use crate::config::UpdateChannel;
use crate::version::{
    APP_VERSION, BUILD_COMMIT, REPO_API_RELEASES_LATEST, REPO_API_RELEASES_LIST, REPO_API_TAGS,
    REPO_URL, branch_commit_api_url, is_newer_version,
};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubReleaseInfo {
    pub tag_name: String,
    pub clean_version: String,
    pub title: String,
    pub html_url: String,
    pub published_at: String,
    pub body: String,
    pub prerelease: bool,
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
    pub channel: UpdateChannel,
    pub branch_name: String,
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
    pub download_progress: Option<(u64, Option<u64>)>,
    pub source_updating: bool,
    pub source_status: Option<String>,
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
    draft: bool,
    #[serde(default)]
    prerelease: bool,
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
#[serde(untagged)]
enum ApiCommitOrList {
    List(Vec<ApiCommit>),
    Single(ApiCommit),
}

#[derive(Debug, Deserialize)]
struct ApiTag {
    name: String,
}

/// Picks the newest channel-compatible version tag from GitHub `/tags` JSON.
pub fn parse_github_tags_newest(
    json_str: &str,
    current_ver: &str,
    channel: UpdateChannel,
) -> Result<Option<String>, String> {
    let tags: Vec<ApiTag> =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub tags JSON: {e}"))?;
    let mut best: Option<String> = None;
    for t in tags {
        let clean = t
            .name
            .trim()
            .trim_start_matches('v')
            .trim_start_matches('V');
        if !channel.allows_release(clean, false) {
            continue;
        }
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

/// Returns the GitHub HTTPS zip archive URL for updating a source branch (`dev` or `beta`).
pub fn branch_source_archive_url(branch: &str) -> String {
    format!("{REPO_URL}/archive/refs/heads/{branch}.zip")
}

/// Validates that a source-archive download URL points strictly to our GitHub branch archive over HTTPS.
pub fn is_trusted_github_source_archive_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("https://github.com/remusiasty/aether-browser/archive/refs/heads/")
        && lower.ends_with(".zip")
}

/// Returns whether `dir` looks like an Aether Browser Rust source checkout (`Cargo.toml` for `aether-browser`).
pub fn is_aether_source_dir(dir: &Path) -> bool {
    let toml = dir.join("Cargo.toml");
    if !toml.is_file() {
        return false;
    }
    std::fs::read_to_string(toml)
        .map(|s| s.contains("name = \"aether-browser\""))
        .unwrap_or(false)
}

/// Default managed source checkout/archive folder under `%LOCALAPPDATA%\AetherBrowser\source\<branch>`.
pub fn default_managed_source_dir(branch: &str) -> PathBuf {
    crate::platform::app_data_dir().join("source").join(branch)
}

/// Detects an existing local Aether Browser source repository (`git` + `Cargo.toml`) or managed checkout.
pub fn detect_source_repo_dir(preferred: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if is_aether_source_dir(&p) {
            return Some(p);
        }
    }
    let mut seeds = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        seeds.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        seeds.push(dir.to_path_buf());
    }
    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR") {
        seeds.push(PathBuf::from(manifest));
    }
    for seed in seeds {
        let mut cur: Option<&Path> = Some(seed.as_path());
        for _ in 0..6 {
            let Some(dir) = cur else { break };
            if dir.join(".git").exists() && is_aether_source_dir(dir) {
                return Some(dir.to_path_buf());
            }
            cur = dir.parent();
        }
    }
    None
}

fn run_hidden_command_capture(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
) -> Result<(bool, String, String), String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Failed invoking {program}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Ok((out.status.success(), stdout, stderr))
}

/// Reads `(branch, full_sha)` from a local git repository without flashing a console window.
pub fn current_local_git_head(repo_dir: &Path) -> Option<(String, String)> {
    if !repo_dir.join(".git").exists() {
        return None;
    }
    let (ok_b, branch, _) = run_hidden_command_capture(
        "git",
        &["rev-parse", "--abbrev-ref", "HEAD"],
        Some(repo_dir),
    )
    .ok()?;
    let (ok_s, sha, _) =
        run_hidden_command_capture("git", &["rev-parse", "HEAD"], Some(repo_dir)).ok()?;
    if ok_b && ok_s && !sha.is_empty() {
        Some((branch, sha))
    } else {
        None
    }
}

fn api_release_to_info(api: ApiRelease) -> GitHubReleaseInfo {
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
    let installer = if cfg!(target_os = "windows") {
        api.assets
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
            })
    } else {
        let deb_arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        };
        api.assets
            .iter()
            .find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with(".deb")
                    && n.contains(deb_arch)
                    && is_trusted_github_asset_url(&a.browser_download_url)
            })
            .or_else(|| {
                api.assets.iter().find(|a| {
                    let n = a.name.to_ascii_lowercase();
                    n.ends_with(".deb") && is_trusted_github_asset_url(&a.browser_download_url)
                })
            })
            .or_else(|| {
                api.assets.iter().find(|a| {
                    let n = a.name.to_ascii_lowercase();
                    (n.ends_with(".appimage") || n.ends_with(".tar.gz"))
                        && is_trusted_github_asset_url(&a.browser_download_url)
                })
            })
    };

    GitHubReleaseInfo {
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
        prerelease: api.prerelease,
        windows_installer_url: installer.map(|a| a.browser_download_url.clone()),
        windows_installer_name: installer.map(|a| a.name.clone()),
    }
}

