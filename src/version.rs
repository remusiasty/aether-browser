#![allow(dead_code)]

/// Canonical application name displayed across About, updater, and Windows registration.
pub const APP_NAME: &str = "Aether Browser";
/// Active display version (supports dev letter builds like `0.1.1a-dev`).
pub const APP_VERSION: &str = match option_env!("AETHER_DISPLAY_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// Release branch tracked for update checks.
pub const RELEASE_CHANNEL: &str = "dev";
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
    "https://api.github.com/repos/remusiasty/aether-browser/commits?sha=main&per_page=1";
pub const REPO_API_TAGS: &str =
    "https://api.github.com/repos/remusiasty/aether-browser/tags?per_page=15";

/// Returns the GitHub REST commit API endpoint for a tracked release branch (`dev`, `beta`, `main`).
/// Uses `per_page=1` list form (compact ~2 KB JSON without multi-MB `files[].patch` diffs).
pub fn branch_commit_api_url(branch: &str) -> String {
    format!(
        "https://api.github.com/repos/remusiasty/aether-browser/commits?sha={branch}&per_page=1"
    )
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
        version: "0.1.1f-dev",
        date: "2026-12-30",
        title: "Input, Groups, Full-Screen Pages, MV3 Extensions & Themes",
        notes: &["Fix Ctrl+A text selection across web inputs, shadow DOM, iframes, and UI fields"],
    },
    ChangelogEntry {
        version: "0.1.1e-dev",
        date: "2026-12-30",
        title: "Dev Build: Linux Platform Support, POSIX SHM Bridge & VM Build Scripts",
        notes: &[
            "Implemented POSIX shared-memory frame bridge (AetherFrameBridge /dev/shm mmap & Rust libc mmap reader) for Gecko software WebRender on Linux",
        ],
    },
    ChangelogEntry {
        version: "0.1.1d-dev",
        date: "2026-12-29",
        title: "Dev Build: Persistent Controls, Optical Glass Layering, 10-Tool DevTools & Permissions",
        notes: &[
            "Fixed Settings controls resetting across categories (Low-End Mode, Default Sidebar Section, GPC/DNT, Private New Tabs, Cookie Policy, Startup, Hardware Acceleration with GPU switch & Relaunch, Developer Mode)",
            "Fixed sidebar bottom switcher click hit-testing across all 5 categories, eliminated overlapping Liquid Glass oversaturation, and removed wallpaper border tinting on Blurred Wallpaper themes",
            "Added smooth top-bar tab drag & group-creation animations, equal bar spacing, interactive 10-tool Liquid Glass Developer Bar with icons, and DOM observer DevTools performance tuning",
            "Fixed Extension popup opening & right-aligned toggle, New Blank Tab routing to Aether Start, 13-permission Site Privacy & floating permission/notification prompts, and waking suspended Pinned Tabs on tab-switch return",
        ],
    },
    ChangelogEntry {
        version: "0.1.1c-dev",
        date: "2026-12-29",
        title: "Dev Build: Liquid Glass Physics, DevTools Editing & WebExtensions Bridge",
        notes: &[
            "Restored optical refractive glass blobs across sliders, toggles, and segmented controls when Low-End Mode is disabled while keeping Settings states strictly isolated per control",
            "Fixed sidebar bottom switcher hit-testing, 250px minimum sidebar width, right-aligned popup toggles, wider menu spacing, Ctrl+N destination routing, and draggable top-bar tab reordering",
            "Removed duplicate Liquid Glass DevTools bar and enabled full CSS/DOM keyboard editing, clipboard actions, and in-DOM DevTools menus and tooltips",
            "Fixed waking sleeping tabs on fallback tab close, avoided returning to pinned tabs on close, centered crash/error cards, fixed site favicon decoding across tabs & Ctrl+T, and wired child WebExtension APIs (tabs.sendMessage, currentWindow popup resolution, favIconUrl, tabs.remove/zoom/capture)",
        ],
    },
    ChangelogEntry {
        version: "0.1.1b-dev",
        date: "2026-12-29",
        title: "Dev Build: Live DevTools, Smooth Reels, Anti-Bot Fix & Profile Separation",
        notes: &[
            "Fixed live DevTools panel mounting, pref loading, and added draggable DevTools split resize",
            "Switched Gecko wheel events to DOM_DELTA_LINE with APZ smooth scroll and complete modern CSS support",
            "Fixed YouTube anti-bot triggers by exempting YouTube/BotGuard hosts from JS fetch/XHR monkey-patching",
            "Split Profiles (separate Gecko storage, DB & Containers per profile) from Containers with unified Symbol & Liquid Glass Color popouts",
            "Fixed workspace inline rename, resize cursor reset, blob slider defaults, non-glass glint removal, omnibox selection, New Blank Tab routing, and MRU tab close",
        ],
    },
    ChangelogEntry {
        version: "0.1.1a-dev",
        date: "2026-12-29",
        title: "Dev Build: Customizable Shortcuts, Container Isolation & Favicons",
        notes: &[
            "Fixed DevTools toolbox initialization error (devtools.toolbox.zoomValue) and added Ctrl+F toggle close",
            "Ensured CSS animations, hover effects, wheel snap scrolling, and site favicons render across all surfaces",
            "Added full Keyboard Shortcuts viewer/editor, balanced drag-and-drop Favorite Pins, and strict per-container isolation with icons/emojis & panel assignment",
        ],
    },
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

/// Splits `raw` core/patch string into `(major, minor, patch, letter_rank, suffix_rank)`.
fn parse_version_components(raw: &str) -> Option<(u64, u64, u64, i32, i32)> {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let without_meta = trimmed.split('+').next()?.trim();
    let (core, suffix_opt) = match without_meta.split_once('-') {
        Some((c, s)) => (c.trim(), Some(s.trim().to_ascii_lowercase())),
        None => (without_meta, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch_raw = parts.next().unwrap_or("0");
    if parts.next().is_some() {
        return None;
    }

    let digit_len = patch_raw
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(patch_raw.len());
    if digit_len == 0 {
        return None;
    }
    let patch = patch_raw[..digit_len].parse::<u64>().ok()?;
    let letter_tail = patch_raw[digit_len..].trim().to_ascii_lowercase();
    if !letter_tail.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    let letter_rank = letter_tail.chars().fold(0i32, |acc, c| {
        acc.saturating_mul(26)
            .saturating_add(i32::from((c as u8) - b'a') + 1)
    });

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

    Some((major, minor, patch, letter_rank, suffix_rank))
}

/// Parses `vX.Y.Z[letter][-suffix]` into `(major, minor, patch, sub_rank)` so post-release hotfixes
/// (`0.1.1-fix`) sort newer than `0.1.1`, and lettered dev builds (`0.1.1a-dev`, `0.1.1b-dev`) sort
/// cleanly after `0.1.1-fix` and monotonically before `0.1.2`.
pub fn parse_version_rank(raw: &str) -> Option<(u64, u64, u64, i32)> {
    let (maj, min, pat, letter_rank, suffix_rank) = parse_version_components(raw)?;
    let combined_sub = letter_rank.saturating_mul(100).saturating_add(suffix_rank);
    Some((maj, min, pat, combined_sub))
}

/// Returns `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (parse_version_rank(candidate), parse_version_rank(current)) {
        (Some(c), Some(cur)) => c > cur,
        _ => false,
    }
}

/// Computes the next patch increment (`x.x.+1`, e.g. `0.1.0 -> 0.1.1`, `0.1.1a-dev -> 0.1.2`).
pub fn next_patch_version(current: &str) -> Option<String> {
    let (maj, min, pat, _) = parse_version_rank(current)?;
    Some(format!("{maj}.{min}.{}", pat + 1))
}

/// Computes the next lettered dev build increment (e.g. `0.1.1-fix -> 0.1.1a-dev`, `0.1.1a-dev -> 0.1.1b-dev`).
pub fn next_dev_version(current: &str) -> Option<String> {
    let (maj, min, pat, letter_rank, _) = parse_version_components(current)?;
    if letter_rank == 0 {
        Some(format!("{maj}.{min}.{pat}a-dev"))
    } else if letter_rank < 26 {
        let next_ch = (b'a' + (letter_rank as u8)) as char;
        Some(format!("{maj}.{min}.{pat}{next_ch}-dev"))
    } else {
        Some(format!("{maj}.{min}.{}a-dev", pat + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_v0_1_1f_dev_changelog_ordering_and_increments() {
        assert_eq!(APP_VERSION, "0.1.1f-dev");
        assert_eq!(CHANGELOG.len(), 10);
        assert_eq!(CHANGELOG[0].version, "0.1.1f-dev");
        assert_eq!(CHANGELOG[1].version, "0.1.1e-dev");
        assert_eq!(CHANGELOG[2].version, "0.1.1d-dev");
        assert_eq!(CHANGELOG[3].version, "0.1.1c-dev");
        assert_eq!(CHANGELOG[4].version, "0.1.1b-dev");
        assert_eq!(CHANGELOG[5].version, "0.1.1a-dev");
        assert_eq!(CHANGELOG[6].version, "0.1.1-fix");
        assert_eq!(CHANGELOG[7].version, "0.1.1");
        assert_eq!(CHANGELOG[8].version, "0.1.0-fix");
        assert_eq!(CHANGELOG[9].version, "0.1.0");
        assert_eq!(CHANGELOG[9].notes, &["Initial release"]);
        let (recent, older) = split_changelog(CHANGELOG);
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].version, "0.1.1f-dev");
        assert_eq!(recent[1].version, "0.1.1e-dev");
        assert_eq!(older.len(), 8);
        assert_eq!(older[0].version, "0.1.1d-dev");
        assert_eq!(older[7].version, "0.1.0");

        assert_eq!(next_patch_version("0.1.0").as_deref(), Some("0.1.1"));
        assert_eq!(next_patch_version("0.1.1-fix").as_deref(), Some("0.1.2"));
        assert_eq!(next_patch_version("0.1.1a-dev").as_deref(), Some("0.1.2"));
        assert_eq!(next_dev_version("0.1.1-fix").as_deref(), Some("0.1.1a-dev"));
        assert_eq!(
            next_dev_version("0.1.1a-dev").as_deref(),
            Some("0.1.1b-dev")
        );
        assert_eq!(
            next_dev_version("0.1.1b-dev").as_deref(),
            Some("0.1.1c-dev")
        );
        assert_eq!(
            next_dev_version("0.1.1c-dev").as_deref(),
            Some("0.1.1d-dev")
        );
        assert_eq!(
            next_dev_version("0.1.1d-dev").as_deref(),
            Some("0.1.1e-dev")
        );
        assert_eq!(
            next_dev_version("0.1.1e-dev").as_deref(),
            Some("0.1.1f-dev")
        );
        assert_eq!(
            next_dev_version("0.1.1z-dev").as_deref(),
            Some("0.1.2a-dev")
        );
        assert!(is_newer_version("0.1.1a-dev", "0.1.1-fix"));
        assert!(is_newer_version("0.1.1b-dev", "0.1.1a-dev"));
        assert!(is_newer_version("0.1.1c-dev", "0.1.1b-dev"));
        assert!(is_newer_version("0.1.1d-dev", "0.1.1c-dev"));
        assert!(is_newer_version("0.1.1e-dev", "0.1.1d-dev"));
        assert!(is_newer_version("0.1.1f-dev", "0.1.1e-dev"));
        assert!(is_newer_version("0.1.2", "0.1.1f-dev"));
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
