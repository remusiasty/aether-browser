use crate::config::{AppearanceMode, GlassSettings};
use crate::platform::PlatformCapabilities;
use std::path::PathBuf;

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn detect_capabilities() -> PlatformCapabilities {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let upper = desktop.to_ascii_uppercase();

    let display_server = if wayland { "wayland" } else { "x11" };
    let supports_native_blur = wayland
        && (upper.contains("KDE")
            || upper.contains("GNOME")
            || upper.contains("HYPRLAND")
            || upper.contains("COSMIC"));

    let blur_mechanism = if wayland {
        "Wayland ext-background-effect-v1 / KWin blur (with translucent fallback)"
    } else {
        "X11 compositor blur property / translucent fallback"
    };

    PlatformCapabilities {
        os_name: "linux",
        display_server,
        supports_native_blur,
        supports_mica: false,
        blur_mechanism,
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn apply_wayland_blur_hint(_appearance: AppearanceMode, _glass: &GlassSettings) {
    // rust-glass renders optical GPU Liquid Glass via Vulkan/wgpu directly across X11 and Wayland.
}

/// Decodes GNOME/KDE `file://` URIs (including surrounding quotes and `%XX` escapes).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn decode_file_uri(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('\'').trim_matches('"').trim();
    if trimmed.is_empty() || trimmed == "none" {
        return None;
    }
    let path_str = if let Some(rest) = trimmed.strip_prefix("file://localhost") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        rest
    } else if trimmed.starts_with('/') {
        trimmed
    } else {
        return None;
    };

    let mut out = Vec::with_capacity(path_str.len());
    let bytes = path_str.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_xdg_user_dir_line(line: &str, key: &str, home: &str) -> Option<PathBuf> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let rest = trimmed.strip_prefix(key)?.trim_start();
    let val = rest
        .strip_prefix('=')?
        .trim()
        .trim_matches('"')
        .trim_matches('\'');
    if val.is_empty() {
        return None;
    }
    let expanded = if let Some(tail) = val.strip_prefix("$HOME") {
        format!("{home}{tail}")
    } else if let Some(tail) = val.strip_prefix("${HOME}") {
        format!("{home}{tail}")
    } else {
        val.to_owned()
    };
    Some(PathBuf::from(expanded))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_kde_dark_scheme(kdeglobals: &str) -> Option<bool> {
    for line in kdeglobals.lines() {
        let t = line.trim();
        if let Some(val) = t.strip_prefix("ColorScheme=") {
            let low = val.trim().to_ascii_lowercase();
            if low.contains("dark") || low.contains("obsidian") || low.contains("night") {
                return Some(true);
            }
            if low.contains("light") || low.contains("day") || low == "breeze" {
                return Some(false);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn read_gnome_gsetting(schema: &str, key: &str) -> Option<String> {
    let out = std::process::Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!val.is_empty()).then_some(val)
}

#[cfg(target_os = "linux")]
pub fn system_uses_dark_theme() -> bool {
    if let Ok(gtk_theme) = std::env::var("GTK_THEME") {
        let low = gtk_theme.to_ascii_lowercase();
        if low.ends_with(":dark") || low.contains("-dark") {
            return true;
        }
        if low.ends_with(":light") || low.contains("-light") {
            return false;
        }
    }

    if let Some(scheme) = read_gnome_gsetting("org.gnome.desktop.interface", "color-scheme") {
        let low = scheme.to_ascii_lowercase();
        if low.contains("prefer-dark") {
            return true;
        }
        if low.contains("prefer-light") {
            return false;
        }
    }

    if let Some(gtk_theme) = read_gnome_gsetting("org.gnome.desktop.interface", "gtk-theme") {
        let low = gtk_theme.to_ascii_lowercase();
        if low.contains("dark") {
            return true;
        }
        if low.contains("light") {
            return false;
        }
    }

    if let Some(home) = std::env::var_os("HOME") {
        let kde_cfg = PathBuf::from(home).join(".config").join("kdeglobals");
        if let Ok(raw) = std::fs::read_to_string(kde_cfg)
            && let Some(is_dark) = parse_kde_dark_scheme(&raw)
        {
            return is_dark;
        }
    }

    true
}

#[cfg(target_os = "linux")]
pub fn desktop_wallpaper_path() -> Option<PathBuf> {
    let dark = system_uses_dark_theme();
    let keys = if dark {
        ["picture-uri-dark", "picture-uri"]
    } else {
        ["picture-uri", "picture-uri-dark"]
    };
    for key in keys {
        if let Some(raw) = read_gnome_gsetting("org.gnome.desktop.background", key)
            && let Some(path) = decode_file_uri(&raw)
            && path.is_file()
        {
            return Some(path);
        }
    }

    if let Some(home) = std::env::var_os("HOME") {
        let plasma_rc = PathBuf::from(home)
            .join(".config")
            .join("plasma-org.kde.plasma.desktop-appletsrc");
        if let Ok(raw) = std::fs::read_to_string(plasma_rc) {
            for line in raw.lines() {
                if let Some(val) = line.trim().strip_prefix("Image=")
                    && let Some(path) = decode_file_uri(val)
                    && path.is_file()
                {
                    return Some(path);
                }
            }
        }
    }

    None
}

#[cfg(target_os = "linux")]
pub fn default_downloads_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR").map(PathBuf::from)
        && !dir.as_os_str().is_empty()
    {
        return Some(dir);
    }
    let home = std::env::var("HOME").ok()?;
    let user_dirs = PathBuf::from(&home).join(".config").join("user-dirs.dirs");
    if let Ok(raw) = std::fs::read_to_string(user_dirs) {
        for line in raw.lines() {
            if let Some(dir) = parse_xdg_user_dir_line(line, "XDG_DOWNLOAD_DIR", &home) {
                return Some(dir);
            }
        }
    }
    Some(PathBuf::from(home).join("Downloads"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_file_uris_xdg_dirs_and_kde_themes() {
        assert_eq!(
            decode_file_uri(" 'file:///home/alex/Pictures/My%20Wallpaper.png' "),
            Some(PathBuf::from("/home/alex/Pictures/My Wallpaper.png"))
        );
        assert_eq!(decode_file_uri("none"), None);
        assert_eq!(
            parse_xdg_user_dir_line(
                r#"XDG_DOWNLOAD_DIR="$HOME/Downloads/Aether""#,
                "XDG_DOWNLOAD_DIR",
                "/home/alex"
            ),
            Some(PathBuf::from("/home/alex/Downloads/Aether"))
        );
        assert_eq!(
            parse_kde_dark_scheme("[General]\nColorScheme=BreezeDark\n"),
            Some(true)
        );
        assert_eq!(
            parse_kde_dark_scheme("[General]\nColorScheme=Breeze\n"),
            Some(false)
        );
    }
}