pub fn parse_github_release_json(json_str: &str) -> Result<GitHubReleaseInfo, String> {
    let api: ApiRelease =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    Ok(api_release_to_info(api))
}

/// Picks the newest non-draft release from GitHub `/releases?per_page=10` matching the chosen branch channel.
pub fn parse_github_releases_best(
    json_str: &str,
    channel: UpdateChannel,
) -> Result<Option<GitHubReleaseInfo>, String> {
    let list: Vec<ApiRelease> = serde_json::from_str(json_str)
        .map_err(|e| format!("Invalid GitHub releases list JSON: {e}"))?;
    let mut best: Option<GitHubReleaseInfo> = None;
    for api in list {
        if api.draft {
            continue;
        }
        let info = api_release_to_info(api);
        if !channel.allows_release(&info.clean_version, info.prerelease) {
            continue;
        }
        match &best {
            None => best = Some(info),
            Some(prev) => {
                if is_newer_version(&info.clean_version, &prev.clean_version)
                    || (info.clean_version == prev.clean_version
                        && info.windows_installer_url.is_some()
                        && prev.windows_installer_url.is_none())
                {
                    best = Some(info);
                }
            }
        }
    }
    Ok(best)
}

pub fn parse_github_main_commit_json(
    json_str: &str,
    last_known_sha: Option<&str>,
    build_commit: &str,
) -> Result<MainBranchCommitInfo, String> {
    let api = match serde_json::from_str::<ApiCommitOrList>(json_str)
        .map_err(|e| format!("Invalid GitHub commit JSON: {e}"))?
    {
        ApiCommitOrList::Single(c) => c,
        ApiCommitOrList::List(list) => list
            .into_iter()
            .next()
            .ok_or_else(|| "GitHub branch has no commits yet".to_owned())?,
    };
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

/// Checks GitHub Releases (for Stable `main`) or source branch head (for `Dev` and `Beta`).
#[allow(dead_code)]
pub fn check_github_updates(
    channel: UpdateChannel,
    last_known_sha: Option<&str>,
) -> UpdateCheckResult {
    check_github_updates_with_source(channel, last_known_sha, None)
}

/// Checks GitHub Releases (for Stable `main`) or source branch head (`Dev` / `Beta`)
/// using an optional user-selected `preferred_source_dir`.
pub fn check_github_updates_with_source(
    channel: UpdateChannel,
    last_known_sha: Option<&str>,
    preferred_source_dir: Option<&str>,
) -> UpdateCheckResult {
    let checked_at_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let branch_name = channel.branch_name().to_owned();

    let mut latest_release = None;
    let mut update_available = false;
    let mut release_note = String::new();
    let mut err_notes: Vec<String> = Vec::new();

    if !channel.is_source_channel() {
        // Stable (`main`) uses binary GitHub Releases / installers.
        match http_get_bytes(
            REPO_API_RELEASES_LIST,
            "application/vnd.github+json",
            4 * 1024 * 1024,
        ) {
            Ok((200, rbody)) => {
                if let Ok(rstr) = String::from_utf8(rbody) {
                    match parse_github_releases_best(&rstr, channel) {
                        Ok(Some(rel)) => {
                            update_available = is_newer_version(&rel.clean_version, APP_VERSION);
                            release_note = if update_available {
                                format!(
                                    "New {} Release {} available (current {APP_VERSION})",
                                    channel.display_label(),
                                    rel.tag_name
                                )
                            } else {
                                format!(
                                    "Up to date on v{APP_VERSION} ({} release: {})",
                                    channel.display_label(),
                                    rel.tag_name
                                )
                            };
                            latest_release = Some(rel);
                        }
                        Ok(None) => {}
                        Err(e) => err_notes.push(e),
                    }
                }
            }
            Ok((404, _)) => {}
            Ok((status, _)) => {
                err_notes.push(format!("GitHub Releases API returned HTTP {status}"))
            }
            Err(e) => err_notes.push(format!("Release check failed: {e}")),
        }

        // Also probe `/releases/latest` when on Stable if list yielded nothing.
        if latest_release.is_none()
            && let Ok((200, body)) = http_get_bytes(
                REPO_API_RELEASES_LATEST,
                "application/vnd.github+json",
                4 * 1024 * 1024,
            )
            && let Ok(s) = String::from_utf8(body)
            && let Ok(rel) = parse_github_release_json(&s)
            && channel.allows_release(&rel.clean_version, rel.prerelease)
        {
            update_available = is_newer_version(&rel.clean_version, APP_VERSION);
            release_note = if update_available {
                format!(
                    "New Stable Release {} available (current {APP_VERSION})",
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

        // Tag fallback when no formal GitHub Release exists yet on Stable.
        if latest_release.is_none() {
            if let Ok((200, tbody)) = http_get_bytes(
                REPO_API_TAGS,
                "application/vnd.github+json",
                2 * 1024 * 1024,
            ) && let Ok(tstr) = String::from_utf8(tbody)
                && let Ok(Some(newer_tag)) = parse_github_tags_newest(&tstr, APP_VERSION, channel)
            {
                let clean = newer_tag
                    .trim()
                    .trim_start_matches('v')
                    .trim_start_matches('V')
                    .to_owned();
                update_available = true;
                let pkg_hint = if cfg!(target_os = "windows") {
                    "Install Package (.exe)"
                } else {
                    "Install Package"
                };
                release_note = format!(
                    "New {} version {newer_tag} tagged on GitHub (current {APP_VERSION}); attach a release installer or select {pkg_hint}.",
                    channel.display_label()
                );
                latest_release = Some(GitHubReleaseInfo {
                    tag_name: newer_tag.clone(),
                    clean_version: clean,
                    title: format!("Tag {newer_tag}"),
                    html_url: format!("{REPO_URL}/releases/tag/{newer_tag}"),
                    published_at: String::new(),
                    body: String::new(),
                    prerelease: false,
                    windows_installer_url: None,
                    windows_installer_name: None,
                });
            } else if release_note.is_empty() {
                release_note = format!(
                    "No {} Releases published yet on remusiasty/aether-browser (running v{APP_VERSION}).",
                    channel.display_label()
                );
            }
        }
    }

    let local_head =
        detect_source_repo_dir(preferred_source_dir).and_then(|d| current_local_git_head(&d));
    let mut main_commit = None;
    let branch_api = branch_commit_api_url(&branch_name);
    match http_get_bytes(&branch_api, "application/vnd.github+json", 4 * 1024 * 1024) {
        Ok((200, body)) => match String::from_utf8(body)
            .map_err(|e| e.to_string())
            .and_then(|s| parse_github_main_commit_json(&s, last_known_sha, BUILD_COMMIT))
        {
            Ok(commit) => {
                if channel.is_source_channel() {
                    let local_matches_branch = local_head.as_ref().is_some_and(|(b, sha)| {
                        b == &branch_name && sha.eq_ignore_ascii_case(&commit.sha)
                    });
                    update_available = !local_matches_branch
                        && (local_head
                            .as_ref()
                            .is_some_and(|(_, sha)| !sha.eq_ignore_ascii_case(&commit.sha))
                            || commit.changed_vs_build
                            || commit.changed_vs_last);
                    release_note = if update_available {
                        format!(
                            "Source update available on '{}' ({}) — ready to pull & rebuild with Cargo.",
                            branch_name, commit.short_sha
                        )
                    } else {
                        format!(
                            "Source branch '{}' is up to date at {} (you can rebuild from source anytime).",
                            branch_name, commit.short_sha
                        )
                    };
                }
                main_commit = Some(commit);
            }
            Err(e) => err_notes.push(e),
        },
        Ok((404, _)) | Ok((409, _)) | Ok((422, _)) => {
            if channel.is_source_channel() {
                release_note = format!(
                    "Remote branch '{branch_name}' has no commits pushed yet on GitHub; you can still update/rebuild from your local source checkout."
                );
            } else if latest_release.is_none() {
                release_note = format!(
                    "No public release/branch visible for remusiasty/aether-browser (running v{APP_VERSION}; repo may be Private or have no GitHub Release yet)."
                );
            }
        }
        Ok((status, _)) => {
            err_notes.push(format!(
                "GitHub {branch_name} branch check returned HTTP {status}"
            ));
        }
        Err(e) => err_notes.push(format!("{branch_name} branch check failed: {e}")),
    }

    if channel.is_source_channel() && release_note.is_empty() {
        release_note = format!(
            "Source-code update channel tracking '{branch_name}' (builds with Cargo — no binary downloads)."
        );
    }

    let error = (!err_notes.is_empty()).then(|| err_notes.join(" • "));
    UpdateCheckResult {
        checked_at_unix,
        channel,
        branch_name,
        current_version: APP_VERSION.to_owned(),
        build_commit: BUILD_COMMIT.to_owned(),
        latest_release,
        update_available,
        release_status_note: release_note,
        main_commit,
        error,
    }
}

/// Prepared source-code checkout & rebuild plan for `Dev` and `Beta` channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceUpdatePlan {
    pub branch: String,
    pub source_dir: PathBuf,
    pub commit_short: String,
    pub install_dir: Option<PathBuf>,
    pub relaunch_exe: PathBuf,
}

fn move_extracted_source_dir(stage: &Path, dest_dir: &Path) -> Result<(), String> {
    let inner = std::fs::read_dir(stage)
        .map_err(|e| format!("Failed reading extracted source directory: {e}"))?
        .flatten()
        .map(|e| e.path())
        .find(|p| is_aether_source_dir(p))
        .ok_or_else(|| "Downloaded GitHub source archive contained no Cargo.toml".to_owned())?;

    let _ = std::fs::remove_dir_all(dest_dir);
    if let Some(parent) = dest_dir.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::rename(&inner, dest_dir).is_err() {
        copy_dir_recursive(&inner, dest_dir)?;
    }
    let _ = std::fs::remove_dir_all(stage);
    Ok(())
}

#[cfg(target_os = "windows")]
fn extract_github_source_zip(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let stage = std::env::temp_dir().join("AetherBrowser-Source-Extract");
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage)
        .map_err(|e| format!("Failed creating source extraction staging dir: {e}"))?;
    let status = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "Expand-Archive -LiteralPath $args[0] -DestinationPath $args[1] -Force",
        ])
        .arg(zip_path)
        .arg(&stage)
        .status()
        .map_err(|e| format!("Failed running source extractor: {e}"))?;
    if !status.success() {
        return Err("Failed extracting downloaded source archive".to_owned());
    }
    move_extracted_source_dir(&stage, dest_dir)
}

