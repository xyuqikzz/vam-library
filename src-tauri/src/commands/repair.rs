//! 库内已损坏资源包就地修复：先预览变更与校验，确认后将原包移入回收站并写入修复副本，同时重建索引。
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::db::Database;
use crate::errors::AppError;
use crate::services::game_process;
use crate::services::install_context::resolve_install_context;
use crate::services::metadata_repair::{self, MetadataRepair, RepairFailure};
use crate::services::resource_files::{self as files, DiskFile};
use crate::services::var_parser;

/// 保存当前实例最近一次库内修复预览计划，执行阶段用于核对指纹、实例代次与用户逐包确认。
#[derive(Default)]
pub struct LibraryRepairState {
    plan: Mutex<Option<LibraryRepairPlan>>,
}

struct LibraryRepairPlan {
    preview: LibraryRepairPreview,
    instance_epoch: u64,
    trash_dir: PathBuf,
    entries: HashMap<String, PlannedRepairEntry>,
}

struct PlannedRepairEntry {
    file_path: String,
    package_id: String,
    fingerprint: DiskFile,
    repair: MetadataRepair,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRepairCandidate {
    pub file_path: String,
    pub package_id: String,
    pub size_bytes: u64,
    /// 取值：`"repairable"` | `"blocked"` | `"not_needed"` | `"missing"`
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair: Option<MetadataRepairPreviewDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<RepairFailureDto>,
}

/// 面向前端序列化的修复预览详情（与 `MetadataRepair` 字段一致）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataRepairPreviewDto {
    pub changes: Vec<MetadataEditDto>,
    pub dependency_count: usize,
    pub content_count: usize,
    pub structural: bool,
    pub missing_content: Vec<String>,
    pub preserved_dependency_count: usize,
    pub merged_dependency_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataEditDto {
    pub line: usize,
    pub column: usize,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairFailureDto {
    pub code: String,
    pub detail: String,
}

impl From<&MetadataRepair> for MetadataRepairPreviewDto {
    fn from(value: &MetadataRepair) -> Self {
        Self {
            changes: value
                .changes
                .iter()
                .map(|c| MetadataEditDto {
                    line: c.line,
                    column: c.column,
                    kind: c.kind.to_string(),
                    name: c.name.clone(),
                })
                .collect(),
            dependency_count: value.dependency_count,
            content_count: value.content_count,
            structural: value.structural,
            missing_content: value.missing_content.clone(),
            preserved_dependency_count: value.preserved_dependency_count,
            merged_dependency_count: value.merged_dependency_count,
        }
    }
}

impl From<RepairFailure> for RepairFailureDto {
    fn from(value: RepairFailure) -> Self {
        Self {
            code: value.code.to_string(),
            detail: value.detail,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRepairPreview {
    pub plan_id: String,
    pub vam_root: String,
    pub items: Vec<LibraryRepairCandidate>,
    pub repairable_count: usize,
    pub blocked_count: usize,
    pub requires_acknowledgement_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRepairItemError {
    pub file_path: String,
    pub package_id: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRepairExecuteResult {
    pub repaired_paths: Vec<String>,
    pub repaired_package_ids: Vec<String>,
    pub skipped_paths: Vec<String>,
    pub failed: Vec<LibraryRepairItemError>,
    pub trash_paths: Vec<String>,
}

fn allowed_roots_for_context(context: &crate::services::install_context::InstallContext) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from(&context.real_addon_dir)];
    if !context.managed_library_dir.trim().is_empty() {
        roots.push(PathBuf::from(&context.managed_library_dir));
    }
    roots
}

fn path_within_allowed_roots(path: &Path, allowed_roots: &[PathBuf]) -> bool {
    let target = std::fs::canonicalize(path)
        .map(|p| files::path_key(&p.to_string_lossy()))
        .unwrap_or_else(|_| files::path_key(&path.to_string_lossy()));
    allowed_roots.iter().any(|root| {
        let root_key = std::fs::canonicalize(root)
            .map(|p| files::path_key(&p.to_string_lossy()))
            .unwrap_or_else(|_| files::path_key(&root.to_string_lossy()));
        let trimmed = root_key.trim_end_matches('/');
        target == trimmed || target.starts_with(&format!("{trimmed}/"))
    })
}

fn infer_package_id(path: &Path, db_package_id: Option<&str>) -> String {
    if let Some(id) = db_package_id {
        if !id.trim().is_empty() {
            return id.to_string();
        }
    }
    if let Some(name) = files::package_name(path) {
        return name.id;
    }
    if let Some(stem) = crate::services::package_identity::package_stem(path) {
        return stem.to_string();
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// 从数据库查询所有已记录的损坏物理包，或者校验调用方显式指定的文件路径清单。
fn collect_target_files(
    db: &Database,
    allowed_roots: &[PathBuf],
    requested_paths: Option<Vec<String>>,
) -> Result<Vec<(String, Option<String>)>, String> {
    let mut targets: Vec<(String, Option<String>)> = Vec::new();
    let mut seen = HashSet::new();

    if let Some(paths) = requested_paths {
        let non_empty: Vec<String> = paths
            .into_iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        if !non_empty.is_empty() {
            // 显式指定路径时必须全部属于当前 VaM 实例的资源目录，防止越界访问。
            let known_ids: HashMap<String, String> = db
                .with_conn(|conn| {
                    let mut stmt = conn.prepare(
                        "SELECT lower(replace(file_path, '\\', '/')), package_id FROM physical_packages",
                    )?;
                    let map = stmt
                        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
                        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
                    Ok(map)
                })
                .unwrap_or_default();

            for path_str in non_empty {
                let key = files::path_key(&path_str);
                if !seen.insert(key.clone()) {
                    continue;
                }
                if !path_within_allowed_roots(Path::new(&path_str), allowed_roots) {
                    return Err(format!(
                        "目标文件不在当前游戏资源目录内，已拒绝检查: {}",
                        path_str
                    ));
                }
                targets.push((path_str, known_ids.get(&key).cloned()));
            }
            return Ok(targets);
        }
    }

    // 未显式指定路径时，检查当前实例所有扫描失败的物理包。
    let failed_rows = db
        .with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT file_path, package_id
                 FROM physical_packages
                 WHERE scan_status = 'failed'
                 ORDER BY file_path",
            )?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .map_err(|e| e.to_string())?;

    for (path_str, pkg_id) in failed_rows {
        let key = files::path_key(&path_str);
        if seen.insert(key) && path_within_allowed_roots(Path::new(&path_str), allowed_roots) {
            targets.push((path_str, Some(pkg_id)));
        }
    }
    Ok(targets)
}

fn build_repair_plan(
    db: &Database,
    vam_root: &Path,
    allowed_roots: &[PathBuf],
    trash_dir: PathBuf,
    file_paths: Option<Vec<String>>,
) -> Result<LibraryRepairPlan, String> {
    let targets = collect_target_files(db, allowed_roots, file_paths)?;
    let plan_id = format!(
        "repair-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    );
    let mut items = Vec::new();
    let mut entries = HashMap::new();
    let mut requires_acknowledgement_paths = Vec::new();
    let mut repairable_count = 0usize;
    let mut blocked_count = 0usize;

    for (file_path, db_package_id) in targets {
        let path = Path::new(&file_path);
        let package_id = infer_package_id(path, db_package_id.as_deref());
        if !path.is_file() {
            blocked_count += 1;
            items.push(LibraryRepairCandidate {
                file_path,
                package_id,
                size_bytes: 0,
                status: "missing".into(),
                repair: None,
                failure: Some(RepairFailureDto {
                    code: "archive".into(),
                    detail: "文件不存在或已被移除".into(),
                }),
            });
            continue;
        }

        if let Err(link_err) = files::ensure_no_links(path) {
            let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            blocked_count += 1;
            items.push(LibraryRepairCandidate {
                file_path,
                package_id,
                size_bytes,
                status: "blocked".into(),
                repair: None,
                failure: Some(RepairFailureDto {
                    code: "archive".into(),
                    detail: link_err,
                }),
            });
            continue;
        }

        let fingerprint = match files::fingerprint(path) {
            Ok(fp) => fp,
            Err(err) => {
                blocked_count += 1;
                items.push(LibraryRepairCandidate {
                    file_path,
                    package_id,
                    size_bytes: 0,
                    status: "blocked".into(),
                    repair: None,
                    failure: Some(RepairFailureDto {
                        code: "archive".into(),
                        detail: err,
                    }),
                });
                continue;
            }
        };

        // 如果原始包已经能被正常解析，无需再做就地改写。
        if var_parser::parse_var_file(path).is_ok() {
            items.push(LibraryRepairCandidate {
                file_path,
                package_id,
                size_bytes: fingerprint.size,
                status: "not_needed".into(),
                repair: None,
                failure: None,
            });
            continue;
        }

        match metadata_repair::inspect(path) {
            Ok(candidate) => {
                // 二次校验：确认修复后的 meta.json 能通过完整 VAR 解析器校验。
                if let Err(parse_err) = var_parser::parse_var_with_metadata(path, &candidate.text) {
                    blocked_count += 1;
                    items.push(LibraryRepairCandidate {
                        file_path,
                        package_id,
                        size_bytes: fingerprint.size,
                        status: "blocked".into(),
                        repair: None,
                        failure: Some(RepairFailureDto {
                            code: "metadata".into(),
                            detail: parse_err.to_string(),
                        }),
                    });
                    continue;
                }

                let preview_dto = MetadataRepairPreviewDto::from(&candidate);
                if !candidate.missing_content.is_empty() {
                    requires_acknowledgement_paths.push(file_path.clone());
                }
                repairable_count += 1;
                let key = files::path_key(&file_path);
                entries.insert(
                    key,
                    PlannedRepairEntry {
                        file_path: file_path.clone(),
                        package_id: package_id.clone(),
                        fingerprint: fingerprint.clone(),
                        repair: candidate,
                    },
                );
                items.push(LibraryRepairCandidate {
                    file_path,
                    package_id,
                    size_bytes: fingerprint.size,
                    status: "repairable".into(),
                    repair: Some(preview_dto),
                    failure: None,
                });
            }
            Err(failure) => {
                blocked_count += 1;
                items.push(LibraryRepairCandidate {
                    file_path,
                    package_id,
                    size_bytes: fingerprint.size,
                    status: "blocked".into(),
                    repair: None,
                    failure: Some(RepairFailureDto::from(failure)),
                });
            }
        }
    }

    let preview = LibraryRepairPreview {
        plan_id,
        vam_root: vam_root.to_string_lossy().into_owned(),
        items,
        repairable_count,
        blocked_count,
        requires_acknowledgement_paths,
    };

    Ok(LibraryRepairPlan {
        preview,
        instance_epoch: db.instance_epoch(),
        trash_dir,
        entries,
    })
}

fn execute_repair_plan(
    db: &Database,
    plan: &LibraryRepairPlan,
    selected_paths: Option<&[String]>,
    accepted_incomplete_paths: &[String],
    check_game_running: impl FnOnce(&Path) -> Result<bool, String>,
) -> Result<LibraryRepairExecuteResult, String> {
    if db.instance_epoch() != plan.instance_epoch {
        return Err("游戏目录已切换，请重新检查修复预览".into());
    }
    if check_game_running(Path::new(&plan.preview.vam_root))? {
        return Err("检测到当前 VaM 游戏正在运行，请先关闭游戏后再执行资源包修复".into());
    }

    files::ensure_no_links(&plan.trash_dir)?;
    std::fs::create_dir_all(&plan.trash_dir).map_err(|e| format!("创建回收站目录失败: {}", e))?;

    let selected_keys: Option<HashSet<String>> = selected_paths.map(|list| {
        list.iter()
            .map(|p| files::path_key(p))
            .filter(|k| !k.is_empty())
            .collect()
    });
    let accepted_keys: HashSet<String> = accepted_incomplete_paths
        .iter()
        .map(|p| files::path_key(p))
        .collect();

    let mut targets: Vec<&PlannedRepairEntry> = Vec::new();
    let mut skipped_paths = Vec::new();

    for item in &plan.preview.items {
        let key = files::path_key(&item.file_path);
        let Some(entry) = plan.entries.get(&key) else {
            if selected_keys.as_ref().is_none_or(|set| set.contains(&key)) {
                skipped_paths.push(item.file_path.clone());
            }
            continue;
        };
        if let Some(ref set) = selected_keys {
            if !set.contains(&key) {
                skipped_paths.push(item.file_path.clone());
                continue;
            }
        }
        // 清单缺失文件的包必须经过用户逐包显式确认，否则整体拦截不改动任何文件。
        if !entry.repair.missing_content.is_empty() && !accepted_keys.contains(&key) {
            return Err("REPAIR_MISSING_ACKNOWLEDGEMENT".into());
        }
        targets.push(entry);
    }

    let mut repaired_paths = Vec::new();
    let mut repaired_package_ids = Vec::new();
    let mut failed = Vec::new();
    let mut trash_paths = Vec::new();

    for (index, entry) in targets.iter().enumerate() {
        match repair_single_entry(db, &plan.preview.plan_id, &plan.trash_dir, index, entry) {
            Ok((package_id, trash_path)) => {
                repaired_paths.push(entry.file_path.clone());
                repaired_package_ids.push(package_id);
                trash_paths.push(trash_path.to_string_lossy().into_owned());
            }
            Err(error) => {
                failed.push(LibraryRepairItemError {
                    file_path: entry.file_path.clone(),
                    package_id: entry.package_id.clone(),
                    error,
                });
            }
        }
    }

    if !repaired_package_ids.is_empty() {
        db.dependency_analysis.clear();
    }

    Ok(LibraryRepairExecuteResult {
        repaired_paths,
        repaired_package_ids,
        skipped_paths,
        failed,
        trash_paths,
    })
}

fn repair_single_entry(
    db: &Database,
    plan_id: &str,
    trash_dir: &Path,
    index: usize,
    entry: &PlannedRepairEntry,
) -> Result<(String, PathBuf), String> {
    let source = Path::new(&entry.file_path);
    files::ensure_no_links(source)?;
    files::verify(&entry.fingerprint)?;

    // 在独立临时目录构建并完整校验 CRC 与 meta.json，确保源文件内容未在预览后发生变化。
    let prepared = metadata_repair::prepare_copy(source, &entry.repair)?;
    let mut parsed_pkg = var_parser::parse_var_file(&prepared.path).map_err(|e| e.to_string())?;
    parsed_pkg.file_path = entry.file_path.clone();

    let file_name = source
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or_else(|| "无效的资源包文件名".to_string())?;
    let trash_path = trash_dir.join(format!("{}_{}_{}", plan_id, index, file_name));

    let mut moved_to_trash = false;
    let mut moved_repaired_into_place = false;

    let tx_result = db.with_conn(|conn| {
        let tx = conn.unchecked_transaction()?;

        // 1. 先记录回收站条目，再把原包移入回收站。
        tx.execute(
            "INSERT INTO cleanup_trash (package_id, original_path, trash_path, size_bytes)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                &parsed_pkg.id,
                &entry.file_path,
                trash_path.to_string_lossy().as_ref(),
                entry.fingerprint.size as i64,
            ],
        )?;

        files::verify(&entry.fingerprint).map_err(AppError::Io)?;
        files::transfer(source, &trash_path, "move").map_err(AppError::Io)?;
        moved_to_trash = true;

        // 2. 将已验证的修复副本移动到原位置。
        files::transfer(&prepared.path, source, "move").map_err(AppError::Io)?;
        moved_repaired_into_place = true;

        // 3. 重建该包在主索引与物理包表中的记录（保留已有标签和原 scan_time）。
        files::index_parsed_package(&tx, &parsed_pkg)?;
        tx.commit()?;
        Ok(())
    });

    if let Err(error) = tx_result {
        let mut rollback_notes = vec![error.to_string()];
        if moved_repaired_into_place && source.exists() {
            if let Err(remove_err) = std::fs::remove_file(source) {
                rollback_notes.push(format!("清理失败的修复副本出错: {}", remove_err));
            }
        }
        if moved_to_trash && trash_path.exists() {
            if let Err(restore_err) = files::transfer(&trash_path, source, "move") {
                rollback_notes.push(format!(
                    "恢复原包失败，原包保留在回收站 {}: {}",
                    trash_path.display(),
                    restore_err
                ));
            }
        }
        return Err(rollback_notes.join("\n"));
    }

    Ok((parsed_pkg.id, trash_path))
}

#[tauri::command]
pub async fn preview_library_repair(
    app_handle: AppHandle,
    db: State<'_, Database>,
    file_paths: Option<Vec<String>>,
) -> Result<LibraryRepairPreview, String> {
    let db_cloned = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = files::maintenance_lock()?;
        let context = resolve_install_context(&app_handle)?;
        let allowed_roots = allowed_roots_for_context(&context);
        let trash_dir = PathBuf::from(&context.vam_root).join("VAMBoxLibrary/.trash");
        let plan = build_repair_plan(
            &db_cloned,
            Path::new(&context.vam_root),
            &allowed_roots,
            trash_dir,
            file_paths,
        )?;
        let preview = plan.preview.clone();
        let state = app_handle.state::<LibraryRepairState>();
        let mut guard = state
            .plan
            .lock()
            .map_err(|e| format!("锁定修复预览状态失败: {}", e))?;
        *guard = Some(plan);
        Ok(preview)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn execute_library_repair(
    app_handle: AppHandle,
    db: State<'_, Database>,
    plan_id: String,
    selected_paths: Option<Vec<String>>,
    accepted_incomplete_paths: Option<Vec<String>>,
) -> Result<LibraryRepairExecuteResult, String> {
    let db_cloned = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _exec_guard = crate::commands::cleanup::execution_guard(&app_handle)?;
        let _maint_guard = files::maintenance_lock()?;
        let context = resolve_install_context(&app_handle)?;

        let state = app_handle.state::<LibraryRepairState>();
        let plan = {
            let guard = state
                .plan
                .lock()
                .map_err(|e| format!("锁定修复预览状态失败: {}", e))?;
            let Some(ref stored) = *guard else {
                return Err("请先执行修复检查预览".into());
            };
            if stored.preview.plan_id != plan_id {
                return Err("修复预览已过期，请重新检查".into());
            }
            if files::path_key(&stored.preview.vam_root) != files::path_key(&context.vam_root) {
                return Err("游戏目录已切换，请重新检查修复预览".into());
            }
            // 读取计划前无需克隆大内容，直接借用执行即可；此处保留计划以允许补勾选后重试。
            LibraryRepairPlan {
                preview: stored.preview.clone(),
                instance_epoch: stored.instance_epoch,
                trash_dir: stored.trash_dir.clone(),
                entries: stored
                    .entries
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            PlannedRepairEntry {
                                file_path: v.file_path.clone(),
                                package_id: v.package_id.clone(),
                                fingerprint: v.fingerprint.clone(),
                                repair: v.repair.clone(),
                            },
                        )
                    })
                    .collect(),
            }
        };

        let result = execute_repair_plan(
            &db_cloned,
            &plan,
            selected_paths.as_deref(),
            accepted_incomplete_paths.as_deref().unwrap_or_default(),
            |root| game_process::game_running(root),
        )?;

        if !result.repaired_paths.is_empty() {
            // 修复成功后清除已消费的预览缓存。
            if let Ok(mut guard) = state.plan.lock() {
                if guard
                    .as_ref()
                    .is_some_and(|stored| stored.preview.plan_id == plan_id)
                {
                    *guard = None;
                }
            }
            crate::commands::cleanup::invalidate_catalog(&app_handle);
            if let Some(downloader) =
                app_handle.try_state::<std::sync::Arc<crate::services::downloader::DownloadManager>>()
            {
                downloader.clear_warnings_for_paths(&result.repaired_paths);
            }
            crate::commands::library_events::emit_library_index_changed(
                &app_handle,
                "package_repaired",
                &["packages", "dashboard", "dependencies", "corrupted"],
                result.repaired_package_ids.clone(),
                result.repaired_paths.clone(),
            );
            crate::services::scene_browser_index::schedule_sync(&app_handle);
        }

        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::resource_files::tests::TestDir;
    use std::fs::File;
    use std::io::Write;

    fn write_var(dir: &Path, filename: &str, meta: &str, extra_files: &[(&str, &[u8])]) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(filename);
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file(
            "meta.json",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(meta.as_bytes()).unwrap();
        for (name, bytes) in extra_files {
            zip.start_file(
                *name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn setup_db(dir: &TestDir) -> Database {
        Database::new(&dir.0.join("test.db")).unwrap()
    }

    #[test]
    fn preview_and_execute_repairs_installed_package_moves_original_to_trash_and_keeps_tags() {
        let dir = TestDir::new();
        let vam_root = dir.0.join("VaM");
        let addon_dir = vam_root.join("AddonPackages");
        let trash_dir = vam_root.join("VAMBoxLibrary/.trash");
        let var_path = write_var(
            &addon_dir,
            "Author.Broken.1.var",
            r#"{"contentList":["Saves/scene/demo.json",],"dependencies":{"Dep.Asset.1":{},},}"#,
            &[("Saves/scene/demo.json", b"{\"scene\":true}")],
        );
        let original_bytes = std::fs::read(&var_path).unwrap();
        let var_str = var_path.to_string_lossy().into_owned();

        let db = setup_db(&dir);
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO packages (id, creator, name, version, file_path, scan_time)
                 VALUES ('Author.Broken.1', 'Author', 'Broken', 1, ?1, '2026-01-01T00:00:00Z')",
                [&var_str],
            )?;
            conn.execute(
                "INSERT INTO package_tags (package_id, tag) VALUES ('Author.Broken.1', '保留标签')",
                [],
            )?;
            conn.execute(
                "INSERT INTO physical_packages (file_path, package_id, size_bytes, scan_time, scan_status, last_error)
                 VALUES (?1, 'Author.Broken.1', ?2, '2026-01-01T00:00:00Z', 'failed', 'meta.json trailing comma')",
                rusqlite::params![&var_str, original_bytes.len() as i64],
            )?;
            Ok(())
        })
        .unwrap();

        let plan = build_repair_plan(&db, &vam_root, &[addon_dir], trash_dir, None).unwrap();
        assert_eq!(plan.preview.repairable_count, 1);
        assert_eq!(plan.preview.blocked_count, 0);
        assert!(plan.preview.requires_acknowledgement_paths.is_empty());

        // 游戏运行中必须拒绝执行且不改动原包
        let running_err = execute_repair_plan(&db, &plan, None, &[], |_| Ok(true)).unwrap_err();
        assert!(running_err.contains("运行"));
        assert_eq!(std::fs::read(&var_path).unwrap(), original_bytes);

        // 游戏关闭后正常修复
        let result = execute_repair_plan(&db, &plan, None, &[], |_| Ok(false)).unwrap();
        assert_eq!(result.repaired_paths, vec![var_str.clone()]);
        assert_eq!(result.repaired_package_ids, vec!["Author.Broken.1".to_string()]);
        assert!(result.failed.is_empty());
        assert_eq!(result.trash_paths.len(), 1);

        // 原包完整移入回收站
        let trashed_bytes = std::fs::read(&result.trash_paths[0]).unwrap();
        assert_eq!(trashed_bytes, original_bytes);

        // 原路径已写入合法修复副本且索引重建、标签保留、失败状态清除
        let parsed = var_parser::parse_var_file(&var_path).unwrap();
        assert_eq!(parsed.meta.as_ref().unwrap().dependencies.len(), 1);
        db.with_conn(|conn| {
            let status: String = conn.query_row(
                "SELECT scan_status FROM physical_packages WHERE file_path = ?1",
                [&var_str],
                |r| r.get(0),
            )?;
            assert_eq!(status, "ok");
            let tag: String = conn.query_row(
                "SELECT tag FROM package_tags WHERE package_id = 'Author.Broken.1'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(tag, "保留标签");
            let trash_count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM cleanup_trash WHERE package_id = 'Author.Broken.1'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(trash_count, 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn missing_content_requires_explicit_acknowledgement_and_blocks_conflicts() {
        let dir = TestDir::new();
        let vam_root = dir.0.join("VaM");
        let addon_dir = vam_root.join("AddonPackages");
        let trash_dir = vam_root.join("VAMBoxLibrary/.trash");
        let missing_var = write_var(
            &addon_dir,
            "Author.MissingContent.1.var",
            r#"{"contentList":["Saves/scene/missing.json",],"dependencies":{},}"#,
            &[],
        );
        let conflict_var = write_var(
            &addon_dir,
            "Author.Conflict.1.var",
            r#"{"dependencies":{"A.B.1":{"licenseType":"CC"}}},"A.B.1":{"licenseType":"FC"}}}"#,
            &[],
        );
        let missing_str = missing_var.to_string_lossy().into_owned();
        let conflict_str = conflict_var.to_string_lossy().into_owned();
        let db = setup_db(&dir);

        let plan = build_repair_plan(
            &db,
            &vam_root,
            &[addon_dir],
            trash_dir,
            Some(vec![missing_str.clone(), conflict_str.clone()]),
        )
        .unwrap();
        assert_eq!(plan.preview.repairable_count, 1);
        assert_eq!(plan.preview.blocked_count, 1);
        assert_eq!(plan.preview.requires_acknowledgement_paths, vec![missing_str.clone()]);

        // 未确认缺失文件时必须拦截
        let ack_err = execute_repair_plan(&db, &plan, None, &[], |_| Ok(false)).unwrap_err();
        assert_eq!(ack_err, "REPAIR_MISSING_ACKNOWLEDGEMENT");

        // 显式确认后可修复 missing_var，conflict_var 保持拦截跳过
        let result = execute_repair_plan(&db, &plan, None, &[missing_str.clone()], |_| Ok(false)).unwrap();
        assert_eq!(result.repaired_paths, vec![missing_str]);
        assert_eq!(result.skipped_paths, vec![conflict_str]);
    }

    #[test]
    fn rejects_out_of_root_paths_and_modified_source_and_rolls_back_db_failure() {
        let dir = TestDir::new();
        let vam_root = dir.0.join("VaM");
        let addon_dir = vam_root.join("AddonPackages");
        let outside_dir = dir.0.join("Outside");
        let trash_dir = vam_root.join("VAMBoxLibrary/.trash");
        let outside_var = write_var(&outside_dir, "Out.Side.1.var", r#"{"dependencies":{},}"#, &[]);
        let db = setup_db(&dir);

        // 越界路径必须拒绝
        assert!(build_repair_plan(
            &db,
            &vam_root,
            &[addon_dir.clone()],
            trash_dir.clone(),
            Some(vec![outside_var.to_string_lossy().into_owned()])
        )
        .is_err());

        // 预览后文件被修改应拒绝写入
        let var_path = write_var(
            &addon_dir,
            "Author.Changed.1.var",
            r#"{"dependencies":{},}"#,
            &[("Saves/scene/a.json", b"{}")],
        );
        let var_str = var_path.to_string_lossy().into_owned();
        let plan = build_repair_plan(
            &db,
            &vam_root,
            &[addon_dir.clone()],
            trash_dir.clone(),
            Some(vec![var_str.clone()]),
        )
        .unwrap();
        write_var(
            &addon_dir,
            "Author.Changed.1.var",
            r#"{"dependencies":{"Other.X.1":{},},}"#,
            &[("Saves/scene/a.json", b"{}")],
        );
        let modified_res = execute_repair_plan(&db, &plan, None, &[], |_| Ok(false)).unwrap();
        assert!(modified_res.repaired_paths.is_empty());
        assert_eq!(modified_res.failed.len(), 1);

        // 数据库写入失败时原包自动从回收站回滚回原位
        let rollback_var = write_var(
            &addon_dir,
            "Author.Rollback.1.var",
            r#"{"dependencies":{},}"#,
            &[("Saves/scene/b.json", b"{}")],
        );
        let before_bytes = std::fs::read(&rollback_var).unwrap();
        let rollback_plan = build_repair_plan(
            &db,
            &vam_root,
            &[addon_dir],
            trash_dir,
            Some(vec![rollback_var.to_string_lossy().into_owned()]),
        )
        .unwrap();
        db.with_conn(|conn| {
            conn.execute_batch(
                "CREATE TRIGGER fail_pkg_insert BEFORE INSERT ON packages
                 BEGIN SELECT RAISE(ABORT, 'injected db failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
        let rollback_res = execute_repair_plan(&db, &rollback_plan, None, &[], |_| Ok(false)).unwrap();
        assert!(rollback_res.repaired_paths.is_empty());
        assert_eq!(rollback_res.failed.len(), 1);
        assert_eq!(std::fs::read(&rollback_var).unwrap(), before_bytes);
    }
}
