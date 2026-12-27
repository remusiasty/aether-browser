#![allow(dead_code)]

/// Canonical application name displayed across About, updater, and Windows registration.
pub const APP_NAME: &str = "Aether Browser";
/// Main branch semantic release version read directly from `Cargo.toml`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Release branch tracked for update checks.
pub const RELEASE_CHANNEL: &str = "main";
/// Short commit hash injected by `build.rs` when built from a git checkout.
pub const BUILD_COMMIT: &str = match option_env!("AETHER_GIT_COMMIT") {
    Some(v) => v,
    None => "main",
};

/// Creator and GitHub profile metadata.
pub const AUTHOR_NAME: &str = "remusiasty";
pub const AUTHOR_GITHUB_URL: &str = "https://github.com/remusiasty";
pub const REPO_URL: &str = "https://github.com/remusiasty/aether-browser";
pub const REPO_API_RELEASES_LATEST: &str =
    "https://api.github.com/repos/remusiasty/aether-browser/releases/latest";
pub const REPO_API_RELEASES_LIST: &str =
    "https://api.github.com/repos/remusiasty/aether-browser/releases?per_page=10";
pub const REPO_API_MAIN_COMMIT: &str =
    "https://api.github.com/repos/remusiasty/aether-browser/commits/main";
pub const REPO_API_TAGS: &str =
    "https://api.github.com/repos/remusiasty/aether-browser/tags?per_page=15";

/// Returns the GitHub REST commit API endpoint for a tracked release branch (`dev`, `beta`, `main`).
pub fn branch_commit_api_url(branch: &str) -> String {
    format!("https://api.github.com/repos/remusiasty/aether-browser/commits/{branch}")
}

/// Returns the GitHub web URL for inspecting a tracked release branch (`dev`, `beta`, `main`).
pub fn branch_tree_url(branch: &str) -> String {
    format!("{REPO_URL}/tree/{branch}")
}

/// Upstream Liquid Glass UI components attribution.
pub const LIQUID_GLASS_AUTHOR: &str = "MasterKPG";
pub const LIQUID_GLASS_URL: &str = "https://github.com/MasterKPG/rust-glass";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangelogEntry {
    pub version: &'static str,
    pub date: &'static str,
    pub title: &'static str,
    pub notes: &'static [&'static str],
}

/// Complete ordered release history (newest first).
pub const CHANGELOG: &[ChangelogEntry] = &[
    ChangelogEntry {
        version: "0.1.1-fix",
        date: "2026-12-27",
        title: "Branch Channels & Release Updater",
        notes: &[
            "Added update branch channel selector in Settings: Dev, Beta, and Stable (main)",
            "Updated commit monitoring, GitHub release filtering, and tag discovery per channel",
            "Shipped 0.1.1-fix installer package and multi-channel updater verification",
        ],
    },
    ChangelogEntry {
        version: "0.1.1",
        date: "2026-12-27",
        title: "In-App Updater & Wallpaper Blur Default",
        notes: &[
            "Added live update download progress, one-click GitHub Release updater, and manual update package (.exe) install with seamless relaunch",
            "Removed experimental tags and promoted Wallpaper Blur themes as the main System, Dark, and Light appearance options",
            "Streamlined Classic Solid options to Dark Solid and Light Solid while preserving theme compatibility",
        ],
    },
    ChangelogEntry {
        version: "0.1.0-fix",
        date: "2026-12-27",
        title: "Self-Update & Appearance Polish",
        notes: &[
            "Promoted Wallpaper Blur (System / Dark / Light) ahead of Classic Solid modes",
            "Cleaned up About & Updates attribution for MasterKPG (rust-glass) and removed redundant settings notices",
            "Added seamless in-place silent update & relaunch flow plus tag fallback detection",
        ],
    },
    ChangelogEntry {
        version: "0.1.0",
        date: "2026-12-27",
        title: "Initial release",
        notes: &["Initial release"],
    },
];

/// Splits changelog entries into `(recent_two, older_rest)` so UI shows only Current & Previous by default.
pub fn split_changelog(entries: &[ChangelogEntry]) -> (&[ChangelogEntry], &[ChangelogEntry]) {
    let split_idx = entries.len().min(2);
    (&entries[..split_idx], &entries[split_idx..])
}

