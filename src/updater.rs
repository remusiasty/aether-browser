use crate::version::{
    APP_VERSION, BUILD_COMMIT, REPO_API_MAIN_COMMIT, REPO_API_RELEASES_LATEST, REPO_API_TAGS,
    REPO_URL, is_newer_version,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubReleaseInfo {
    pub tag_name: String,
    pub clean_version: String,
    pub title: String,
    pub html_url: String,
    pub published_at: String,
    pub body: String,
    pub windows_installer_url: Option<String>,
    pub windows_installer_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainBranchCommitInfo {
    pub sha: String,
    pub short_sha: String,
    pub message: String,
    pub date: String,
    pub html_url: String,
    pub changed_vs_last: bool,
    pub changed_vs_build: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheckResult {
    pub checked_at_unix: i64,
    pub current_version: String,
    pub build_commit: String,
    pub latest_release: Option<GitHubReleaseInfo>,
    pub update_available: bool,
    pub release_status_note: String,
    pub main_commit: Option<MainBranchCommitInfo>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdaterUiState {
    pub checking: bool,
    pub downloading: bool,
    pub result: Option<UpdateCheckResult>,
    pub downloaded_installer: Option<PathBuf>,
    pub status_message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ApiReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ApiCommitAuthor {
    #[serde(default)]
    date: String,
}

#[derive(Debug, Deserialize)]
struct ApiCommitInner {
    #[serde(default)]
    message: String,
    #[serde(default)]
    author: Option<ApiCommitAuthor>,
}

#[derive(Debug, Deserialize)]
struct ApiCommit {
    sha: String,
    #[serde(default)]
    html_url: String,
    commit: ApiCommitInner,
}

#[derive(Debug, Deserialize)]
struct ApiTag {
    name: String,
}

/// Picks the newest version tag from GitHub `/tags` JSON (used when no formal Release is attached yet).
pub fn parse_github_tags_newest(
    json_str: &str,
    current_ver: &str,
) -> Result<Option<String>, String> {
    let tags: Vec<ApiTag> =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub tags JSON: {e}"))?;
    let mut best: Option<String> = None;
    for t in tags {
        if is_newer_version(&t.name, best.as_deref().unwrap_or(current_ver)) {
            best = Some(t.name);
        }
    }
    Ok(best)
}

/// Validates that an update release or installer download URL uses HTTPS on GitHub hosts.
pub fn is_trusted_github_asset_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://github.com/remusiasty/aether-browser/")
        || lower.starts_with("https://api.github.com/repos/remusiasty/aether-browser/")
        || lower.starts_with("https://objects.githubusercontent.com/")
        || lower.starts_with("https://release-assets.githubusercontent.com/")
        || lower.starts_with("https://github-releases.githubusercontent.com/")
}

pub fn parse_github_release_json(json_str: &str) -> Result<GitHubReleaseInfo, String> {
    let api: ApiRelease =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    let clean_version = api
        .tag_name
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .to_owned();
    let title = api
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&api.tag_name)
        .to_owned();
    let installer = api
        .assets
        .iter()
        .find(|a| {
            let n = a.name.to_ascii_lowercase();
            (n.ends_with(".exe") || n.ends_with(".msi"))
                && is_trusted_github_asset_url(&a.browser_download_url)
        })
        .or_else(|| {
            api.assets.iter().find(|a| {
                a.name.to_ascii_lowercase().ends_with(".zip")
                    && is_trusted_github_asset_url(&a.browser_download_url)
            })
        });

    Ok(GitHubReleaseInfo {
        tag_name: api.tag_name,
        clean_version,
        title,
        html_url: if api.html_url.is_empty() {
            format!("{REPO_URL}/releases")
        } else {
            api.html_url
        },
        published_at: api.published_at.unwrap_or_default(),
        body: api.body.unwrap_or_default(),
        windows_installer_url: installer.map(|a| a.browser_download_url.clone()),
        windows_installer_name: installer.map(|a| a.name.clone()),
    })
}

pub fn parse_github_main_commit_json(
    json_str: &str,
    last_known_sha: Option<&str>,
    build_commit: &str,
) -> Result<MainBranchCommitInfo, String> {
    let api: ApiCommit =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub commit JSON: {e}"))?;
    let short_sha: String = api.sha.chars().take(7).collect();
    let first_line = api
        .commit
        .message
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    let date = api
        .commit
        .author
        .as_ref()
        .map(|a| a.date.clone())
        .unwrap_or_default();
    let changed_vs_last = last_known_sha
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some_and(|prev| {
            !api.sha.eq_ignore_ascii_case(prev) && !short_sha.eq_ignore_ascii_case(prev)
        });
    let build_clean = build_commit.trim();
    let changed_vs_build = !build_clean.is_empty()
        && !build_clean.eq_ignore_ascii_case("main")
        && !build_clean.eq_ignore_ascii_case("dev")
        && !api.sha.starts_with(build_clean)
        && !short_sha.eq_ignore_ascii_case(build_clean);

    Ok(MainBranchCommitInfo {
        sha: api.sha,
        short_sha,
        message: first_line,
        date,
        html_url: if api.html_url.is_empty() {
            format!("{REPO_URL}/commits/main")
        } else {
            api.html_url
        },
        changed_vs_last,
        changed_vs_build,
    })
}

/// Checks GitHub Releases (`/releases/latest`) AND the remote `main` branch commit head.
pub fn check_github_updates(last_known_main_sha: Option<&str>) -> UpdateCheckResult {
    let checked_at_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut latest_release = None;
    let mut update_available = false;
    let mut release_note = String::new();
    let mut err_notes: Vec<String> = Vec::new();

    match http_get_bytes(
        REPO_API_RELEASES_LATEST,
        "application/vnd.github+json",
        512 * 1024,
    ) {
        Ok((200, body)) => match String::from_utf8(body)
            .map_err(|e| e.to_string())
            .and_then(|s| parse_github_release_json(&s))
        {
            Ok(rel) => {
                update_available = is_newer_version(&rel.clean_version, APP_VERSION);
                release_note = if update_available {
                    format!(
                        "New GitHub Release {} available (current {APP_VERSION})",
                        rel.tag_name
                    )
                } else {
                    format!(
                        "Up to date on v{APP_VERSION} (latest release: {})",
                        rel.tag_name
                    )
                };
                latest_release = Some(rel);
            }
            Err(e) => err_notes.push(e),
        },
        Ok((404, _)) => {
            // If no formal GitHub Release has been published yet, check GitHub tags (e.g. `0.1.0-fix`) cleanly.
            let mut tag_hit: Option<String> = None;
            if let Ok((200, tbody)) =
                http_get_bytes(REPO_API_TAGS, "application/vnd.github+json", 256 * 1024)
                && let Ok(tstr) = String::from_utf8(tbody)
                && let Ok(Some(newer_tag)) = parse_github_tags_newest(&tstr, APP_VERSION)
            {
                tag_hit = Some(newer_tag);
            }
            if let Some(tag) = tag_hit {
                let clean = tag
                    .trim()
                    .trim_start_matches('v')
                    .trim_start_matches('V')
                    .to_owned();
                update_available = true;
                release_note = format!(
                    "New version {tag} tagged on GitHub (current {APP_VERSION}); publish release assets to enable 1-click install."
                );
                latest_release = Some(GitHubReleaseInfo {
                    tag_name: tag.clone(),
                    clean_version: clean,
                    title: format!("Tag {tag}"),
                    html_url: format!("{REPO_URL}/releases/tag/{tag}"),
                    published_at: String::new(),
                    body: String::new(),
                    windows_installer_url: None,
                    windows_installer_name: None,
                });
            } else {
                release_note = format!(
                    "No GitHub Releases published yet on remusiasty/aether-browser (running v{APP_VERSION})."
                );
            }
        }
        Ok((status, _)) => {
            err_notes.push(format!("GitHub Releases API returned HTTP {status}"));
        }
        Err(e) => err_notes.push(format!("Release check failed: {e}")),
    }

    let mut main_commit = None;
    match http_get_bytes(
        REPO_API_MAIN_COMMIT,
        "application/vnd.github+json",
        512 * 1024,
    ) {
        Ok((200, body)) => match String::from_utf8(body)
            .map_err(|e| e.to_string())
            .and_then(|s| parse_github_main_commit_json(&s, last_known_main_sha, BUILD_COMMIT))
        {
            Ok(commit) => {
                main_commit = Some(commit);
            }
            Err(e) => err_notes.push(e),
        },
        Ok((404, _)) | Ok((409, _)) => {
            if latest_release.is_none() {
                release_note = format!(
                    "No public release/branch visible for remusiasty/aether-browser (running v{APP_VERSION}; repo may be Private or have no GitHub Release yet)."
                );
            }
        }
        Ok((status, _)) => {
            err_notes.push(format!("GitHub main branch check returned HTTP {status}"));
        }
        Err(e) => err_notes.push(format!("main branch check failed: {e}")),
    }

    let error = (!err_notes.is_empty()).then(|| err_notes.join(" • "));
    UpdateCheckResult {
        checked_at_unix,
        current_version: APP_VERSION.to_owned(),
        build_commit: BUILD_COMMIT.to_owned(),
        latest_release,
        update_available,
        release_status_note: release_note,
        main_commit,
        error,
    }
}

/// Downloads a verified GitHub release installer asset safely into `%TEMP%`.
pub fn download_update_installer(url: &str, file_name: &str) -> Result<PathBuf, String> {
    if !is_trusted_github_asset_url(url) {
        return Err(
            "Blocked untrusted update download URL (HTTPS GitHub asset required)".to_owned(),
        );
    }
    let clean_name: String = file_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let final_name = if clean_name.is_empty() {
        "AetherBrowserSetup-update.exe".to_owned()
    } else {
        format!("AetherBrowser-Update-{clean_name}")
    };
    let (status, bytes) = http_get_bytes(url, "application/octet-stream", 280 * 1024 * 1024)?;
    if status != 200 || bytes.is_empty() {
        return Err(format!("Update download failed with HTTP {status}"));
    }
    let target = std::env::temp_dir().join(final_name);
    std::fs::write(&target, &bytes).map_err(|e| format!("Failed writing update file: {e}"))?;
    Ok(target)
}

fn split_https_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .ok_or_else(|| "Only HTTPS URLs are permitted for updates".to_owned())?;
    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err("Missing host in HTTPS URL".to_owned());
    }
    let (host, port) = if let Some((h, p_str)) = authority.rsplit_once(':') {
        let p = p_str
            .parse::<u16>()
            .map_err(|_| "Invalid port in HTTPS URL".to_owned())?;
        (h.to_owned(), p)
    } else {
        (authority.to_owned(), 443)
    };
    Ok((host, port, path_part.to_owned()))
}

#[cfg(target_os = "windows")]
fn http_get_bytes(url: &str, accept: &str, max_bytes: usize) -> Result<(u16, Vec<u8>), String> {
    use core::ffi::c_void;
    use windows_sys::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
        WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    };

    struct HandleGuard(*mut c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Valid WinHTTP handle created by WinHttpOpen/Connect/OpenRequest.
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let (host, port, path_and_query) = split_https_url(url)?;
    let ua = to_wide(&format!("AetherBrowser/{APP_VERSION}"));
    let host_w = to_wide(&host);
    let verb_w = to_wide("GET");
    let path_w = to_wide(&path_and_query);
    let hdr_w = to_wide(&format!(
        "Accept: {accept}\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
    ));

    // SAFETY: Standard WinHTTP synchronous HTTPS request with OS certificate validation active.
    unsafe {
        let session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".to_owned());
        }
        let _s_guard = HandleGuard(session);
        let _ = WinHttpSetTimeouts(session, 8000, 10000, 15000, 30000);

        let conn = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if conn.is_null() {
            return Err("WinHttpConnect failed".to_owned());
        }
        let _c_guard = HandleGuard(conn);

        let req = WinHttpOpenRequest(
            conn,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if req.is_null() {
            return Err("WinHttpOpenRequest failed".to_owned());
        }
        let _r_guard = HandleGuard(req);

        let _ = WinHttpAddRequestHeaders(req, hdr_w.as_ptr(), u32::MAX, 0);
        if WinHttpSendRequest(req, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
            return Err("Network request to GitHub failed (offline or TLS error)".to_owned());
        }
        if WinHttpReceiveResponse(req, std::ptr::null_mut()) == 0 {
            return Err("Did not receive HTTP response from GitHub".to_owned());
        }

        let mut status_code: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&raw mut status_code).cast(),
            &raw mut status_len,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err("Failed reading HTTP status code".to_owned());
        }

        let mut out = Vec::new();
        let mut chunk = vec![0u8; 32 * 1024];
        loop {
            let mut read_len: u32 = 0;
            if WinHttpReadData(
                req,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &raw mut read_len,
            ) == 0
            {
                return Err("WinHttpReadData interrupted".to_owned());
            }
            if read_len == 0 {
                break;
            }
            if out.len().saturating_add(read_len as usize) > max_bytes {
                return Err("Update payload exceeded size safety limit".to_owned());
            }
            out.extend_from_slice(&chunk[..read_len as usize]);
        }
        Ok((status_code as u16, out))
    }
}