#[cfg(not(target_os = "windows"))]
fn extract_github_source_zip(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let stage = std::env::temp_dir().join("AetherBrowser-Source-Extract");
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage)
        .map_err(|e| format!("Failed creating source extraction staging dir: {e}"))?;

    let unzipped = std::process::Command::new("unzip")
        .arg("-q")
        .arg("-o")
        .arg(zip_path)
        .arg("-d")
        .arg(&stage)
        .status()
        .is_ok_and(|s| s.success());
    if !unzipped {
        let py_ok = std::process::Command::new("python3")
            .args(["-m", "zipfile", "-e"])
            .arg(zip_path)
            .arg(&stage)
            .status()
            .is_ok_and(|s| s.success());
        if !py_ok {
            return Err(
                "Failed extracting downloaded source archive (requires `unzip` or `python3`)"
                    .to_owned(),
            );
        }
    }
    move_extracted_source_dir(&stage, dest_dir)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("Failed creating {}: {e}", dst.display()))?;
    let entries =
        std::fs::read_dir(src).map_err(|e| format!("Failed reading {}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|e| {
                format!("Failed copying {} -> {}: {e}", from.display(), to.display())
            })?;
        }
    }
    Ok(())
}

/// Syncs `Dev` or `Beta` source code from GitHub (via `git` or HTTPS source zip, never binary `.exe`s)
/// and produces a rebuild/relaunch plan.
pub fn prepare_source_update_with_progress<F>(
    channel: UpdateChannel,
    preferred_source_dir: Option<&str>,
    mut on_status: F,
) -> Result<SourceUpdatePlan, String>
where
    F: FnMut(&str),
{
    if !channel.is_source_channel() {
        return Err(
            "Source-code updates are enabled for Dev and Beta; Stable uses binary releases."
                .to_owned(),
        );
    }
    let branch = channel.branch_name();

    on_status("Checking local Rust/Cargo toolchain…");
    let (cargo_ok, _, cargo_err) = run_hidden_command_capture("cargo", &["--version"], None)?;
    if !cargo_ok {
        return Err(format!(
            "Cargo toolchain is required to build {branch} from source ({cargo_err})"
        ));
    }

    let managed_dir = default_managed_source_dir(branch);
    let git_available = run_hidden_command_capture("git", &["--version"], None)
        .map(|(ok, _, _)| ok)
        .unwrap_or(false);

    let existing_repo = detect_source_repo_dir(preferred_source_dir).or_else(|| {
        (managed_dir.join(".git").exists() && is_aether_source_dir(&managed_dir))
            .then_some(managed_dir.clone())
    });

    let (source_dir, commit_short) = if let Some(repo) = existing_repo {
        if git_available {
            on_status(&format!("Inspecting git checkout at {}…", repo.display()));
            let (stat_ok, dirty_out, stat_err) =
                run_hidden_command_capture("git", &["status", "--porcelain"], Some(&repo))?;
            if !stat_ok {
                return Err(format!("git status failed: {stat_err}"));
            }
            if !dirty_out.is_empty() {
                return Err(format!(
                    "Uncommitted local changes in {}; commit or stash them before updating branch '{branch}'.",
                    repo.display()
                ));
            }
            on_status(&format!("Fetching origin/{branch}…"));
            let (fetch_ok, _, fetch_err) =
                run_hidden_command_capture("git", &["fetch", "origin", branch], Some(&repo))?;
            if !fetch_ok {
                return Err(format!("Failed fetching origin/{branch}: {fetch_err}"));
            }
            let (cur_b, _) = current_local_git_head(&repo).unwrap_or_default();
            if cur_b != branch {
                let target_ref = format!("origin/{branch}");
                let (chk_ok, _, chk_err) = run_hidden_command_capture(
                    "git",
                    &["checkout", "-B", branch, &target_ref],
                    Some(&repo),
                )?;
                if !chk_ok {
                    return Err(format!("Failed switching to {branch}: {chk_err}"));
                }
            } else {
                let target_ref = format!("origin/{branch}");
                let (ff_ok, _, ff_err) = run_hidden_command_capture(
                    "git",
                    &["merge", "--ff-only", &target_ref],
                    Some(&repo),
                )?;
                if !ff_ok {
                    return Err(format!("Fast-forward pull on '{branch}' failed: {ff_err}"));
                }
            }
            let short = current_local_git_head(&repo)
                .map(|(_, s)| s.chars().take(7).collect::<String>())
                .unwrap_or_else(|| branch.to_owned());
            (repo, short)
        } else {
            return Err("Git CLI not found on PATH; cannot pull existing git checkout".to_owned());
        }
    } else {
        let dest = preferred_source_dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or(managed_dir);

        if git_available {
            on_status(&format!("Cloning GitHub '{branch}' branch via git…"));
            if dest.exists() && !dest.join(".git").exists() {
                let _ = std::fs::remove_dir_all(&dest);
            }
            let repo_git_url = format!("{REPO_URL}.git");
            let dest_str = dest.to_string_lossy().into_owned();
            let (clone_ok, _, clone_err) = run_hidden_command_capture(
                "git",
                &[
                    "clone",
                    "--depth",
                    "1",
                    "--branch",
                    branch,
                    &repo_git_url,
                    &dest_str,
                ],
                None,
            )?;
            if !clone_ok {
                return Err(format!(
                    "Failed cloning GitHub branch '{branch}': {clone_err}"
                ));
            }
            let short = current_local_git_head(&dest)
                .map(|(_, s)| s.chars().take(7).collect::<String>())
                .unwrap_or_else(|| branch.to_owned());
            (dest, short)
        } else {
            let archive_url = branch_source_archive_url(branch);
            if !is_trusted_github_source_archive_url(&archive_url) {
                return Err("Blocked untrusted source archive URL".to_owned());
            }
            on_status(&format!(
                "Downloading '{branch}' source archive from GitHub…"
            ));
            let (status, bytes) =
                http_get_bytes(&archive_url, "application/zip", 256 * 1024 * 1024)?;
            if status != 200 || bytes.is_empty() {
                return Err(format!(
                    "GitHub source archive download for '{branch}' failed with HTTP {status}"
                ));
            }
            let zip_path = std::env::temp_dir().join(format!("AetherBrowser-source-{branch}.zip"));
            std::fs::write(&zip_path, &bytes)
                .map_err(|e| format!("Failed saving source archive: {e}"))?;
            on_status("Extracting source tree…");
            extract_github_source_zip(&zip_path, &dest)?;
            (dest, branch.to_owned())
        }
    };

    let mut install_dir = None;
    let mut relaunch_exe =
        source_dir
            .join("target")
            .join("release")
            .join(if cfg!(target_os = "windows") {
                "aether-browser.exe"
            } else {
                "aether-browser"
            });

    #[cfg(target_os = "windows")]
    if let Ok(cur_exe) = std::env::current_exe()
        && let Some(cur_dir) = cur_exe.parent()
    {
        let candidate_inst = if cur_dir.join("uninstall.exe").is_file() {
            Some(cur_dir.to_path_buf())
        } else if cur_dir
            .parent()
            .is_some_and(|p| p.join("uninstall.exe").is_file())
        {
            cur_dir.parent().map(Path::to_path_buf)
        } else {
            None
        };
        if let Some(inst) = candidate_inst
            && is_dir_writable_by_current_process(&inst)
        {
            relaunch_exe = inst.join("aether-browser.exe");
            install_dir = Some(inst);
        }
    }

    #[cfg(not(target_os = "windows"))]
    if let Ok(cur_exe) = std::env::current_exe()
        && let Some(cur_dir) = cur_exe.parent()
        && cur_dir.join("gecko-app").join("application.ini").is_file()
    {
        let probe = cur_dir.join(".aether_write_probe.tmp");
        if std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&probe)
            .is_ok()
        {
            let _ = std::fs::remove_file(&probe);
            relaunch_exe = cur_dir.join("aether-browser");
            install_dir = Some(cur_dir.to_path_buf());
        }
    }

    Ok(SourceUpdatePlan {
        branch: branch.to_owned(),
        source_dir,
        commit_short,
        install_dir,
        relaunch_exe,
    })
}

