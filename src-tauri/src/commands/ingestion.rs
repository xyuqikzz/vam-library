use super::migration::{localized_type_folder, target_root, MigrationMode};
use super::unpack::{self, UnpackTempDir};
use crate::db::Database;
use crate::errors::AppError;
use crate::models::resource::primary_resource_type;
use crate::services::{
    install_context::resolve_install_context, resource_files as files, var_parser,
};
use files::DiskFile;
use crate::services::metadata_repair::{self, MetadataRepair, RepairFailure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Emitter, Manager};

#[derive(Clone, Deserialize)]
pub struct IngestionConfig {
    #[serde(default)]
    source_dir: String,
    source_files: Option<Vec<String>>,
    mode: MigrationMode,
    custom_folder: String,
    locale: Option<String>,
    #[serde(default)]
    repair_metadata: bool,
}

#[derive(Clone, Serialize)]
pub struct IngestionGroup {
    package_id: String,
    source: String,
    destination: String,
    incoming: bool,
    repair: Option<MetadataRepair>,
    retired: Vec<DiskFile>,
    #[serde(skip)]
    winner: DiskFile,
}

#[derive(Clone, Serialize)]
pub struct IngestionRepairIssue {
    source: String,
    problem: RepairFailure,
}

#[derive(Clone, Serialize)]
pub struct IngestionPreview {
    plan_id: String,
    source_dir: String,
    target_dir: String,
    total_files: usize,
    move_count: usize,
    retire_count: usize,
    skipped: usize,
    warnings: Vec<String>,
    repair_checked: bool,
    repair_issues: Vec<IngestionRepairIssue>,
    groups: Vec<IngestionGroup>,
    extracted_archive_count: usize,
    extracted_var_count: usize,
    nested_archive_count: usize,
}

struct IngestionPlan {
    preview: IngestionPreview,
    source_paths: Option<Vec<String>>,
    direct_source_files: Vec<DiskFile>,
    source_archives: Vec<DiskFile>,
    staged_files: Vec<DiskFile>,
    target_files: Vec<DiskFile>,
    excluded: HashSet<String>,
    trash: PathBuf,
    /// 隔离解压压缩包的 RAII 临时目录；预览取消、失败、覆盖或执行完成后自动彻底清理。
    _staging_dir: Option<UnpackTempDir>,
}

#[derive(Default)]
pub struct IngestionState(Mutex<Option<IngestionPlan>>);

#[derive(Default, Clone, Serialize)]
pub struct IngestionResult {
    plan_id: String,
    completed: usize,
    moved: usize,
    retired: usize,
    failed: usize,
    total: usize,
    errors: Vec<String>,
}

fn is_var_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("var"))
}

fn inventory(
    root: &Path,
    excluded: &HashSet<String>,
) -> Result<(Vec<DiskFile>, Vec<String>), String> {
    if !root.exists() {
        return Ok((vec![], vec![]));
    }
    let (mut entries, warnings) = files::inventory(root, excluded)?;
    entries.retain(|f| crate::services::package_identity::is_var_package_path(Path::new(&f.path)));
    Ok((entries, warnings))
}

fn source_dir_inventory(
    root: &Path,
    excluded: &HashSet<String>,
) -> Result<(Vec<DiskFile>, Vec<DiskFile>, Vec<String>), String> {
    if !root.exists() {
        return Ok((vec![], vec![], vec![]));
    }
    let (entries, warnings) = files::inventory(root, excluded)?;
    let mut vars = Vec::new();
    let mut archives = Vec::new();
    for file in entries {
        let path = Path::new(&file.path);
        if is_var_path(path) {
            vars.push(file);
        } else if unpack::is_supported_ingestion_archive(path) {
            archives.push(file);
        }
    }
    vars.sort_by(|a, b| a.path.cmp(&b.path));
    archives.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((vars, archives, warnings))
}

fn within(path: &Path, root: &Path) -> bool {
    let path = files::path_key(&path.to_string_lossy());
    let root = files::path_key(&root.to_string_lossy());
    path == root || path.starts_with(&(root.trim_end_matches('/').to_string() + "/"))
}

fn selected_inventory(
    paths: &[String],
    target: &Path,
    trash: &Path,
    excluded: &HashSet<String>,
) -> Result<(Vec<DiskFile>, Vec<DiskFile>, Vec<String>), String> {
    if paths.is_empty() {
        return Err("没有选择 VAR 文件或压缩包".into());
    }
    let mut seen = HashSet::new();
    let mut vars = vec![];
    let mut archives = vec![];
    let mut warnings = vec![];
    for value in paths {
        let path = Path::new(value);
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(format!("必须选择绝对路径的 VAR 文件或压缩包: {}", value));
        }
        let is_var = is_var_path(path);
        let is_archive = !is_var && unpack::is_supported_ingestion_archive(path);
        if !is_var && !is_archive {
            return Err(format!(
                "必须选择绝对路径的 VAR 文件或支持的压缩包（zip / 7z / rar / 伪装压缩包）: {}",
                value
            ));
        }
        files::ensure_no_links(path)?;
        let path = files::canonical_dir(path.parent().ok_or("无效文件路径")?)?
            .join(path.file_name().ok_or("无效文件名")?);
        if !seen.insert(files::path_key(&path.to_string_lossy())) {
            continue;
        }
        let internal = path.ancestors().skip(1).any(|p| {
            p.file_name().is_some_and(|name| {
                matches!(
                    name.to_string_lossy().to_lowercase().as_str(),
                    ".trash" | ".downloads" | ".vamboxlibrary-downloads"
                )
            })
        });
        if within(&path, target)
            || within(&path, trash)
            || internal
            || excluded.iter().any(|p| within(&path, Path::new(p)))
        {
            warnings.push(format!(
                "已跳过游戏内资源、回收站、托管映射或内部目录: {}",
                path.display()
            ));
            continue;
        }
        let fp = files::fingerprint(&path)?;
        if is_var {
            vars.push(fp);
        } else {
            archives.push(fp);
        }
    }
    vars.sort_by(|a, b| a.path.cmp(&b.path));
    archives.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((vars, archives, warnings))
}

fn custom_folder(value: &str) -> Result<PathBuf, String> {
    // Accept nested relative folders, but never roots, traversal, internal folders or ADS.
    let value = value.trim().replace('\\', "/");
    if value.is_empty()
        || value.split('/').any(|s| {
            s.is_empty()
                || s == "."
                || s == ".."
                || s.ends_with(['.', ' '])
                || s.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c))
                || matches!(
                    s.to_lowercase().as_str(),
                    ".trash" | ".downloads" | ".vamboxlibrary-downloads"
                )
                || matches!(
                    s.split('.')
                        .next()
                        .unwrap_or_default()
                        .to_uppercase()
                        .as_str(),
                    "CON"
                        | "PRN"
                        | "AUX"
                        | "NUL"
                        | "COM1"
                        | "COM2"
                        | "COM3"
                        | "COM4"
                        | "COM5"
                        | "COM6"
                        | "COM7"
                        | "COM8"
                        | "COM9"
                        | "LPT1"
                        | "LPT2"
                        | "LPT3"
                        | "LPT4"
                        | "LPT5"
                        | "LPT6"
                        | "LPT7"
                        | "LPT8"
                        | "LPT9"
                )
        })
    {
        return Err("自定义规则必须是有效的相对子目录，例如 收藏/场景".into());
    }
    Ok(PathBuf::from(value))
}

