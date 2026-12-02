use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::db::Database;
use crate::errors::AppError;
use crate::services::{
    dependencies::{load_installed_packages, DependencyIndex},
    game_process,
    install_context::{resolve_install_context, InstallContext},
    package_identity,
    resource_files as files,
};

const SNAPSHOT_STATE_KEY: &str = "last_profile_snapshot";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub package_ids: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSceneProfileInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub package_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileMissingDependency {
    pub package_id: String,
    pub depends_on_id: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneProfilePreview {
    pub root_package_ids: Vec<String>,
    pub dependency_package_ids: Vec<String>,
    pub required_package_ids: Vec<String>,
    pub to_enable_ids: Vec<String>,
    pub to_disable_ids: Vec<String>,
    pub already_enabled_count: usize,
    pub already_disabled_count: usize,
    pub total_package_count: usize,
    pub missing_dependencies: Vec<ProfileMissingDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TogglePackagesResult {
    pub enabled: bool,
    pub changed_package_ids: Vec<String>,
    pub changed_file_count: usize,
    pub unchanged_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileFileChangeRecord {
    pub package_id: String,
    pub from_path: String,
    pub to_path: String,
    pub was_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRollbackSnapshot {
    pub applied_at: String,
    pub profile_id: Option<String>,
    pub profile_name: String,
    pub enabled_count: usize,
    pub disabled_count: usize,
    pub changes: Vec<ProfileFileChangeRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileApplyResult {
    pub profile_name: String,
    pub enabled_count: usize,
    pub disabled_count: usize,
    pub changed_file_count: usize,
    pub has_rollback_snapshot: bool,
}

#[derive(Debug, Clone)]
struct IndexedFileRecord {
    package_id: String,
    file_path: String,
    enabled: bool,
}

#[derive(Debug, Clone)]
struct PlannedRename {
    package_id: String,
    from: PathBuf,
    to: PathBuf,
    was_enabled: bool,
    target_enabled: bool,
}

fn allowed_roots_for_context(context: &InstallContext) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from(&context.real_addon_dir)];
    if !context.managed_library_dir.trim().is_empty() {
        roots.push(PathBuf::from(&context.managed_library_dir));
    }
    roots
}

fn path_within_allowed_roots(path: &Path, allowed_roots: &[PathBuf]) -> bool {
    let target = fs::canonicalize(path)
        .map(|p| files::path_key(&p.to_string_lossy()))
        .unwrap_or_else(|_| files::path_key(&path.to_string_lossy()));
    allowed_roots.iter().any(|root| {
        let root_key = fs::canonicalize(root)
            .map(|p| files::path_key(&p.to_string_lossy()))
            .unwrap_or_else(|_| files::path_key(&root.to_string_lossy()));
        let trimmed = root_key.trim_end_matches('/');
        target == trimmed || target.starts_with(&format!("{trimmed}/"))
    })
}

fn load_all_indexed_files(conn: &rusqlite::Connection) -> Result<Vec<IndexedFileRecord>, AppError> {
    let mut by_path: BTreeMap<String, IndexedFileRecord> = BTreeMap::new();

    let mut stmt_pkg = conn.prepare("SELECT id, file_path FROM packages")?;
    let pkg_rows = stmt_pkg.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in pkg_rows {
        let (package_id, file_path) = row?;
        let key = files::path_key(&file_path);
        let enabled = !package_identity::is_disabled_var_path(Path::new(&file_path));
        by_path.insert(
            key,
            IndexedFileRecord {
                package_id,
                file_path,
                enabled,
            },
        );
    }

    let mut stmt_phys = conn.prepare("SELECT package_id, file_path FROM physical_packages")?;
    let phys_rows = stmt_phys.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in phys_rows {
        let (package_id, file_path) = row?;
        let key = files::path_key(&file_path);
        let enabled = !package_identity::is_disabled_var_path(Path::new(&file_path));
        by_path.entry(key).or_insert(IndexedFileRecord {
            package_id,
            file_path,
            enabled,
        });
    }

    Ok(by_path.into_values().collect())
}

fn load_dependency_edges(
    conn: &rusqlite::Connection,
) -> Result<HashMap<String, Vec<String>>, AppError> {
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    let mut stmt = conn.prepare("SELECT package_id, depends_on_id FROM dependencies")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (pkg_id, dep_id) = row?;
        edges
            .entry(pkg_id.to_ascii_lowercase())
            .or_default()
            .push(dep_id);
    }
    Ok(edges)
}

/// 利用现有依赖图与安装索引计算传递依赖闭包和启停变更预览。
fn compute_profile_preview_in_conn(
    conn: &rusqlite::Connection,
    requested_root_ids: &[String],
) -> Result<SceneProfilePreview, AppError> {
    let installed = load_installed_packages(conn)?;
    let dep_index = DependencyIndex::new(&installed);
    let edges = load_dependency_edges(conn)?;
    let all_files = load_all_indexed_files(conn)?;

    // 收集所有已知包及其当前启用状态（只要该包有任意物理副本处于启用即视作当前启用）。
    let mut canonical_id_map: HashMap<String, String> = HashMap::new();
    let mut package_enabled_map: HashMap<String, bool> = HashMap::new();
    for rec in &all_files {
        let lower = rec.package_id.to_ascii_lowercase();
        canonical_id_map
            .entry(lower.clone())
            .or_insert_with(|| rec.package_id.clone());
        let entry = package_enabled_map.entry(lower).or_insert(false);
        if rec.enabled {
            *entry = true;
        }
    }
    for pkg in &installed {
        canonical_id_map
            .entry(pkg.id.to_ascii_lowercase())
            .or_insert_with(|| pkg.id.clone());
    }

    let mut root_set_lower: BTreeSet<String> = BTreeSet::new();
    let mut root_package_ids: Vec<String> = Vec::new();
    let mut required_lower: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();

    for raw in requested_root_ids {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(canonical) = canonical_id_map.get(&lower) {
            if root_set_lower.insert(lower.clone()) {
                root_package_ids.push(canonical.clone());
            }
            if required_lower.insert(lower.clone()) {
                queue.push_back(lower);
            }
        }
    }
    root_package_ids.sort();

    let mut missing_seen: HashSet<(String, String)> = HashSet::new();
    let mut missing_dependencies: Vec<ProfileMissingDependency> = Vec::new();

    while let Some(current_lower) = queue.pop_front() {
        let current_canonical = canonical_id_map
            .get(&current_lower)
            .cloned()
            .unwrap_or_else(|| current_lower.clone());
        if let Some(dep_list) = edges.get(&current_lower) {
            for dep_id in dep_list {
                let res = dep_index.resolve(dep_id);
                if let Some(resolved_id) = res.resolved {
                    let resolved_lower = resolved_id.to_ascii_lowercase();
                    if required_lower.insert(resolved_lower.clone()) {
                        queue.push_back(resolved_lower);
                    }
                } else {
                    let key = (current_lower.clone(), dep_id.to_ascii_lowercase());
                    if missing_seen.insert(key) {
                        missing_dependencies.push(ProfileMissingDependency {
                            package_id: current_canonical.clone(),
                            depends_on_id: dep_id.clone(),
                            status: res.status.to_string(),
                        });
                    }
                }
            }
        }
    }

    missing_dependencies.sort_by(|a, b| {
        a.depends_on_id
            .to_ascii_lowercase()
            .cmp(&b.depends_on_id.to_ascii_lowercase())
            .then_with(|| a.package_id.cmp(&b.package_id))
    });

    let mut dependency_package_ids = Vec::new();
    let mut required_package_ids = Vec::new();
    for lower in &required_lower {
        if let Some(canonical) = canonical_id_map.get(lower) {
            required_package_ids.push(canonical.clone());
            if !root_set_lower.contains(lower) {
                dependency_package_ids.push(canonical.clone());
            }
        }
    }
    dependency_package_ids.sort();
    required_package_ids.sort();

    let mut to_enable_ids = Vec::new();
    let mut to_disable_ids = Vec::new();
    let mut already_enabled_count = 0usize;
    let mut already_disabled_count = 0usize;

    for (lower, currently_enabled) in &package_enabled_map {
        let canonical = canonical_id_map
            .get(lower)
            .cloned()
            .unwrap_or_else(|| lower.clone());
        let should_enable = required_lower.contains(lower);
        match (should_enable, *currently_enabled) {
            (true, true) => already_enabled_count += 1,
            (true, false) => to_enable_ids.push(canonical),
            (false, true) => to_disable_ids.push(canonical),
            (false, false) => already_disabled_count += 1,
        }
    }
    to_enable_ids.sort();
    to_disable_ids.sort();

    Ok(SceneProfilePreview {
        root_package_ids,
        dependency_package_ids,
        required_package_ids,
        to_enable_ids,
        to_disable_ids,
        already_enabled_count,
        already_disabled_count,
        total_package_count: package_enabled_map.len(),
        missing_dependencies,
    })
}

/// 校验并执行一批原地 `.var` <-> `.var.disabled` 重命名，同时在单事务内更新数据库；任一步失败立即回滚。
fn execute_planned_renames(
    db: &Database,
    allowed_roots: &[PathBuf],
    planned: &[PlannedRename],
    snapshot_to_store: Option<ProfileRollbackSnapshot>,
    clear_snapshot: bool,
) -> Result<usize, String> {
    if planned.is_empty() && snapshot_to_store.is_none() && !clear_snapshot {
        return Ok(0);
    }

    // 1. 前置完整校验：归属目录、无符号链接、源文件存在、目标路径无已存在文件且批内无冲突。
    let mut planned_targets: HashSet<String> = HashSet::new();
    let mut planned_sources: HashSet<String> = HashSet::new();
    for item in planned {
        planned_sources.insert(files::path_key(&item.from.to_string_lossy()));
    }
    for item in planned {
        files::ensure_no_links(&item.from)?;
        files::ensure_no_links(&item.to)?;
        if !item.from.is_file() {
            return Err(format!("找不到要切换的资源文件: {}", item.from.display()));
        }
        if !path_within_allowed_roots(&item.from, allowed_roots) {
            return Err(format!(
                "拒绝修改当前游戏目录之外的文件: {}",
                item.from.display()
            ));
        }
        let target_key = files::path_key(&item.to.to_string_lossy());
        if !planned_targets.insert(target_key.clone()) {
            return Err(format!("切换目标路径存在冲突: {}", item.to.display()));
        }
        if item.to.exists() && !planned_sources.contains(&target_key) {
            return Err(format!(
                "目标文件名已存在，为避免覆盖已中止切换: {}",
                item.to.display()
            ));
        }
    }

    // 2. 顺序执行磁盘原地重命名，出错立即逆序回滚。
    let mut renamed: Vec<(&Path, &Path)> = Vec::with_capacity(planned.len());
    for item in planned {
        if let Err(err) = fs::rename(&item.from, &item.to) {
            let mut rollback_errors = vec![format!(
                "切换 {} -> {} 失败: {}",
                item.from.display(),
                item.to.display(),
                err
            )];
            for (src, dst) in renamed.iter().rev() {
                if let Err(rb_err) = fs::rename(dst, src) {
                    rollback_errors.push(format!(
                        "回滚 {} -> {} 失败: {}",
                        dst.display(),
                        src.display(),
                        rb_err
                    ));
                }
            }
            return Err(rollback_errors.join("\n"));
        }
        renamed.push((&item.from, &item.to));
    }

    // 3. 在单个数据库事务中更新全部路径与启用状态（及快照）；若 DB 失败则回滚磁盘重命名。
    let db_result = db.with_conn(|conn| {
        let tx = conn.unchecked_transaction()?;
        for item in planned {
            let from_str = item.from.to_string_lossy();
            let to_str = item.to.to_string_lossy();
            let from_key = files::path_key(&from_str);
            let enabled_int = i32::from(item.target_enabled);
            tx.execute(
                "UPDATE packages SET file_path = ?1, enabled = ?2, updated_at = datetime('now')
                 WHERE lower(replace(file_path, '\\', '/')) = ?3",
                rusqlite::params![to_str.as_ref(), enabled_int, from_key],
            )?;
            tx.execute(
                "UPDATE physical_packages SET file_path = ?1, enabled = ?2
                 WHERE lower(replace(file_path, '\\', '/')) = ?3",
                rusqlite::params![to_str.as_ref(), enabled_int, from_key],
            )?;
        }
        if clear_snapshot {
            tx.execute(
                "DELETE FROM profile_state WHERE key = ?1",
                [SNAPSHOT_STATE_KEY],
            )?;
        } else if let Some(snapshot) = &snapshot_to_store {
            let serialized = serde_json::to_string(snapshot)?;
            tx.execute(
                "INSERT INTO profile_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![SNAPSHOT_STATE_KEY, serialized],
            )?;
        }
        tx.commit()?;
        Ok(())
    });

    if let Err(db_err) = db_result {
        let mut errors = vec![format!("更新数据库状态失败，已回滚文件切换: {}", db_err)];
        for (src, dst) in renamed.iter().rev() {
            if let Err(rb_err) = fs::rename(dst, src) {
                errors.push(format!(
                    "回滚 {} -> {} 失败: {}",
                    dst.display(),
                    src.display(),
                    rb_err
                ));
            }
        }
        return Err(errors.join("\n"));
    }

    Ok(planned.len())
}

fn toggle_packages_internal(
    db: &Database,
    vam_root: &Path,
    allowed_roots: &[PathBuf],
    package_ids: &[String],
    enable: bool,
    check_game_running: impl FnOnce(&Path) -> Result<bool, String>,
) -> Result<TogglePackagesResult, String> {
    if check_game_running(vam_root)? {
        return Err("检测到当前 VaM 游戏正在运行，请先关闭游戏再启用或禁用资源包".into());
    }
    let targets_lower: HashSet<String> = package_ids
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if targets_lower.is_empty() {
        return Err("请至少选择一个资源包".into());
    }

    let records = db
        .with_conn(load_all_indexed_files)
        .map_err(|e| e.to_string())?;

    let mut planned = Vec::new();
    let mut changed_pkgs: BTreeSet<String> = BTreeSet::new();
    let mut unchanged_pkgs: HashSet<String> = HashSet::new();

    for rec in records {
        let lower = rec.package_id.to_ascii_lowercase();
        if !targets_lower.contains(&lower) {
            continue;
        }
        let from = PathBuf::from(&rec.file_path);
        let Some(to) = package_identity::toggled_var_path(&from, enable) else {
            continue;
        };
        if files::path_key(&from.to_string_lossy()) == files::path_key(&to.to_string_lossy()) {
            unchanged_pkgs.insert(lower);
            continue;
        }
        changed_pkgs.insert(rec.package_id.clone());
        planned.push(PlannedRename {
            package_id: rec.package_id,
            from,
            to,
            was_enabled: rec.enabled,
            target_enabled: enable,
        });
    }

    let changed_file_count = execute_planned_renames(db, allowed_roots, &planned, None, false)?;
    for id in &changed_pkgs {
        unchanged_pkgs.remove(&id.to_ascii_lowercase());
    }

    Ok(TogglePackagesResult {
        enabled: enable,
        changed_package_ids: changed_pkgs.into_iter().collect(),
        changed_file_count,
        unchanged_count: unchanged_pkgs.len(),
    })
}

fn apply_profile_internal(
    db: &Database,
    vam_root: &Path,
    allowed_roots: &[PathBuf],
    profile_id: Option<String>,
    profile_name: String,
    root_package_ids: &[String],
    check_game_running: impl FnOnce(&Path) -> Result<bool, String>,
) -> Result<ProfileApplyResult, String> {
    if check_game_running(vam_root)? {
        return Err("检测到当前 VaM 游戏正在运行，请先关闭游戏再切换场景方案".into());
    }

    let (preview, records) = db
        .with_conn(|conn| {
            let preview = compute_profile_preview_in_conn(conn, root_package_ids)?;
            let records = load_all_indexed_files(conn)?;
            Ok((preview, records))
        })
        .map_err(|e| e.to_string())?;

    if preview.root_package_ids.is_empty() {
        return Err("当前方案中没有可匹配的已安装起点资源包".into());
    }

    let required_lower: HashSet<String> = preview
        .required_package_ids
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let mut planned = Vec::new();
    let mut enabled_pkgs: HashSet<String> = HashSet::new();
    let mut disabled_pkgs: HashSet<String> = HashSet::new();

    for rec in records {
        let lower = rec.package_id.to_ascii_lowercase();
        let should_enable = required_lower.contains(&lower);
        let from = PathBuf::from(&rec.file_path);
        let Some(to) = package_identity::toggled_var_path(&from, should_enable) else {
            continue;
        };
        if files::path_key(&from.to_string_lossy()) == files::path_key(&to.to_string_lossy()) {
            continue;
        }
        if should_enable {
            enabled_pkgs.insert(lower);
        } else {
            disabled_pkgs.insert(lower);
        }
        planned.push(PlannedRename {
            package_id: rec.package_id,
            from,
            to,
            was_enabled: rec.enabled,
            target_enabled: should_enable,
        });
    }

    let snapshot = if !planned.is_empty() {
        Some(ProfileRollbackSnapshot {
            applied_at: chrono::Utc::now().to_rfc3339(),
            profile_id,
            profile_name: profile_name.clone(),
            enabled_count: enabled_pkgs.len(),
            disabled_count: disabled_pkgs.len(),
            changes: planned
                .iter()
                .map(|item| ProfileFileChangeRecord {
                    package_id: item.package_id.clone(),
                    from_path: item.from.to_string_lossy().into_owned(),
                    to_path: item.to.to_string_lossy().into_owned(),
                    was_enabled: item.was_enabled,
                })
                .collect(),
        })
    } else {
        None
    };

    let has_rollback_snapshot = snapshot.is_some();
    let changed_file_count =
        execute_planned_renames(db, allowed_roots, &planned, snapshot, false)?;

    Ok(ProfileApplyResult {
        profile_name,
        enabled_count: enabled_pkgs.len(),
        disabled_count: disabled_pkgs.len(),
        changed_file_count,
        has_rollback_snapshot,
    })
}

fn rollback_profile_internal(
    db: &Database,
    vam_root: &Path,
    allowed_roots: &[PathBuf],
    check_game_running: impl FnOnce(&Path) -> Result<bool, String>,
) -> Result<ProfileApplyResult, String> {
    if check_game_running(vam_root)? {
        return Err("检测到当前 VaM 游戏正在运行，请先关闭游戏再回滚场景方案".into());
    }

    let snapshot = load_last_snapshot_from_db(db)?.ok_or_else(|| "当前没有可回滚的切换记录".to_string())?;
    let mut planned = Vec::with_capacity(snapshot.changes.len());
    let mut restored_enabled_pkgs: HashSet<String> = HashSet::new();
    let mut restored_disabled_pkgs: HashSet<String> = HashSet::new();

    for record in snapshot.changes.iter().rev() {
        let current_path = PathBuf::from(&record.to_path);
        let original_path = PathBuf::from(&record.from_path);
        if files::path_key(&current_path.to_string_lossy())
            == files::path_key(&original_path.to_string_lossy())
        {
            continue;
        }
        let lower = record.package_id.to_ascii_lowercase();
        if record.was_enabled {
            restored_enabled_pkgs.insert(lower);
        } else {
            restored_disabled_pkgs.insert(lower);
        }
        planned.push(PlannedRename {
            package_id: record.package_id.clone(),
            from: current_path,
            to: original_path,
            was_enabled: !record.was_enabled,
            target_enabled: record.was_enabled,
        });
    }

    let changed_file_count = execute_planned_renames(db, allowed_roots, &planned, None, true)?;
    Ok(ProfileApplyResult {
        profile_name: snapshot.profile_name,
        enabled_count: restored_enabled_pkgs.len(),
        disabled_count: restored_disabled_pkgs.len(),
        changed_file_count,
        has_rollback_snapshot: false,
    })
}

fn load_last_snapshot_from_db(db: &Database) -> Result<Option<ProfileRollbackSnapshot>, String> {
    db.with_conn(|conn| {
        let raw: Option<String> = match conn.query_row(
            "SELECT value FROM profile_state WHERE key = ?1",
            [SNAPSHOT_STATE_KEY],
            |row| row.get(0),
        ) {
            Ok(v) => Some(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(e.into()),
        };
        let Some(text) = raw else {
            return Ok(None);
        };
        let snapshot: ProfileRollbackSnapshot = serde_json::from_str(&text)?;
        Ok(Some(snapshot))
    })
    .map_err(|e| e.to_string())
}

fn notify_library_toggled(app_handle: &AppHandle, package_ids: Vec<String>) {
    super::library_events::emit_library_index_changed(
        app_handle,
        "packages_enabled_changed",
        &[
            "packages",
            "dashboard",
            "dependencies",
            "statistics",
            "folders",
        ],
        package_ids,
        vec![],
    );
    crate::services::scene_browser_index::schedule_sync(app_handle);
}

#[tauri::command]
pub async fn set_packages_enabled(
    app_handle: AppHandle,
    db: State<'_, Database>,
    package_ids: Vec<String>,
    enabled: bool,
) -> Result<TogglePackagesResult, String> {
    let db_clone = db.inner().clone();
    let app_clone = app_handle.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _guard = files::maintenance_lock()?;
        let context = resolve_install_context(&app_clone)?;
        let allowed_roots = allowed_roots_for_context(&context);
        toggle_packages_internal(
            &db_clone,
            Path::new(&context.vam_root),
            &allowed_roots,
            &package_ids,
            enabled,
            |root| game_process::game_running(root),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    if result.changed_file_count > 0 {
        notify_library_toggled(&app_handle, result.changed_package_ids.clone());
    }
    Ok(result)
}

#[tauri::command]
pub async fn enable_all_packages(
    app_handle: AppHandle,
    db: State<'_, Database>,
) -> Result<TogglePackagesResult, String> {
    let db_clone = db.inner().clone();
    let app_clone = app_handle.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _guard = files::maintenance_lock()?;
        let context = resolve_install_context(&app_clone)?;
        let allowed_roots = allowed_roots_for_context(&context);
        let disabled_ids: Vec<String> = db_clone
            .with_conn(|conn| {
                let records = load_all_indexed_files(conn)?;
                Ok(records
                    .into_iter()
                    .filter(|r| !r.enabled)
                    .map(|r| r.package_id)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect())
            })
            .map_err(|e| e.to_string())?;
        if disabled_ids.is_empty() {
            return Ok(TogglePackagesResult {
                enabled: true,
                changed_package_ids: vec![],
                changed_file_count: 0,
                unchanged_count: 0,
            });
        }
        toggle_packages_internal(
            &db_clone,
            Path::new(&context.vam_root),
            &allowed_roots,
            &disabled_ids,
            true,
            |root| game_process::game_running(root),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    if result.changed_file_count > 0 {
        notify_library_toggled(&app_handle, result.changed_package_ids.clone());
    }
    Ok(result)
}

#[tauri::command]
pub async fn list_scene_profiles(db: State<'_, Database>) -> Result<Vec<SceneProfile>, String> {
    db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, name, description, package_ids, created_at, updated_at
             FROM scene_profiles
             ORDER BY updated_at DESC, name ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let ids_json: String = row.get(3)?;
                let package_ids: Vec<String> = serde_json::from_str(&ids_json).unwrap_or_default();
                Ok(SceneProfile {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    package_ids,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_scene_profile(
    db: State<'_, Database>,
    profile: SaveSceneProfileInput,
) -> Result<SceneProfile, String> {
    let name = profile.name.trim().to_string();
    if name.is_empty() {
        return Err("方案名称不能为空".into());
    }
    let description = profile.description.trim().to_string();
    let mut seen = HashSet::new();
    let mut package_ids = Vec::new();
    for id in profile.package_ids {
        let trimmed = id.trim().to_string();
        if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
            package_ids.push(trimmed);
        }
    }

    let id = profile
        .id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "prof_{}",
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
            )
        });
    let ids_json = serde_json::to_string(&package_ids).map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();

    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO scene_profiles (id, name, description, package_ids, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               description = excluded.description,
               package_ids = excluded.package_ids,
               updated_at = excluded.updated_at",
            rusqlite::params![id, name, description, ids_json, now],
        )?;
        let saved = conn.query_row(
            "SELECT id, name, description, package_ids, created_at, updated_at
             FROM scene_profiles WHERE id = ?1",
            [&id],
            |row| {
                let raw_ids: String = row.get(3)?;
                let parsed_ids: Vec<String> = serde_json::from_str(&raw_ids).unwrap_or_default();
                Ok(SceneProfile {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    package_ids: parsed_ids,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            },
        )?;
        Ok(saved)
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_scene_profile(
    db: State<'_, Database>,
    profile_id: String,
) -> Result<(), String> {
    db.with_conn(|conn| {
        conn.execute("DELETE FROM scene_profiles WHERE id = ?1", [&profile_id])?;
        Ok(())
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn preview_scene_profile(
    db: State<'_, Database>,
    package_ids: Vec<String>,
) -> Result<SceneProfilePreview, String> {
    let db_clone = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        db_clone
            .with_conn(|conn| compute_profile_preview_in_conn(conn, &package_ids))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn apply_scene_profile(
    app_handle: AppHandle,
    db: State<'_, Database>,
    profile_id: Option<String>,
    profile_name: Option<String>,
    package_ids: Vec<String>,
) -> Result<ProfileApplyResult, String> {
    let db_clone = db.inner().clone();
    let app_clone = app_handle.clone();
    let display_name = profile_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Custom Profile".to_string());

    let result = tauri::async_runtime::spawn_blocking(move || {
        let _guard = files::maintenance_lock()?;
        let context = resolve_install_context(&app_clone)?;
        let allowed_roots = allowed_roots_for_context(&context);
        apply_profile_internal(
            &db_clone,
            Path::new(&context.vam_root),
            &allowed_roots,
            profile_id,
            display_name,
            &package_ids,
            |root| game_process::game_running(root),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    if result.changed_file_count > 0 {
        notify_library_toggled(&app_handle, vec![]);
    }
    Ok(result)
}

#[tauri::command]
pub async fn get_last_profile_snapshot(
    db: State<'_, Database>,
) -> Result<Option<ProfileRollbackSnapshot>, String> {
    load_last_snapshot_from_db(&db)
}

#[tauri::command]
pub async fn rollback_last_scene_profile(
    app_handle: AppHandle,
    db: State<'_, Database>,
) -> Result<ProfileApplyResult, String> {
    let db_clone = db.inner().clone();
    let app_clone = app_handle.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _guard = files::maintenance_lock()?;
        let context = resolve_install_context(&app_clone)?;
        let allowed_roots = allowed_roots_for_context(&context);
        rollback_profile_internal(
            &db_clone,
            Path::new(&context.vam_root),
            &allowed_roots,
            |root| game_process::game_running(root),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    if result.changed_file_count > 0 {
        notify_library_toggled(&app_handle, vec![]);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{
        dedup_analysis, resource_files::tests::TestDir, scanner,
    };
    use std::io::Write;
    use std::sync::atomic::AtomicBool;

    fn write_test_var(path: &Path, deps: &[&str], content_entry: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        let mut dep_obj = serde_json::Map::new();
        for d in deps {
            dep_obj.insert((*d).to_string(), serde_json::json!({}));
        }
        let meta = serde_json::json!({
            "licenseType": "CC BY",
            "dependencies": dep_obj,
        });
        zip.start_file("meta.json", opts).unwrap();
        zip.write_all(meta.to_string().as_bytes()).unwrap();
        zip.start_file(content_entry, opts).unwrap();
        zip.write_all(b"{}").unwrap();
        zip.finish().unwrap();
    }

    fn scan_into_db(root: &Path, db: &Database) {
        let (pkgs, res) = scanner::scan_addon_packages_simple(root).unwrap();
        assert!(res.errors.is_empty(), "scan errors: {:?}", res.errors);
        db.with_conn(|conn| {
            for pkg in &pkgs {
                files::index_parsed_package(conn, pkg)?;
            }
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn disabled_var_packages_are_indexed_satisfy_deps_and_join_dedup() {
        let dir = TestDir::new();
        let addons = dir.0.join("AddonPackages");
        let db = Database::new(&dir.0.join("library.db")).unwrap();

        // Scene 依赖 Base，而 Base 当前为 .var.disabled 状态，且另有同内容副本在子目录
        write_test_var(
            &addons.join("Author.SceneA.1.var"),
            &["Lib.Base.1"],
            "Saves/scene/a.json",
        );
        let base_disabled = addons.join("Lib.Base.1.var.disabled");
        write_test_var(&base_disabled, &[], "Custom/Assets/base.assetbundle");
        let base_copy = addons.join("sub/Lib.Base.1.var");
        fs::create_dir_all(base_copy.parent().unwrap()).unwrap();
        fs::copy(&base_disabled, &base_copy).unwrap();

        scan_into_db(&dir.0, &db);

        // 1. 完整索引且不丢失包 ID 与启用状态
        db.with_conn(|conn| {
            let installed = load_installed_packages(conn)?;
            let idx = DependencyIndex::new(&installed);
            assert_eq!(idx.resolve("Lib.Base.1").status, "satisfied");
            let disabled_flag: i32 = conn.query_row(
                "SELECT enabled FROM physical_packages WHERE lower(replace(file_path,'\\','/'))=?1",
                [files::path_key(&base_disabled.to_string_lossy())],
                |r| r.get(0),
            )?;
            assert_eq!(disabled_flag, 0);
            Ok(())
        })
        .unwrap();

        // 2. 去重分析能识别 .var.disabled 与 .var 的同包重复副本
        let snapshot = dedup_analysis::analyze(
            &addons,
            HashSet::new(),
            dedup_analysis::Mode::Standard,
            Some(&db),
            &dedup_analysis::Protection {
                complete: true,
                required: HashMap::new(),
                manual: HashSet::new(),
            },
            &AtomicBool::new(false),
            &mut |_, _, _, _| {},
        )
        .unwrap();
        assert!(
            snapshot.groups.iter().any(|g| g.instances.len() == 2
                && g.instances
                    .iter()
                    .any(|i| i.package_id.eq_ignore_ascii_case("Lib.Base.1"))),
            "dedup should group .var and .var.disabled copies together"
        );

        // 3. 清理引用检查不会漏掉 .var.disabled 且不绕过保护规则
        let ctx = crate::services::resource_cleanup::Context {
            vam_root: dir.0.to_string_lossy().into_owned(),
            library_key: files::path_key(&addons.to_string_lossy()),
            roots: vec![addons.to_string_lossy().into_owned()],
            managed: false,
            shared: false,
        };
        let cleanup_plan = crate::services::resource_cleanup::make_plan(
            &db,
            ctx,
            "plan_disabled_check".into(),
            vec!["Lib.Base.1".into()],
            false,
            vec![],
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        assert!(
            cleanup_plan.preview.items.is_empty(),
            "referenced .var.disabled package must not enter removable items"
        );
        let blocked_base = cleanup_plan
            .preview
            .blocked
            .iter()
            .find(|p| p.package_id.eq_ignore_ascii_case("Lib.Base.1"))
            .expect("referenced .var.disabled package must be blocked in resource cleanup preview");
        assert_eq!(blocked_base.file_count, 2);
    }

    #[test]
    fn toggle_packages_and_profile_closure_apply_and_rollback_safely() {
        let dir = TestDir::new();
        let addons = dir.0.join("AddonPackages");
        let db = Database::new(&dir.0.join("library.db")).unwrap();

        // 依赖链：SceneA -> Mid -> Base（Base 初始禁用）；另有一个无关包 Extra（初始启用）
        let scene_path = addons.join("Author.SceneA.1.var");
        let mid_path = addons.join("Author.Mid.1.var");
        let base_disabled = addons.join("Author.Base.1.var.disabled");
        let extra_path = addons.join("Other.Extra.1.var");

        write_test_var(&scene_path, &["Author.Mid.1"], "Saves/scene/main.json");
        write_test_var(&mid_path, &["Author.Base.1"], "Custom/Clothing/mid.vap");
        write_test_var(&base_disabled, &[], "Custom/Assets/base.txt");
        write_test_var(&extra_path, &[], "Saves/scene/extra.json");

        scan_into_db(&dir.0, &db);
        let allowed = vec![addons.clone()];

        // 1. 预览以 SceneA 为起点的闭包
        let preview = db
            .with_conn(|conn| {
                compute_profile_preview_in_conn(conn, &["Author.SceneA.1".to_string()])
            })
            .unwrap();
        assert_eq!(preview.root_package_ids, vec!["Author.SceneA.1"]);
        assert_eq!(
            preview.dependency_package_ids,
            vec!["Author.Base.1", "Author.Mid.1"]
        );
        assert_eq!(preview.to_enable_ids, vec!["Author.Base.1"]);
        assert_eq!(preview.to_disable_ids, vec!["Other.Extra.1"]);

        // 2. 游戏运行中拒绝切换
        let err = apply_profile_internal(
            &db,
            &dir.0,
            &allowed,
            Some("p1".into()),
            "夜场方案".into(),
            &["Author.SceneA.1".to_string()],
            |_| Ok(true),
        )
        .unwrap_err();
        assert!(err.contains("运行"));

        // 3. 正式应用 Profile：Base 启用为 .var，Extra 禁用为 .var.disabled
        let applied = apply_profile_internal(
            &db,
            &dir.0,
            &allowed,
            Some("p1".into()),
            "夜场方案".into(),
            &["Author.SceneA.1".to_string()],
            |_| Ok(false),
        )
        .unwrap();
        assert_eq!(applied.enabled_count, 1);
        assert_eq!(applied.disabled_count, 1);
        assert!(applied.has_rollback_snapshot);
        assert!(addons.join("Author.Base.1.var").is_file());
        assert!(!base_disabled.exists());
        assert!(addons.join("Other.Extra.1.var.disabled").is_file());
        assert!(!extra_path.exists());

        // 验证数据库 enabled 同步更新
        db.with_conn(|conn| {
            let base_en: i32 =
                conn.query_row("SELECT enabled FROM packages WHERE id='Author.Base.1'", [], |r| {
                    r.get(0)
                })?;
            let extra_en: i32 =
                conn.query_row("SELECT enabled FROM packages WHERE id='Other.Extra.1'", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(base_en, 1);
            assert_eq!(extra_en, 0);
            Ok(())
        })
        .unwrap();

        // 4. 一键回滚应精确恢复 Base 为禁用、Extra 为启用，并清除快照
        let rolled = rollback_profile_internal(&db, &dir.0, &allowed, |_| Ok(false)).unwrap();
        assert_eq!(rolled.changed_file_count, 2);
        assert!(!rolled.has_rollback_snapshot);
        assert!(base_disabled.is_file());
        assert!(extra_path.is_file());
        assert!(load_last_snapshot_from_db(&db).unwrap().is_none());

        // 5. 单包切换与冲突保护测试
        let toggled = toggle_packages_internal(
            &db,
            &dir.0,
            &allowed,
            &["Other.Extra.1".to_string()],
            false,
            |_| Ok(false),
        )
        .unwrap();
        assert_eq!(toggled.changed_file_count, 1);
        assert!(addons.join("Other.Extra.1.var.disabled").is_file());

        // 如果目标文件已存在，应显式拦截不覆盖
        fs::write(&extra_path, b"do not overwrite").unwrap();
        let conflict = toggle_packages_internal(
            &db,
            &dir.0,
            &allowed,
            &["Other.Extra.1".to_string()],
            true,
            |_| Ok(false),
        )
        .unwrap_err();
        assert!(conflict.contains("已存在"));
        assert_eq!(fs::read(&extra_path).unwrap(), b"do not overwrite");
    }
}