/// Generates a Windows batch script that waits for Aether to unlock `aether_browser_core.dll`,
/// rebuilds from updated source via `cargo build --release`, installs if applicable, and relaunches.
pub fn build_source_update_script(plan: &SourceUpdatePlan) -> String {
    let src = plan.source_dir.to_string_lossy();
    let relaunch = plan.relaunch_exe.to_string_lossy();
    let copy_step = if let Some(ref inst) = plan.install_dir {
        let inst_s = inst.to_string_lossy();
        format!(
            "copy /Y \"{src}\\target\\release\\aether-browser.exe\" \"{inst_s}\\aether-browser.exe\" >nul || goto :fail\r\n\
copy /Y \"{src}\\target\\release\\aether_browser_core.dll\" \"{inst_s}\\aether_browser_core.dll\" >nul || goto :fail\r\n\
if exist \"{src}\\engine\\gecko\\app\" xcopy /E /I /Y \"{src}\\engine\\gecko\\app\" \"{inst_s}\\gecko-app\" >nul || goto :fail\r\n"
        )
    } else {
        String::new()
    };
    format!(
        "@echo off\r\n\
title Aether Browser Source Updater ({branch} @ {commit})\r\n\
echo Updating Aether Browser from source branch \"{branch}\" ({commit})...\r\n\
timeout /t 2 /nobreak >nul\r\n\
cd /d \"{src}\" || goto :fail\r\n\
echo Building release binary and host DLL via Cargo...\r\n\
cargo build --release --lib --bin aether-browser || goto :fail\r\n\
{copy_step}\
echo Build succeeded. Launching Aether Browser...\r\n\
start \"\" \"{relaunch}\"\r\n\
del \"%~f0\" >nul 2>&1\r\n\
exit /b 0\r\n\
:fail\r\n\
echo.\r\n\
echo Source build failed. Resolve the error above and press any key to close.\r\n\
pause >nul\r\n\
exit /b 1\r\n",
        branch = plan.branch,
        commit = plan.commit_short
    )
}

