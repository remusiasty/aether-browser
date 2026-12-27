use crate::config::{AppearanceMode, GlassSettings};
use crate::platform::PlatformCapabilities;
use std::path::PathBuf;
use std::sync::OnceLock;

pub fn detect_capabilities() -> PlatformCapabilities {
    let build = windows_build_number();
    let supports_mica = build >= 22621;
    let supports_native_blur = build >= 17763;
    let blur_mechanism = if supports_mica {
        "rust-glass wgpu Optical Shaders + Windows 11 DWM Frame"
    } else if supports_native_blur {
        "rust-glass wgpu Optical Shaders + Win32 Composition"
    } else {
        "rust-glass wgpu Optical Shaders"
    };

    PlatformCapabilities {
        os_name: "windows",
        display_server: "win32",
        supports_native_blur,
        supports_mica,
        blur_mechanism,
    }
}

#[cfg(target_os = "windows")]
pub fn total_system_ram_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `status.dwLength` is initialized to exact struct size before calling Win32 API.
    let ok = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    if ok != 0 {
        status.ullTotalPhys / (1024 * 1024)
    } else {
        0
    }
}

#[cfg(target_os = "windows")]
pub fn system_uses_dark_theme() -> bool {
    use std::os::windows::process::CommandExt;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    static CACHE: OnceLock<Mutex<(Instant, bool)>> = OnceLock::new();
    if let Some(cell) = CACHE.get()
        && let Ok(guard) = cell.lock()
        && guard.0.elapsed() < Duration::from_secs(2)
    {
        return guard.1;
    }

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut detected = true;
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "/v",
            "AppsUseLightTheme",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    if let Ok(out) = output {
        let text = String::from_utf8_lossy(&out.stdout);
        for token in text.split_whitespace().rev() {
            if let Some(hex) = token.strip_prefix("0x")
                && let Ok(v) = u32::from_str_radix(hex, 16)
            {
                detected = v == 0;
                break;
            }
            if let Ok(v) = token.parse::<u32>() {
                detected = v == 0;
                break;
            }
        }
    }
    let cell = CACHE.get_or_init(|| Mutex::new((Instant::now(), detected)));
    if let Ok(mut guard) = cell.lock() {
        *guard = (Instant::now(), detected);
    }
    detected
}

#[cfg(not(target_os = "windows"))]
pub fn system_uses_dark_theme() -> bool {
    true
}

#[cfg(target_os = "windows")]
fn clean_win_path(path: &std::path::Path) -> PathBuf {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let raw = resolved.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{stripped}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        resolved
    }
}

/// Resolve the OS-configured Windows Downloads folder (`FOLDERID_Downloads`).
#[cfg(target_os = "windows")]
pub fn default_downloads_dir() -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath};

    let mut ptr: *mut u16 = std::ptr::null_mut();
    // SAFETY: `FOLDERID_Downloads` is valid; `SHGetKnownFolderPath` allocates `ptr` with COM allocator and we free it via `CoTaskMemFree`.
    let hr =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut ptr) };
    if hr < 0 || ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    // SAFETY: Win32 guarantees `ptr` points to a null-terminated UTF-16 string while non-null.
    unsafe {
        while *ptr.add(len) != 0 && len < 32_768 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let path = PathBuf::from(String::from_utf16_lossy(slice));
        CoTaskMemFree(ptr.cast());
        if path.is_dir() {
            Some(clean_win_path(&path))
        } else {
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn default_downloads_dir() -> Option<PathBuf> {
    None
}

#[cfg(target_os = "windows")]
pub fn open_downloaded_file(path: &str) {
    let target = std::path::Path::new(path);
    if !target.is_file() {
        return;
    }
    let clean = clean_win_path(target);
    let _ = std::process::Command::new("explorer.exe")
        .arg(clean)
        .spawn();
}

#[cfg(target_os = "windows")]
pub fn reveal_downloaded_file(path: &str) {
    use std::os::windows::process::CommandExt;

    let target = std::path::Path::new(path);
    if target.exists() {
        let clean = clean_win_path(target);
        let text = clean.to_string_lossy();
        if !text.contains('"') {
            // Keep `/select,` unquoted outside `"..."`; otherwise Win32 Explorer misparses switches and falls back to Documents.
            let _ = std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{text}\""))
                .spawn();
            return;
        }
    }
    if let Some(parent) = target.parent()
        && parent.is_dir()
    {
        let _ = std::process::Command::new("explorer.exe")
            .arg(clean_win_path(parent))
            .spawn();
        return;
    }
    if let Some(dl) = default_downloads_dir() {
        let _ = std::process::Command::new("explorer.exe").arg(dl).spawn();
    }
}

#[cfg(not(target_os = "windows"))]
pub fn open_downloaded_file(_path: &str) {}

#[cfg(not(target_os = "windows"))]
pub fn reveal_downloaded_file(_path: &str) {}

/// Read the active Windows desktop wallpaper path via SystemParametersInfoW(SPI_GETDESKWALLPAPER).
#[cfg(target_os = "windows")]
pub fn desktop_wallpaper_path() -> Option<PathBuf> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SystemParametersInfoW,
    };

    let mut buf = [0u16; 520];
    // SAFETY: Stack UTF-16 buffer of exact capacity `buf.len()`; Win32 populates null-terminated path.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            buf.as_mut_ptr().cast(),
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    let path = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    path.is_file().then_some(path)
}

#[cfg(not(target_os = "windows"))]
pub fn desktop_wallpaper_path() -> Option<PathBuf> {
    None
}

/// Apply native Windows 11 corner preference and dark/light titlebar without forcing Acrylic alpha drops
/// on the opaque `wgpu` swapchain.
pub fn apply_windows_chrome_style(
    hwnd_raw: isize,
    appearance: AppearanceMode,
    _glass: &GlassSettings,
) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            DwmSetWindowAttribute,
        };

        let hwnd = hwnd_raw as HWND;
        if hwnd.is_null() {
            return;
        }
        let build = windows_build_number();
        let dark_mode: i32 = i32::from(crate::ui::appearance::is_dark_appearance(appearance));
        // SAFETY: Valid Win32 HWND; stack i32 attributes match Win32 DWM ABI.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const dark_mode).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            if build >= 22000 {
                let corner = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    (&raw const corner).cast(),
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, appearance);
    }
}

#[cfg(target_os = "windows")]
fn windows_build_number() -> u32 {
    use std::os::windows::process::CommandExt;

    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let output = std::process::Command::new("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                "/v",
                "CurrentBuildNumber",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if let Ok(out) = output {
            let text = String::from_utf8_lossy(&out.stdout);
            for token in text.split_whitespace().rev() {
                if let Ok(num) = token.parse::<u32>() {
                    return num;
                }
            }
        }
        22621
    })
}

#[cfg(not(target_os = "windows"))]
fn windows_build_number() -> u32 {
    0
}