#[cfg(not(target_os = "windows"))]
fn http_get_bytes(url: &str, accept: &str, max_bytes: usize) -> Result<(u16, Vec<u8>), String> {
    let _ = split_https_url(url)?;
    let output = std::process::Command::new("curl")
        .args([
            "-sSL",
            "-H",
            &format!("Accept: {accept}"),
            "-H",
            &format!("User-Agent: AetherBrowser/{APP_VERSION}"),
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(|e| format!("Failed invoking curl: {e}"))?;
    let stdout = output.stdout;
    if stdout.len() > max_bytes + 16 {
        return Err("Update payload exceeded size safety limit".to_owned());
    }
    let Some(pos) = stdout.iter().rposition(|&b| b == b'\n') else {
        return Err("Missing HTTP status line from curl".to_owned());
    };
    let status_str = String::from_utf8_lossy(&stdout[pos + 1..])
        .trim()
        .to_owned();
    let code = status_str
        .parse::<u16>()
        .map_err(|_| format!("Invalid HTTP status {status_str}"))?;
    Ok((code, stdout[..pos].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_release_and_picks_trusted_installer_asset() -> Result<(), String> {
        let json = r#"{
            "tag_name": "v0.1.1",
            "name": "Aether Browser 0.1.1",
            "html_url": "https://github.com/remusiasty/aether-browser/releases/tag/v0.1.1",
            "published_at": "2026-12-28T10:00:00Z",
            "body": "Bug fixes and stability polish",
            "assets": [
                {
                    "name": "AetherBrowserSetup-0.1.1-win64.exe",
                    "browser_download_url": "https://github.com/remusiasty/aether-browser/releases/download/v0.1.1/AetherBrowserSetup-0.1.1-win64.exe"
                }
            ]
        }"#;
        let parsed = parse_github_release_json(json)?;
        assert_eq!(parsed.clean_version, "0.1.1");
        assert!(is_newer_version(&parsed.clean_version, "0.1.0"));
        assert_eq!(
            parsed.windows_installer_name.as_deref(),
            Some("AetherBrowserSetup-0.1.1-win64.exe")
        );

        let hotfix_json = r#"{
            "tag_name": "0.1.0-fix",
            "name": "Aether Browser 0.1.0-fix",
            "html_url": "https://github.com/remusiasty/aether-browser/releases/tag/0.1.0-fix",
            "assets": [{
                "name": "AetherBrowserSetup-0.1.0-fix-win64.exe",
                "browser_download_url": "https://github.com/remusiasty/aether-browser/releases/download/0.1.0-fix/AetherBrowserSetup-0.1.0-fix-win64.exe"
            }]
        }"#;
        let hotfix = parse_github_release_json(hotfix_json)?;
        assert!(is_newer_version(&hotfix.clean_version, "0.1.0"));

        let tags_json = r#"[{"name":"0.1.0"},{"name":"0.1.0-fix"}]"#;
        assert_eq!(
            parse_github_tags_newest(tags_json, "0.1.0")?.as_deref(),
            Some("0.1.0-fix")
        );
        Ok(())
    }

    #[test]
    fn detects_main_branch_commit_changes_and_rejects_untrusted_urls() -> Result<(), String> {
        let commit_json = r#"{
            "sha": "abcdef1234567890",
            "html_url": "https://github.com/remusiasty/aether-browser/commit/abcdef1234567890",
            "commit": {
                "message": "Bump version to 0.1.1\n\nDetails",
                "author": { "date": "2026-12-28T12:00:00Z" }
            }
        }"#;
        let info = parse_github_main_commit_json(commit_json, Some("1111111"), "1111111")?;
        assert_eq!(info.short_sha, "abcdef1");
        assert_eq!(info.message, "Bump version to 0.1.1");
        assert!(info.changed_vs_last);
        assert!(info.changed_vs_build);

        assert!(is_trusted_github_asset_url(
            "https://github.com/remusiasty/aether-browser/releases/download/v0.1.1/setup.exe"
        ));
        assert!(is_trusted_github_asset_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_trusted_github_asset_url("http://github.com/evil.exe"));
        assert!(!is_trusted_github_asset_url(
            "https://evil.example/setup.exe"
        ));
        Ok(())
    }
}