/// Writes and launches the detached Cargo source-rebuild helper so locked DLLs can be replaced cleanly.
#[cfg(target_os = "windows")]
pub fn launch_source_build_and_relaunch(plan: &SourceUpdatePlan) -> Result<(), String> {
    let script = build_source_update_script(plan);
    let script_path =
        std::env::temp_dir().join(format!("aether_source_update_{}.cmd", plan.branch));
    std::fs::write(&script_path, script)
        .map_err(|e| format!("Failed writing source updater script: {e}"))?;
    std::process::Command::new("cmd")
        .args(["/C", "start", "", "/D"])
        .arg(&plan.source_dir)
        .arg(&script_path)
        .spawn()
        .map_err(|e| format!("Failed starting source rebuild script: {e}"))?;
    Ok(())
}

/// Generates a POSIX shell script that rebuilds Aether from source and relaunches it.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub fn build_unix_source_update_script(plan: &SourceUpdatePlan) -> String {
    let src = plan.source_dir.to_string_lossy();
    let relaunch = plan.relaunch_exe.to_string_lossy();
    let copy_step = if let Some(ref inst) = plan.install_dir {
        let inst_s = inst.to_string_lossy();
        format!(
            "cp -f '{src}/target/release/aether-browser' '{inst_s}/aether-browser'\n\
if [ -d '{src}/engine/gecko/app' ]; then mkdir -p '{inst_s}/gecko-app' && cp -rf '{src}/engine/gecko/app/.' '{inst_s}/gecko-app/'; fi\n"
        )
    } else {
        String::new()
    };
    format!(
        "#!/bin/sh\n\
set -eu\n\
sleep 1\n\
cd '{src}'\n\
cargo build --release --bin aether-browser\n\
{copy_step}\
nohup '{relaunch}' >/dev/null 2>&1 &\n\
rm -f \"$0\" >/dev/null 2>&1 || true\n"
    )
}