fn build_plan(
    config: &IngestionConfig,
    target: &Path,
    trash: PathBuf,
    excluded: HashSet<String>,
) -> Result<IngestionPlan, String> {
    let source = if config.source_files.is_some() {
        None
    } else {
        Some(files::canonical_dir(Path::new(&config.source_dir))?)
    };
    let target = target_root(target)?;
    let trash = target_root(&trash)?;
    if let Some(source) = &source {
        for (root, error) in [
            (&target, "来源与游戏资源目录不能相同或互相包含"),
            (
                &trash,
                "来源不能是回收站，也不能包含回收站；请使用回收站恢复功能",
            ),
        ] {
            if within(source, root) || within(root, source) {
                return Err(error.into());
            }
        }
    }
    let custom = if config.mode == MigrationMode::Custom {
        custom_folder(&config.custom_folder)?
    } else {
        PathBuf::new()
    };
    let (direct_source_files, source_archives, mut warnings) = if let Some(paths) = &config.source_files {
        selected_inventory(paths, &target, &trash, &excluded)?
    } else {
        source_dir_inventory(source.as_ref().unwrap(), &excluded)?
    };
    let selected_skipped = if config.source_files.is_some() {
        warnings.len()
    } else {
        0
    };
    // 如果输入包含压缩包（含伪装图片后缀及嵌套归档），先在隔离临时目录提取其中的 .var 文件。
    let mut staging_dir: Option<UnpackTempDir> = None;
    let mut staged_files: Vec<DiskFile> = Vec::new();
    let mut staged_keys: HashSet<String> = HashSet::new();
    let mut extracted_archive_count = 0usize;
    let mut extracted_var_count = 0usize;
    let mut nested_archive_count = 0usize;
    if !source_archives.is_empty() {
        let archive_paths: Vec<PathBuf> = source_archives
            .iter()
            .map(|f| PathBuf::from(&f.path))
            .collect();
        let batch = unpack::extract_archives_for_ingestion(&archive_paths)?;
        extracted_archive_count = batch.archive_count;
        nested_archive_count = batch.nested_archive_count;
        extracted_var_count = batch.extracted_vars.len();
        if batch.extracted_vars.is_empty() {
            warnings.push(format!(
                "已检查 {} 个压缩包，未在其中发现任何 .var 资源包（原压缩包保持不变）",
                batch.archive_count
            ));
        } else {
            for var_path in &batch.extracted_vars {
                let fp = files::fingerprint(var_path)?;
                staged_keys.insert(files::path_key(&fp.path));
                staged_files.push(fp);
            }
            staged_files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        staging_dir = Some(batch.temp_dir);
    }
    let mut source_files = Vec::with_capacity(direct_source_files.len() + staged_files.len());
    source_files.extend(direct_source_files.iter().cloned());
    source_files.extend(staged_files.iter().cloned());
    let (target_files, target_warnings) = inventory(&target, &excluded)?;
    warnings.extend(target_warnings);
    let mut families: BTreeMap<String, Vec<(DiskFile, bool, u64)>> = BTreeMap::new();
    let mut skipped = selected_skipped;
    for file in &source_files {
        if let Some(name) = files::package_name(Path::new(&file.path)) {
            families
                .entry(name.family.to_lowercase())
                .or_default()
                .push((file.clone(), true, name.version));
        } else {
            skipped += 1;
            warnings.push(format!("无法识别资源包名称，保留原文件: {}", file.path));
        }
    }
    for file in &target_files {
        if let Some(name) = files::package_name(Path::new(&file.path)) {
            if let Some(group) = families.get_mut(&name.family.to_lowercase()) {
                group.push((file.clone(), false, name.version));
            }
        }
    }
    // A managed hard link can look like an ordinary file. Do not supersede its manifest.
    let blocked: HashSet<_> = excluded
        .iter()
        .filter_map(|p| files::package_name(Path::new(p)).map(|n| n.family.to_lowercase()))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let mut groups = vec![];
    let mut repair_issues = vec![];
    let mut destinations = HashSet::new();
    for (family, mut candidates) in families {
        candidates.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| {
                    now.abs_diff(a.0.modified.parse::<u128>().unwrap_or(0))
                        .cmp(&now.abs_diff(b.0.modified.parse::<u128>().unwrap_or(0)))
                })
                .then_with(|| a.1.cmp(&b.1)) // Equal timestamps: keep the installed copy.
                .then_with(|| a.0.path.cmp(&b.0.path))
        });
        let (winner, incoming, _) = &candidates[0];
        let mut repair = None;
        let mut pkg = var_parser::parse_var_file(Path::new(&winner.path));
        if pkg.is_err() && !blocked.contains(&family) {
            let problem = if !incoming {
                Some(RepairFailure { code: "installed", detail: pkg.as_ref().err().unwrap().to_string() })
            } else if !config.repair_metadata {
                Some(RepairFailure { code: "unchecked", detail: pkg.as_ref().err().unwrap().to_string() })
            } else {
                match metadata_repair::inspect(Path::new(&winner.path)) {
                    Ok(candidate) => {
                        pkg = var_parser::parse_var_with_metadata(Path::new(&winner.path), &candidate.text);
                        if let Err(error) = &pkg {
                            Some(RepairFailure { code: "metadata", detail: error.to_string() })
                        } else {
                            repair = Some(candidate);
                            None
                        }
                    }
                    Err(error) => Some(error),
                }
            };
            if let Some(problem) = problem {
                repair_issues.push(IngestionRepairIssue { source: winner.path.clone(), problem });
            }
        }
        if blocked.contains(&family) || pkg.is_err() {
            skipped += candidates.iter().filter(|c| c.1).count();
            warnings.push(format!(
                "保留整个资源包组 {}: {}",
                family,
                if blocked.contains(&family) {
                    "存在按需启动托管映射，请先在资源迁移中还原".to_string()
                } else {
                    pkg.err().unwrap().to_string()
                }
            ));
            continue;
        }
        let pkg = pkg.unwrap();
        let folder = match config.mode {
            MigrationMode::Flatten => PathBuf::new(),
            MigrationMode::ByCreator => custom_folder(&pkg.creator)?,
            MigrationMode::ByType => PathBuf::from(localized_type_folder(
                &primary_resource_type(pkg.resource_types.clone()),
                config.locale.as_deref(),
            )),
            MigrationMode::ByScene => {
                if pkg.resource_types.iter().any(|t| t == "scene") {
                    custom_folder(&pkg.creator)?
                } else {
                    PathBuf::from("dependencies")
                }
            }
            MigrationMode::Custom => custom.clone(),
        };
        let destination = if *incoming {
            target
                .join(folder)
                .join(Path::new(&winner.path).file_name().ok_or("无效文件名")?)
        } else {
            PathBuf::from(&winner.path)
        };
        files::ensure_no_links(&destination)?;
        let key = files::path_key(&destination.to_string_lossy());
        if !destinations.insert(key.clone())
            || (destination.exists()
                && !candidates.iter().any(|c| files::path_key(&c.0.path) == key))
        {
            return Err(format!("目标被其他文件占用: {}", destination.display()));
        }
        let mut retired = Vec::new();
        for candidate in candidates.iter().skip(1) {
            if staged_keys.contains(&files::path_key(&candidate.0.path)) {
                // 压缩包解出的冗余或旧版本不进入回收站，避免产生指向临时目录的失效记录；原压缩包保持完整。
                skipped += 1;
                warnings.push(format!(
                    "压缩包内的旧版或重复资源已跳过（原压缩包保持不变）: {}",
                    Path::new(&candidate.0.path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| candidate.0.path.clone())
                ));
            } else {
                retired.push(candidate.0.clone());
            }
        }
        groups.push(IngestionGroup {
            package_id: pkg.id,
            source: winner.path.clone(),
            destination: destination.to_string_lossy().into_owned(),
            incoming: *incoming,
            repair,
            winner: winner.clone(),
            retired,
        });
    }
    let preview = IngestionPreview {
        plan_id: format!(
            "ing_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ),
        source_dir: source
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        target_dir: target.to_string_lossy().into_owned(),
        total_files: source_files.len() + selected_skipped,
        move_count: groups.iter().filter(|g| g.incoming).count(),
        retire_count: groups.iter().map(|g| g.retired.len()).sum(),
        skipped,
        warnings,
        repair_checked: config.repair_metadata,
        repair_issues,
        groups,
        extracted_archive_count,
        extracted_var_count,
        nested_archive_count,
    };
    Ok(IngestionPlan {
        preview,
        source_paths: config.source_files.clone(),
        direct_source_files,
        source_archives,
        staged_files,
        target_files,
        excluded,
        trash,
        _staging_dir: staging_dir,
    })
}

