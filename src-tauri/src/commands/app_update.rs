//! 客户端更新检查（只读访问 GitHub Releases，支持 API 限流自动降级到 Web 通道）与 SceneBrowser 插件同步提醒。
use std::cmp::Ordering;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use chrono::Utc;
use regex::Regex;
use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH, LOCATION, RETRY_AFTER, USER_AGENT};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::commands::game_mods;
use crate::commands::settings::read_settings_file;

const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/xyuqikzz/vam-library/releases/latest";
const GITHUB_LATEST_RELEASE_WEB: &str =
    "https://github.com/xyuqikzz/vam-library/releases/latest";
const GITHUB_RELEASES_ATOM_URL: &str =
    "https://github.com/xyuqikzz/vam-library/releases.atom";
const GITHUB_REPO_RELEASES_URL: &str = "https://github.com/xyuqikzz/vam-library/releases";
const GITHUB_REPO_TAG_PREFIX_HTTPS: &str =
    "https://github.com/xyuqikzz/vam-library/releases/tag/";
const GITHUB_REPO_TAG_PREFIX_PATH: &str = "/xyuqikzz/vam-library/releases/tag/";
const DEFAULT_RATE_LIMIT_COOLDOWN_SECS: i64 = 600;

#[derive(Debug, Clone)]
struct UpdateEndpoints {
    api_latest: String,
    web_latest: String,
    web_atom: String,
}

impl UpdateEndpoints {
    fn official() -> Self {
        Self {
            api_latest: GITHUB_LATEST_RELEASE_API.to_string(),
            web_latest: GITHUB_LATEST_RELEASE_WEB.to_string(),
            web_atom: GITHUB_RELEASES_ATOM_URL.to_string(),
        }
    }
}

#[derive(Debug, Default, Clone)]
struct ApiFetchCache {
    etag: Option<String>,
    cached_release: Option<GithubReleaseResponse>,
    rate_limited_until: Option<i64>,
}

static API_FETCH_CACHE: OnceLock<Mutex<ApiFetchCache>> = OnceLock::new();

fn global_api_cache() -> &'static Mutex<ApiFetchCache> {
    API_FETCH_CACHE.get_or_init(|| Mutex::new(ApiFetchCache::default()))
}

#[derive(Debug, Clone, Deserialize)]
struct GithubReleaseResponse {
    tag_name: Option<String>,
    name: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct WebLatestJsonResponse {
    tag_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AtomReleaseEntry {
    tag_name: Option<String>,
    title: Option<String>,
    html_url: Option<String>,
    updated: Option<String>,
    body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_name: String,
    pub release_notes: String,
    pub release_url: String,
    pub published_at: Option<String>,
    pub bundled_plugin_version: String,
    pub latest_plugin_version: Option<String>,
    pub plugin_update_included: bool,
    pub local_plugin_needs_sync: bool,
}

fn clean_version(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['v', 'V'])
        .trim()
        .to_string()
}

/// 按语义化版本号比较（支持 `X.Y.Z` 及 `-prerelease` 后缀）。
fn compare_semver(left: &str, right: &str) -> Ordering {
    fn parse(v: &str) -> (Vec<u64>, Option<String>) {
        let cleaned = clean_version(v);
        let (core, pre) = match cleaned.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (cleaned.as_str(), None),
        };
        let nums = core
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>();
        (nums, pre)
    }

    let (l_nums, l_pre) = parse(left);
    let (r_nums, r_pre) = parse(right);
    let max_len = l_nums.len().max(r_nums.len());
    for i in 0..max_len {
        let a = *l_nums.get(i).unwrap_or(&0);
        let b = *r_nums.get(i).unwrap_or(&0);
        match a.cmp(&b) {
            Ordering::Equal => continue,
            non_eq => return non_eq,
        }
    }
    match (l_pre, r_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => a.cmp(&b),
    }
}

/// 从 Release 说明正文中提取 `SceneBrowser` 插件版本号及是否包含插件更新的信号。
fn detect_plugin_update(
    release_body: &str,
    bundled_plugin_version: &str,
    has_app_update: bool,
) -> (Option<String>, bool) {
    let mut detected_version: Option<String> = None;

    if let Ok(re) = Regex::new(
        r"(?i)(?:SceneBrowser|VamLibrary\.SceneBrowser|VaM\s*管理增强插件|场景浏览器插件)[^\n\r\d]{0,24}v?(\d+\.\d+\.\d+)",
    ) {
        for cap in re.captures_iter(release_body) {
            if let Some(m) = cap.get(1) {
                let candidate = m.as_str().to_string();
                let should_take = detected_version
                    .as_ref()
                    .is_none_or(|cur| compare_semver(&candidate, cur) == Ordering::Greater);
                if should_take {
                    detected_version = Some(candidate);
                }
            }
        }
    }

    if let Some(ref latest_plugin) = detected_version {
        let newer = compare_semver(latest_plugin, bundled_plugin_version) == Ordering::Greater;
        return (detected_version, newer);
    }

    let lower = release_body.to_lowercase();
    let mentions_plugin = lower.contains("scenebrowser")
        || lower.contains("vamlibrary.scenebrowser")
        || release_body.contains("管理增强插件")
        || release_body.contains("游戏内插件");
    (None, has_app_update && mentions_plugin)
}

