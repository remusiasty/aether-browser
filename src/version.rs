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
pub const REPO_API_MAIN_COMMIT: &str =
    "https://api.github.com/repos/remusiasty/aether-browser/commits/main";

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
/// Increment x.x.+1 on each subsequent release until the next milestone.
pub const CHANGELOG: &[ChangelogEntry] = &[ChangelogEntry {
    version: "0.1.0",
    date: "2026-12-27",
    title: "Initial release",
    notes: &["Initial release"],
}];

/// Splits changelog entries into `(recent_two, older_rest)` so UI shows only Current & Previous by default.
pub fn split_changelog(entries: &[ChangelogEntry]) -> (&[ChangelogEntry], &[ChangelogEntry]) {
    let split_idx = entries.len().min(2);
    (&entries[..split_idx], &entries[split_idx..])
}

/// Parses `vX.Y.Z` / `X.Y.Z` into `(major, minor, patch)`.
pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .split(['-', '+'])
        .next()?
        .trim();
    let mut parts = clean.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (parse_semver_tuple(candidate), parse_semver_tuple(current)) {
        (Some(c), Some(cur)) => c > cur,
        _ => false,
    }
}

/// Computes the next patch increment (`x.x.+1`, e.g. `0.1.0 -> 0.1.1`).
pub fn next_patch_version(current: &str) -> Option<String> {
    let (maj, min, pat) = parse_semver_tuple(current)?;
    Some(format!("{maj}.{min}.{}", pat + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_v0_1_0_initial_release_and_patch_increment() {
        assert_eq!(APP_VERSION, "0.1.0");
        assert_eq!(CHANGELOG.len(), 1);
        assert_eq!(CHANGELOG[0].version, "0.1.0");
        assert_eq!(CHANGELOG[0].notes, &["Initial release"]);
        assert_eq!(next_patch_version("0.1.0").as_deref(), Some("0.1.1"));
        assert!(is_newer_version("v0.1.1", "0.1.0"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.0.9", "0.1.0"));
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