#[cfg(not(target_os = "windows"))]
pub fn launch_source_build_and_relaunch(plan: &SourceUpdatePlan) -> Result<(), String> {
    let script = build_unix_source_update_script(plan);
    let script_path = std::env::temp_dir().join(format!("aether_source_update_{}.sh", plan.branch));
    std::fs::write(&script_path, script)
        .map_err(|e| format!("Failed writing source updater script: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&script_path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o700);
            let _ = std::fs::set_permissions(&script_path, perms);
        }
    }
    std::process::Command::new("sh")
        .arg(&script_path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed starting Unix source rebuild script: {e}"))?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateLaunchOutcome {
    SilentInPlaceRelaunching,
    InteractiveLaunched,
}

/// Downloads a verified GitHub release installer asset safely into `%TEMP%` with live byte progress.
pub fn download_update_installer_with_progress<F>(
    url: &str,
    file_name: &str,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, Option<u64>),
{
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
    let (status, bytes) = http_get_bytes_with_progress(
        url,
        "application/octet-stream",
        512 * 1024 * 1024,
        Some(&mut on_progress),
    )?;
    if status != 200 || bytes.is_empty() {
        return Err(format!("Update download failed with HTTP {status}"));
    }
    let target = std::env::temp_dir().join(&final_name);
    std::fs::write(&target, &bytes).map_err(|e| format!("Failed writing update file: {e}"))?;

    if final_name.to_ascii_lowercase().ends_with(".zip") {
        return extract_installer_from_zip(&target);
    }
    Ok(target)
}

/// Downloads a verified GitHub release installer asset safely into `%TEMP%`.
#[allow(dead_code)]
pub fn download_update_installer(url: &str, file_name: &str) -> Result<PathBuf, String> {
    download_update_installer_with_progress(url, file_name, |_, _| {})
}

#[cfg(target_os = "windows")]
fn extract_installer_from_zip(zip_path: &Path) -> Result<PathBuf, String> {
    let extract_dir = std::env::temp_dir().join("AetherBrowser-Update-Extract");
    let _ = std::fs::remove_dir_all(&extract_dir);
    std::fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed preparing update extraction directory: {e}"))?;

    let status = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "Expand-Archive -LiteralPath $args[0] -DestinationPath $args[1] -Force",
        ])
        .arg(zip_path)
        .arg(&extract_dir)
        .status()
        .map_err(|e| format!("Failed invoking archive extractor: {e}"))?;
    if !status.success() {
        return Err("Failed extracting zipped update package".to_owned());
    }
    find_installer_binary_in_dir(&extract_dir)
        .ok_or_else(|| "Zip release archive contained no Windows setup executable".to_owned())
}

#[cfg(not(target_os = "windows"))]
fn extract_installer_from_zip(zip_path: &Path) -> Result<PathBuf, String> {
    Ok(zip_path.to_path_buf())
}

fn find_installer_binary_in_dir(dir: &Path) -> Option<PathBuf> {
    let mut fallback: Option<PathBuf> = None;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return None;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_installer_binary_in_dir(&p) {
                return Some(found);
            }
            continue;
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if (name.contains("setup") || name.contains("install"))
            && (name.ends_with(".exe") || name.ends_with(".msi"))
        {
            return Some(p);
        }
        if fallback.is_none() && (name.ends_with(".exe") || name.ends_with(".msi")) {
            fallback = Some(p);
        }
    }
    fallback
}