fn sanitize_release_url(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some(url)
            if url.starts_with("https://github.com/xyuqikzz/vam-library/")
                || url == "https://github.com/xyuqikzz/vam-library" =>
        {
            url.to_string()
        }
        _ => GITHUB_REPO_RELEASES_URL.to_string(),
    }
}

/// 对 URL 路径段中的百分号编码做安全 UTF-8 解码。
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

/// 从 `github.com/.../releases/latest` 的重定向 `Location` 提取最新正式版标签和规范页面链接。
fn extract_tag_from_latest_location(location: &str) -> Result<(String, String), String> {
    let trimmed = location.trim();
    let without_suffix = trimmed.split(['?', '#']).next().unwrap_or(trimmed);

    let rest = if let Some(tag_part) = without_suffix.strip_prefix(GITHUB_REPO_TAG_PREFIX_HTTPS) {
        tag_part
    } else if let Some(tag_part) = without_suffix.strip_prefix(GITHUB_REPO_TAG_PREFIX_PATH) {
        tag_part
    } else if without_suffix == GITHUB_REPO_RELEASES_URL
        || without_suffix == "/xyuqikzz/vam-library/releases"
    {
        return Err("GitHub 仓库暂无已发布的正式版本".to_string());
    } else {
        return Err(format!("GitHub 重定向目标不受信任或格式异常: {}", trimmed));
    };

    let raw_tag = rest.trim_matches('/');
    if raw_tag.is_empty() || raw_tag.contains('/') {
        return Err(format!("无法从重定向地址解析版本号标签: {}", trimmed));
    }

    let decoded_tag = percent_decode(raw_tag);
    let normalized_url = format!("{}{}", GITHUB_REPO_TAG_PREFIX_HTTPS, raw_tag);
    Ok((decoded_tag, normalized_url))
}

/// 解码常见 XML / HTML 字符实体（含十进制与十六进制数字实体）。
fn decode_xml_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        let Some(semi_idx) = after_amp.find(';') else {
            out.push('&');
            rest = after_amp;
            break;
        };
        let entity = &after_amp[..semi_idx];
        let decoded = match entity {
            "amp" => Some("&".to_string()),
            "lt" => Some("<".to_string()),
            "gt" => Some(">".to_string()),
            "quot" => Some("\"".to_string()),
            "apos" => Some("'".to_string()),
            "nbsp" => Some(" ".to_string()),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
            }
            _ if entity.starts_with('#') => entity[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
            _ => None,
        };
        if let Some(val) = decoded {
            out.push_str(&val);
        } else {
            out.push('&');
            out.push_str(entity);
            out.push(';');
        }
        rest = &after_amp[semi_idx + 1..];
    }
    out.push_str(rest);
    out
}

/// 将 Atom `<content type="html">` 中解码后的 HTML 转为整洁可读的纯文本更新说明。
fn html_notes_to_plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let bytes = html.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = html[i..].find('>') {
                let raw_tag = html[i + 1..i + rel_end].trim();
                let is_closing = raw_tag.starts_with('/');
                let name = raw_tag
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();

                match (is_closing, name.as_str()) {
                    (false, "br") => out.push('\n'),
                    (false, "li") => {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("- ");
                    }
                    (true, "li") => out.push('\n'),
                    (false, "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "ul" | "ol" | "pre" | "blockquote") => {
                        if !out.is_empty() && !out.ends_with('\n') && !out.ends_with("- ") {
                            out.push('\n');
                        }
                    }
                    (true, "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "ul" | "ol" | "div" | "pre" | "blockquote") => {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        if matches!(name.as_str(), "h1" | "h2" | "h3" | "p" | "ul" | "ol") {
                            out.push('\n');
                        }
                    }
                    _ => {}
                }

                i += rel_end + 1;
                continue;
            }
        }

        let ch = html[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    let decoded = decode_xml_html_entities(&out).replace("\r\n", "\n");
    let mut normalized_lines = Vec::new();
    let mut empty_run = 0usize;
    for raw_line in decoded.lines() {
        let line = raw_line.trim_end();
        if line.trim().is_empty() {
            if !normalized_lines.is_empty() && empty_run == 0 {
                normalized_lines.push(String::new());
                empty_run += 1;
            }
        } else {
            empty_run = 0;
            normalized_lines.push(line.to_string());
        }
    }
    while normalized_lines.last().is_some_and(|l| l.is_empty()) {
        normalized_lines.pop();
    }
    normalized_lines.join("\n")
}