fn validate_plan(plan: &IngestionPlan) -> Result<(), String> {
    target_root(Path::new(&plan.preview.target_dir))?;
    let (direct_source, archives, _) = if let Some(paths) = &plan.source_paths {
        selected_inventory(
            paths,
            Path::new(&plan.preview.target_dir),
            &plan.trash,
            &plan.excluded,
        )?
    } else {
        source_dir_inventory(Path::new(&plan.preview.source_dir), &plan.excluded)?
    };
    let (target, _) = inventory(Path::new(&plan.preview.target_dir), &plan.excluded)?;
    if direct_source != plan.direct_source_files
        || archives != plan.source_archives
        || target != plan.target_files
    {
        return Err("来源或游戏资源目录已变化，请重新预览".into());
    }
    for staged in &plan.staged_files {
        files::verify(staged)?;
    }
    files::ensure_no_links(&plan.trash)?;
    for group in &plan.preview.groups {
        files::ensure_no_links(Path::new(&group.destination))?;
        if group.incoming
            && Path::new(&group.destination).exists()
            && !group
                .retired
                .iter()
                .any(|f| files::path_key(&f.path) == files::path_key(&group.destination))
        {
            return Err(format!("目标已被占用，请重新预览: {}", group.destination));
        }
    }
    Ok(())
}

fn execute_group(
    db: &Database,
    plan: &IngestionPlan,
    group: &IngestionGroup,
    index: usize,
) -> Result<(), String> {
    files::verify(&group.winner)?;
    for file in &group.retired {
        files::verify(file)?;
    }
    // Fully validate a task-owned repaired copy before retiring any installed file.
    let prepared = group.repair.as_ref()
        .map(|repair| metadata_repair::prepare_copy(Path::new(&group.source), repair))
        .transpose()?;
    let import_source = prepared.as_ref().map(|copy| copy.path.as_path())
        .unwrap_or_else(|| Path::new(&group.source));
    let mut pkg = var_parser::parse_var_file(import_source).map_err(|e| e.to_string())?;
    pkg.file_path = group.destination.clone();
    let mut moved: Vec<(PathBuf, PathBuf)> = vec![];
    let result = db.with_conn(|conn| {
        let tx = conn.unchecked_transaction()?;
        for (n, file) in group.retired.iter().enumerate() {
            let source = Path::new(&file.path);
            let trash = plan.trash.join(format!("{}_{}_{}_{}", plan.preview.plan_id, index, n, source.file_name().unwrap().to_string_lossy()));
            let id = files::package_name(source).ok_or_else(|| AppError::Io("无效资源包".into()))?.id;
            tx.execute("INSERT INTO cleanup_trash (package_id, original_path, trash_path, size_bytes) VALUES (?1,?2,?3,?4)", rusqlite::params![id,file.path,trash.to_string_lossy(),file.size])?;
            files::verify(file).map_err(AppError::Io)?;
            files::transfer(source, &trash, "move").map_err(AppError::Io)?;
            moved.push((source.to_path_buf(), trash));
            tx.execute("DELETE FROM physical_packages WHERE lower(replace(file_path, '\\', '/'))=?1", [files::path_key(&file.path)])?;
            // Preserve tags and metadata for a same-ID replacement until its upsert below.
            tx.execute("DELETE FROM packages WHERE lower(replace(file_path, '\\', '/'))=?1 AND id<>?2", rusqlite::params![files::path_key(&file.path),pkg.id])?;
        }
        if group.incoming {
            files::verify(&group.winner).map_err(AppError::Io)?;
            files::transfer(import_source, Path::new(&group.destination), "move").map_err(AppError::Io)?;
            moved.push((import_source.to_path_buf(), PathBuf::from(&group.destination)));
            if prepared.is_none() {
                files::update_index_path(&tx, &group.source, &group.destination)?;
            }
        }
        files::index_parsed_package(&tx, &pkg)?;
        if group.incoming {
            // Maintenance reindexing preserves scan_time; an actual import must
            // advance it even when replacing the same package ID and version.
            let imported_at = chrono::Utc::now().to_rfc3339();
            tx.execute("UPDATE packages SET scan_time=?1 WHERE id=?2", rusqlite::params![imported_at,pkg.id])?;
            tx.execute("UPDATE physical_packages SET scan_time=?1 WHERE file_path=?2", rusqlite::params![imported_at,pkg.file_path])?;
        }
        tx.commit()?;
        Ok(())
    });
    if let Err(error) = result {
        let mut errors = vec![error.to_string()];
        for (source, destination) in moved.iter().rev() {
            if let Err(e) = files::transfer(destination, source, "move") {
                errors.push(format!(
                    "恢复失败，文件保留在 {}: {}",
                    destination.display(),
                    e
                ));
            }
        }
        return Err(errors.join("\n"));
    }
    Ok(())
}

/// 主动取消当前入库预览并立即清理隔离临时解压目录。
#[tauri::command]
pub async fn cancel_ingestion_preview(app_handle: tauri::AppHandle) -> Result<(), String> {
    let old_plan = {
        let state = app_handle.state::<IngestionState>();
        let mut guard = state.0.lock().map_err(|e| e.to_string())?;
        guard.take()
    };
    drop(old_plan);
    Ok(())
}

#[tauri::command]
pub async fn preview_ingestion(
    app_handle: tauri::AppHandle,
    config: IngestionConfig,
) -> Result<IngestionPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = files::maintenance_lock()?;
        let context = resolve_install_context(&app_handle)?;
        let plan = build_plan(
            &config,
            Path::new(&context.real_addon_dir),
            Path::new(&context.vam_root).join("VAMBoxLibrary/.trash"),
            super::deduplication::managed_link_paths(&app_handle),
        )?;
        let preview = plan.preview.clone();
        *app_handle
            .state::<IngestionState>()
            .0
            .lock()
            .map_err(|e| e.to_string())? = Some(plan);
        Ok(preview)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Clone, Serialize, Deserialize)]
pub struct IngestionResource {
    id: String,
    creator: String,
    name: String,
    version: i32,
    size_bytes: u64,
    resource_types: Vec<String>,
    description: Option<String>,
    dependencies: Vec<String>,
    content_count: usize,
    thumbnail: Option<String>,
    thumbnail_error: Option<String>,
}

fn preview_resource_file(plan: &IngestionPlan, plan_id: &str, path: &str) -> Result<DiskFile, String> {
    if plan.preview.plan_id != plan_id {
        return Err("入库预览已失效，请重新预览".into());
    }
    let key = files::path_key(path);
    plan.preview.groups.iter()
        .flat_map(|group| std::iter::once(&group.winner).chain(group.retired.iter()))
        .find(|file| files::path_key(&file.path) == key)
        .cloned()
        .ok_or_else(|| "这个文件不在本次入库预览中，请重新预览".into())
}

fn read_ingestion_resource(file: &DiskFile, cache_directory: &Path) -> Result<IngestionResource, String> {
    read_ingestion_resource_with_repair(file, cache_directory, None)
}

