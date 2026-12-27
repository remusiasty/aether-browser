#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../installer_common.rs"]
mod installer_common;
#[path = "../version.rs"]
mod version;

#[cfg(target_os = "windows")]
fn run_windows_uninstall() -> Result<(), String> {
    use installer_common::win::{
        cleanup_all_registry_keys, common_programs_dir, public_desktop_dir,
        resolve_installed_dir_fallback, show_message_box, terminate_aether_processes_in_dir,
        to_wide, user_desktop_dir, user_programs_dir,
    };
    use installer_common::{UninstallPlanContext, build_uninstall_plan};
    use std::fs;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use version::APP_NAME;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_YESNO, MessageBoxW,
    };

    let args: Vec<String> = std::env::args().collect();
    let silent = args.iter().any(|a| a.eq_ignore_ascii_case("/S"));
    let self_exe = std::env::current_exe().ok();
    let install_dir = resolve_installed_dir_fallback(self_exe.as_deref());

    let local_app = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming_app = std::env::var_os("APPDATA").map(PathBuf::from);
    let temp_dir = std::env::temp_dir();
    let user_progs = user_programs_dir();
    let common_progs = common_programs_dir();
    let user_desk = user_desktop_dir();
    let public_desk = public_desktop_dir();

    let plan = build_uninstall_plan(UninstallPlanContext {
        install_dir: install_dir.clone(),
        local_app_data: local_app.as_deref(),
        roaming_app_data: roaming_app.as_deref(),
        temp_dir: Some(&temp_dir),
        user_programs_dir: user_progs.as_deref(),
        common_programs_dir: common_progs.as_deref(),
        user_desktop_dir: user_desk.as_deref(),
        public_desktop_dir: public_desk.as_deref(),
    });

    if !silent {
        let loc_note = plan
            .install_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(Not found — data & registry cleanup only)".to_owned());
        let msg = format!(
            "Completely uninstall {APP_NAME}?\n\n\
             This will permanently remove ALL associated files and settings:\n\
             • Application files: {loc_note}\n\
             • User profiles, SQLite databases, bookmarks, history & extensions\n\
             • All caches and temporary files\n\
             • Start Menu & Desktop shortcuts\n\
             • All {APP_NAME} Windows Registry keys and URL/file associations"
        );
        let t = to_wide(&format!("Uninstall {APP_NAME}"));
        let m = to_wide(&msg);
        // SAFETY: Valid Win32 MessageBoxW UTF-16 dialog.
        let choice = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                m.as_ptr(),
                t.as_ptr(),
                MB_YESNO | MB_ICONWARNING,
            )
        };
        if choice != IDYES {
            return Ok(());
        }
    }

    if let Some(ref dir) = plan.install_dir {
        terminate_aether_processes_in_dir(dir);
    }

    // 1. Delete shortcuts and shortcut directories.
    for lnk in &plan.shortcut_files {
        let _ = fs::remove_file(lnk);
    }
    for dir in &plan.shortcut_dirs {
        let _ = fs::remove_dir_all(dir);
    }

    // 2. Delete all profile, SQLite, Gecko cache, and crash directories.
    for dir in &plan.data_and_cache_dirs {
        if dir.exists() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    // 3. Delete all Aether temporary files and folders.
    for tmp in &plan.temp_entries {
        if tmp.is_dir() {
            let _ = fs::remove_dir_all(tmp);
        } else if tmp.is_file() {
            let _ = fs::remove_file(tmp);
        }
    }

    // 4. Delete all Windows Registry keys, URL ProgIDs, App Paths & Uninstall entries.
    cleanup_all_registry_keys();

    // 5. Delete everything inside InstallDir except active uninstall.exe, then schedule self-delete.
    if let Some(ref dir) = plan.install_dir
        && dir.is_dir()
    {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if self_exe.as_ref().is_some_and(|me| *me == p) {
                    continue;
                }
                if p.is_dir() {
                    let _ = fs::remove_dir_all(&p);
                } else {
                    let _ = fs::remove_file(&p);
                }
            }
        }

        // Schedule delayed hidden self-deletion of uninstall.exe + empty install directory + batch script itself.
        let batch_path = temp_dir.join(format!("aether_cleanup_{}.cmd", std::process::id()));
        let dir_str = dir.to_string_lossy();
        let self_str = self_exe
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let script = format!(
            "@echo off\r\n\
             ping -n 3 127.0.0.1 >nul\r\n\
             if exist \"{self_str}\" del /f /q \"{self_str}\" >nul 2>&1\r\n\
             if exist \"{dir_str}\" rmdir /s /q \"{dir_str}\" >nul 2>&1\r\n\
             del /f /q \"%~f0\" >nul 2>&1\r\n"
        );
        if fs::write(&batch_path, script).is_ok() {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            let _ = std::process::Command::new("cmd.exe")
                .args(["/C", &batch_path.to_string_lossy()])
                .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
                .spawn();
        }
    }

    if !silent {
        show_message_box(
            &format!("{APP_NAME} Uninstalled"),
            &format!(
                "All {APP_NAME} files, caches, profiles, temporary files, shortcuts, and Windows Registry entries have been removed."
            ),
            MB_ICONINFORMATION,
        );
    }
    Ok(())
}

fn main() {
    #[cfg(target_os = "windows")]
    if let Err(err) = run_windows_uninstall() {
        installer_common::win::show_message_box(
            "Aether Browser Uninstall Error",
            &err,
            windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
        );
        std::process::exit(1);
    }

    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("Aether Windows Uninstaller is intended for Windows hosts.");
        std::process::exit(1);
    }
}