/// 从单个 `<entry>` XML 片段中提取指定元素的内部文本。
fn extract_xml_tag_inner(fragment: &str, tag_name: &str) -> Option<String> {
    let open_prefix = format!("<{}", tag_name);
    let mut search_from = 0;
    while let Some(rel_start) = fragment[search_from..].find(&open_prefix) {
        let start = search_from + rel_start;
        let after_name_idx = start + open_prefix.len();
        let next_char = fragment[after_name_idx..].chars().next()?;
        if !matches!(next_char, '>' | ' ' | '\t' | '\r' | '\n' | '/') {
            search_from = after_name_idx;
            continue;
        }
        let open_end = fragment[after_name_idx..].find('>')? + after_name_idx;
        if fragment[after_name_idx..open_end].trim_end().ends_with('/') {
            return None;
        }
        let content_start = open_end + 1;
        let close_tag = format!("</{}>", tag_name);
        let close_start = fragment[content_start..].find(&close_tag)? + content_start;
        return Some(fragment[content_start..close_start].to_string());
    }
    None
}

/// 从 `<entry>` 片段中提取 `<link ... href="..."/>` 的链接地址。
fn extract_atom_entry_href(fragment: &str) -> Option<String> {
    let mut search_from = 0;
    while let Some(rel_start) = fragment[search_from..].find("<link") {
        let start = search_from + rel_start;
        let end = fragment[start..].find('>')? + start;
        let tag_str = &fragment[start..=end];
        if let Some(href_pos) = tag_str.find("href=") {
            let after_eq = &tag_str[href_pos + 5..];
            let mut chars = after_eq.chars();
            if let Some(quote @ ('"' | '\'')) = chars.next() {
                if let Some(end_quote) = after_eq[1..].find(quote) {
                    let href = decode_xml_html_entities(&after_eq[1..1 + end_quote]);
                    return Some(href);
                }
            }
        }
        search_from = end + 1;
    }
    None
}

/// 解析 GitHub `releases.atom` 中的所有 Release 条目。
fn parse_atom_entries(atom_xml: &str) -> Vec<AtomReleaseEntry> {
    let mut entries = Vec::new();
    let mut cursor = atom_xml;

    while let Some(entry_start) = cursor.find("<entry") {
        let after_start = &cursor[entry_start..];
        let Some(open_end) = after_start.find('>') else {
            break;
        };
        let body_start = &after_start[open_end + 1..];
        let Some(entry_end) = body_start.find("</entry>") else {
            break;
        };
        let fragment = &body_start[..entry_end];

        let href = extract_atom_entry_href(fragment);
        let id_raw = extract_xml_tag_inner(fragment, "id")
            .map(|s| decode_xml_html_entities(s.trim()));
        let tag_from_href = href
            .as_deref()
            .and_then(|url| extract_tag_from_latest_location(url).ok())
            .map(|(tag, _)| tag);
        let tag_from_id = id_raw.as_deref().and_then(|id| {
            id.rsplit('/')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(percent_decode)
        });
        let tag_name = tag_from_href.or(tag_from_id);

        let title = extract_xml_tag_inner(fragment, "title")
            .map(|s| decode_xml_html_entities(s.trim()))
            .filter(|s| !s.is_empty());
        let updated = extract_xml_tag_inner(fragment, "updated")
            .map(|s| decode_xml_html_entities(s.trim()))
            .filter(|s| !s.is_empty());
        let body = extract_xml_tag_inner(fragment, "content")
            .map(|raw| {
                let trimmed = raw.trim();
                let html = if let Some(cdata) = trimmed
                    .strip_prefix("<![CDATA[")
                    .and_then(|s| s.strip_suffix("]]>"))
                {
                    cdata.to_string()
                } else {
                    decode_xml_html_entities(trimmed)
                };
                html_notes_to_plain_text(&html)
            })
            .unwrap_or_default();

        entries.push(AtomReleaseEntry {
            tag_name,
            title,
            html_url: href,
            updated,
            body,
        });

        cursor = &body_start[entry_end + "</entry>".len()..];
    }

    entries
}

/// 在 Atom 列表中查找与目标最新正式版 tag 匹配的条目。
fn find_matching_atom_entry<'a>(
    entries: &'a [AtomReleaseEntry],
    target_tag: &str,
) -> Option<&'a AtomReleaseEntry> {
    let target_clean = clean_version(target_tag);
    entries.iter().find(|entry| {
        entry.tag_name.as_deref().is_some_and(|tag| {
            tag.eq_ignore_ascii_case(target_tag)
                || clean_version(tag).eq_ignore_ascii_case(&target_clean)
        })
    })
}