fn read_ingestion_resource_with_repair(file: &DiskFile, cache_directory: &Path, repair: Option<&MetadataRepair>) -> Result<IngestionResource, String> {
    files::verify(file)?;
    let path = Path::new(&file.path);
    let cache = crate::services::preview_cache::PreviewCache::new(cache_directory, path, if repair.is_some() { "ingestion:repaired-metadata" } else { "ingestion:metadata" })?;
    let mut resource = cache.json(|| {
        let package = match repair {
            Some(repair) => var_parser::parse_var_with_metadata(path, &repair.text),
            None => var_parser::parse_var_file(path),
        }.map_err(|e| e.to_string())?;
        let mut dependencies: Vec<String> = package.meta.as_ref()
            .map(|meta| meta.dependencies.keys().cloned().collect()).unwrap_or_default();
        dependencies.sort();
        Ok(IngestionResource {
            description: package.meta.as_ref().and_then(|meta| meta.description.clone()),
            id: package.id,
            creator: package.creator,
            name: package.name,
            version: package.version,
            size_bytes: package.size_bytes,
            resource_types: package.resource_types,
            content_count: package.contents.len(),
            dependencies,
            thumbnail: None,
            thumbnail_error: None,
        })
    })?;
    match super::packages::thumbnail_for_path(path, &resource.id, cache_directory) {
        Ok(thumbnail) => resource.thumbnail = thumbnail,
        Err(error) => resource.thumbnail_error = Some(error),
    }
    files::verify(file)?;
    Ok(resource)
}

/// Read only a fingerprinted file belonging to the current preview. Package IDs
/// alone cannot distinguish an incoming archive from its installed/older copies.
#[tauri::command]
pub async fn get_ingestion_resource(
    app_handle: tauri::AppHandle,
    plan_id: String,
    path: String,
) -> Result<IngestionResource, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (file, repair) = {
            let state = app_handle.state::<IngestionState>();
            let guard = state.0.lock().map_err(|e| e.to_string())?;
            let plan = guard.as_ref().ok_or("入库预览已失效，请重新预览")?;
            let file = preview_resource_file(plan, &plan_id, &path)?;
            let repair = plan.preview.groups.iter()
                .find(|group| files::path_key(&group.source) == files::path_key(&file.path))
                .and_then(|group| group.repair.clone());
            (file, repair)
        };
        let cache = super::packages::thumbnail_directory(&app_handle)?;
        match repair {
            Some(repair) => read_ingestion_resource_with_repair(&file, &cache, Some(&repair)),
            None => read_ingestion_resource(&file, &cache),
        }
    }).await.map_err(|e| e.to_string())?
}

