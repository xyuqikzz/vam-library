//! VaM Hub 已安装包版本更新检测（Update Checker）、忽略管理与下载后旧版安全回收。
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures::stream::{self, StreamExt};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::hub::{fetch_hub_package_info_basic, HubApiResponse};
use crate::db::Database;
use crate::errors::AppError;
use crate::services::downloader::{parse_package_info, DownloadItem};
use crate::services::game_process;
use crate::services::install_context::resolve_install_context;
use crate::services::resource_files as files;

const MAX_CONCURRENT_UPDATE_CHECKS: usize = 6;

/// 管理正在进行的更新检查任务的取消信号。
#[derive(Default)]
pub struct HubUpdateCheckState {
    active_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubUpdateIgnoreEntry {
    pub package_key: String,
    /// `0` 表示忽略整个包的全部更新；正数表示忽略该指定版本号及以下。
    pub ignored_version: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubUpdateProgressPayload {
    pub checked: usize,
    pub total: usize,
    pub found: usize,
    pub current: String,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubPackageUpdateItem {
    pub package_key: String,
    pub creator: String,
    pub name: String,
    pub resource_types: Vec<String>,
    pub installed_version: i32,
    pub installed_package_id: String,
    pub installed_size_bytes: u64,
    pub latest_version: i32,
    pub latest_filename: String,
    pub latest_size_bytes: u64,
    pub size_delta_bytes: i64,
    pub download_url: String,
    pub resource_id: Option<String>,
    pub title: Option<String>,
    /// `None` 未忽略；`Some("package")` 整包忽略；`Some("version")` 仅忽略此版本
    pub ignored_mode: Option<String>,
    /// 固定依赖当前已安装旧版本的其他包 ID 列表（用于提示为何旧版会被保留）
    pub pinned_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubUpdateCheckResult {
    pub updates: Vec<HubPackageUpdateItem>,
    pub checked_count: usize,
    pub total_candidates: usize,
    pub not_found_count: usize,
    pub error_count: usize,
    pub ignored_count: usize,
    pub cancelled: bool,
}

#[derive(Debug, Clone)]
struct InstalledPackageCandidate {
    package_key: String,
    creator: String,
    name: String,
    resource_types: Vec<String>,
    installed_version: i32,
    installed_package_id: String,
    installed_size_bytes: u64,
    pinned_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HubLatestCandidate {
    version: i32,
    filename: String,
    size_bytes: u64,
    download_url: String,
    resource_id: Option<String>,
    title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldVersionRetireOutcome {
    pub trashed_package_ids: Vec<String>,
    pub retained_reasons: Vec<String>,
}

fn normalize_package_key(creator: &str, name: &str) -> String {
    format!("{}.{}", creator.trim().to_lowercase(), name.trim().to_lowercase())
}

fn normalize_raw_key(raw: &str) -> String {
    raw.trim().to_lowercase()
}

/// 解析 Hub 文件大小字符串（支持纯字节整数或带 KB/MB/GB 单位的字符串）。
fn parse_hub_size_bytes(raw: Option<&str>) -> u64 {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0;
    };
    if let Ok(bytes) = text.replace(',', "").parse::<u64>() {
        return bytes;
    }
    let upper = text.to_ascii_uppercase();
    let (num_part, multiplier) = if let Some(prefix) = upper.strip_suffix("GB") {
        (prefix.trim(), 1024.0 * 1024.0 * 1024.0)
    } else if let Some(prefix) = upper.strip_suffix("MB") {
        (prefix.trim(), 1024.0 * 1024.0)
    } else if let Some(prefix) = upper.strip_suffix("KB") {
        (prefix.trim(), 1024.0)
    } else if let Some(prefix) = upper.strip_suffix('B') {
        (prefix.trim(), 1.0)
    } else {
        (upper.as_str(), 1.0)
    };
    num_part
        .replace(',', "")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| (v * multiplier).round() as u64)
        .unwrap_or(0)
}

/// 从数据库汇总每个 `creator.name` 的最高已安装数字版本，并附带固定版本依赖引用信息。
fn load_installed_candidates(
    conn: &Connection,
    creator_filter: Option<&str>,
    resource_type_filter: Option<&str>,
) -> Result<Vec<InstalledPackageCandidate>, AppError> {
    // 1. 收集所有非 latest 的固定版本依赖引用：depends_on_id(lower) -> Vec<dependent_package_id>
    let mut pinned_map: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT package_id, depends_on_id, required_version
             FROM dependencies
             WHERE LOWER(TRIM(required_version)) != 'latest' AND TRIM(required_version) != ''",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (pkg_id, dep_id, req_ver) = row?;
            if req_ver.trim().parse::<i32>().is_ok() && !pkg_id.eq_ignore_ascii_case(&dep_id) {
                pinned_map
                    .entry(dep_id.to_lowercase())
                    .or_default()
                    .push(pkg_id);
            }
        }
        for users in pinned_map.values_mut() {
            users.sort();
            users.dedup();
        }
    }

    // 2. 读取已安装包并按 creator.name 聚合最高版本
    let mut stmt = conn.prepare(
        "SELECT id, creator, name, version, size_bytes, resource_types
         FROM packages
         WHERE version > 0
         ORDER BY LOWER(creator), LOWER(name), version DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i32>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;

    let creator_needle = creator_filter
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let type_needle = resource_type_filter
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty() && s != "all");

    let mut by_key: HashMap<String, InstalledPackageCandidate> = HashMap::new();
    let mut all_pinned_by_key: HashMap<String, HashSet<String>> = HashMap::new();

    for row in rows {
        let (id, creator, name, version, size_bytes, resource_types_json) = row?;
        if creator.trim().is_empty() || name.trim().is_empty() {
            continue;
        }
        let key = normalize_package_key(&creator, &name);
        if let Some(users) = pinned_map.get(&id.to_lowercase()) {
            all_pinned_by_key
                .entry(key.clone())
                .or_default()
                .extend(users.iter().cloned());
        }

        let types: Vec<String> =
            serde_json::from_str::<Vec<String>>(&resource_types_json).unwrap_or_default();

        by_key.entry(key.clone()).or_insert_with(|| InstalledPackageCandidate {
            package_key: key,
            creator,
            name,
            resource_types: types,
            installed_version: version,
            installed_package_id: id,
            installed_size_bytes: size_bytes.max(0) as u64,
            pinned_by: Vec::new(),
        });
    }

    let mut list: Vec<InstalledPackageCandidate> = by_key
        .into_values()
        .filter_map(|mut item| {
            if let Some(ref c) = creator_needle {
                if item.creator.to_lowercase() != *c {
                    return None;
                }
            }
            if let Some(ref t) = type_needle {
                if !item
                    .resource_types
                    .iter()
                    .any(|rt| rt.eq_ignore_ascii_case(t))
                {
                    return None;
                }
            }
            if let Some(users) = all_pinned_by_key.remove(&item.package_key) {
                let mut sorted: Vec<String> = users.into_iter().collect();
                sorted.sort();
                item.pinned_by = sorted;
            }
            Some(item)
        })
        .collect();

    list.sort_by(|a, b| a.package_key.cmp(&b.package_key));
    Ok(list)
}

fn load_ignores_map(conn: &Connection) -> Result<HashMap<String, HashSet<i64>>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT package_key, ignored_version FROM hub_update_ignores",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut map: HashMap<String, HashSet<i64>> = HashMap::new();
    for row in rows {
        let (key, ver) = row?;
        map.entry(normalize_raw_key(&key)).or_default().insert(ver);
    }
    Ok(map)
}

fn resolve_ignore_mode(
    ignores: &HashMap<String, HashSet<i64>>,
    package_key: &str,
    latest_version: i32,
) -> Option<String> {
    let entries = ignores.get(&normalize_raw_key(package_key))?;
    if entries.contains(&0) {
        return Some("package".into());
    }
    if entries.iter().any(|&v| v > 0 && v >= latest_version as i64) {
        return Some("version".into());
    }
    None
}

/// 从 Hub API 详情响应中提取与 `creator.name` 匹配的最高版本 `.var` 文件。
fn extract_latest_hub_candidate(
    creator: &str,
    name: &str,
    response: &HubApiResponse,
) -> Option<HubLatestCandidate> {
    let target_key = normalize_package_key(creator, name);
    let hub_files = response.hub_files.as_ref()?;
    let mut best: Option<HubLatestCandidate> = None;

    for file in hub_files {
        let Some(filename) = file.filename.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if !filename.to_ascii_lowercase().ends_with(".var") {
            continue;
        }
        let Some(url) = file.url_hosted.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(parsed) = parse_package_info(filename) else {
            continue;
        };
        if normalize_package_key(&parsed.creator, &parsed.name) != target_key {
            continue;
        }
        let size_bytes = parse_hub_size_bytes(file.file_size.as_deref());
        let replace = best
            .as_ref()
            .is_none_or(|current| parsed.version > current.version);
        if replace {
            best = Some(HubLatestCandidate {
                version: parsed.version,
                filename: filename.to_string(),
                size_bytes,
                download_url: url.to_string(),
                resource_id: response.resource_id.clone(),
                title: response.title.clone(),
            });
        }
    }

    best
}

fn build_update_item(
    candidate: &InstalledPackageCandidate,
    latest: HubLatestCandidate,
    ignores: &HashMap<String, HashSet<i64>>,
) -> Option<HubPackageUpdateItem> {
    if latest.version <= candidate.installed_version {
        return None;
    }
    let ignored_mode = resolve_ignore_mode(ignores, &candidate.package_key, latest.version);
    let size_delta_bytes = latest.size_bytes as i64 - candidate.installed_size_bytes as i64;
    Some(HubPackageUpdateItem {
        package_key: candidate.package_key.clone(),
        creator: candidate.creator.clone(),
        name: candidate.name.clone(),
        resource_types: candidate.resource_types.clone(),
        installed_version: candidate.installed_version,
        installed_package_id: candidate.installed_package_id.clone(),
        installed_size_bytes: candidate.installed_size_bytes,
        latest_version: latest.version,
        latest_filename: latest.filename,
        latest_size_bytes: latest.size_bytes,
        size_delta_bytes,
        download_url: latest.download_url,
        resource_id: latest.resource_id,
        title: latest.title,
        ignored_mode,
        pinned_by: candidate.pinned_by.clone(),
    })
}

fn set_ignore_in_conn(
    conn: &Connection,
    package_key: &str,
    ignored_version: i64,
) -> Result<(), AppError> {
    let key = normalize_raw_key(package_key);
    if key.is_empty() {
        return Err(AppError::Io("无效的资源包标识".into()));
    }
    let version = ignored_version.max(0);
    let tx = conn.unchecked_transaction()?;
    if version == 0 {
        tx.execute("DELETE FROM hub_update_ignores WHERE package_key = ?1", [&key])?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO hub_update_ignores (package_key, ignored_version) VALUES (?1, ?2)",
        params![key, version],
    )?;
    tx.commit()?;
    Ok(())
}

fn remove_ignore_in_conn(
    conn: &Connection,
    package_key: &str,
    ignored_version: Option<i64>,
) -> Result<(), AppError> {
    let key = normalize_raw_key(package_key);
    if let Some(version) = ignored_version {
        conn.execute(
            "DELETE FROM hub_update_ignores WHERE package_key = ?1 AND ignored_version = ?2",
            params![key, version],
        )?;
    } else {
        conn.execute(
            "DELETE FROM hub_update_ignores WHERE package_key = ?1",
            [&key],
        )?;
    }
    Ok(())
}

fn list_ignores_in_conn(conn: &Connection) -> Result<Vec<HubUpdateIgnoreEntry>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT package_key, ignored_version, created_at
         FROM hub_update_ignores
         ORDER BY package_key, ignored_version",
    )?;
    let rows = stmt
        .query_map([], |row| {
            Ok(HubUpdateIgnoreEntry {
                package_key: row.get(0)?,
                ignored_version: row.get(1)?,
                created_at: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// 下载并入库新版本后，安全将同包旧版本移入回收站，同时尊重固定版本依赖与手动保护标记。
pub fn retire_old_versions_after_download(
    app: &AppHandle,
    item: &DownloadItem,
    new_target: &Path,
) -> Result<Option<String>, String> {
    let context = resolve_install_context(app)?;
    if game_process::game_running(Path::new(&context.vam_root))? {
        return Ok(Some(
            "新版本已安装，但当前 VaM 游戏正在运行，旧版本暂保留在原目录。".into(),
        ));
    }

    let trash_dir = PathBuf::from(&context.vam_root).join("VAMBoxLibrary/.trash");
    let db = app.state::<Database>();
    let outcome = db
        .with_conn(|conn| {
            retire_superseded_versions_in_conn(
                conn,
                &item.creator,
                &item.name,
                item.version,
                new_target,
                &trash_dir,
            )
        })
        .map_err(|e| e.to_string())?;

    if !outcome.trashed_package_ids.is_empty() {
        db.dependency_analysis.clear();
        crate::commands::cleanup::invalidate_catalog(app);
        crate::commands::library_events::emit_library_index_changed(
            app,
            "old_version_trashed",
            &["packages", "dashboard", "dependencies", "trash"],
            outcome.trashed_package_ids.clone(),
            Vec::new(),
        );
        crate::services::scene_browser_index::schedule_sync(app);
    }

    if outcome.retained_reasons.is_empty() {
        Ok(None)
    } else {
        Ok(Some(format!(
            "新版本已安装；部分旧版本按保护规则已保留：{}",
            outcome.retained_reasons.join("；")
        )))
    }
}

/// 在已持有维护锁的事务中执行旧版本安全移入回收站（供下载完成钩子与单元测试共用）。
fn retire_superseded_versions_in_conn(
    conn: &Connection,
    creator: &str,
    name: &str,
    new_version: i32,
    new_target: &Path,
    trash_dir: &Path,
) -> Result<OldVersionRetireOutcome, AppError> {
    let new_target_key = files::path_key(&new_target.to_string_lossy());
    let mut old_stmt = conn.prepare(
        "SELECT id, version, file_path, size_bytes
         FROM packages
         WHERE LOWER(creator) = LOWER(?1) AND LOWER(name) = LOWER(?2) AND version > 0 AND version < ?3
         ORDER BY version ASC",
    )?;
    let old_packages: Vec<(String, i32, String, i64)> = old_stmt
        .query_map(params![creator, name, new_version], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    if old_packages.is_empty() {
        return Ok(OldVersionRetireOutcome {
            trashed_package_ids: Vec::new(),
            retained_reasons: Vec::new(),
        });
    }

    // 读取手动保护列表
    let protected_ids: HashSet<String> = {
        let mut stmt = conn.prepare(
            "SELECT LOWER(package_id) FROM cleanup_marks WHERE protected = 1",
        )?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        rows
    };

    files::ensure_no_links(trash_dir).map_err(AppError::Io)?;
    std::fs::create_dir_all(trash_dir)
        .map_err(|e| AppError::Io(format!("创建回收站目录失败: {}", e)))?;

    let mut trashed_package_ids = Vec::new();
    let mut retained_reasons = Vec::new();
    let batch_tag = format!("hubupd-{}", chrono::Utc::now().timestamp_millis());

    for (idx, (old_id, old_version, old_path_str, size_bytes)) in old_packages.into_iter().enumerate()
    {
        if files::path_key(&old_path_str) == new_target_key {
            continue;
        }
        // 1. 尊重手动保护标记
        if protected_ids.contains(&old_id.to_lowercase()) {
            retained_reasons.push(format!("v{} 已手动保护", old_version));
            continue;
        }
        // 2. 尊重固定版本依赖保护规则（非 latest 且非自身引用）
        let pinned_by: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT package_id
                 FROM dependencies
                 WHERE LOWER(depends_on_id) = LOWER(?1)
                   AND LOWER(package_id) != LOWER(?1)
                   AND LOWER(TRIM(required_version)) != 'latest'
                   AND TRIM(required_version) != ''
                 ORDER BY package_id",
            )?;
            let rows = stmt
                .query_map([&old_id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        if !pinned_by.is_empty() {
            let sample = pinned_by.iter().take(2).cloned().collect::<Vec<_>>().join("、");
            retained_reasons.push(format!("v{} 被 {} 固定依赖", old_version, sample));
            continue;
        }

        // 3. 收集该旧版本对应的全部物理副本路径
        let physical_paths: Vec<(String, i64)> = {
            let mut stmt = conn.prepare(
                "SELECT file_path, size_bytes FROM physical_packages WHERE LOWER(package_id) = LOWER(?1)",
            )?;
            let mut rows = stmt
                .query_map([&old_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if rows.is_empty() {
                rows.push((old_path_str.clone(), size_bytes));
            }
            rows
        };

        let tx = conn.unchecked_transaction()?;
        let mut moved_files: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut move_failed: Option<String> = None;

        for (copy_idx, (phys_path_str, phys_size)) in physical_paths.iter().enumerate() {
            if files::path_key(phys_path_str) == new_target_key {
                continue;
            }
            let src = Path::new(phys_path_str);
            if !src.exists() {
                continue;
            }
            if let Err(err) = files::ensure_no_links(src) {
                move_failed = Some(err);
                break;
            }
            let fname = src
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("{}.var", old_id));
            let dst = trash_dir.join(format!("{}_{}_{}_{}", batch_tag, idx, copy_idx, fname));
            if let Err(err) = files::transfer(src, &dst, "move") {
                move_failed = Some(err);
                break;
            }
            moved_files.push((src.to_path_buf(), dst.clone()));
            if let Err(err) = tx.execute(
                "INSERT INTO cleanup_trash (package_id, original_path, trash_path, size_bytes)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    &old_id,
                    phys_path_str,
                    dst.to_string_lossy().as_ref(),
                    *phys_size
                ],
            ) {
                move_failed = Some(err.to_string());
                break;
            }
        }

        if let Some(err) = move_failed {
            for (src, dst) in moved_files.into_iter().rev() {
                let _ = files::transfer(&dst, &src, "move");
            }
            retained_reasons.push(format!("v{} 移动失败（{}）", old_version, err));
            continue;
        }

        tx.execute(
            "DELETE FROM physical_packages WHERE LOWER(package_id) = LOWER(?1)",
            [&old_id],
        )?;
        tx.execute("DELETE FROM packages WHERE LOWER(id) = LOWER(?1)", [&old_id])?;
        tx.commit()?;
        trashed_package_ids.push(old_id);
    }

    Ok(OldVersionRetireOutcome {
        trashed_package_ids,
        retained_reasons,
    })
}

#[tauri::command]
pub async fn check_hub_updates(
    app_handle: AppHandle,
    db: State<'_, Database>,
    update_state: State<'_, HubUpdateCheckState>,
    creator_filter: Option<String>,
    resource_type_filter: Option<String>,
    include_ignored: Option<bool>,
) -> Result<HubUpdateCheckResult, String> {
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let mut active = update_state
            .active_cancel
            .lock()
            .map_err(|e| format!("锁定更新检查状态失败: {}", e))?;
        if let Some(prev) = active.replace(Arc::clone(&cancel_flag)) {
            prev.store(true, Ordering::SeqCst);
        }
    }

    let (candidates, ignores) = db
        .with_conn(|conn| {
            let candidates = load_installed_candidates(
                conn,
                creator_filter.as_deref(),
                resource_type_filter.as_deref(),
            )?;
            let ignores = load_ignores_map(conn)?;
            Ok((candidates, ignores))
        })
        .map_err(|e| e.to_string())?;

    let show_ignored = include_ignored.unwrap_or(false);
    let total_candidates = candidates.len();
    let ignores_arc = Arc::new(ignores);
    let checked_counter = Arc::new(AtomicUsize::new(0));
    let found_counter = Arc::new(AtomicUsize::new(0));
    let not_found_counter = Arc::new(AtomicUsize::new(0));
    let error_counter = Arc::new(AtomicUsize::new(0));
    let ignored_counter = Arc::new(AtomicUsize::new(0));

    let _ = app_handle.emit(
        "hub-update-check-progress",
        HubUpdateProgressPayload {
            checked: 0,
            total: total_candidates,
            found: 0,
            current: String::new(),
            cancelled: false,
        },
    );

    let results: Vec<Option<HubPackageUpdateItem>> = stream::iter(candidates)
        .map(|candidate| {
            let cancel = Arc::clone(&cancel_flag);
            let ignores_ref = Arc::clone(&ignores_arc);
            let checked = Arc::clone(&checked_counter);
            let found = Arc::clone(&found_counter);
            let not_found = Arc::clone(&not_found_counter);
            let errors = Arc::clone(&error_counter);
            let ignored = Arc::clone(&ignored_counter);
            let app = app_handle.clone();

            async move {
                if cancel.load(Ordering::SeqCst) {
                    return None;
                }
                let query_name = format!("{}.{}.latest", candidate.creator, candidate.name);
                let update_item = match fetch_hub_package_info_basic(query_name.clone()).await {
                    Ok(resp) => {
                        if let Some(latest) =
                            extract_latest_hub_candidate(&candidate.creator, &candidate.name, &resp)
                        {
                            if let Some(item) = build_update_item(&candidate, latest, &ignores_ref)
                            {
                                if item.ignored_mode.is_some() {
                                    ignored.fetch_add(1, Ordering::SeqCst);
                                    if show_ignored {
                                        found.fetch_add(1, Ordering::SeqCst);
                                        Some(item)
                                    } else {
                                        None
                                    }
                                } else {
                                    found.fetch_add(1, Ordering::SeqCst);
                                    Some(item)
                                }
                            } else {
                                None
                            }
                        } else {
                            not_found.fetch_add(1, Ordering::SeqCst);
                            None
                        }
                    }
                    Err(err) => {
                        let lower = err.to_lowercase();
                        if lower.contains("not found") || lower.contains("no resource") {
                            not_found.fetch_add(1, Ordering::SeqCst);
                        } else {
                            errors.fetch_add(1, Ordering::SeqCst);
                        }
                        None
                    }
                };

                let done = checked.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = app.emit(
                    "hub-update-check-progress",
                    HubUpdateProgressPayload {
                        checked: done,
                        total: total_candidates,
                        found: found.load(Ordering::SeqCst),
                        current: candidate.installed_package_id.clone(),
                        cancelled: cancel.load(Ordering::SeqCst),
                    },
                );
                update_item
            }
        })
        .buffer_unordered(MAX_CONCURRENT_UPDATE_CHECKS)
        .collect()
        .await;

    let cancelled = cancel_flag.load(Ordering::SeqCst);
    if let Ok(mut active) = update_state.active_cancel.lock() {
        if active
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &cancel_flag))
        {
            *active = None;
        }
    }

    let mut updates: Vec<HubPackageUpdateItem> = results.into_iter().flatten().collect();
    updates.sort_by(|a, b| a.package_key.cmp(&b.package_key));

    let checked_count = checked_counter.load(Ordering::SeqCst);
    let _ = app_handle.emit(
        "hub-update-check-progress",
        HubUpdateProgressPayload {
            checked: checked_count,
            total: total_candidates,
            found: updates.len(),
            current: String::new(),
            cancelled,
        },
    );

    Ok(HubUpdateCheckResult {
        updates,
        checked_count,
        total_candidates,
        not_found_count: not_found_counter.load(Ordering::SeqCst),
        error_count: error_counter.load(Ordering::SeqCst),
        ignored_count: ignored_counter.load(Ordering::SeqCst),
        cancelled,
    })
}

#[tauri::command]
pub async fn cancel_hub_update_check(
    update_state: State<'_, HubUpdateCheckState>,
) -> Result<(), String> {
    let active = update_state
        .active_cancel
        .lock()
        .map_err(|e| format!("锁定更新检查状态失败: {}", e))?;
    if let Some(ref cancel) = *active {
        cancel.store(true, Ordering::SeqCst);
    }
    Ok(())
}

#[tauri::command]
pub async fn list_hub_update_ignores(
    db: State<'_, Database>,
) -> Result<Vec<HubUpdateIgnoreEntry>, String> {
    db.with_conn(list_ignores_in_conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_hub_update_ignore(
    db: State<'_, Database>,
    package_key: String,
    ignored_version: i64,
) -> Result<Vec<HubUpdateIgnoreEntry>, String> {
    db.with_conn(|conn| {
        set_ignore_in_conn(conn, &package_key, ignored_version)?;
        list_ignores_in_conn(conn)
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_hub_update_ignore(
    db: State<'_, Database>,
    package_key: String,
    ignored_version: Option<i64>,
) -> Result<Vec<HubUpdateIgnoreEntry>, String> {
    db.with_conn(|conn| {
        remove_ignore_in_conn(conn, &package_key, ignored_version)?;
        list_ignores_in_conn(conn)
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::hub::HubFile;
    use crate::services::resource_files::tests::TestDir;

    fn memory_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        crate::db::schema::create_tables(&conn).unwrap();
        conn
    }

    #[test]
    fn aggregates_highest_version_evaluates_hub_update_and_ignores() {
        let conn = memory_conn();
        conn.execute(
            "INSERT INTO packages (id, creator, name, version, file_path, size_bytes, resource_types, scan_time)
             VALUES ('Alice.Look.1', 'Alice', 'Look', 1, 'C:/VaM/AddonPackages/Alice.Look.1.var', 1000, '[\"appearance\"]', '2026-01-01T00:00:00Z'),
                    ('Alice.Look.2', 'Alice', 'Look', 2, 'C:/VaM/AddonPackages/Alice.Look.2.var', 1500, '[\"appearance\"]', '2026-01-02T00:00:00Z'),
                    ('Bob.Scene.1', 'Bob', 'Scene', 1, 'C:/VaM/AddonPackages/Bob.Scene.1.var', 5000, '[\"scene\"]', '2026-01-02T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dependencies (package_id, depends_on_id, required_version)
             VALUES ('Bob.Scene.1', 'Alice.Look.1', '1')",
            [],
        )
        .unwrap();

        let candidates = load_installed_candidates(&conn, None, Some("appearance")).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].installed_version, 2);
        assert_eq!(candidates[0].pinned_by, vec!["Bob.Scene.1".to_string()]);

        let resp = HubApiResponse {
            title: Some("Alice Look".into()),
            tag_line: None,
            username: Some("Alice".into()),
            version_string: Some("4".into()),
            description: None,
            download_count: None,
            rating_avg: None,
            image_url: None,
            icon_url: None,
            resource_id: Some("1234".into()),
            category: None,
            view_count: None,
            rating_count: None,
            dependency_count: None,
            hub_files: Some(vec![
                HubFile {
                    filename: Some("Alice.Look.3.var".into()),
                    file_size: Some("2000".into()),
                    creator_name: Some("Alice".into()),
                    license_type: None,
                    url_hosted: Some("https://hub.virtamate.com/dl/3".into()),
                },
                HubFile {
                    filename: Some("Alice.Look.4.var".into()),
                    file_size: Some("2500".into()),
                    creator_name: Some("Alice".into()),
                    license_type: None,
                    url_hosted: Some("https://hub.virtamate.com/dl/4".into()),
                },
            ]),
            dependencies: None,
        };

        let latest = extract_latest_hub_candidate("Alice", "Look", &resp).unwrap();
        assert_eq!(latest.version, 4);
        assert_eq!(latest.size_bytes, 2500);

        // 忽略 v4 时应标记 version 忽略，升级到 v5 则不再忽略
        set_ignore_in_conn(&conn, "alice.look", 4).unwrap();
        let ignores = load_ignores_map(&conn).unwrap();
        let item = build_update_item(&candidates[0], latest.clone(), &ignores).unwrap();
        assert_eq!(item.size_delta_bytes, 1000);
        assert_eq!(item.ignored_mode.as_deref(), Some("version"));

        let mut v5 = latest.clone();
        v5.version = 5;
        let item_v5 = build_update_item(&candidates[0], v5, &ignores).unwrap();
        assert_eq!(item_v5.ignored_mode, None);

        // 忽略整个包（version = 0）时所有版本都忽略
        set_ignore_in_conn(&conn, "alice.look", 0).unwrap();
        let ignores_all = load_ignores_map(&conn).unwrap();
        let mut v6 = latest;
        v6.version = 6;
        assert_eq!(
            build_update_item(&candidates[0], v6, &ignores_all)
                .unwrap()
                .ignored_mode
                .as_deref(),
            Some("package")
        );

        remove_ignore_in_conn(&conn, "alice.look", None).unwrap();
        assert!(list_ignores_in_conn(&conn).unwrap().is_empty());
    }

    #[test]
    fn retire_superseded_versions_trashes_unpinned_and_preserves_pinned_and_protected() {
        let dir = TestDir::new();
        let addon = dir.0.join("VaM/AddonPackages");
        let trash = dir.0.join("VaM/VAMBoxLibrary/.trash");
        std::fs::create_dir_all(&addon).unwrap();

        let v1 = addon.join("Alice.Pack.1.var");
        let v2 = addon.join("Alice.Pack.2.var");
        let v3 = addon.join("Alice.Pack.3.var");
        let v4 = addon.join("Alice.Pack.4.var");
        std::fs::write(&v1, b"v1-bytes").unwrap();
        std::fs::write(&v2, b"v2-bytes").unwrap();
        std::fs::write(&v3, b"v3-bytes").unwrap();
        std::fs::write(&v4, b"v4-bytes").unwrap();

        let conn = memory_conn();
        for (id, ver, path) in [
            ("Alice.Pack.1", 1, &v1),
            ("Alice.Pack.2", 2, &v2),
            ("Alice.Pack.3", 3, &v3),
            ("Alice.Pack.4", 4, &v4),
        ] {
            let p = path.to_string_lossy().into_owned();
            conn.execute(
                "INSERT INTO packages (id, creator, name, version, file_path, size_bytes, scan_time)
                 VALUES (?1, 'Alice', 'Pack', ?2, ?3, 8, '2026-01-01T00:00:00Z')",
                params![id, ver, &p],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO physical_packages (file_path, package_id, size_bytes, scan_time)
                 VALUES (?1, ?2, 8, '2026-01-01T00:00:00Z')",
                params![&p, id],
            )
            .unwrap();
        }
        // v1 被场景固定引用；v2 被手动保护；v3 无保护无固定引用应进回收站
        conn.execute(
            "INSERT INTO packages (id, creator, name, version, file_path, size_bytes, scan_time)
             VALUES ('User.Scene.1', 'User', 'Scene', 1, 'C:/VaM/AddonPackages/User.Scene.1.var', 10, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dependencies (package_id, depends_on_id, required_version)
             VALUES ('User.Scene.1', 'Alice.Pack.1', '1')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cleanup_marks (library_key, package_id, pending, protected)
             VALUES ('test-lib', 'alice.pack.2', 0, 1)",
            [],
        )
        .unwrap();

        let outcome =
            retire_superseded_versions_in_conn(&conn, "Alice", "Pack", 4, &v4, &trash).unwrap();
        assert_eq!(outcome.trashed_package_ids, vec!["Alice.Pack.3".to_string()]);
        assert_eq!(outcome.retained_reasons.len(), 2);
        assert!(v1.exists(), "pinned version must stay");
        assert!(v2.exists(), "manually protected version must stay");
        assert!(!v3.exists(), "unpinned superseded version must move to trash");
        assert!(v4.exists(), "newly downloaded version must stay");

        let trash_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM cleanup_trash WHERE package_id = 'Alice.Pack.3'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(trash_rows, 1);
    }
}