/// 判断 API 错误响应是否为 GitHub 限流，并计算建议冷却截止时间戳（Unix 秒）。
fn detect_rate_limit_reset(
    status: StatusCode,
    headers: &reqwest::header::HeaderMap,
    body_text: &str,
    now_unix: i64,
) -> Option<i64> {
    if status != StatusCode::FORBIDDEN && status != StatusCode::TOO_MANY_REQUESTS {
        return None;
    }

    let remaining_zero = headers
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim() == "0");
    let has_retry_after = headers.contains_key(RETRY_AFTER);
    let body_lower = body_text.to_ascii_lowercase();
    let body_mentions_limit =
        body_lower.contains("rate limit") || body_lower.contains("secondary rate limit");

    if !remaining_zero
        && !has_retry_after
        && !body_mentions_limit
        && status != StatusCode::TOO_MANY_REQUESTS
    {
        return None;
    }

    if let Some(reset_ts) = headers
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<i64>().ok())
    {
        if reset_ts > now_unix {
            return Some(reset_ts);
        }
    }

    if let Some(retry_secs) = headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<i64>().ok())
    {
        if retry_secs > 0 {
            return Some(now_unix + retry_secs);
        }
    }

    Some(now_unix + DEFAULT_RATE_LIMIT_COOLDOWN_SECS)
}

fn build_update_info(
    current_version: &str,
    bundled_plugin_version: &str,
    local_plugin_needs_sync: bool,
    release: GithubReleaseResponse,
) -> Result<AppUpdateInfo, String> {
    let tag_raw = release
        .tag_name
        .as_deref()
        .map(clean_version)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "GitHub Release 响应缺少版本号标签".to_string())?;
    let current = clean_version(current_version);
    let has_update = compare_semver(&tag_raw, &current) == Ordering::Greater;
    let body = release.body.unwrap_or_default().trim().to_string();
    let release_name = release
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("v{}", tag_raw));
    let (latest_plugin_version, plugin_update_included) =
        detect_plugin_update(&body, bundled_plugin_version, has_update);

    Ok(AppUpdateInfo {
        current_version: current,
        latest_version: tag_raw,
        has_update,
        release_name,
        release_notes: body,
        release_url: sanitize_release_url(release.html_url.as_deref()),
        published_at: release.published_at,
        bundled_plugin_version: bundled_plugin_version.to_string(),
        latest_plugin_version,
        plugin_update_included,
        local_plugin_needs_sync,
    })
}

/// 尝试通过 GitHub REST API 获取最新 Release（附带 ETag 条件请求和限流冷却判断）。
async fn try_fetch_release_via_api(
    client: &reqwest::Client,
    api_url: &str,
    user_agent: &str,
    cache: &Mutex<ApiFetchCache>,
) -> Result<GithubReleaseResponse, String> {
    let now = Utc::now().timestamp();
    let (etag, cached_release, skip_due_to_cooldown) = {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        let cooling = guard.rate_limited_until.is_some_and(|until| now < until);
        (guard.etag.clone(), guard.cached_release.clone(), cooling)
    };

    if skip_due_to_cooldown {
        return Err("GitHub API 仍处于限流冷却期".to_string());
    }

    let mut request = client
        .get(api_url)
        .header(USER_AGENT, user_agent)
        .header(ACCEPT, "application/vnd.github+json");
    if let Some(ref etag_val) = etag {
        request = request.header(IF_NONE_MATCH, etag_val);
    }

    let response = request
        .send()
        .await
        .map_err(|e| format!("无法连接到 GitHub API: {}", e))?;

    let status = response.status();
    let headers = response.headers().clone();

    if status == StatusCode::NOT_MODIFIED {
        if let Some(release) = cached_release {
            return Ok(release);
        }
    }

    if !status.is_success() {
        let body_text = response.text().await.unwrap_or_default();
        if let Some(reset_until) = detect_rate_limit_reset(status, &headers, &body_text, now) {
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            guard.rate_limited_until = Some(reset_until);
            return Err(format!("GitHub API 请求频率受限（{}）", status));
        }
        return Err(format!("GitHub API 返回错误状态码: {}", status));
    }

    let new_etag = headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let payload = response
        .json::<GithubReleaseResponse>()
        .await
        .map_err(|e| format!("解析 GitHub API 响应失败: {}", e))?;

    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.rate_limited_until = None;
        if new_etag.is_some() {
            guard.etag = new_etag;
            guard.cached_release = Some(payload.clone());
        }
    }

    Ok(payload)
}