fn validate_repair_acknowledgements(plan: &IngestionPlan, accepted: &[String]) -> Result<(), String> {
    let accepted: HashSet<_> = accepted.iter().map(|path| files::path_key(path)).collect();
    for group in &plan.preview.groups {
        if group.repair.as_ref().is_some_and(|repair| !repair.missing_content.is_empty())
            && !accepted.contains(&files::path_key(&group.source))
        {
            return Err("INGESTION_REPAIR_MISSING_ACKNOWLEDGEMENT".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn execute_ingestion(
    app_handle: tauri::AppHandle,
    plan_id: String,
    accepted_incomplete_repairs: Option<Vec<String>>,
) -> Result<IngestionResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = files::maintenance_lock()?;
        let plan = {
            let state = app_handle.state::<IngestionState>();
            let mut guard = state.0.lock().map_err(|e| e.to_string())?;
            if guard.as_ref().map(|p| &p.preview.plan_id) != Some(&plan_id) {
                return Err("入库预览已失效，请重新预览".into());
            }
            validate_repair_acknowledgements(guard.as_ref().unwrap(), accepted_incomplete_repairs.as_deref().unwrap_or_default())?;
            guard.take().unwrap()
        };
        let context = resolve_install_context(&app_handle)?;
        if files::path_key(&target_root(Path::new(&context.real_addon_dir))?.to_string_lossy())
            != files::path_key(&plan.preview.target_dir)
            || super::deduplication::managed_link_paths(&app_handle) != plan.excluded
        {
            return Err("游戏目录或托管映射已改变，请重新预览".into());
        }
        validate_plan(&plan)?;
        let mut result = IngestionResult {
            plan_id,
            total: plan.preview.groups.len(),
            ..Default::default()
        };
        for (index, group) in plan.preview.groups.iter().enumerate() {
            match execute_group(&app_handle.state::<Database>(), &plan, group, index) {
                Ok(()) => {
                    result.completed += 1;
                    result.moved += usize::from(group.incoming);
                    result.retired += group.retired.len();
                }
                Err(e) => {
                    result.failed += 1;
                    result.errors.push(format!("{}: {}", group.package_id, e));
                }
            }
            let _ = app_handle.emit("ingestion-progress", &result);
            // Stop on failure: a partial result must be previewed again before retrying.
            if result.failed > 0 {
                break;
            }
        }
        super::library_events::emit_library_index_changed(
            &app_handle,
            "ingestion_changed",
            &[
                "packages",
                "dashboard",
                "dependencies",
                "statistics",
                "folders",
                "dedupe",
            ],
            vec![],
            plan.preview
                .groups
                .iter()
                .map(|g| g.destination.clone())
                .collect(),
        );
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use files::tests::TestDir;
    use std::fs;
    use std::io::Write;

    fn var(dir: &TestDir, name: &str, seconds: u64, content: &str) -> PathBuf {
        let path = dir.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("meta.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(br#"{"dependencies":{"D.Dependency.latest":{}}}"#)
            .unwrap();
        zip.start_file(content, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"{}").unwrap();
        zip.finish()
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds)),
            )
            .unwrap();
        path
    }

    fn config(source: &TestDir) -> IngestionConfig {
        IngestionConfig {
            source_dir: source.0.to_string_lossy().into_owned(),
            source_files: None,
            mode: MigrationMode::Flatten,
            custom_folder: "Favorites/Scenes".into(),
            locale: Some("zh-CN".into()),
            repair_metadata: false,
        }
    }

    fn plan(source: &TestDir, game: &TestDir) -> IngestionPlan {
        build_plan(
            &config(source),
            &game.0.join("AddonPackages"),
            game.0.join("VAMBoxLibrary/.trash"),
            HashSet::new(),
        )
        .unwrap()
    }

    fn selected_plan(paths: Vec<PathBuf>, mode: MigrationMode, game: &TestDir) -> IngestionPlan {
        build_plan(
            &IngestionConfig {
                source_dir: String::new(),
                source_files: Some(
                    paths
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                ),
                mode,
                custom_folder: String::new(),
                locale: Some("zh-CN".into()),
                repair_metadata: false,
            },
            &game.0.join("AddonPackages"),
            game.0.join("VAMBoxLibrary/.trash"),
            HashSet::new(),
        )
        .unwrap()
    }

    fn repairable_var(source: &TestDir, text: &str) -> PathBuf {
        let path = source.0.join("A.Scene.2.var");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        archive.start_file("meta.json", zip::write::SimpleFileOptions::default()).unwrap();
        archive.write_all(text.as_bytes()).unwrap();
        archive.start_file("Saves/scene/demo.json", zip::write::SimpleFileOptions::default()).unwrap();
        archive.write_all(b"{\"scene\":true}").unwrap();
        archive.finish().unwrap();
        path
    }

    fn repair_plan(source: &TestDir, game: &TestDir) -> IngestionPlan {
        let mut config = config(source);
        config.repair_metadata = true;
        build_plan(&config, &game.0.join("AddonPackages"), game.0.join(".trash"), HashSet::new()).unwrap()
    }

    #[test]
    fn metadata_repair_preview_is_opt_in_and_import_keeps_original() {
        let source = TestDir::new();
        let game = TestDir::new();
        let cache = TestDir::new();
        let incoming = repairable_var(&source, r#"{"contentList":["Saves/scene/demo.json",],"dependencies":{"D.Asset.1":{},},}"#);
        let bytes = fs::read(&incoming).unwrap();
        let old = var(&game, "AddonPackages/A.Scene.1.var", 100, "Custom/old.txt");
        let ordinary = plan(&source, &game);
        assert!(ordinary.preview.groups.is_empty());
        assert_eq!(ordinary.preview.repair_issues[0].problem.code, "unchecked");
        assert!(old.exists());
        let plan = repair_plan(&source, &game);
        assert!(plan.preview.repair_checked);
        assert!(plan.preview.repair_issues.is_empty());
        let group = &plan.preview.groups[0];
        let repair = group.repair.as_ref().unwrap();
        assert_eq!(repair.dependency_count, 1);
        assert_eq!(repair.content_count, 1);
        let info = read_ingestion_resource_with_repair(&group.winner, &cache.0, Some(repair)).unwrap();
        assert_eq!(info.dependencies, vec!["D.Asset.1"]);
        assert_eq!(fs::read(&incoming).unwrap(), bytes, "preview must not modify the source");
        let db = Database::new(&cache.0.join("test.db")).unwrap();
        validate_plan(&plan).unwrap();
        execute_group(&db, &plan, group, 0).unwrap();
        assert_eq!(fs::read(&incoming).unwrap(), bytes, "successful repair must retain the original");
        assert!(!old.exists());
        let result = var_parser::parse_var_file(Path::new(&group.destination)).unwrap();
        assert!(result.meta.unwrap().dependencies.contains_key("D.Asset.1"));
        db.with_conn(|conn| {
            let size: u64 = conn.query_row("SELECT size_bytes FROM packages WHERE id='A.Scene.2'", [], |r| r.get(0))?;
            assert_eq!(size, fs::metadata(&group.destination).unwrap().len());
            Ok(())
        }).unwrap();
    }

    #[test]
    fn metadata_repair_blocks_ambiguous_json_without_retiring_working_packages() {
        let source = TestDir::new();
        let game = TestDir::new();
        let old = var(&game, "AddonPackages/A.Scene.1.var", 100, "Custom/old.txt");
        for (text, code) in [
            (r#"{"dependencies":{"D.Asset.1":{"licenseType":"CC BY"},"D.Asset.1":{"licenseType":"CC BY-NC"},},}"#, "dependencyConflict"),
            (r#"{"dependencies":{"D.Asset.1":{}}},"unknown":{}}}"#, "structure"),
        ] {
            repairable_var(&source, text);
            let plan = repair_plan(&source, &game);
            assert_eq!(plan.preview.skipped, 1);
            assert!(plan.preview.groups.is_empty());
            assert_eq!(plan.preview.repair_issues[0].problem.code, code);
            assert!(old.exists());
        }
    }

    #[test]
    fn metadata_repair_missing_content_requires_acknowledgement_for_this_source() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let path = repairable_var(&source, r#"{"dependencies":{},"contentList":["missing.vmi",],}"#);
        let original = fs::read(&path).unwrap();
        let plan = repair_plan(&source, &game);
        let group = &plan.preview.groups[0];
        assert_eq!(group.repair.as_ref().unwrap().missing_content, vec!["missing.vmi"]);
        assert!(validate_repair_acknowledgements(&plan, &[]).is_err());
        assert!(validate_repair_acknowledgements(&plan, &["unrelated.var".into()]).is_err());
        assert!(!Path::new(&group.destination).exists());
        validate_repair_acknowledgements(&plan, &[group.source.clone()]).unwrap();
        let db = Database::new(&data.0.join("test.db")).unwrap();
        execute_group(&db, &plan, group, 0).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(var_parser::parse_var_file(Path::new(&group.destination)).unwrap().meta.unwrap().content_list, vec!["missing.vmi"]);
    }

    #[test]
    fn metadata_repair_structural_candidate_imports_all_merged_dependencies() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let path = repairable_var(&source, r#"{"contentList":["Saves/scene/demo.json"],"dependencies":{"A.Asset.1":{"dependencies":{"D.Old.1":{}}}}},"A.Asset.1":{"dependencies":{"D.New.latest":{}}},"B.Asset.2":{}}}"#);
        let original = fs::read(&path).unwrap();
        let plan = repair_plan(&source, &game);
        let group = &plan.preview.groups[0];
        let repair = group.repair.as_ref().unwrap();
        assert!(repair.structural);
        assert_eq!(repair.preserved_dependency_count, 4);
        assert_eq!(repair.merged_dependency_count, 1);
        validate_repair_acknowledgements(&plan, &[]).unwrap();
        let db = Database::new(&data.0.join("test.db")).unwrap();
        execute_group(&db, &plan, group, 0).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        let meta = var_parser::parse_var_file(Path::new(&group.destination)).unwrap().meta.unwrap();
        assert_eq!(meta.dependencies.len(), 2);
        assert_eq!(meta.dependencies["A.Asset.1"]["dependencies"].as_object().unwrap().len(), 2);
    }

    #[test]
    fn metadata_repair_rollback_restores_installed_copy_and_keeps_source() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let incoming = repairable_var(&source, r#"{"dependencies":{"D.Asset.1":{},},}"#);
        let original = fs::read(&incoming).unwrap();
        let old = var(&game, "AddonPackages/A.Scene.2.var", 100, "Custom/old.txt");
        let old_bytes = fs::read(&old).unwrap();
        let plan = repair_plan(&source, &game);
        let db = Database::new(&data.0.join("test.db")).unwrap();
        db.with_conn(|conn| {
            conn.execute_batch("CREATE TRIGGER fail_repair BEFORE INSERT ON packages BEGIN SELECT RAISE(ABORT, 'injected failure'); END;")?;
            Ok(())
        }).unwrap();
        assert!(execute_group(&db, &plan, &plan.preview.groups[0], 0).is_err());
        assert_eq!(fs::read(&incoming).unwrap(), original);
        assert_eq!(fs::read(&old).unwrap(), old_bytes);
        db.with_conn(|conn| {
            assert_eq!(conn.query_row("SELECT count(*) FROM cleanup_trash", [], |r| r.get::<_, i64>(0))?, 0);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn preview_resource_reads_each_archive_instead_of_the_family_winner() {
        let source = TestDir::new();
        let game = TestDir::new();
        let cache = TestDir::new();
        let incoming = var(&source, "A.Mixed.2.var", 200, "Saves/scene/new.json");
        let older = var(&game, "AddonPackages/A.Mixed.1.var", 100, "Custom/Clothing/old.vam");
        let p = plan(&source, &game);
        for (path, expected_id, expected_type) in [(&incoming, "A.Mixed.2", "scene"), (&older, "A.Mixed.1", "clothing")] {
            let file = preview_resource_file(&p, &p.preview.plan_id, &path.to_string_lossy()).unwrap();
            let resource = read_ingestion_resource(&file, &cache.0).unwrap();
            assert_eq!(resource.id, expected_id);
            assert!(resource.resource_types.iter().any(|kind| kind == expected_type));
            assert_eq!(resource.dependencies, vec!["D.Dependency.latest"]);
            assert!(resource.thumbnail.is_none());
            assert!(path.exists());
        }
        assert!(preview_resource_file(&p, "expired-plan", &incoming.to_string_lossy()).is_err());
        let unrelated = var(&source, "B.Unrelated.1.var", 100, "Custom/Hair/one.vam");
        assert!(preview_resource_file(&p, &p.preview.plan_id, &unrelated.to_string_lossy()).is_err());
    }

    #[test]
    fn preview_resource_rejects_changed_files_even_after_metadata_is_cached() {
        let source = TestDir::new();
        let game = TestDir::new();
        let cache = TestDir::new();
        let incoming = var(&source, "A.Scene.1.var", 100, "Saves/scene/one.json");
        let p = plan(&source, &game);
        let snapshot = preview_resource_file(&p, &p.preview.plan_id, &incoming.to_string_lossy()).unwrap();
        read_ingestion_resource(&snapshot, &cache.0).unwrap();
        fs::OpenOptions::new().append(true).open(&incoming).unwrap().write_all(b"changed").unwrap();
        assert!(read_ingestion_resource(&snapshot, &cache.0).is_err());
    }

    #[test]
    fn preview_resource_cover_cache_distinguishes_duplicate_file_paths() {
        let source = TestDir::new();
        let game = TestDir::new();
        let cache = TestDir::new();
        let first = var(&source, "one/A.Scene.1.var", 200, "Saves/scene/cover.jpg");
        let second = var(&source, "two/A.Scene.1.var", 100, "Saves/scene/cover.jpg");
        let p = plan(&source, &game);
        let read = |path: &Path| {
            let file = preview_resource_file(&p, &p.preview.plan_id, &path.to_string_lossy()).unwrap();
            read_ingestion_resource(&file, &cache.0).unwrap()
        };
        let first_resource = read(&first);
        let second_resource = read(&second);
        assert_eq!(first_resource.id, second_resource.id);
        assert!(first_resource.thumbnail.is_some());
        assert!(second_resource.thumbnail.is_some());
        assert_ne!(first_resource.thumbnail, second_resource.thumbnail);
        assert_eq!(read(&first).thumbnail, first_resource.thumbnail);
    }

    #[test]
    fn selected_files_import_only_dropped_packages_from_multiple_folders() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let first = var(
            &source,
            "中文 folder/A.Scene.1.var",
            100,
            "Saves/scene/one.json",
        );
        let second = var(
            &source,
            "elsewhere/B.Asset.1.var",
            100,
            "Custom/Assets/one.assetbundle",
        );
        let neighbor = var(
            &source,
            "中文 folder/A.Scene.9.var",
            100,
            "Saves/scene/other.json",
        );
        let p = selected_plan(
            vec![first.clone(), second.clone(), first.clone()],
            MigrationMode::Flatten,
            &game,
        );
        assert_eq!(p.preview.total_files, 2);
        assert_eq!(p.preview.move_count, 2);
        assert_eq!(p.preview.retire_count, 0);
        assert!(first.exists() && second.exists()); // Preview has no file side effects.
        validate_plan(&p).unwrap();
        let db = Database::new(&data.0.join("test.db")).unwrap();
        for (i, group) in p.preview.groups.iter().enumerate() {
            execute_group(&db, &p, group, i).unwrap();
        }
        assert!(!first.exists() && !second.exists());
        assert!(neighbor.exists());
        assert!(game.0.join("AddonPackages/A.Scene.1.var").is_file());
        assert!(game.0.join("AddonPackages/B.Asset.1.var").is_file());
        db.with_conn(|conn| {
            assert_eq!(
                conn.query_row("SELECT count(*) FROM packages", [], |r| r.get::<_, i64>(0))?,
                2
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn selected_files_use_primary_type_and_validate_only_selected_sources() {
        let source = TestDir::new();
        let game = TestDir::new();
        let scene = var(&source, "A.Scene.1.var", 100, "Saves/scene/one.json");
        let clothing = var(
            &source,
            "nested/B.Clothing.1.var",
            100,
            "Custom/Clothing/Female/one.vam",
        );
        let p = selected_plan(vec![scene.clone(), clothing], MigrationMode::ByType, &game);
        assert!(p
            .preview
            .groups
            .iter()
            .any(|g| Path::new(&g.destination) == game.0.join("AddonPackages/场景/A.Scene.1.var")));
        assert!(p.preview.groups.iter().any(
            |g| Path::new(&g.destination) == game.0.join("AddonPackages/服装/B.Clothing.1.var")
        ));
        var(&source, "Unrelated.Asset.1.var", 100, "Custom/a.txt");
        validate_plan(&p).unwrap();
        fs::remove_file(scene).unwrap();
        assert!(validate_plan(&p).is_err());
    }

    #[test]
    fn selected_import_skips_installed_and_internal_files_and_reuses_duplicate_policy() {
        let source = TestDir::new();
        let game = TestDir::new();
        let incoming = var(&source, "A.Asset.1.var", 100, "Custom/one.txt");
        let installed = var(&game, "AddonPackages/A.Asset.2.var", 200, "Custom/two.txt");
        let trash = var(
            &game,
            "VAMBoxLibrary/.trash/B.Asset.1.var",
            100,
            "Custom/trash.txt",
        );
        let p = selected_plan(
            vec![incoming.clone(), installed.clone(), trash.clone()],
            MigrationMode::Flatten,
            &game,
        );
        assert_eq!(p.preview.total_files, 3);
        assert_eq!(p.preview.skipped, 2);
        assert_eq!(p.preview.move_count, 0);
        assert_eq!(p.preview.retire_count, 1);
        assert_eq!(Path::new(&p.preview.groups[0].source), installed);
        assert_eq!(Path::new(&p.preview.groups[0].retired[0].path), incoming);
        assert!(trash.exists());
    }

    #[test]
    fn selected_import_rejects_empty_missing_and_non_var_sources() {
        let source = TestDir::new();
        let game = TestDir::new();
        let target = game.0.join("AddonPackages");
        let trash = game.0.join("VAMBoxLibrary/.trash");
        for paths in [
            vec![],
            vec!["relative.var".into()],
            vec![source.0.join("missing.var").to_string_lossy().into_owned()],
            vec![source.0.join("notes.txt").to_string_lossy().into_owned()],
        ] {
            assert!(selected_inventory(&paths, &target, &trash, &HashSet::new()).is_err());
        }
    }

    #[test]
    fn recursively_imports_highest_numeric_version_and_recycles_duplicates() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        var(&source, "a/A.Asset.2.var", 300, "Custom/a.txt");
        let winner = var(&source, "b/A.Asset.10.var", 100, "Custom/b.txt");
        let bytes = fs::read(&winner).unwrap();
        var(
            &game,
            "AddonPackages/nested/A.Asset.1.var",
            400,
            "Custom/c.txt",
        );
        let unrelated = var(
            &game,
            "AddonPackages/B.Unrelated.1.var",
            100,
            "Custom/d.txt",
        );
        let ordinary = source.write("a/readme.txt", b"leave me");
        let p = plan(&source, &game);
        assert_eq!(p.preview.total_files, 2);
        assert_eq!(p.preview.move_count, 1);
        assert_eq!(p.preview.retire_count, 2);
        assert_eq!(p.preview.groups[0].package_id, "A.Asset.10");
        validate_plan(&p).unwrap();
        let db = Database::new(&data.0.join("test.db")).unwrap();
        execute_group(&db, &p, &p.preview.groups[0], 0).unwrap();
        assert!(!winner.exists());
        assert!(ordinary.exists() && unrelated.exists());
        assert_eq!(
            fs::read(game.0.join("AddonPackages/A.Asset.10.var")).unwrap(),
            bytes
        );
        db.with_conn(|conn| {
            let count: i64 =
                conn.query_row("SELECT count(*) FROM cleanup_trash", [], |r| r.get(0))?;
            assert_eq!(count, 2);
            let path: String = conn.query_row(
                "SELECT file_path FROM packages WHERE id='A.Asset.10'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(
                Path::new(&path),
                game.0.join("AddonPackages/A.Asset.10.var")
            );
            let deps: i64 = conn.query_row(
                "SELECT count(*) FROM dependencies WHERE package_id='A.Asset.10'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(deps, 1);
            let mut stmt = conn.prepare("SELECT trash_path FROM cleanup_trash")?;
            for path in stmt.query_map([], |r| r.get::<_, String>(0))? {
                assert!(Path::new(&path?).is_file());
            }
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn equal_version_replaces_older_installed_copy_and_updates_import_time_preserving_tags() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let incoming = var(&source, "nested/A.Asset.1.var", 200, "Custom/new.txt");
        let installed = var(&game, "AddonPackages/A.Asset.1.var", 100, "Custom/old.txt");
        let bytes = fs::read(&incoming).unwrap();
        let db = Database::new(&data.0.join("test.db")).unwrap();
        db.with_conn(|conn| {
            files::index_package(conn, &installed)?;
            conn.execute_batch(
                "UPDATE packages SET scan_time='2000-01-01T00:00:00Z';
                 UPDATE physical_packages SET scan_time='2000-01-01T00:00:00Z';",
            )?;
            conn.execute(
                "INSERT INTO package_tags (package_id,tag) VALUES ('A.Asset.1','favorite')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        let p = plan(&source, &game);
        let started = chrono::Utc::now();
        execute_group(&db, &p, &p.preview.groups[0], 0).unwrap();
        let finished = chrono::Utc::now();
        assert_eq!(fs::read(&installed).unwrap(), bytes);
        assert_eq!(
            files::fingerprint(&installed).unwrap().modified,
            "200000000000"
        );
        db.with_conn(|conn| {
            let (imported, physical): (String, String) = conn.query_row(
                "SELECT p.scan_time, pp.scan_time FROM packages p
                 JOIN physical_packages pp ON pp.file_path=p.file_path WHERE p.id='A.Asset.1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let time = chrono::DateTime::parse_from_rfc3339(&imported).unwrap();
            assert!(time >= started && time <= finished);
            assert_eq!(physical, imported);
            // A later maintenance reindex must retain the successful reimport time.
            files::index_package(conn, Path::new(&p.preview.groups[0].destination))?;
            assert_eq!(
                conn.query_row(
                    "SELECT scan_time FROM packages WHERE id='A.Asset.1'",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                imported
            );
            assert_eq!(
                conn.query_row("SELECT count(*) FROM package_tags", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            assert_eq!(
                conn.query_row("SELECT count(*) FROM physical_packages", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn installed_winner_stays_in_place_and_incoming_duplicates_are_recycled() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let incoming = var(&source, "A.Asset.1.var", 100, "Custom/one.txt");
        let installed = var(
            &game,
            "AddonPackages/Author/A.Asset.1.var",
            200,
            "Custom/two.txt",
        );
        let p = plan(&source, &game);
        assert_eq!(p.preview.move_count, 0);
        assert_eq!(Path::new(&p.preview.groups[0].destination), installed);
        let db = Database::new(&data.0.join("test.db")).unwrap();
        db.with_conn(|conn| {
            files::index_package(conn, Path::new(&p.preview.groups[0].source))?;
            conn.execute_batch(
                "UPDATE packages SET scan_time='2000-01-01T00:00:00Z';
                 UPDATE physical_packages SET scan_time='2000-01-01T00:00:00Z';",
            )?;
            Ok(())
        })
        .unwrap();
        execute_group(&db, &p, &p.preview.groups[0], 0).unwrap();
        assert!(!incoming.exists());
        assert!(installed.exists());
        db.with_conn(|conn| {
            let (imported, physical): (String, String) = conn.query_row(
                "SELECT p.scan_time, pp.scan_time FROM packages p
                 JOIN physical_packages pp ON pp.file_path=p.file_path WHERE p.id='A.Asset.1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(imported, "2000-01-01T00:00:00Z");
            assert_eq!(physical, imported);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn same_version_prefers_closest_time_and_installed_copy_on_exact_tie() {
        let source = TestDir::new();
        let game = TestDir::new();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        var(&source, "a/A.Asset.1.var", now - 5, "Custom/a.txt");
        var(&source, "future/A.Asset.1.var", now + 1000, "Custom/b.txt");
        let installed = var(
            &game,
            "AddonPackages/A.Asset.1.var",
            now - 5,
            "Custom/c.txt",
        );
        let p = plan(&source, &game);
        assert_eq!(Path::new(&p.preview.groups[0].source), installed);
        assert_eq!(p.preview.retire_count, 2);
    }

    #[test]
    fn all_rules_produce_expected_relative_folders() {
        let source = TestDir::new();
        let game = TestDir::new();
        var(&source, "A.Scene.1.var", 100, "Saves/scene/demo.json");
        var(&source, "B.Plugin.1.var", 100, "Custom/Scripts/demo.cs");
        for (mode, scene_folder, plugin_folder) in [
            (MigrationMode::Flatten, "", ""),
            (MigrationMode::ByCreator, "A", "B"),
            (MigrationMode::ByType, "场景", "插件"),
            (MigrationMode::ByScene, "A", "dependencies"),
            (
                MigrationMode::Custom,
                "Favorites/Scenes",
                "Favorites/Scenes",
            ),
        ] {
            let mut c = config(&source);
            c.mode = mode;
            let p = build_plan(
                &c,
                &game.0.join("AddonPackages"),
                game.0.join(".trash"),
                HashSet::new(),
            )
            .unwrap();
            assert_eq!(
                Path::new(&p.preview.groups[0].destination),
                game.0
                    .join("AddonPackages")
                    .join(scene_folder)
                    .join("A.Scene.1.var")
            );
            assert_eq!(
                Path::new(&p.preview.groups[1].destination),
                game.0
                    .join("AddonPackages")
                    .join(plugin_folder)
                    .join("B.Plugin.1.var")
            );
        }
    }

    #[test]
    fn stale_preview_rejects_new_target_files_and_changed_source() {
        let source = TestDir::new();
        let game = TestDir::new();
        var(&source, "A.Asset.1.var", 100, "Custom/a.txt");
        let p = plan(&source, &game);
        var(&game, "AddonPackages/A.Asset.2.var", 100, "Custom/a.txt");
        assert!(validate_plan(&p).is_err());
        let p = plan(&source, &game);
        source.write("A.Asset.1.var", b"changed");
        assert!(validate_plan(&p).is_err());
    }

    #[test]
    fn rollback_restores_all_files_when_index_update_fails() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let incoming = var(&source, "A.Asset.1.var", 200, "Custom/new.txt");
        let installed = var(&game, "AddonPackages/A.Asset.1.var", 100, "Custom/old.txt");
        let old = fs::read(&installed).unwrap();
        let new = fs::read(&incoming).unwrap();
        let p = plan(&source, &game);
        let db = Database::new(&data.0.join("test.db")).unwrap();
        db.with_conn(|conn| {
            conn.execute_batch("CREATE TRIGGER fail_import BEFORE INSERT ON packages BEGIN SELECT RAISE(ABORT, 'injected failure'); END;")?;
            Ok(())
        }).unwrap();
        assert!(execute_group(&db, &p, &p.preview.groups[0], 0).is_err());
        assert_eq!(fs::read(&installed).unwrap(), old);
        assert_eq!(fs::read(&incoming).unwrap(), new);
        db.with_conn(|conn| {
            assert_eq!(
                conn.query_row("SELECT count(*) FROM cleanup_trash", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn failed_import_time_update_rolls_back_files_and_index() {
        let source = TestDir::new();
        let game = TestDir::new();
        let data = TestDir::new();
        let incoming = var(&source, "A.Asset.1.var", 200, "Custom/new.txt");
        let installed = var(&game, "AddonPackages/A.Asset.1.var", 100, "Custom/old.txt");
        let old = fs::read(&installed).unwrap();
        let new = fs::read(&incoming).unwrap();
        let p = plan(&source, &game);
        let db = Database::new(&data.0.join("test.db")).unwrap();
        db.with_conn(|conn| {
            files::index_package(conn, &installed)?;
            conn.execute_batch(
                "UPDATE packages SET scan_time='2000-01-01T00:00:00Z';
                 UPDATE physical_packages SET scan_time='2000-01-01T00:00:00Z';
                 CREATE TRIGGER fail_import_time BEFORE UPDATE OF scan_time ON physical_packages
                 BEGIN SELECT RAISE(ABORT, 'injected timestamp failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
        let error = execute_group(&db, &p, &p.preview.groups[0], 0).unwrap_err();
        assert!(error.contains("injected timestamp failure"));
        assert_eq!(fs::read(&installed).unwrap(), old);
        assert_eq!(fs::read(&incoming).unwrap(), new);
        db.with_conn(|conn| {
            let (imported, physical): (String, String) = conn.query_row(
                "SELECT p.scan_time, pp.scan_time FROM packages p
                 JOIN physical_packages pp ON pp.file_path=p.file_path WHERE p.id='A.Asset.1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(imported, "2000-01-01T00:00:00Z");
            assert_eq!(physical, imported);
            assert_eq!(
                conn.query_row("SELECT count(*) FROM cleanup_trash", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn corrupt_winner_and_managed_mapping_preserve_whole_family() {
        let source = TestDir::new();
        let game = TestDir::new();
        source.write("A.Asset.2.var", b"corrupt");
        var(&game, "AddonPackages/A.Asset.1.var", 100, "Custom/a.txt");
        let p = plan(&source, &game);
        assert!(p.preview.groups.is_empty());
        assert_eq!(p.preview.skipped, 1);
        var(&source, "A.Asset.2.var", 200, "Custom/a.txt");
        let p = build_plan(
            &config(&source),
            &game.0.join("AddonPackages"),
            game.0.join(".trash"),
            HashSet::from([files::path_key(
                &game.0.join("AddonPackages/A.Asset.1.var").to_string_lossy(),
            )]),
        )
        .unwrap();
        assert!(p.preview.groups.is_empty());
        assert_eq!(p.preview.skipped, 1);
    }

    #[test]
    fn rejects_overlapping_roots_and_unsafe_custom_paths() {
        let source = TestDir::new();
        let game = TestDir::new();
        assert!(build_plan(
            &config(&source),
            &game.0.join("AddonPackages"),
            source.0.join(".trash"),
            HashSet::new()
        )
        .is_err());
        assert!(build_plan(
            &config(&source),
            &game.0.join("AddonPackages"),
            source.0.clone(),
            HashSet::new()
        )
        .is_err());
        assert!(build_plan(
            &config(&source),
            &source.0,
            source.0.join(".trash"),
            HashSet::new()
        )
        .is_err());
        assert!(build_plan(
            &config(&source),
            &source.0.join("nested"),
            source.0.join(".trash"),
            HashSet::new()
        )
        .is_err());
        for path in [
            "",
            "../escape",
            "/absolute",
            "C:\\absolute",
            "x/../y",
            ".trash",
            "a:stream",
            "CON",
            "NUL.txt",
            "a//b",
        ] {
            assert!(custom_folder(path).is_err(), "{}", path);
        }
        assert_eq!(
            custom_folder("收藏\\场景").unwrap(),
            PathBuf::from("收藏/场景")
        );
    }

    fn build_var_bytes(meta_json: &str, content_entry: &str) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            zip.start_file("meta.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(meta_json.as_bytes()).unwrap();
            zip.start_file(content_entry, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"{}").unwrap();
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            for (name, data) in entries {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn archive_and_disguised_nested_archive_ingest_vars_and_cleanup_temp_dir() {
        let source = TestDir::new();
        let game = TestDir::new();
        let cache = TestDir::new();

        // 游戏目录已有旧版本 v1
        let old_installed = var(&game, "AddonPackages/ArchAuthor.SceneX.1.var", 100, "Saves/scene/old.json");

        // 构造一个包含伪装为 .jpg 的嵌套 ZIP，内含新版 v3 与冗余旧版 v2
        let v3_bytes = build_var_bytes(r#"{"dependencies":{"D.Dep.1":{}}}"#, "Saves/scene/new.json");
        let v2_bytes = build_var_bytes(r#"{"dependencies":{}}"#, "Saves/scene/mid.json");
        let inner_zip = build_zip_bytes(&[
            ("nested/ArchAuthor.SceneX.3.var", &v3_bytes),
            ("nested/ArchAuthor.SceneX.2.var", &v2_bytes),
        ]);
        let outer_zip_bytes = build_zip_bytes(&[("cover_disguised.jpg", &inner_zip)]);
        let archive_path = source.write("bundle.zip", &outer_zip_bytes);

        let p = selected_plan(vec![archive_path.clone()], MigrationMode::Flatten, &game);
        assert_eq!(p.preview.extracted_archive_count, 1);
        assert_eq!(p.preview.nested_archive_count, 1);
        assert_eq!(p.preview.extracted_var_count, 2);
        assert_eq!(p.preview.groups.len(), 1);
        assert_eq!(p.preview.groups[0].package_id, "ArchAuthor.SceneX.3");
        // 仅游戏目录里的旧版 v1 进回收站；压缩包解出的 v2 跳过不污染回收站
        assert_eq!(p.preview.groups[0].retired.len(), 1);
        assert_eq!(
            files::path_key(&p.preview.groups[0].retired[0].path),
            files::path_key(&old_installed.to_string_lossy())
        );

        let staging_path = p._staging_dir.as_ref().unwrap().0.clone();
        assert!(staging_path.exists());

        let db = Database::new(&cache.0.join("test.db")).unwrap();
        validate_plan(&p).unwrap();
        execute_group(&db, &p, &p.preview.groups[0], 0).unwrap();

        // 原压缩包完整保留，新版已移入 AddonPackages，旧版移入回收站
        assert_eq!(fs::read(&archive_path).unwrap(), outer_zip_bytes);
        assert!(Path::new(&p.preview.groups[0].destination).exists());
        assert!(!old_installed.exists());

        // 计划释放（执行结束或取消）时临时目录彻底删除
        drop(p);
        assert!(!staging_path.exists());
    }

    #[test]
    fn archive_with_repairable_var_supports_metadata_repair_pipeline() {
        let source = TestDir::new();
        let game = TestDir::new();
        let cache = TestDir::new();

        // 伪装为 .png 的外层压缩包，内含一个 meta.json 有尾逗号语法错误的 .var
        let broken_var = build_var_bytes(
            r#"{"contentList":["Saves/scene/demo.json",],"dependencies":{"D.Lib.1":{},},}"#,
            "Saves/scene/demo.json",
        );
        let archive_bytes = build_zip_bytes(&[("FixAuthor.Pack.2.var", &broken_var)]);
        let disguised_path = source.write("download_pack.png", &archive_bytes);

        let mut cfg = config(&source);
        cfg.repair_metadata = true;
        let p = build_plan(
            &cfg,
            &game.0.join("AddonPackages"),
            game.0.join("VAMBoxLibrary/.trash"),
            HashSet::new(),
        )
        .unwrap();
        assert_eq!(p.preview.extracted_archive_count, 1);
        assert_eq!(p.preview.groups.len(), 1);
        assert!(p.preview.groups[0].repair.is_some());
        let staging_path = p._staging_dir.as_ref().unwrap().0.clone();

        let db = Database::new(&cache.0.join("test.db")).unwrap();
        validate_plan(&p).unwrap();
        execute_group(&db, &p, &p.preview.groups[0], 0).unwrap();

        let parsed = var_parser::parse_var_file(Path::new(&p.preview.groups[0].destination)).unwrap();
        assert!(parsed.meta.unwrap().dependencies.contains_key("D.Lib.1"));
        assert_eq!(fs::read(&disguised_path).unwrap(), archive_bytes);
        drop(p);
        assert!(!staging_path.exists());
    }

    #[test]
    fn malicious_archive_zip_slip_fails_cleanly_without_leaving_temp_files() {
        let source = TestDir::new();
        let game = TestDir::new();
        let bad_zip = build_zip_bytes(&[("../escape.var", b"evil")]);
        let bad_path = source.write("malicious.zip", &bad_zip);
        let err = build_plan(
            &IngestionConfig {
                source_dir: String::new(),
                source_files: Some(vec![bad_path.to_string_lossy().into_owned()]),
                mode: MigrationMode::Flatten,
                custom_folder: String::new(),
                locale: Some("zh-CN".into()),
                repair_metadata: false,
            },
            &game.0.join("AddonPackages"),
            game.0.join("VAMBoxLibrary/.trash"),
            HashSet::new(),
        )
        .err()
        .expect("zip slip archive must fail");
        assert!(err.contains("非法路径"));
    }
}
