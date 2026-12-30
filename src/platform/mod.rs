#[cfg(target_os = "windows")]
pub mod dxgi;
pub mod linux;
pub mod macos;
pub mod shm;
pub mod windows;

/// Pending frame update (full SHM frame, dirty SHM sub-rect, or zero-copy DXGI handle).
#[derive(Clone)]
pub enum PendingFrame {
    Full(RawFrame),
    Dirty {
        seq: u64,
        full_w: u32,
        full_h: u32,
        dirty: shm::DirtyRect,
        bgra: Vec<u8>,
    },
    Dxgi(shm::DxgiFrameMetadata),
}

impl From<shm::FrameUpdate> for PendingFrame {
    fn from(upd: shm::FrameUpdate) -> Self {
        match upd {
            shm::FrameUpdate::ShmFull {
                seq,
                width,
                height,
                bgra_pixels,
            } => Self::Full(RawFrame {
                seq,
                width,
                height,
                bgra: bgra_pixels,
            }),
            shm::FrameUpdate::ShmDirty {
                seq,
                width,
                height,
                dirty,
                bgra_subrect,
            } => Self::Dirty {
                seq,
                full_w: width,
                full_h: height,
                dirty,
                bgra: bgra_subrect,
            },
            shm::FrameUpdate::Dxgi(meta) => Self::Dxgi(meta),
        }
    }
}

