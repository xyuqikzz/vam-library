use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use tauri::{AppHandle, Emitter, State};
use zip::write::{FileOptions, ZipWriter};

use crate::db::Database;
use crate::errors::AppError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharePreview {
    pub package_id: String,
    #[serde(default)]
    pub root_package_ids: Vec<String>,
    pub dependencies: Vec<ShareDependencyNode>,
    pub missing_dependencies: Vec<String>,
    pub total_size_bytes: u64,
    pub total_files: usize,
    pub excluded_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareDependencyNode {
    pub id: String,
    pub creator: String,
    pub name: String,
    pub version: i32,
    pub size_bytes: u64,
    pub file_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShareProgress {
    pub phase: String, // "zipping" | "done" | "error"
    pub current_file: String,
    pub processed_files: usize,
    pub total_files: usize,
    pub percentage: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportedMissingDependency {
    pub package_id: String,
    pub depends_on_id: String,
    pub required_version: String,
    pub dependent_package: String,
    pub status: String,
    pub installed_version: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDependencyGapReport {
    pub source_path: String,
    pub source_name: String,
    /// 取值：`"txt_manifest"` | `"json_scene"`
    pub source_kind: String,
    pub total_referenced: usize,
    pub satisfied_count: usize,
    pub missing_items: Vec<ImportedMissingDependency>,
}

fn parse_package_id(package_id: &str) -> (String, String, i32) {
    let trimmed = package_id
        .trim()
        .strip_suffix(".var")
        .or_else(|| package_id.trim().strip_suffix(".VAR"))
        .unwrap_or_else(|| package_id.trim());
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() < 2 {
        return (String::new(), trimmed.to_lowercase(), 0);
    }

    let last = parts.last().copied().unwrap_or_default();
    if let Ok(version) = last.parse::<i32>() {
        let creator = parts[0].to_lowercase();
        let name = parts[1..parts.len() - 1].join(".").to_lowercase();
        (creator, name, version)
    } else if last.eq_ignore_ascii_case("latest") {
        let creator = parts[0].to_lowercase();
        let name = parts[1..parts.len() - 1].join(".").to_lowercase();
        (creator, name, i32::MAX)
    } else {
        let creator = parts[0].to_lowercase();
        let name = parts[1..].join(".").to_lowercase();
        (creator, name, i32::MAX)
    }
}

fn load_exclude_list(path_str: &str) -> Result<HashMap<(String, String), i32>, String> {
    let path = Path::new(path_str);
    if !path.exists() {
        return Err(format!("排除列表文件不存在: {}", path_str));
    }

    let mut file = File::open(path).map_err(|e| format!("打开排除列表文件失败: {}", e))?;
    let mut contents = String::new();
    file.read_to_string(&mut contents)
        .map_err(|e| format!("读取排除列表文件失败: {}", e))?;

    let mut exclude_map = HashMap::new();

    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let (creator, name, version) = parse_package_id(trimmed);
        if creator.is_empty() && name.is_empty() {
            continue;
        }

        let key = (creator, name);
        let entry = exclude_map.entry(key).or_insert(version);
        if version > *entry {
            *entry = version;
        }
    }

    Ok(exclude_map)
}

/// 导出所有本地已安装包的 ID 列表为一个 TXT 文件
#[tauri::command]
pub async fn export_installed_packages(
    db: State<'_, Database>,
    target_path: String,
) -> Result<(), String> {
    db.with_conn(|conn| {
        let installed = load_installed_packages(conn).map_err(|e| e.to_string())?;

        let mut file = File::create(&target_path).map_err(|e| format!("创建文件失败: {}", e))?;

        for pkg in installed {
            writeln!(file, "{}", pkg.id).map_err(|e| format!("写入文件失败: {}", e))?;
        }

        Ok(())
    })
    .map_err(|e| e.to_string())
}

/// 合并计算单个或多个根包（以及指定标签下的全部资源包）的传递依赖闭包。
fn compute_share_preview_in_conn(
    conn: &rusqlite::Connection,
    requested_package_ids: &[String],
    requested_tags: &[String],
    exclude_map: Option<&HashMap<(String, String), i32>>,
) -> Result<SharePreview, AppError> {
    let installed_packages = load_installed_packages(conn)?;
    let dependency_pairs = load_dependency_pairs(conn)?;

    let mut seed_inputs: Vec<String> = requested_package_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if !requested_tags.is_empty() {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT package_id FROM package_tags WHERE tag = ?1 ORDER BY package_id",
        )?;
        for tag in requested_tags {
            let trimmed = tag.trim();
            if trimmed.is_empty() {
                continue;
            }
            let tagged_ids = stmt
                .query_map([trimmed], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            seed_inputs.extend(tagged_ids);
        }
    }

    let mut root_package_ids: Vec<String> = Vec::new();
    let mut selected: HashSet<String> = HashSet::new();
    let mut missing: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();

    for seed in seed_inputs {
        if let Some(resolved_root) = resolve_installed_dependency_id(&seed, &installed_packages) {
            if selected.insert(resolved_root.clone()) {
                root_package_ids.push(resolved_root.clone());
                queue.push_back(resolved_root);
            }
        } else {
            missing.insert(seed);
        }
    }
    root_package_ids.sort();

    while let Some(current) = queue.pop_front() {
        for (_, dep_id) in dependency_pairs
            .iter()
            .filter(|(source, _)| source.eq_ignore_ascii_case(&current))
        {
            let Some(resolved_dep_id) =
                resolve_installed_dependency_id(dep_id, &installed_packages)
            else {
                missing.insert(dep_id.clone());
                continue;
            };

            if selected.insert(resolved_dep_id.clone()) {
                queue.push_back(resolved_dep_id);
            }
        }
    }

    let mut excluded_count = 0;
    let mut dependencies: Vec<ShareDependencyNode> = Vec::new();

    for pkg in installed_packages {
        if !selected.contains(&pkg.id) {
            continue;
        }
        if let Some(map) = exclude_map {
            let (creator, name, version) = parse_package_id(&pkg.id);
            if map
                .get(&(creator, name))
                .is_some_and(|&excluded| version <= excluded)
            {
                excluded_count += 1;
                continue;
            }
        }
        dependencies.push(pkg);
    }
    dependencies.sort_by(|a, b| a.id.cmp(&b.id));

    let total_size_bytes = dependencies.iter().map(|pkg| pkg.size_bytes).sum();
    let total_files = dependencies.len();
    let mut missing_dependencies: Vec<String> = missing.into_iter().collect();
    missing_dependencies.sort();

    let display_package_id = if root_package_ids.len() == 1 {
        root_package_ids[0].clone()
    } else if !requested_tags.is_empty() && requested_package_ids.is_empty() {
        requested_tags.join(", ")
    } else {
        requested_package_ids
            .first()
            .cloned()
            .unwrap_or_default()
    };

    Ok(SharePreview {
        package_id: display_package_id,
        root_package_ids,
        dependencies,
        missing_dependencies,
        total_size_bytes,
        total_files,
        excluded_count,
    })
}

/// 递归计算单个资源包的一键分享预览，按本地已安装版本解析依赖。
#[tauri::command]
pub async fn get_share_preview(
    db: State<'_, Database>,
    package_id: String,
    exclude_list_path: Option<String>,
) -> Result<SharePreview, String> {
    let exclude_map = parse_optional_exclude_list(exclude_list_path.as_deref())?;
    db.with_conn(|conn| {
        compute_share_preview_in_conn(conn, &[package_id], &[], exclude_map.as_ref())
    })
    .map_err(|e| e.to_string())
}

/// 批量计算多个资源包或指定标签下全部资源包的合并依赖闭包分享预览。
#[tauri::command]
pub async fn get_batch_share_preview(
    db: State<'_, Database>,
    package_ids: Option<Vec<String>>,
    tags: Option<Vec<String>>,
    exclude_list_path: Option<String>,
) -> Result<SharePreview, String> {
    let exclude_map = parse_optional_exclude_list(exclude_list_path.as_deref())?;
    let ids = package_ids.unwrap_or_default();
    let tag_list = tags.unwrap_or_default();
    if ids.is_empty() && tag_list.is_empty() {
        return Err("请至少选择一个资源包或标签后再预览分享".into());
    }
    db.with_conn(|conn| compute_share_preview_in_conn(conn, &ids, &tag_list, exclude_map.as_ref()))
        .map_err(|e| e.to_string())
}

fn parse_optional_exclude_list(
    exclude_list_path: Option<&str>,
) -> Result<Option<HashMap<(String, String), i32>>, String> {
    match exclude_list_path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(path) => Ok(Some(load_exclude_list(path)?)),
        None => Ok(None),
    }
}

fn load_installed_packages(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<ShareDependencyNode>> {
    let mut stmt =
        conn.prepare("SELECT id, creator, name, version, size_bytes, file_path FROM packages")?;
    let packages = stmt
        .query_map([], |row| {
            Ok(ShareDependencyNode {
                id: row.get(0)?,
                creator: row.get(1)?,
                name: row.get(2)?,
                version: row.get(3)?,
                size_bytes: row.get::<_, i64>(4)? as u64,
                file_path: row.get(5)?,
            })
        })?
        .collect();
    packages
}

fn load_dependency_pairs(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare("SELECT package_id, depends_on_id FROM dependencies")?;
    let pairs = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect();
    pairs
}

fn resolve_installed_dependency_id(
    depends_on_id: &str,
    installed_packages: &[ShareDependencyNode],
) -> Option<String> {
    if let Some(pkg) = installed_packages
        .iter()
        .find(|pkg| pkg.id.eq_ignore_ascii_case(depends_on_id))
    {
        return Some(pkg.id.clone());
    }

    let (creator, name, required_version) =
        crate::services::dependencies::parse_dependency_parts(depends_on_id)?;
    installed_packages
        .iter()
        .filter(|pkg| {
            pkg.creator.eq_ignore_ascii_case(&creator)
                && pkg.name.eq_ignore_ascii_case(&name)
                && required_version.map_or(true, |required| pkg.version >= required)
        })
        .max_by_key(|pkg| pkg.version)
        .map(|pkg| pkg.id.clone())
}

/// 后台线程执行 ZIP 打包，同时附带 `vam_share_manifest.txt` 方便接收方反向核对缺口。
fn do_export_zip(
    app: AppHandle,
    preview: SharePreview,
    target_zip_path: String,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use std::fs;

    let target_path = Path::new(&target_zip_path);
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let file = File::create(target_path)?;
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::<()>::default().compression_method(zip::CompressionMethod::Stored);

    let total_files = preview.dependencies.len();
    let mut written_entry_names = HashSet::new();

    for (idx, dep) in preview.dependencies.iter().enumerate() {
        let src_path = Path::new(&dep.file_path);
        if !src_path.exists() {
            return Err(format!("文件不存在: {:?}", src_path).into());
        }

        let filename = src_path
            .file_name()
            .and_then(|f| f.to_str())
            .ok_or_else(|| format!("无效文件名: {:?}", src_path))?;

        let progress_percentage = if total_files > 0 {
            (idx as f64 / total_files as f64) * 100.0
        } else {
            100.0
        };
        let _ = app.emit(
            "share-progress",
            ShareProgress {
                phase: "zipping".to_string(),
                current_file: filename.to_string(),
                processed_files: idx,
                total_files,
                percentage: progress_percentage,
            },
        );

        let zip_entry_name = format!("AddonPackages/{}", filename);
        if !written_entry_names.insert(zip_entry_name.to_lowercase()) {
            continue;
        }
        zip.start_file(zip_entry_name, options)?;

        let mut f = File::open(src_path)?;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let bytes_read = f.read(&mut buffer)?;
            if bytes_read == 0 {
                break;
            }
            zip.write_all(&buffer[..bytes_read])?;
        }
    }

    // 附带可读清单，方便对方通过「依赖补全 → 导入清单」核对或补全缺失项。
    if !preview.dependencies.is_empty() || !preview.missing_dependencies.is_empty() {
        zip.start_file("vam_share_manifest.txt", options)?;
        writeln!(zip, "# VAM Library Share Manifest")?;
        for dep in &preview.dependencies {
            writeln!(zip, "{}", dep.id)?;
        }
        for missing in &preview.missing_dependencies {
            writeln!(zip, "{}", missing)?;
        }
    }

    zip.finish()?;

    let _ = app.emit(
        "share-progress",
        ShareProgress {
            phase: "done".to_string(),
            current_file: "".to_string(),
            processed_files: total_files,
            total_files,
            percentage: 100.0,
        },
    );

    Ok(())
}

/// 导出单个资源包及其依赖闭包为 ZIP。
#[tauri::command]
pub async fn export_share_zip(
    app: AppHandle,
    db: State<'_, Database>,
    package_id: String,
    target_zip_path: String,
    exclude_list_path: Option<String>,
) -> Result<(), String> {
    let preview = get_share_preview(db, package_id, exclude_list_path).await?;
    spawn_zip_export(app, preview, target_zip_path);
    Ok(())
}

/// 批量导出多个资源包或指定标签下全部资源包的合并依赖闭包为 ZIP。
#[tauri::command]
pub async fn export_batch_share_zip(
    app: AppHandle,
    db: State<'_, Database>,
    package_ids: Option<Vec<String>>,
    tags: Option<Vec<String>>,
    target_zip_path: String,
    exclude_list_path: Option<String>,
) -> Result<(), String> {
    let preview = get_batch_share_preview(db, package_ids, tags, exclude_list_path).await?;
    spawn_zip_export(app, preview, target_zip_path);
    Ok(())
}

fn spawn_zip_export(app: AppHandle, preview: SharePreview, target_zip_path: String) {
    tokio::spawn(async move {
        let result = do_export_zip(app.clone(), preview, target_zip_path);
        if let Err(e) = result {
            let _ = app.emit(
                "share-progress",
                ShareProgress {
                    phase: "error".to_string(),
                    current_file: e.to_string(),
                    processed_files: 0,
                    total_files: 0,
                    percentage: 0.0,
                },
            );
        }
    });
}

/// 从外部 `.txt` 包清单中提取引用的包标识符集合。
fn extract_refs_from_txt_manifest(content: &str) -> Vec<String> {
    let cleaned = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut results = Vec::new();
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        // 允许行内带有目录路径（例如 AddonPackages/Author.Pack.1.var）或冒号路径（Author.Pack.1:/Saves/...）
        let before_colon = trimmed.split(":/").next().unwrap_or(trimmed).trim();
        let file_name = before_colon
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(before_colon)
            .trim();
        let normalized = file_name
            .strip_suffix(".var")
            .or_else(|| file_name.strip_suffix(".VAR"))
            .unwrap_or(file_name)
            .trim();
        if crate::services::dependencies::parse_dependency_parts(normalized).is_some() {
            results.push(normalized.to_string());
        }
    }
    results
}

/// 从本地 VaM `.json` 场景/预设文件中提取引用的 VAR 包标识符（如 `Creator.Package.1:/...` 与 `latest:/...`）。
fn extract_refs_from_json_scene(content: &str) -> Vec<String> {
    let cleaned = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut results = Vec::new();

    // 1. 扫描所有形如 `Creator.Name.12:/` 或 `Creator.Name.latest:/` 的资源路径引用
    if let Ok(re) = Regex::new(r#"([A-Za-z0-9_\-\s]+\.[A-Za-z0-9_\-\.\s]+\.(?:\d+|latest)):/"#) {
        for cap in re.captures_iter(cleaned) {
            if let Some(m) = cap.get(1) {
                let candidate = m.as_str().trim();
                if !candidate.eq_ignore_ascii_case("SELF")
                    && crate::services::dependencies::parse_dependency_parts(candidate).is_some()
                {
                    results.push(candidate.to_string());
                }
            }
        }
    }

    // 2. 如果 JSON 中带有 `dependencies` 对象（如 meta.json 或导出清单），一并提取其键名
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(cleaned) {
        fn collect_dep_keys(node: &serde_json::Value, out: &mut Vec<String>) {
            if let Some(deps) = node.get("dependencies").and_then(|d| d.as_object()) {
                for (k, v) in deps {
                    if crate::services::dependencies::parse_dependency_parts(k).is_some() {
                        out.push(k.clone());
                    }
                    collect_dep_keys(v, out);
                }
            }
        }
        collect_dep_keys(&val, &mut results);
    }

    results
}

/// 比对外部引用的包列表与本地已安装索引，生成缺失/版本过低缺口报告。
fn analyze_external_refs_in_conn(
    conn: &rusqlite::Connection,
    source_path: &str,
    source_kind: &str,
    raw_refs: Vec<String>,
) -> Result<ExternalDependencyGapReport, AppError> {
    let installed = load_installed_packages(conn)?;
    let source_name = Path::new(source_path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| source_path.to_string());

    // 聚合重复引用：同一 creator.name 取最高数字需求版本（若有固定数字版本），否则保留 latest。
    struct AggregatedRef {
        creator: String,
        name: String,
        required_version: Option<i32>,
    }
    let mut grouped: HashMap<(String, String), AggregatedRef> = HashMap::new();
    for raw in raw_refs {
        let Some((creator, name, req_ver)) =
            crate::services::dependencies::parse_dependency_parts(&raw)
        else {
            continue;
        };
        let key = (creator.to_lowercase(), name.to_lowercase());
        grouped
            .entry(key)
            .and_modify(|existing| match (existing.required_version, req_ver) {
                (Some(cur), Some(next)) if next > cur => existing.required_version = Some(next),
                (None, Some(next)) => existing.required_version = Some(next),
                _ => {}
            })
            .or_insert(AggregatedRef {
                creator,
                name,
                required_version: req_ver,
            });
    }

    let mut installed_max: HashMap<(String, String), i32> = HashMap::new();
    for pkg in installed {
        let key = (pkg.creator.to_lowercase(), pkg.name.to_lowercase());
        installed_max
            .entry(key)
            .and_modify(|v| {
                if pkg.version > *v {
                    *v = pkg.version;
                }
            })
            .or_insert(pkg.version);
    }

    let total_referenced = grouped.len();
    let mut satisfied_count = 0usize;
    let mut missing_items = Vec::new();

    for ((c_key, n_key), req) in grouped {
        let req_str = req
            .required_version
            .map(|v| v.to_string())
            .unwrap_or_else(|| "latest".to_string());
        let depends_on_id = format!("{}.{}.{}", req.creator, req.name, req_str);

        match installed_max.get(&(c_key, n_key)).copied() {
            Some(inst_ver) => {
                if req.required_version.is_none_or(|need| inst_ver >= need) {
                    satisfied_count += 1;
                } else {
                    missing_items.push(ImportedMissingDependency {
                        package_id: source_name.clone(),
                        depends_on_id,
                        required_version: req_str,
                        dependent_package: source_name.clone(),
                        status: "lower_version".into(),
                        installed_version: Some(inst_ver),
                    });
                }
            }
            None => {
                missing_items.push(ImportedMissingDependency {
                    package_id: source_name.clone(),
                    depends_on_id,
                    required_version: req_str,
                    dependent_package: source_name.clone(),
                    status: "missing".into(),
                    installed_version: None,
                });
            }
        }
    }

    missing_items.sort_by(|a, b| {
        a.depends_on_id
            .to_lowercase()
            .cmp(&b.depends_on_id.to_lowercase())
    });

    Ok(ExternalDependencyGapReport {
        source_path: source_path.to_string(),
        source_name,
        source_kind: source_kind.to_string(),
        total_referenced,
        satisfied_count,
        missing_items,
    })
}

/// 解析外部包清单（`.txt`）或本地 `.json` 场景文件，并与当前实例索引比对缺口。
#[tauri::command]
pub async fn analyze_external_dependency_source(
    db: State<'_, Database>,
    file_path: String,
) -> Result<ExternalDependencyGapReport, String> {
    let path = Path::new(&file_path);
    if !path.is_file() {
        return Err(format!("所选文件不存在或无法读取: {}", file_path));
    }
    let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件信息: {}", e))?;
    if meta.len() > 64 * 1024 * 1024 {
        return Err("文件超过 64 MB，已拒绝解析".into());
    }
    let content = std::fs::read_to_string(path).map_err(|e| format!("读取文件内容失败: {}", e))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let (source_kind, refs) = if ext == "json" || ext == "vap" || ext == "vaj" {
        ("json_scene", extract_refs_from_json_scene(&content))
    } else {
        ("txt_manifest", extract_refs_from_txt_manifest(&content))
    };

    db.with_conn(|conn| analyze_external_refs_in_conn(conn, &file_path, source_kind, refs))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_share_conn() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::schema::create_tables(&conn).unwrap();
        conn.execute(
            "INSERT INTO packages (id, creator, name, version, file_path, size_bytes, scan_time)
             VALUES ('Author.SceneA.1', 'Author', 'SceneA', 1, 'a.var', 100, '2026-01-01T00:00:00Z'),
                    ('Author.SceneB.1', 'Author', 'SceneB', 1, 'b.var', 200, '2026-01-01T00:00:00Z'),
                    ('Shared.Tex.2', 'Shared', 'Tex', 2, 'tex.var', 50, '2026-01-01T00:00:00Z'),
                    ('OnlyA.Hair.1', 'OnlyA', 'Hair', 1, 'hair.var', 30, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dependencies (package_id, depends_on_id, required_version)
             VALUES ('Author.SceneA.1', 'Shared.Tex.latest', 'latest'),
                    ('Author.SceneA.1', 'OnlyA.Hair.1', '1'),
                    ('Author.SceneB.1', 'Shared.Tex.2', '2'),
                    ('Author.SceneB.1', 'Missing.Plugin.3', '3')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO package_tags (package_id, tag)
             VALUES ('Author.SceneA.1', '合集'),
                    ('Author.SceneB.1', '合集')",
            [],
        )
        .unwrap();
        conn
    }

    #[test]
    fn dependency_selection_retains_share_metadata_and_version_rules() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE packages (id TEXT, creator TEXT, name TEXT, version INTEGER, size_bytes INTEGER, file_path TEXT);
            INSERT INTO packages VALUES ('Author.Sub.Package.1', 'Author', 'Sub.Package', 1, 123, 'one.var');
            INSERT INTO packages VALUES ('Author.Sub.Package.10', 'Author', 'Sub.Package', 10, 456, 'ten.var');").unwrap();
        let packages = load_installed_packages(&conn).unwrap();
        for (id, expected) in [
            ("author.sub.package.1", Some("Author.Sub.Package.1")),
            ("Author.Sub.Package.2", Some("Author.Sub.Package.10")),
            ("Author.Sub.Package.latest", Some("Author.Sub.Package.10")),
            ("Author.Sub.Package.11", None),
            ("Missing.Package.latest", None),
        ] {
            assert_eq!(
                resolve_installed_dependency_id(id, &packages).as_deref(),
                expected,
                "{id}"
            );
        }
        let serialized = serde_json::to_value(&packages[0]).unwrap();
        assert_eq!(
            serialized,
            serde_json::json!({
                "id": "Author.Sub.Package.1", "creator": "Author", "name": "Sub.Package",
                "version": 1, "size_bytes": 123, "file_path": "one.var",
            })
        );
    }

    #[test]
    fn batch_and_tag_share_merges_dependency_closure_and_applies_excludes() {
        let conn = setup_share_conn();
        let mut excludes = HashMap::new();
        excludes.insert(("onlya".to_string(), "hair".to_string()), 1);

        let preview =
            compute_share_preview_in_conn(&conn, &[], &["合集".to_string()], Some(&excludes))
                .unwrap();

        assert_eq!(
            preview.root_package_ids,
            vec!["Author.SceneA.1".to_string(), "Author.SceneB.1".to_string()]
        );
        let included: Vec<&str> = preview.dependencies.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(included, vec!["Author.SceneA.1", "Author.SceneB.1", "Shared.Tex.2"]);
        assert_eq!(preview.excluded_count, 1);
        assert_eq!(preview.total_size_bytes, 350);
        assert_eq!(preview.missing_dependencies, vec!["Missing.Plugin.3".to_string()]);
    }

    #[test]
    fn parses_txt_manifest_and_json_scene_and_computes_local_gaps() {
        let conn = setup_share_conn();

        // 1. TXT 清单：包含注释、.var 后缀、路径前缀与版本高低混合
        let txt = "\u{feff}# 分享清单\nAddonPackages/Shared.Tex.2.var\nShared.Tex.5\nUnknown.Asset.latest\nAuthor.SceneA.1\n";
        let txt_refs = extract_refs_from_txt_manifest(txt);
        let txt_report = analyze_external_refs_in_conn(&conn, "C:/list.txt", "txt_manifest", txt_refs).unwrap();
        assert_eq!(txt_report.total_referenced, 3);
        assert_eq!(txt_report.satisfied_count, 1); // Author.SceneA.1 已满足
        assert_eq!(txt_report.missing_items.len(), 2);
        assert_eq!(txt_report.missing_items[0].depends_on_id, "Shared.Tex.5");
        assert_eq!(txt_report.missing_items[0].status, "lower_version");
        assert_eq!(txt_report.missing_items[0].installed_version, Some(2));
        assert_eq!(txt_report.missing_items[1].depends_on_id, "Unknown.Asset.latest");
        assert_eq!(txt_report.missing_items[1].status, "missing");

        // 2. 本地 JSON 场景：包含包内路径引用与 SELF 引用
        let json_scene = r#"{
            "atoms": [
                { "url": "SELF:/Custom/Assets/local.assetbundle" },
                { "url": "Shared.Tex.2:/Custom/Textures/skin.png" },
                { "url": "CreatorX.Dress.4:/Custom/Clothing/a.vam" },
                { "url": "CreatorY.Morph.latest:/Custom/Morphs/b.vmi" }
            ]
        }"#;
        let json_refs = extract_refs_from_json_scene(json_scene);
        let json_report = analyze_external_refs_in_conn(&conn, "C:/Saves/scene/My.json", "json_scene", json_refs).unwrap();
        assert_eq!(json_report.total_referenced, 3);
        assert_eq!(json_report.satisfied_count, 1); // Shared.Tex.2 已满足
        assert_eq!(json_report.missing_items.len(), 2);
        assert_eq!(json_report.missing_items[0].depends_on_id, "CreatorX.Dress.4");
        assert_eq!(json_report.missing_items[1].depends_on_id, "CreatorY.Morph.latest");
    }
}
