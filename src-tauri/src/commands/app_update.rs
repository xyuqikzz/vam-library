//! 客户端更新检查（只读访问 GitHub Releases）与 SceneBrowser 插件同步提醒。
use std::cmp::Ordering;
use std::path::Path;

use regex::Regex;
use reqwest::header::{ACCEPT, USER_AGENT};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::commands::game_mods;
use crate::commands::settings::read_settings_file;

const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/xyuqikzz/vam-library/releases/latest";
const GITHUB_REPO_RELEASES_URL: &str = "https://github.com/xyuqikzz/vam-library/releases";

#[derive(Debug, Clone, Deserialize)]
struct GithubReleaseResponse {
    tag_name: Option<String>,
    name: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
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

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .connect_timeout(std::time::Duration::from_secs(6))
        .build()
        .map_err(|e| format!("初始化网络客户端失败: {}", e))?;

    let response = client
        .get(GITHUB_LATEST_RELEASE_API)
        .header(USER_AGENT, format!("vam-library/{}", current_version))
        .header(ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("无法连接到 GitHub Releases: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "GitHub Releases 返回错误状态码: {}",
            response.status()
        ));
    }

    let payload = response
        .json::<GithubReleaseResponse>()
        .await
        .map_err(|e| format!("解析 GitHub Release 信息失败: {}", e))?;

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
}