/// Owned BGRA8 frame pixels produced by the Gecko shared-memory compositor.
#[derive(Clone)]
pub struct RawFrame {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl From<shm::FrameSnapshot> for RawFrame {
    fn from(snap: shm::FrameSnapshot) -> Self {
        Self {
            seq: snap.seq,
            width: snap.width,
            height: snap.height,
            bgra: snap.bgra_pixels,
        }
    }
}

use crate::config::{AppearanceMode, GlassSettings};
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("Blocked unsafe external URL scheme: {0}")]
    UnsafeUrlScheme(String),
    #[error("Shared memory error: {0}")]
    SharedMemory(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformCapabilities {
    pub os_name: &'static str,
    pub display_server: &'static str,
    pub supports_native_blur: bool,
    pub supports_mica: bool,
    pub blur_mechanism: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareProfile {
    pub cpu_threads: usize,
    pub total_ram_mb: u64,
    pub gpu_name: String,
    pub is_old_hardware: bool,
}

/// Detect CPU threads, physical memory, and GPU tier so older hardware avoids costly effects by default.
pub fn detect_hardware_profile(gpu_name: &str, gpu_low_end: bool) -> HardwareProfile {
    let cpu_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    #[cfg(target_os = "windows")]
    let total_ram_mb = windows::total_system_ram_mb();
    #[cfg(not(target_os = "windows"))]
    let total_ram_mb = 0;

    let weak_cpu = cpu_threads <= 4;
    let low_ram = total_ram_mb > 0 && total_ram_mb <= 6144;
    let is_old_hardware = gpu_low_end || weak_cpu || low_ram;

    HardwareProfile {
        cpu_threads,
        total_ram_mb,
        gpu_name: gpu_name.to_owned(),
        is_old_hardware,
    }
}

/// Detect runtime OS capabilities for backdrop blur and window integration.
pub fn detect_capabilities() -> PlatformCapabilities {
    #[cfg(target_os = "windows")]
    {
        windows::detect_capabilities()
    }
    #[cfg(target_os = "macos")]
    {
        macos::detect_capabilities()
    }
    #[cfg(target_os = "linux")]
    {
        linux::detect_capabilities()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        PlatformCapabilities {
            os_name: std::env::consts::OS,
            display_server: "unknown",
            supports_native_blur: false,
            supports_mica: false,
            blur_mechanism: "Translucent tint fallback",
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowBackgroundAppearance {
    Opaque,
    Blurred,
    MicaBackdrop,
    Transparent,
}

/// Choose the appropriate background appearance for the requested mode and platform.
#[allow(dead_code)]
pub fn resolve_window_background(
    appearance: AppearanceMode,
    glass: &GlassSettings,
    caps: &PlatformCapabilities,
) -> WindowBackgroundAppearance {
    if !appearance.uses_blurred_wallpaper() || glass.reduced_transparency {
        return WindowBackgroundAppearance::Opaque;
    }

    if !caps.supports_native_blur {
        return WindowBackgroundAppearance::Transparent;
    }

    #[cfg(target_os = "windows")]
    {
        if glass.blur_strength >= 0.45 {
            WindowBackgroundAppearance::Blurred
        } else if caps.supports_mica {
            WindowBackgroundAppearance::MicaBackdrop
        } else {
            WindowBackgroundAppearance::Transparent
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = glass;
        WindowBackgroundAppearance::Blurred
    }
}

/// Resolve OS desktop wallpaper path if available on the current platform.
pub fn current_desktop_wallpaper_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        windows::desktop_wallpaper_path()
    }
    #[cfg(target_os = "linux")]
    {
        linux::desktop_wallpaper_path()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

/// Apply live OS window frame styling without restarting the application.
pub fn apply_window_chrome(
    hwnd_raw: Option<isize>,
    appearance: AppearanceMode,
    glass: &GlassSettings,
) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = hwnd_raw {
        windows::apply_windows_chrome_style(hwnd, appearance, glass);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, appearance, glass);
    }
    #[cfg(target_os = "macos")]
    macos::apply_vibrancy_if_supported(appearance, glass);
    #[cfg(target_os = "linux")]
    linux::apply_wayland_blur_hint(appearance, glass);
}

/// Detect whether the OS user prefers Dark Mode (reads Windows registry / Linux GTK+GNOME+KDE).
pub fn detect_system_dark_theme() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::system_uses_dark_theme()
    }
    #[cfg(target_os = "linux")]
    {
        linux::system_uses_dark_theme()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        true
    }
}

/// Open a completed downloaded file using its default OS handler.
pub fn open_downloaded_file(path: &str) {
    #[cfg(target_os = "windows")]
    {
        windows::open_downloaded_file(path);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Open the OS file manager with the downloaded file highlighted.
pub fn show_in_file_manager(path: &str) {
    #[cfg(target_os = "windows")]
    {
        windows::reveal_downloaded_file(path);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .args(["-R", path])
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(parent) = std::path::Path::new(path).parent() {
            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

/// Resolve the OS user Downloads directory accurately (falling back to `$HOME/Downloads`).
pub fn default_downloads_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Some(dir) = windows::default_downloads_dir() {
        return dir;
    }
    #[cfg(target_os = "linux")]
    if let Some(dir) = linux::default_downloads_dir() {
        return dir;
    }
    std::env::var_os("XDG_DOWNLOAD_DIR")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|p| {
            if p.ends_with("Downloads") {
                p
            } else {
                p.join("Downloads")
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Pick an image file for custom browser wallpaper.
pub fn pick_image_file(initial: Option<&std::path::Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]);
    if let Some(dir) = initial {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

/// Pick a local update installer or package using the native OS file dialog.
pub fn pick_update_installer_file(initial: Option<&std::path::Path>) -> Option<PathBuf> {
    let dialog_base = rfd::FileDialog::new().set_title("Select Aether Browser Update Package");
    #[cfg(target_os = "windows")]
    let mut dialog = dialog_base.add_filter("Aether Installer (*.exe, *.msi)", &["exe", "msi"]);
    #[cfg(not(target_os = "windows"))]
    let mut dialog = dialog_base.add_filter(
        "Aether Package (*.tar.gz, *.AppImage, *.deb)",
        &["gz", "tgz", "appimage", "deb"],
    );
    if let Some(dir) = initial {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

/// Open an existing directory in the OS file manager.
pub fn open_directory(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Pick a directory using the native OS file dialog.
pub fn pick_directory(initial: Option<&std::path::Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(dir) = initial {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder()
}

/// Pick a file using the native OS file dialog.
#[allow(dead_code)]
pub fn pick_open_file(initial: Option<&std::path::Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(dir) = initial {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

/// Pick a save destination using the native OS file dialog.
#[allow(dead_code)]
pub fn pick_save_file(default_name: &str, initial: Option<&std::path::Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_file_name(default_name);
    if let Some(dir) = initial {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file()
}

/// Resolve the default per-user persistent application data directory.
pub fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("AetherBrowser");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("AetherBrowser");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("aether-browser");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("aether-browser");
    }
    PathBuf::from(".aether-data")
}

/// Validate an external URL before handing it off to the OS shell.
pub fn sanitize_external_url(raw: &str) -> Result<String, PlatformError> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Ok(trimmed.to_owned())
    } else {
        Err(PlatformError::UnsafeUrlScheme(trimmed.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_external_urls() {
        assert!(sanitize_external_url("https://mozilla.org").is_ok());
        assert!(sanitize_external_url("http://localhost:3000").is_ok());
        assert!(sanitize_external_url("javascript:alert(1)").is_err());
        assert!(sanitize_external_url("file:///C:/Windows/System32/cmd.exe").is_err());
    }

    #[test]
    fn glass_fallback_respects_reduced_transparency() {
        let caps = PlatformCapabilities {
            os_name: "windows",
            display_server: "win32",
            supports_native_blur: true,
            supports_mica: true,
            blur_mechanism: "DWM",
        };
        let glass = GlassSettings {
            reduced_transparency: true,
            ..Default::default()
        };
        assert_eq!(
            resolve_window_background(AppearanceMode::Glass, &glass, &caps),
            WindowBackgroundAppearance::Opaque
        );
    }
}