/// Parses `vX.Y.Z[-suffix]` into `(major, minor, patch, suffix_rank)` so post-release hotfixes like
/// `0.1.0-fix` compare newer than `0.1.0` while pre-releases (`-alpha`, `-beta`, `-rc`) sort older.
pub fn parse_version_rank(raw: &str) -> Option<(u64, u64, u64, i32)> {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let without_meta = trimmed.split('+').next()?.trim();
    let (core, suffix_opt) = match without_meta.split_once('-') {
        Some((c, s)) => (c.trim(), Some(s.trim().to_ascii_lowercase())),
        None => (without_meta, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }

    let suffix_rank = match suffix_opt.as_deref() {
        None | Some("") => 0,
        Some(s)
            if s.starts_with("fix")
                || s.starts_with("hotfix")
                || s.starts_with("patch")
                || s.starts_with("rev") =>
        {
            let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
            digits.parse::<i32>().unwrap_or(1).max(1)
        }
        Some(s) if s.starts_with("dev") || s.starts_with("nightly") || s.starts_with("test") => -4,
        Some(s) if s.starts_with("alpha") => -3,
        Some(s) if s.starts_with("beta") => -2,
        Some(_) => -1,
    };

    Some((major, minor, patch, suffix_rank))
}

/// Returns `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (parse_version_rank(candidate), parse_version_rank(current)) {
        (Some(c), Some(cur)) => c > cur,
        _ => false,
    }
}

/// Computes the next patch increment (`x.x.+1`, e.g. `0.1.0 -> 0.1.1`, `0.1.0-fix -> 0.1.1`).
pub fn next_patch_version(current: &str) -> Option<String> {
    let (maj, min, pat, _) = parse_version_rank(current)?;
    Some(format!("{maj}.{min}.{}", pat + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_v0_1_1_fix_changelog_ordering_and_patch_increment() {
        assert_eq!(APP_VERSION, "0.1.1-fix");
        assert_eq!(CHANGELOG.len(), 4);
        assert_eq!(CHANGELOG[0].version, "0.1.1-fix");
        assert_eq!(CHANGELOG[1].version, "0.1.1");
        assert_eq!(CHANGELOG[2].version, "0.1.0-fix");
        assert_eq!(CHANGELOG[3].version, "0.1.0");
        assert_eq!(CHANGELOG[3].notes, &["Initial release"]);
        let (recent, older) = split_changelog(CHANGELOG);
        assert_eq!(recent.len(), 2);
        assert_eq!(older.len(), 2);
        assert_eq!(older[0].version, "0.1.0-fix");
        assert_eq!(older[1].version, "0.1.0");

        assert_eq!(next_patch_version("0.1.0").as_deref(), Some("0.1.1"));
        assert_eq!(next_patch_version("0.1.1-fix").as_deref(), Some("0.1.2"));
        assert!(is_newer_version("0.1.1-fix", "0.1.1"));
        assert!(is_newer_version("0.1.1", "0.1.0-fix"));
        assert!(is_newer_version("0.1.0-fix", "0.1.0"));
        assert!(!is_newer_version("0.1.1-beta", "0.1.1"));
        assert!(!is_newer_version("0.1.1-fix", "0.1.1-fix"));
    }

    #[test]
    fn splits_changelog_keeping_only_two_latest_visible() {
        let sample = [
            ChangelogEntry {
                version: "0.1.3",
                date: "2027-01-04",
                title: "Release 3",
                notes: &["Third"],
            },
            ChangelogEntry {
                version: "0.1.2",
                date: "2027-01-03",
                title: "Release 2",
                notes: &["Second"],
            },
            ChangelogEntry {
                version: "0.1.1",
                date: "2027-01-02",
                title: "Release 1",
                notes: &["First patch"],
            },
            ChangelogEntry {
                version: "0.1.0",
                date: "2026-12-27",
                title: "Initial release",
                notes: &["Initial release"],
            },
        ];
        let (recent, older) = split_changelog(&sample);
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].version, "0.1.3");
        assert_eq!(recent[1].version, "0.1.2");
        assert_eq!(older.len(), 2);
        assert_eq!(older[0].version, "0.1.1");
        assert_eq!(older[1].version, "0.1.0");
    }
}