/// 通过 `github.com` 公开 Web 通道（`releases/latest` 重定向 + `releases.atom`）获取最新正式版信息，不受 REST API 60 次/小时限流影响。
async fn fetch_release_via_web(
    no_redirect_client: &reqwest::Client,
    client: &reqwest::Client,
    web_latest_url: &str,
    web_atom_url: &str,
    user_agent: &str,
) -> Result<GithubReleaseResponse, String> {
    let latest_resp = no_redirect_client
        .get(web_latest_url)
        .header(USER_AGENT, user_agent)
        .header(ACCEPT, "application/json, text/html;q=0.9")
        .send()
        .await
        .map_err(|e| format!("无法连接到 GitHub Releases 页面: {}", e))?;

    let status = latest_resp.status();
    let (tag_name, release_url) = if status.is_redirection() {
        let location = latest_resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| "GitHub Releases 重定向缺少 Location 响应头".to_string())?;
        extract_tag_from_latest_location(location)?
    } else if status.is_success() {
        // 兼容直接返回 JSON（如测试环境或未发生重定向时）
        let parsed = latest_resp
            .json::<WebLatestJsonResponse>()
            .await
            .map_err(|e| format!("解析 GitHub Releases 页面响应失败: {}", e))?;
        let tag = parsed
            .tag_name
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| "GitHub Releases 页面响应缺少版本号标签".to_string())?;
        let url = format!("{}{}", GITHUB_REPO_TAG_PREFIX_HTTPS, tag);
        (tag, url)
    } else {
        return Err(format!("GitHub Releases 页面返回错误状态码: {}", status));
    };

    // 补充拉取 releases.atom 获取标题、发布时间和更新内容；失败时降级仅返回版本号与链接
    let atom_entry = match client
        .get(web_atom_url)
        .header(USER_AGENT, user_agent)
        .header(ACCEPT, "application/atom+xml, application/xml;q=0.9")
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => resp
            .text()
            .await
            .ok()
            .and_then(|xml| {
                let entries = parse_atom_entries(&xml);
                find_matching_atom_entry(&entries, &tag_name).cloned()
            }),
        _ => None,
    };

    let (name, body, published_at, html_url) = if let Some(entry) = atom_entry {
        (
            entry.title,
            Some(entry.body),
            entry.updated,
            entry.html_url.or(Some(release_url)),
        )
    } else {
        (None, None, None, Some(release_url))
    };

    Ok(GithubReleaseResponse {
        tag_name: Some(tag_name),
        name,
        body,
        html_url,
        published_at,
    })
}

async fn fetch_latest_release(
    endpoints: &UpdateEndpoints,
    current_version: &str,
    cache: &Mutex<ApiFetchCache>,
) -> Result<GithubReleaseResponse, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .connect_timeout(std::time::Duration::from_secs(6))
        .build()
        .map_err(|e| format!("初始化网络客户端失败: {}", e))?;

    let no_redirect_client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .connect_timeout(std::time::Duration::from_secs(6))
        .build()
        .map_err(|e| format!("初始化网络客户端失败: {}", e))?;

    fetch_latest_release_with_clients(
        &client,
        &no_redirect_client,
        endpoints,
        current_version,
        cache,
    )
    .await
}

async fn fetch_latest_release_with_clients(
    client: &reqwest::Client,
    no_redirect_client: &reqwest::Client,
    endpoints: &UpdateEndpoints,
    current_version: &str,
    cache: &Mutex<ApiFetchCache>,
) -> Result<GithubReleaseResponse, String> {
    let user_agent = format!("vam-library/{}", current_version);

    match try_fetch_release_via_api(client, &endpoints.api_latest, &user_agent, cache).await {
        Ok(release) => Ok(release),
        Err(api_err) => {
            log::info!(
                "GitHub API 检查更新未成功，切换至 Web 备用通道: {}",
                api_err
            );
            fetch_release_via_web(
                no_redirect_client,
                client,
                &endpoints.web_latest,
                &endpoints.web_atom,
                &user_agent,
            )
            .await
            .map_err(|web_err| format!("{}；备用通道也失败: {}", api_err, web_err))
        }
    }
}