/// Validates and launches an Aether Browser update installer `.exe`, using silent in-place
/// replacement + relaunch when invoked from a user-writable installed copy (`uninstall.exe` present).
#[cfg(target_os = "windows")]
pub fn launch_update_installer(installer_path: &Path) -> Result<UpdateLaunchOutcome, String> {
    if !installer_path.is_file() {
        return Err("Selected update installer does not exist".to_owned());
    }
    let ext = installer_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext != "exe" && ext != "msi" {
        return Err("Unsupported update package format (expected .exe or .msi)".to_owned());
    }

    if ext == "exe"
        && let Ok(cur_exe) = std::env::current_exe()
        && let Some(cur_dir) = cur_exe.parent()
        && cur_dir.join("uninstall.exe").is_file()
        && is_dir_writable_by_current_process(cur_dir)
    {
        let dir_arg = format!("/D={}", cur_dir.to_string_lossy());
        std::process::Command::new(installer_path)
            .args(["/S", &dir_arg, "/LAUNCH"])
            .spawn()
            .map_err(|e| format!("Failed starting silent update installer: {e}"))?;
        return Ok(UpdateLaunchOutcome::SilentInPlaceRelaunching);
    }

    if ext == "msi" {
        std::process::Command::new("msiexec")
            .arg("/i")
            .arg(installer_path)
            .spawn()
            .map_err(|e| format!("Failed starting MSI installer: {e}"))?;
    } else {
        std::process::Command::new(installer_path)
            .spawn()
            .map_err(|e| format!("Failed starting update installer: {e}"))?;
    }
    Ok(UpdateLaunchOutcome::InteractiveLaunched)
}

#[cfg(target_os = "linux")]
pub fn launch_update_installer(installer_path: &Path) -> Result<UpdateLaunchOutcome, String> {
    if !installer_path.is_file() {
        return Err("Selected update package does not exist".to_owned());
    }
    let ext = installer_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext != "deb" {
        return Err(
            "Selected package must be a `.deb` installer on Debian/Ubuntu/Zorin OS (or use Source Updates for Dev/Beta).".to_owned(),
        );
    }
    std::process::Command::new("xdg-open")
        .arg(installer_path)
        .spawn()
        .map_err(|e| format!("Failed opening .deb package installer: {e}"))?;
    Ok(UpdateLaunchOutcome::InteractiveLaunched)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn launch_update_installer(_installer_path: &Path) -> Result<UpdateLaunchOutcome, String> {
    Err("Self-update installer execution is currently implemented for Windows and Debian/Ubuntu `.deb` hosts".to_owned())
}

#[cfg(target_os = "windows")]
fn is_dir_writable_by_current_process(dir: &Path) -> bool {
    let probe = dir.join(".aether_write_probe.tmp");
    match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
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
    http_get_bytes_with_progress(url, accept, max_bytes, None)
}

#[cfg(target_os = "windows")]
fn http_get_bytes_with_progress(
    url: &str,
    accept: &str,
    max_bytes: usize,
    mut on_progress: Option<&mut dyn FnMut(u64, Option<u64>)>,
) -> Result<(u16, Vec<u8>), String> {
    use core::ffi::c_void;
    use windows_sys::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_FLAG_NUMBER64, WINHTTP_QUERY_STATUS_CODE,
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts,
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

        let mut content_length: u64 = 0;
        let mut cl_len: u32 = std::mem::size_of::<u64>() as u32;
        let total_bytes = if WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            std::ptr::null(),
            (&raw mut content_length).cast(),
            &raw mut cl_len,
            std::ptr::null_mut(),
        ) != 0
            && content_length > 0
        {
            Some(content_length)
        } else {
            None
        };

        if let Some(cb) = on_progress.as_deref_mut() {
            cb(0, total_bytes);
        }

        let mut out = if let Some(tot) = total_bytes {
            Vec::with_capacity((tot as usize).min(max_bytes))
        } else {
            Vec::new()
        };
        let mut last_reported: u64 = 0;
        let mut chunk = vec![0u8; 64 * 1024];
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
            if let Some(cb) = on_progress.as_deref_mut() {
                let now_len = out.len() as u64;
                if now_len.saturating_sub(last_reported) >= 131_072
                    || total_bytes.is_some_and(|tot| now_len >= tot)
                {
                    last_reported = now_len;
                    cb(now_len, total_bytes);
                }
            }
        }
        if let Some(cb) = on_progress {
            let now_len = out.len() as u64;
            if now_len != last_reported {
                cb(now_len, total_bytes.or(Some(now_len)));
            }
        }
        Ok((status_code as u16, out))
    }
}

#[cfg(not(target_os = "windows"))]
fn http_get_bytes(url: &str, accept: &str, max_bytes: usize) -> Result<(u16, Vec<u8>), String> {
    http_get_bytes_with_progress(url, accept, max_bytes, None)
}

