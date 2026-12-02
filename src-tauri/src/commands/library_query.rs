use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::types::Value as SqlValue;
use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::db::Database;
use crate::errors::AppError;
use crate::models::resource::normalize_resource_types;
use crate::models::var_package::VarPackageSummary;
use crate::services::package_identity;

const KNOWN_STAT_TYPES: [&str; 10] = [
    "scene",
    "plugin",
    "asset",
    "appearance",
    "clothing",
    "hair",
    "morph",
    "texture",
    "sound",
    "other",
];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagePageQuery {
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub resource_type: Option<String>,
    #[serde(default)]
    pub folder_prefix: Option<String>,
    #[serde(default)]
    pub vam_root: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub min_size_bytes: Option<u64>,
    #[serde(default)]
    pub max_size_bytes: Option<u64>,
    #[serde(default)]
    pub missing_deps_only: bool,
    #[serde(default)]
    pub issues_only: bool,
    #[serde(default)]
    pub package_ids_filter: Option<Vec<String>>,
    #[serde(default)]
    pub sort_by: Option<String>,
    #[serde(default = "default_page")]
    pub page: usize,
    #[serde(default = "default_page_size")]
    pub page_size: usize,
}

fn default_page() -> usize {
    1
}

fn default_page_size() -> usize {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagePageResult {
    pub items: Vec<VarPackageSummary>,
    pub total: usize,
    pub page: usize,
    pub page_size: usize,
    pub total_library_count: usize,
    pub total_size_bytes: u64,
    pub disabled_count: usize,
    pub type_counts: HashMap<String, usize>,
    pub tag_counts: HashMap<String, usize>,
    pub used_fts: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryStatRow {
    pub name: String,
    pub count: usize,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryStatRow {
    pub resource_type: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatorStatRow {
    pub creator: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SizeBucketRow {
    pub label: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryHealthStats {
    pub file_name_issues: usize,
    pub unknown_type_count: usize,
    pub empty_content_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStatistics {
    pub total_packages: usize,
    pub total_size_bytes: u64,
    pub average_size_bytes: f64,
    pub disabled_packages: usize,
    pub directory_rows: Vec<DirectoryStatRow>,
    pub category_rows: Vec<CategoryStatRow>,
    pub health: LibraryHealthStats,
    pub top_creators: Vec<CreatorStatRow>,
    pub size_distribution: Vec<SizeBucketRow>,
}

/// 将用户输入的自由文本安全转换为 SQLite FTS5 前缀匹配表达式，防止语法注入。
pub(crate) fn build_fts5_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| {
            c.is_whitespace() || matches!(c, '.' | '/' | '\\' | ':' | ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'' | '*' | '+' | '-')
        })
        .map(str::trim)
        .filter(|tok| !tok.is_empty())
        .map(|tok| format!("\"{}\"*", tok.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn contains_non_ascii(text: &str) -> bool {
    text.chars().any(|c| !c.is_ascii())
}

fn normalize_slashes(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_string()
}

fn load_tags_for_ids(
    conn: &Connection,
    ids: &[String],
) -> Result<HashMap<String, Vec<String>>, AppError> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    if ids.is_empty() {
        return Ok(map);
    }
    for chunk in ids.chunks(400) {
        let placeholders = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT package_id, tag FROM package_tags WHERE package_id IN ({placeholders}) ORDER BY tag COLLATE NOCASE ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(chunk.iter().map(|s| s.as_str())),
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;
        for row in rows {
            let (pkg_id, tag) = row?;
            map.entry(pkg_id).or_default().push(tag);
        }
    }
    Ok(map)
}

fn query_library_facets(
    conn: &Connection,
) -> Result<(usize, u64, usize, HashMap<String, usize>, HashMap<String, usize>), AppError> {
    let (total_library_count, total_size_bytes, disabled_count): (i64, i64, i64) =
        conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0), COALESCE(SUM(CASE WHEN COALESCE(enabled, 1) = 0 THEN 1 ELSE 0 END), 0) FROM packages",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;

    let mut type_counts: HashMap<String, usize> = HashMap::new();
    type_counts.insert("all".to_string(), total_library_count.max(0) as usize);
    let mut stmt_types = conn.prepare("SELECT resource_types FROM packages")?;
    let type_rows = stmt_types.query_map([], |row| row.get::<_, String>(0))?;
    for row in type_rows {
        let json_str = row?;
        let parsed: Vec<String> = serde_json::from_str(&json_str).unwrap_or_default();
        let normalized = normalize_resource_types(parsed);
        let unique: HashSet<String> = normalized.into_iter().collect();
        for rt in unique {
            *type_counts.entry(rt).or_insert(0) += 1;
        }
    }

    let mut tag_counts: HashMap<String, usize> = HashMap::new();
    let mut stmt_tags = conn.prepare(
        "SELECT tag, COUNT(*) FROM package_tags GROUP BY tag ORDER BY tag COLLATE NOCASE ASC",
    )?;
    let tag_rows = stmt_tags.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in tag_rows {
        let (tag, cnt) = row?;
        tag_counts.insert(tag, cnt.max(0) as usize);
    }

    Ok((
        total_library_count.max(0) as usize,
        total_size_bytes.max(0) as u64,
        disabled_count.max(0) as usize,
        type_counts,
        tag_counts,
    ))
}

fn query_packages_page_in_conn(
    conn: &Connection,
    query: &PackagePageQuery,
    missing_pkg_ids: Option<&HashSet<String>>,
    problem_pkg_ids: Option<&HashSet<String>>,
) -> Result<PackagePageResult, AppError> {
    let page = query.page.max(1);
    let page_size = query.page_size.clamp(1, 500);
    let offset = (page - 1).saturating_mul(page_size);

    let (total_library_count, total_size_bytes, disabled_count, type_counts, tag_counts) =
        query_library_facets(conn)?;

    let mut conditions: Vec<String> = Vec::new();
    let mut params: Vec<SqlValue> = Vec::new();
    let mut used_fts = false;

    // 1. 全文检索（FTS5）：纯 ASCII 走纯倒排索引；含非 ASCII（如中文子串）叠加 FTS5 + 子串匹配避免漏查
    if let Some(raw_search) = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(fts_expr) = build_fts5_query(raw_search) {
            used_fts = true;
            if contains_non_ascii(raw_search) {
                let like_pattern = format!("%{}%", raw_search.to_lowercase());
                let p_fts = params.len() + 1;
                params.push(SqlValue::Text(fts_expr));
                let p_like = params.len() + 1;
                params.push(SqlValue::Text(like_pattern));
                conditions.push(format!(
                    "(p.id IN (SELECT package_id FROM packages_fts WHERE packages_fts MATCH ?{p_fts})
                      OR lower(p.id) LIKE ?{p_like}
                      OR lower(p.name) LIKE ?{p_like}
                      OR lower(p.creator) LIKE ?{p_like}
                      OR lower(COALESCE(p.description, '')) LIKE ?{p_like}
                      OR EXISTS (SELECT 1 FROM package_tags pt WHERE pt.package_id = p.id AND lower(pt.tag) LIKE ?{p_like})
                      OR EXISTS (SELECT 1 FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('scene','appearance','clothing','hair','morph','plugin') AND lower(c.file_path) LIKE ?{p_like}))"
                ));
            } else {
                let p_fts = params.len() + 1;
                params.push(SqlValue::Text(fts_expr));
                conditions.push(format!(
                    "p.id IN (SELECT package_id FROM packages_fts WHERE packages_fts MATCH ?{p_fts})"
                ));
            }
        }
    }

    // 2. 资源类型筛选
    if let Some(rt) = query
        .resource_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
    {
        let p_idx = params.len() + 1;
        params.push(SqlValue::Text(format!("%\"{}\"%", rt.to_lowercase())));
        conditions.push(format!("lower(p.resource_types) LIKE ?{p_idx}"));
    }

    // 3. 目录前缀筛选
    if let Some(folder) = query
        .folder_prefix
        .as_deref()
        .map(|s| normalize_slashes(s.trim()))
        .filter(|s| !s.is_empty())
    {
        let folder_lower = folder.trim_matches('/').to_lowercase();
        if let Some(root) = query
            .vam_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let norm_root = normalize_slashes(root).to_lowercase();
            let prefix_addon = format!("{norm_root}/addonpackages/{folder_lower}/%");
            let prefix_lib = format!("{norm_root}/vamboxlibrary/addonpackages/{folder_lower}/%");
            let p1 = params.len() + 1;
            params.push(SqlValue::Text(prefix_addon));
            let p2 = params.len() + 1;
            params.push(SqlValue::Text(prefix_lib));
            conditions.push(format!(
                "(lower(replace(p.file_path, '\\', '/')) LIKE ?{p1} OR lower(replace(p.file_path, '\\', '/')) LIKE ?{p2})"
            ));
        } else {
            let p1 = params.len() + 1;
            params.push(SqlValue::Text(format!("%/addonpackages/{folder_lower}/%")));
            conditions.push(format!("lower(replace(p.file_path, '\\', '/')) LIKE ?{p1}"));
        }
    }

    // 4. 标签筛选
    if let Some(tag) = query.tag.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let p_idx = params.len() + 1;
        params.push(SqlValue::Text(tag.to_string()));
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM package_tags pt WHERE pt.package_id = p.id AND pt.tag = ?{p_idx})"
        ));
    }

    // 5. 启用/禁用状态筛选
    if let Some(enabled) = query.enabled {
        if enabled {
            conditions.push("COALESCE(p.enabled, 1) != 0".to_string());
        } else {
            conditions.push("COALESCE(p.enabled, 1) = 0".to_string());
        }
    }

    // 6. 体积区间筛选
    if let Some(min_bytes) = query.min_size_bytes {
        let p_idx = params.len() + 1;
        params.push(SqlValue::Integer(min_bytes as i64));
        conditions.push(format!("p.size_bytes >= ?{p_idx}"));
    }
    if let Some(max_bytes) = query.max_size_bytes {
        let p_idx = params.len() + 1;
        params.push(SqlValue::Integer(max_bytes as i64));
        conditions.push(format!("p.size_bytes <= ?{p_idx}"));
    }

    // 7. 缺失依赖 / 问题包 / 收藏限定 ID 集合的交集计算
    let mut restricted_ids: Option<HashSet<String>> = None;
    if query.missing_deps_only {
        restricted_ids = Some(missing_pkg_ids.cloned().unwrap_or_default());
    }
    if query.issues_only {
        let set = problem_pkg_ids.cloned().unwrap_or_default();
        restricted_ids = Some(match restricted_ids {
            Some(cur) => cur.intersection(&set).cloned().collect(),
            None => set,
        });
    }
    if let Some(filter_ids) = &query.package_ids_filter {
        let set: HashSet<String> = filter_ids.iter().cloned().collect();
        restricted_ids = Some(match restricted_ids {
            Some(cur) => cur.intersection(&set).cloned().collect(),
            None => set,
        });
    }

    if let Some(ids_set) = restricted_ids {
        if ids_set.is_empty() {
            return Ok(PackagePageResult {
                items: Vec::new(),
                total: 0,
                page,
                page_size,
                total_library_count,
                total_size_bytes,
                disabled_count,
                type_counts,
                tag_counts,
                used_fts,
            });
        }
        let mut sorted_ids: Vec<String> = ids_set.into_iter().collect();
        sorted_ids.sort();
        // 避免超长 SQLite 变量数限制（单查询上限 999，保留余量至 800）
        if sorted_ids.len() <= 800 {
            let mut ph = Vec::with_capacity(sorted_ids.len());
            for id in sorted_ids {
                let idx = params.len() + 1;
                params.push(SqlValue::Text(id));
                ph.push(format!("?{idx}"));
            }
            conditions.push(format!("p.id IN ({})", ph.join(",")));
        } else {
            // 超过 800 个 ID 时，借助只读连接的 json_each 解析 JSON 数组（单参数不触碰 SQLITE_MAX_VARIABLE_NUMBER）
            let json_ids = serde_json::to_string(&sorted_ids)?;
            let idx = params.len() + 1;
            params.push(SqlValue::Text(json_ids));
            conditions.push(format!(
                "p.id IN (SELECT value FROM json_each(?{idx}))"
            ));
        }
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };

    let order_by = match query.sort_by.as_deref().unwrap_or("imported") {
        "size" => "ORDER BY p.size_bytes DESC, lower(p.creator) ASC, lower(p.name) ASC, p.version DESC",
        "creator" => "ORDER BY lower(p.creator) ASC, lower(p.name) ASC, p.version DESC",
        "created" => "ORDER BY COALESCE(p.file_created_time, p.scan_time) DESC, lower(p.creator) ASC, lower(p.name) ASC",
        "name" => "ORDER BY lower(p.name) ASC, lower(p.creator) ASC, p.version DESC",
        _ => "ORDER BY p.scan_time DESC, lower(p.creator) ASC, lower(p.name) ASC, p.version DESC",
    };

    let count_sql = format!("SELECT COUNT(*) FROM packages p {where_clause}");
    let total: i64 = conn.query_row(&count_sql, params_from_iter(params.iter()), |row| {
        row.get(0)
    })?;

    let limit_idx = params.len() + 1;
    let offset_idx = params.len() + 2;
    let mut page_params = params;
    page_params.push(SqlValue::Integer(page_size as i64));
    page_params.push(SqlValue::Integer(offset as i64));

    let data_sql = format!(
        "SELECT p.id, p.creator, p.name, p.version, p.file_path, p.size_bytes, p.resource_types,
                COALESCE(p.file_created_time, p.scan_time) as created_time, p.scan_time,
                (SELECT COUNT(*) FROM dependencies d WHERE d.package_id = p.id) as dep_count,
                (SELECT COUNT(*) FROM dependencies d WHERE d.depends_on_id = p.id) as rev_dep_count,
                (SELECT COUNT(*) FROM contents c WHERE c.package_id = p.id) as content_count,
                COALESCE(p.enabled, 1) as enabled
         FROM packages p
         {where_clause}
         {order_by}
         LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
    );

    let mut stmt = conn.prepare(&data_sql)?;
    let mut items: Vec<VarPackageSummary> = stmt
        .query_map(params_from_iter(page_params.iter()), |row| {
            let file_path: String = row.get(4)?;
            let resource_types_json: String = row.get(6)?;
            let resource_types: Vec<String> =
                serde_json::from_str(&resource_types_json).unwrap_or_default();
            let enabled_col: i64 = row.get(12).unwrap_or(1);
            let enabled =
                enabled_col != 0 && !package_identity::is_disabled_var_path(Path::new(&file_path));
            Ok(VarPackageSummary {
                id: row.get(0)?,
                creator: row.get(1)?,
                name: row.get(2)?,
                version: row.get(3)?,
                file_path,
                size_bytes: row.get(5)?,
                resource_types: normalize_resource_types(resource_types),
                created_time: row.get(7)?,
                scan_time: row.get(8)?,
                dependency_count: row.get(9)?,
                dependents_count: row.get(10)?,
                content_count: row.get(11)?,
                tags: Vec::new(),
                enabled,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let page_ids: Vec<String> = items.iter().map(|p| p.id.clone()).collect();
    let mut tags_map = load_tags_for_ids(conn, &page_ids)?;
    for item in &mut items {
        if let Some(tags) = tags_map.remove(&item.id) {
            item.tags = tags;
        }
    }

    Ok(PackagePageResult {
        items,
        total: total.max(0) as usize,
        page,
        page_size,
        total_library_count,
        total_size_bytes,
        disabled_count,
        type_counts,
        tag_counts,
        used_fts,
    })
}

fn top_level_directory(file_path: &str, vam_root: Option<&str>) -> String {
    let normalized = normalize_slashes(file_path);
    if let Some(root) = vam_root.map(str::trim).filter(|s| !s.is_empty()) {
        let addon_root = format!("{}/AddonPackages", normalize_slashes(root));
        if normalized
            .to_lowercase()
            .starts_with(&format!("{}/", addon_root.to_lowercase()))
        {
            let rel = normalized[addon_root.len()..].trim_start_matches('/');
            let segments: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
            return if segments.len() > 1 {
                segments[0].to_string()
            } else {
                "AddonPackages".to_string()
            };
        }
    }
    let lower = normalized.to_lowercase();
    if let Some(idx) = lower.rfind("/addonpackages/") {
        let rel = &normalized[idx + "/addonpackages/".len()..];
        let segments: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
        return if segments.len() > 1 {
            segments[0].to_string()
        } else {
            "AddonPackages".to_string()
        };
    }
    "__other__".to_string()
}

fn query_library_statistics_in_conn(
    conn: &Connection,
    vam_root: Option<&str>,
) -> Result<LibraryStatistics, AppError> {
    let (total_packages, total_size_bytes, disabled_packages): (i64, i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0), COALESCE(SUM(CASE WHEN COALESCE(enabled, 1) = 0 THEN 1 ELSE 0 END), 0) FROM packages",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let total_pkgs = total_packages.max(0) as usize;
    let total_bytes = total_size_bytes.max(0) as u64;
    let average_size_bytes = if total_pkgs > 0 {
        total_bytes as f64 / total_pkgs as f64
    } else {
        0.0
    };

    // 1. 作者 Top 20（SQL 直接 GROUP BY 聚合）
    let mut creator_stmt = conn.prepare(
        "SELECT COALESCE(NULLIF(TRIM(creator), ''), '') as c, COUNT(*) as cnt
         FROM packages
         GROUP BY c
         ORDER BY cnt DESC, c COLLATE NOCASE ASC
         LIMIT 20",
    )?;
    let top_creators: Vec<CreatorStatRow> = creator_stmt
        .query_map([], |row| {
            Ok(CreatorStatRow {
                creator: row.get(0)?,
                count: row.get::<_, i64>(1)?.max(0) as usize,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // 2. 7 档体积分布（单条 SQL CASE WHEN 聚合）
    let mb: i64 = 1024 * 1024;
    let gb: i64 = 1024 * mb;
    let (b0, b1, b2, b3, b4, b5, b6): (i64, i64, i64, i64, i64, i64, i64) = conn.query_row(
        "SELECT
            COALESCE(SUM(CASE WHEN size_bytes < ?1 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN size_bytes >= ?1 AND size_bytes < ?2 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN size_bytes >= ?2 AND size_bytes < ?3 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN size_bytes >= ?3 AND size_bytes < ?4 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN size_bytes >= ?4 AND size_bytes < ?5 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN size_bytes >= ?5 AND size_bytes < ?6 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN size_bytes >= ?6 THEN 1 ELSE 0 END), 0)
         FROM packages",
        rusqlite::params![mb, 10 * mb, 50 * mb, 100 * mb, 500 * mb, gb],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        },
    )?;
    let size_distribution = vec![
        SizeBucketRow { label: "<1MB".into(), count: b0.max(0) as usize },
        SizeBucketRow { label: "1-10MB".into(), count: b1.max(0) as usize },
        SizeBucketRow { label: "10-50MB".into(), count: b2.max(0) as usize },
        SizeBucketRow { label: "50-100MB".into(), count: b3.max(0) as usize },
        SizeBucketRow { label: "100-500MB".into(), count: b4.max(0) as usize },
        SizeBucketRow { label: "500MB-1GB".into(), count: b5.max(0) as usize },
        SizeBucketRow { label: "≥1GB".into(), count: b6.max(0) as usize },
    ];

    // 3. 空包数（SQL LEFT JOIN / NOT EXISTS 统计）
    let empty_content_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM packages p WHERE NOT EXISTS (SELECT 1 FROM contents c WHERE c.package_id = p.id)",
        [],
        |row| row.get(0),
    )?;

    // 4. 目录分布、主类型分布与文件名健康度（单次轻量流式扫描 id/file_path/size_bytes/resource_types）
    let mut dir_map: HashMap<String, (usize, u64)> = HashMap::new();
    let mut type_map: HashMap<String, usize> = HashMap::new();
    let mut file_name_issues = 0usize;
    let mut unknown_type_count = 0usize;

    let mut scan_stmt =
        conn.prepare("SELECT id, file_path, size_bytes, resource_types FROM packages")?;
    let scan_rows = scan_stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;

    for row in scan_rows {
        let (id, file_path, size, types_json) = row?;
        let size_u64 = size.max(0) as u64;

        let dir_name = top_level_directory(&file_path, vam_root);
        if dir_name != "AddonPackages" {
            let entry = dir_map.entry(dir_name).or_insert((0, 0));
            entry.0 += 1;
            entry.1 = entry.1.saturating_add(size_u64);
        }

        let parsed: Vec<String> = serde_json::from_str(&types_json).unwrap_or_default();
        let normalized = normalize_resource_types(parsed);
        let primary = normalized
            .first()
            .filter(|t| KNOWN_STAT_TYPES.contains(&t.as_str()))
            .cloned()
            .unwrap_or_else(|| "unknown".to_string());
        if primary == "unknown" {
            unknown_type_count += 1;
        }
        *type_map.entry(primary).or_insert(0) += 1;

        // 正确兼容 .var 与 .var.disabled：只要剥离后缀后的干名与 id 一致即视为正常文件名
        let stem = package_identity::package_stem(Path::new(&file_path));
        if !stem.is_some_and(|s| s.eq_ignore_ascii_case(&id)) {
            file_name_issues += 1;
        }
    }

    let mut directory_rows: Vec<DirectoryStatRow> = dir_map
        .into_iter()
        .map(|(name, (count, size_bytes))| DirectoryStatRow {
            name,
            count,
            size_bytes,
        })
        .collect();
    directory_rows.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.name.cmp(&b.name)));
    directory_rows.truncate(10);

    let mut category_rows: Vec<CategoryStatRow> = type_map
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(resource_type, count)| CategoryStatRow {
            resource_type,
            count,
        })
        .collect();
    category_rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.resource_type.cmp(&b.resource_type)));

    Ok(LibraryStatistics {
        total_packages: total_pkgs,
        total_size_bytes: total_bytes,
        average_size_bytes,
        disabled_packages: disabled_packages.max(0) as usize,
        directory_rows,
        category_rows,
        health: LibraryHealthStats {
            file_name_issues,
            unknown_type_count,
            empty_content_count: empty_content_count.max(0) as usize,
        },
        top_creators,
        size_distribution,
    })
}