/// 只读检查 GitHub Releases 最新版本，同时判断是否需要同步更新游戏内 SceneBrowser 插件。
#[tauri::command]
pub async fn check_app_update(app_handle: AppHandle) -> Result<AppUpdateInfo, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let bundled_plugin_version = game_mods::bundled_version();
    let local_plugin_needs_sync = app_handle
        .path()
        .app_data_dir()
        .ok()
        .and_then(|dir| read_settings_file(&dir.join("settings.json")).ok())
        .and_then(|settings| settings.vam_root_path)
        .is_some_and(|root| game_mods::installed_plugin_needs_sync(Path::new(&root)));

    let payload = fetch_latest_release(
        &UpdateEndpoints::official(),
        &current_version,
        global_api_cache(),
    )
    .await?;

    build_update_info(
        &current_version,
        &bundled_plugin_version,
        local_plugin_needs_sync,
        payload,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn compares_semver_versions_accurately() {
        assert_eq!(compare_semver("0.2.0", "0.1.4"), Ordering::Greater);
        assert_eq!(compare_semver("v0.1.10", "0.1.4"), Ordering::Greater);
        assert_eq!(compare_semver("0.1.4", "v0.1.4"), Ordering::Equal);
        assert_eq!(compare_semver("0.2.0-beta.1", "0.2.0"), Ordering::Less);
        assert_eq!(compare_semver("0.1.3", "0.1.4"), Ordering::Less);
    }

    #[test]
    fn detects_app_update_plugin_version_and_sanitizes_release_url() {
        let info = build_update_info(
            "0.1.4",
            "1.2.0",
            false,
            GithubReleaseResponse {
                tag_name: Some("v0.3.0".into()),
                name: Some("VAM Library v0.3.0".into()),
                body: Some("- 新增 FTS5 检索\n- 升级 VaM 管理增强插件 1.3.0 支持标签筛选".into()),
                html_url: Some("https://github.com/xyuqikzz/vam-library/releases/tag/v0.3.0".into()),
                published_at: Some("2026-12-01T10:00:00Z".into()),
            },
        )
        .unwrap();

        assert!(info.has_update);
        assert_eq!(info.latest_version, "0.3.0");
        assert!(info.plugin_update_included);
        assert_eq!(info.latest_plugin_version.as_deref(), Some("1.3.0"));
        assert_eq!(
            info.release_url,
            "https://github.com/xyuqikzz/vam-library/releases/tag/v0.3.0"
        );

        // 非官方域名链接必须回落到固定官方 releases 地址
        let fallback = build_update_info(
            "0.3.0",
            "1.3.0",
            true,
            GithubReleaseResponse {
                tag_name: Some("v0.3.0".into()),
                name: None,
                body: Some("SceneBrowser 1.3.0".into()),
                html_url: Some("https://evil.example/download".into()),
                published_at: None,
            },
        )
        .unwrap();
        assert!(!fallback.has_update);
        assert!(!fallback.plugin_update_included);
        assert!(fallback.local_plugin_needs_sync);
        assert_eq!(fallback.release_url, GITHUB_REPO_RELEASES_URL);
    }

    #[test]
    fn extracts_latest_tag_from_redirect_location() {
        assert_eq!(
            extract_tag_from_latest_location(
                "https://github.com/xyuqikzz/vam-library/releases/tag/v0.1.4"
            )
            .unwrap(),
            (
                "v0.1.4".to_string(),
                "https://github.com/xyuqikzz/vam-library/releases/tag/v0.1.4".to_string()
            )
        );
        assert_eq!(
            extract_tag_from_latest_location(
                "/xyuqikzz/vam-library/releases/tag/v0.2.0?utm=1#notes"
            )
            .unwrap(),
            (
                "v0.2.0".to_string(),
                "https://github.com/xyuqikzz/vam-library/releases/tag/v0.2.0".to_string()
            )
        );
        assert_eq!(
            extract_tag_from_latest_location(
                "https://github.com/xyuqikzz/vam-library/releases/tag/v0.2.0%2Bhotfix"
            )
            .unwrap()
            .0,
            "v0.2.0+hotfix"
        );
        assert!(extract_tag_from_latest_location(
            "https://github.com/xyuqikzz/vam-library/releases"
        )
        .is_err());
        assert!(extract_tag_from_latest_location(
            "https://evil.example/xyuqikzz/vam-library/releases/tag/v9.9.9"
        )
        .is_err());
    }

    #[test]
    fn parses_atom_entries_and_converts_html_release_notes() {
        let sample_atom = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1248717342/v0.3.0-rc.1</id>
    <updated>2026-12-20T01:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/xyuqikzz/vam-library/releases/tag/v0.3.0-rc.1"/>
    <title>VAM Library v0.3.0-rc.1</title>
    <content type="html">&lt;p&gt;预发布测试版本&lt;/p&gt;</content>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1248717342/v0.2.0</id>
    <updated>2026-12-10T08:30:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/xyuqikzz/vam-library/releases/tag/v0.2.0"/>
    <title>VAM Library v0.2.0</title>
    <content type="html">&lt;h1&gt;VAM Library 0.2.0&lt;/h1&gt;
&lt;h2&gt;新增与改进&lt;/h2&gt;
&lt;ul&gt;
&lt;li&gt;升级 VaM 管理增强插件 1.3.0，支持 &amp;lt;场景&amp;gt; &amp;amp; 预设筛选。&lt;/li&gt;
&lt;li&gt;&lt;p&gt;优化 &lt;code&gt;check_app_update&lt;/code&gt; 稳定性。&lt;/p&gt;&lt;/li&gt;
&lt;/ul&gt;</content>
  </entry>
</feed>"#;

        let entries = parse_atom_entries(sample_atom);
        assert_eq!(entries.len(), 2);

        let matched = find_matching_atom_entry(&entries, "v0.2.0").expect("应匹配正式版 v0.2.0");
        assert_eq!(matched.title.as_deref(), Some("VAM Library v0.2.0"));
        assert_eq!(matched.updated.as_deref(), Some("2026-12-10T08:30:00Z"));
        assert!(matched.body.contains("- 升级 VaM 管理增强插件 1.3.0，支持 <场景> & 预设筛选。"));
        assert!(matched.body.contains("- 优化 check_app_update 稳定性。"));

        let (plugin_ver, includes_plugin) = detect_plugin_update(&matched.body, "1.2.0", true);
        assert_eq!(plugin_ver.as_deref(), Some("1.3.0"));
        assert!(includes_plugin);
    }

    #[test]
    fn detects_rate_limit_headers_and_body() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset", "2000000000".parse().unwrap());
        assert_eq!(
            detect_rate_limit_reset(StatusCode::FORBIDDEN, &headers, "", 1900000000),
            Some(2000000000)
        );

        let empty_headers = reqwest::header::HeaderMap::new();
        assert_eq!(
            detect_rate_limit_reset(
                StatusCode::FORBIDDEN,
                &empty_headers,
                r#"{"message":"API rate limit exceeded"}"#,
                1000
            ),
            Some(1000 + DEFAULT_RATE_LIMIT_COOLDOWN_SECS)
        );
        assert_eq!(
            detect_rate_limit_reset(StatusCode::FORBIDDEN, &empty_headers, "access denied", 1000),
            None
        );
        assert_eq!(
            detect_rate_limit_reset(StatusCode::TOO_MANY_REQUESTS, &empty_headers, "", 1000),
            Some(1000 + DEFAULT_RATE_LIMIT_COOLDOWN_SECS)
        );
    }

    /// 启动本地轻量测试服务器，按请求路径和请求头返回指定响应。
    async fn spawn_mock_server<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
    where
        F: Fn(&str, &str) -> String + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                    let resp = handler(path, &req);
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (format!("http://{}", addr), handle)
    }

    fn build_local_test_clients() -> (reqwest::Client, reqwest::Client) {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let no_redirect = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        (client, no_redirect)
    }

    #[tokio::test]
    async fn falls_back_to_web_channel_on_api_403_and_respects_cooldown() {
        let api_hits = Arc::new(AtomicUsize::new(0));
        let api_hits_clone = Arc::clone(&api_hits);
        let reset_ts = Utc::now().timestamp() + 3600;

        let (base_url, server) = spawn_mock_server(move |path, _| match path {
            "/api/latest" => {
                api_hits_clone.fetch_add(1, AtomicOrdering::SeqCst);
                let body = r#"{"message":"API rate limit exceeded"}"#;
                format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    reset_ts,
                    body.len(),
                    body
                )
            }
            "/web/latest" => {
                "HTTP/1.1 302 Found\r\nLocation: https://github.com/xyuqikzz/vam-library/releases/tag/v0.2.0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string()
            }
            "/web/releases.atom" => {
                let atom = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1248717342/v0.2.0</id>
    <updated>2026-12-28T03:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/xyuqikzz/vam-library/releases/tag/v0.2.0"/>
    <title>VAM Library v0.2.0</title>
    <content type="html">&lt;ul&gt;&lt;li&gt;升级 SceneBrowser 1.4.0&lt;/li&gt;&lt;/ul&gt;</content>
  </entry>
</feed>"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/atom+xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    atom.len(),
                    atom
                )
            }
            _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_string(),
        })
        .await;

        let endpoints = UpdateEndpoints {
            api_latest: format!("{}/api/latest", base_url),
            web_latest: format!("{}/web/latest", base_url),
            web_atom: format!("{}/web/releases.atom", base_url),
        };
        let cache = Mutex::new(ApiFetchCache::default());
        let (client, no_redirect) = build_local_test_clients();

        // 首次调用：API 返回 403 限流 -> 自动降级到 Web 通道成功拿到版本与更新日志
        let first = fetch_latest_release_with_clients(
            &client,
            &no_redirect,
            &endpoints,
            "0.1.4",
            &cache,
        )
        .await
        .expect("403 限流后应通过 Web 通道成功返回");
        let first_info = build_update_info("0.1.4", "1.2.0", false, first).unwrap();
        assert!(first_info.has_update);
        assert_eq!(first_info.latest_version, "0.2.0");
        assert_eq!(first_info.release_name, "VAM Library v0.2.0");
        assert!(first_info.release_notes.contains("- 升级 SceneBrowser 1.4.0"));
        assert_eq!(first_info.latest_plugin_version.as_deref(), Some("1.4.0"));
        assert!(first_info.plugin_update_included);
        assert_eq!(api_hits.load(AtomicOrdering::SeqCst), 1);

        // 冷却期内二次调用：直接走 Web 通道，不再重复请求 API
        let second = fetch_latest_release_with_clients(
            &client,
            &no_redirect,
            &endpoints,
            "0.1.4",
            &cache,
        )
        .await
        .expect("冷却期内应直接通过 Web 通道成功返回");
        assert_eq!(second.tag_name.as_deref(), Some("v0.2.0"));
        assert_eq!(api_hits.load(AtomicOrdering::SeqCst), 1);

        server.abort();
    }

    #[tokio::test]
    async fn reuses_etag_cache_on_304_and_tolerates_atom_failure() {
        let (base_url, server) = spawn_mock_server(move |path, req| match path {
            "/api/etag" => {
                if req.to_ascii_lowercase().contains("if-none-match: \"etag-v015\"") {
                    "HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else {
                    let body = r#"{"tag_name":"v0.1.5","name":"VAM Library v0.1.5","body":"修复若干问题","html_url":"https://github.com/xyuqikzz/vam-library/releases/tag/v0.1.5","published_at":"2026-12-28T03:00:00Z"}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"etag-v015\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                }
            }
            "/api/fail" => {
                "HTTP/1.1 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string()
            }
            "/web/latest" => {
                "HTTP/1.1 302 Found\r\nLocation: https://github.com/xyuqikzz/vam-library/releases/tag/v0.1.6\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string()
            }
            "/web/atom-broken" => {
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string()
            }
            _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_string(),
        })
        .await;

        // 1. 验证 ETag + 304 复用缓存
        let etag_endpoints = UpdateEndpoints {
            api_latest: format!("{}/api/etag", base_url),
            web_latest: format!("{}/web/latest", base_url),
            web_atom: format!("{}/web/atom-broken", base_url),
        };
        let etag_cache = Mutex::new(ApiFetchCache::default());
        let (client, no_redirect) = build_local_test_clients();
        let r1 = fetch_latest_release_with_clients(
            &client,
            &no_redirect,
            &etag_endpoints,
            "0.1.4",
            &etag_cache,
        )
        .await
        .unwrap();
        let r2 = fetch_latest_release_with_clients(
            &client,
            &no_redirect,
            &etag_endpoints,
            "0.1.4",
            &etag_cache,
        )
        .await
        .unwrap();
        assert_eq!(r1.tag_name.as_deref(), Some("v0.1.5"));
        assert_eq!(r2.tag_name.as_deref(), Some("v0.1.5"));
        assert_eq!(r2.body.as_deref(), Some("修复若干问题"));

        // 2. 验证 Atom 失败时仍能通过 Web 302 正常返回版本信息
        let broken_atom_endpoints = UpdateEndpoints {
            api_latest: format!("{}/api/fail", base_url),
            web_latest: format!("{}/web/latest", base_url),
            web_atom: format!("{}/web/atom-broken", base_url),
        };
        let fallback_cache = Mutex::new(ApiFetchCache::default());
        let r3 = fetch_latest_release_with_clients(
            &client,
            &no_redirect,
            &broken_atom_endpoints,
            "0.1.4",
            &fallback_cache,
        )
        .await
        .unwrap();
        let info3 = build_update_info("0.1.4", "1.2.0", false, r3).unwrap();
        assert!(info3.has_update);
        assert_eq!(info3.latest_version, "0.1.6");
        assert_eq!(info3.release_name, "v0.1.6");
        assert_eq!(info3.release_notes, "");
        assert_eq!(
            info3.release_url,
            "https://github.com/xyuqikzz/vam-library/releases/tag/v0.1.6"
        );

        server.abort();
    }

    #[tokio::test]
    #[ignore = "需要访问真实 GitHub 网络，手动实测验证用"]
    async fn live_smoke_check_against_official_github() {
        let cache = Mutex::new(ApiFetchCache::default());
        let release = fetch_latest_release(&UpdateEndpoints::official(), "0.1.4", &cache)
            .await
            .expect("实网检查更新应成功返回（即使 API 403 限流也应自动降级成功）");
        let info = build_update_info("0.1.4", "1.0.0", false, release).unwrap();
        println!(
            "live check => latest={}, name={}, url={}, notes_len={}",
            info.latest_version,
            info.release_name,
            info.release_url,
            info.release_notes.len()
        );
        assert!(!info.latest_version.is_empty());
        assert!(info
            .release_url
            .starts_with("https://github.com/xyuqikzz/vam-library/"));
        assert!(!info.release_notes.is_empty());
    }
}