#[cfg(not(target_os = "windows"))]
fn http_get_bytes_with_progress(
    url: &str,
    accept: &str,
    max_bytes: usize,
    mut on_progress: Option<&mut dyn FnMut(u64, Option<u64>)>,
) -> Result<(u16, Vec<u8>), String> {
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
    let body = stdout[..pos].to_vec();
    if let Some(cb) = on_progress.as_deref_mut() {
        let len = body.len() as u64;
        cb(len, Some(len));
    }
    Ok((code, body))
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

        let tags_json = r#"[{"name":"0.1.0"},{"name":"0.1.0-fix"},{"name":"0.1.2-beta"},{"name":"0.1.1a-dev"},{"name":"0.1.1b-dev"}]"#;
        assert_eq!(
            parse_github_tags_newest(tags_json, "0.1.0", UpdateChannel::Main)?.as_deref(),
            Some("0.1.0-fix")
        );
        assert_eq!(
            parse_github_tags_newest(tags_json, "0.1.0", UpdateChannel::Beta)?.as_deref(),
            Some("0.1.2-beta")
        );
        assert_eq!(
            parse_github_tags_newest(tags_json, "0.1.1a-dev", UpdateChannel::Dev)?.as_deref(),
            Some("0.1.2-beta")
        );
        let dev_only_tags = r#"[{"name":"0.1.1-fix"},{"name":"0.1.1a-dev"},{"name":"0.1.1b-dev"}]"#;
        assert_eq!(
            parse_github_tags_newest(dev_only_tags, "0.1.1a-dev", UpdateChannel::Dev)?.as_deref(),
            Some("0.1.1b-dev")
        );

        let releases_list_json = r#"[
            {
                "tag_name": "0.1.0",
                "draft": false,
                "prerelease": false,
                "assets": []
            },
            {
                "tag_name": "v0.1.2-draft",
                "draft": true,
                "prerelease": false,
                "assets": []
            },
            {
                "tag_name": "0.1.1-fix",
                "draft": false,
                "prerelease": false,
                "assets": [
                    {
                        "name": "AetherBrowserSetup-0.1.1-fix-win64.exe",
                        "browser_download_url": "https://github.com/remusiasty/aether-browser/releases/download/0.1.1-fix/AetherBrowserSetup-0.1.1-fix-win64.exe"
                    }
                ]
            },
            {
                "tag_name": "v0.1.2-beta",
                "draft": false,
                "prerelease": true,
                "assets": [
                    {
                        "name": "AetherBrowser-0.1.2-beta-win64.zip",
                        "browser_download_url": "https://github.com/remusiasty/aether-browser/releases/download/v0.1.2-beta/AetherBrowser-0.1.2-beta-win64.zip"
                    }
                ]
            },
            {
                "tag_name": "v0.1.3-dev",
                "draft": false,
                "prerelease": true,
                "assets": []
            }
        ]"#;
        let best_main = parse_github_releases_best(releases_list_json, UpdateChannel::Main)?
            .ok_or_else(|| "Expected best stable release".to_owned())?;
        assert_eq!(best_main.clean_version, "0.1.1-fix");
        assert_eq!(
            best_main.windows_installer_name.as_deref(),
            Some("AetherBrowserSetup-0.1.1-fix-win64.exe")
        );

        let best_beta = parse_github_releases_best(releases_list_json, UpdateChannel::Beta)?
            .ok_or_else(|| "Expected best beta release".to_owned())?;
        assert_eq!(best_beta.clean_version, "0.1.2-beta");

        let best_dev = parse_github_releases_best(releases_list_json, UpdateChannel::Dev)?
            .ok_or_else(|| "Expected best dev release".to_owned())?;
        assert_eq!(best_dev.clean_version, "0.1.3-dev");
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

        // Compact list response from `/commits?sha=<branch>&per_page=1` avoids large file patches.
        let list_json = format!("[{commit_json}]");
        let list_info = parse_github_main_commit_json(&list_json, Some("1111111"), "1111111")?;
        assert_eq!(list_info.sha, "abcdef1234567890");
        assert_eq!(list_info.short_sha, "abcdef1");
        assert!(branch_commit_api_url("dev").contains("commits?sha=dev&per_page=1"));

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

    #[test]
    fn validates_source_channels_archive_urls_and_build_script() -> Result<(), String> {
        assert!(UpdateChannel::Dev.is_source_channel());
        assert!(UpdateChannel::Beta.is_source_channel());
        assert!(!UpdateChannel::Main.is_source_channel());

        let dev_zip = branch_source_archive_url("dev");
        assert!(is_trusted_github_source_archive_url(&dev_zip));
        assert!(is_trusted_github_source_archive_url(
            &branch_source_archive_url("beta")
        ));
        assert!(!is_trusted_github_source_archive_url(
            "https://evil.example/archive/refs/heads/dev.zip"
        ));
        assert!(!is_trusted_github_source_archive_url(
            "https://github.com/remusiasty/aether-browser/releases/download/v0.1.1/setup.exe"
        ));

        let plan = SourceUpdatePlan {
            branch: "dev".to_owned(),
            source_dir: PathBuf::from(r"C:\src\aether-browser"),
            commit_short: "abc1234".to_owned(),
            install_dir: Some(PathBuf::from(r"C:\Apps\Aether")),
            relaunch_exe: PathBuf::from(r"C:\Apps\Aether\aether-browser.exe"),
        };
        let cmd = build_source_update_script(&plan);
        assert!(cmd.contains("cargo build --release --lib --bin aether-browser"));
        assert!(cmd.contains(r#"cd /d "C:\src\aether-browser""#));
        assert!(cmd.contains(r#"aether_browser_core.dll"#));
        assert!(cmd.contains(r#"start "" "C:\Apps\Aether\aether-browser.exe""#));

        let unix_plan = SourceUpdatePlan {
            branch: "dev".to_owned(),
            source_dir: PathBuf::from("/home/alex/aether-browser"),
            commit_short: "abc1234".to_owned(),
            install_dir: Some(PathBuf::from("/home/alex/.local/aether")),
            relaunch_exe: PathBuf::from("/home/alex/.local/aether/aether-browser"),
        };
        let sh = build_unix_source_update_script(&unix_plan);
        assert!(sh.contains("cargo build --release --bin aether-browser"));
        assert!(sh.contains("cd '/home/alex/aether-browser'"));
        assert!(sh.contains("nohup '/home/alex/.local/aether/aether-browser'"));
        Ok(())
    }
}
