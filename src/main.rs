#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
fn try_launch_unified_host() -> Option<i32> {
    use std::path::PathBuf;
    use std::process::Command;

    if std::env::var_os("AETHER_NO_TRAMPOLINE").is_some()
        || std::env::var_os("AETHER_HOST_DLL").is_some()
    {
        return None;
    }

    let current_exe = std::env::current_exe().ok()?;
    let exe_dir = current_exe.parent()?;
    let dll_path = exe_dir.join("aether_browser_core.dll");
    if !dll_path.is_file() {
        return None;
    }

    // If we are already running from a folder alongside xul.dll (unified binary), run directly.
    if exe_dir.join("xul.dll").is_file() {
        return None;
    }

    let gecko_candidates = [
        exe_dir.join("gecko").join("aether-browser.exe"),
        PathBuf::from("engine/obj-gecko/dist/bin/aether-browser.exe"),
        exe_dir.join("gecko").join("firefox.exe"),
        PathBuf::from("engine/obj-gecko/dist/bin/firefox.exe"),
    ];
    let unified_exe = gecko_candidates.into_iter().find(|p| p.is_file())?;

    let mut cmd = Command::new(&unified_exe);
    cmd.args(std::env::args_os().skip(1))
        .env("AETHER_HOST_DLL", &dll_path);

    let ini_candidates = [
        exe_dir.join("gecko-app").join("application.ini"),
        PathBuf::from("engine/gecko/app/application.ini"),
    ];
    if std::env::var_os("AETHER_GECKO_APP_INI").is_none()
        && let Some(ini) = ini_candidates.into_iter().find(|p| p.is_file())
        && let Ok(abs_ini) = std::fs::canonicalize(&ini)
    {
        let stripped = abs_ini.to_string_lossy();
        let clean = stripped.strip_prefix(r"\\?\").unwrap_or(&stripped);
        cmd.env("AETHER_GECKO_APP_INI", clean);
    }

    if cmd.spawn().is_ok() {
        return Some(0);
    }
    None
}

fn main() {
    #[cfg(target_os = "windows")]
    if let Some(code) = try_launch_unified_host() {
        std::process::exit(code);
    }

    let reset_first_run = std::env::args().any(|a| a == "--reset-first-run" || a == "--fresh");
    let code = aether_browser_core::run_browser_cli(reset_first_run);
    if code != 0 {
        std::process::exit(code);
    }
}