/// 后端组合筛选、FTS5 全文检索与分页查询（走只读连接池并发执行）。
#[tauri::command]
pub async fn query_packages_page(
    db: State<'_, Database>,
    query: PackagePageQuery,
) -> Result<PackagePageResult, String> {
    let missing_pkg_ids = if query.missing_deps_only || query.issues_only {
        let analysis = crate::services::dependency_analysis::get(&db).await?;
        let set: HashSet<String> = analysis
            .missing
            .iter()
            .map(|m| m.package_id.clone())
            .collect();
        Some(set)
    } else {
        None
    };

    let db_clone = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        db_clone
            .with_read_conn(|conn| {
                let problem_pkg_ids = if query.issues_only {
                    let mut set = missing_pkg_ids.clone().unwrap_or_default();
                    let mut stmt = conn.prepare(
                        "SELECT DISTINCT package_id FROM physical_packages WHERE scan_status = 'failed'",
                    )?;
                    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                    for row in rows {
                        set.insert(row?);
                    }
                    Some(set)
                } else {
                    None
                };
                query_packages_page_in_conn(
                    conn,
                    &query,
                    missing_pkg_ids.as_ref(),
                    problem_pkg_ids.as_ref(),
                )
            })
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// SQL 下沉聚合大库统计指标（走只读连接池并发执行）。
#[tauri::command]
pub async fn get_library_statistics(
    db: State<'_, Database>,
    vam_root: Option<String>,
) -> Result<LibraryStatistics, String> {
    let db_clone = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        db_clone
            .with_read_conn(|conn| query_library_statistics_in_conn(conn, vam_root.as_deref()))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::resource_files::tests::TestDir;

    fn seed_package(
        conn: &Connection,
        id: &str,
        creator: &str,
        name: &str,
        file_path: &str,
        size_bytes: i64,
        resource_types: &str,
        description: &str,
        enabled: i32,
        tags: &[&str],
        contents: &[(&str, &str)],
    ) {
        conn.execute(
            "INSERT INTO packages (id, creator, name, version, file_path, size_bytes, resource_types, description, scan_time, enabled)
             VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, ?7, '2026-01-01T00:00:00Z', ?8)",
            rusqlite::params![id, creator, name, file_path, size_bytes, resource_types, description, enabled],
        )
        .unwrap();
        for tag in tags {
            conn.execute(
                "INSERT INTO package_tags (package_id, tag) VALUES (?1, ?2)",
                rusqlite::params![id, tag],
            )
            .unwrap();
        }
        for (entry_path, rt) in contents {
            conn.execute(
                "INSERT INTO contents (package_id, file_path, resource_type, size_bytes) VALUES (?1, ?2, ?3, 100)",
                rusqlite::params![id, entry_path, rt],
            )
            .unwrap();
        }
    }

    #[test]
    fn fts5_searches_name_creator_desc_tags_scenes_and_presets_and_updates_via_triggers() {
        let dir = TestDir::new();
        let db = Database::new(&dir.0.join("fts.db")).unwrap();

        db.with_conn(|conn| {
            seed_package(
                conn,
                "Alice.CyberClub.1",
                "Alice",
                "CyberClub",
                "E:/VaM/AddonPackages/Scenes/Alice.CyberClub.1.var",
                50 * 1024 * 1024,
                r#"["scene"]"#,
                "Neon cyberpunk penthouse lighting showcase",
                1,
                &["Nightlife", "精选夜景"],
                &[("Saves/scene/NeonPenthouse.json", "scene")],
            );
            seed_package(
                conn,
                "Bob.SilkDress.2",
                "Bob",
                "SilkDress",
                "E:/VaM/AddonPackages/Clothing/Bob.SilkDress.2.var.disabled",
                5 * 1024 * 1024,
                r#"["clothing","appearance"]"#,
                "Evening gown outfit",
                0,
                &["Fashion"],
                &[("Custom/Atom/Person/Clothing/Preset_VelvetGown.vap", "clothing")],
            );
            Ok(())
        })
        .unwrap();

        let run_search = |q: &str| {
            db.with_read_conn(|conn| {
                query_packages_page_in_conn(
                    conn,
                    &PackagePageQuery {
                        search: Some(q.into()),
                        ..Default::default()
                    },
                    None,
                    None,
                )
            })
            .unwrap()
        };

        // 1. 检索描述词
        let r_desc = run_search("cyberpunk");
        assert!(r_desc.used_fts);
        assert_eq!(r_desc.items.len(), 1);
        assert_eq!(r_desc.items[0].id, "Alice.CyberClub.1");

        // 2. 检索包内场景文件名
        let r_scene = run_search("NeonPenthouse");
        assert_eq!(r_scene.items.len(), 1);
        assert_eq!(r_scene.items[0].id, "Alice.CyberClub.1");

        // 3. 检索包内预设文件名
        let r_preset = run_search("VelvetGown");
        assert_eq!(r_preset.items.len(), 1);
        assert_eq!(r_preset.items[0].id, "Bob.SilkDress.2");
        assert!(!r_preset.items[0].enabled);

        // 4. 检索中文标签子串
        let r_cn = run_search("夜景");
        assert_eq!(r_cn.items.len(), 1);
        assert_eq!(r_cn.items[0].id, "Alice.CyberClub.1");

        // 5. 动态增删标签通过触发器自动同步 FTS5
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO package_tags (package_id, tag) VALUES ('Bob.SilkDress.2', 'RunwaySpecial')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(run_search("RunwaySpecial").items.len(), 1);

        db.with_conn(|conn| {
            conn.execute(
                "DELETE FROM package_tags WHERE package_id='Bob.SilkDress.2' AND tag='RunwaySpecial'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(run_search("RunwaySpecial").items.len(), 0);
    }

    #[test]
    fn backend_combined_filters_pagination_and_sql_statistics_match_expected() {
        let dir = TestDir::new();
        let db = Database::new(&dir.0.join("stats.db")).unwrap();

        db.with_conn(|conn| {
            seed_package(
                conn,
                "Alice.BigScene.1",
                "Alice",
                "BigScene",
                "E:/VaM/AddonPackages/Scenes/Alice.BigScene.1.var",
                120 * 1024 * 1024,
                r#"["scene"]"#,
                "Large scene",
                1,
                &["Featured"],
                &[("Saves/scene/big.json", "scene")],
            );
            seed_package(
                conn,
                "Alice.SmallLook.1",
                "Alice",
                "SmallLook",
                "E:/VaM/AddonPackages/Looks/Alice.SmallLook.1.var.disabled",
                2 * 1024 * 1024,
                r#"["appearance"]"#,
                "Disabled look",
                0,
                &["Featured"],
                &[("Custom/Atom/Person/Appearance/Preset_Small.vap", "appearance")],
            );
            seed_package(
                conn,
                "Charlie.EmptyPack.1",
                "Charlie",
                "EmptyPack",
                "E:/VaM/AddonPackages/Charlie.EmptyPack.1.var",
                500 * 1024,
                r#"["other"]"#,
                "Empty package",
                1,
                &[],
                &[],
            );
            Ok(())
        })
        .unwrap();

        // 组合筛选：标签 Featured + 体积 >= 10MB + 仅启用 + 分页
        let page = db
            .with_read_conn(|conn| {
                query_packages_page_in_conn(
                    conn,
                    &PackagePageQuery {
                        tag: Some("Featured".into()),
                        enabled: Some(true),
                        min_size_bytes: Some(10 * 1024 * 1024),
                        page: 1,
                        page_size: 1,
                        ..Default::default()
                    },
                    None,
                    None,
                )
            })
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.total_library_count, 3);
        assert_eq!(page.disabled_count, 1);
        assert_eq!(page.items[0].id, "Alice.BigScene.1");

        // SQL 聚合统计验证：含作者排行、体积分布、目录分布、健康度（.var.disabled 不应被误报为文件名异常）
        let stats = db
            .with_read_conn(|conn| query_library_statistics_in_conn(conn, Some("E:/VaM")))
            .unwrap();
        assert_eq!(stats.total_packages, 3);
        assert_eq!(stats.disabled_packages, 1);
        assert_eq!(stats.top_creators[0].creator, "Alice");
        assert_eq!(stats.top_creators[0].count, 2);
        assert_eq!(stats.health.file_name_issues, 0);
        assert_eq!(stats.health.empty_content_count, 1);
        assert_eq!(stats.size_distribution.iter().map(|b| b.count).sum::<usize>(), 3);
        assert_eq!(stats.directory_rows.len(), 2);
        assert_eq!(stats.directory_rows[0].name, "Scenes");
    }
}
