#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../installer_common.rs"]
mod installer_common;
#[path = "../version.rs"]
mod version;

#[cfg(target_os = "windows")]
fn run_windows_setup() -> Result<(), String> {
    use installer_common::win::{
        common_programs_dir, create_shortcut_lnk, public_desktop_dir,
        register_windows_installation, show_message_box, terminate_aether_processes_in_dir,
        user_desktop_dir, user_programs_dir,
    };
    use installer_common::{
        default_all_users_install_dir, default_per_user_install_dir, extract_embedded_package,
        read_embedded_manifest,
    };
    use std::path::PathBuf;
    use version::{APP_NAME, APP_VERSION, REPO_URL};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_YESNO,
    };

    let args: Vec<String> = std::env::args().collect();
    let silent = args.iter().any(|a| a.eq_ignore_ascii_case("/S"));
    let all_users = args.iter().any(|a| a.eq_ignore_ascii_case("/ALLUSERS"));
    let skip_shortcuts = args.iter().any(|a| a.eq_ignore_ascii_case("/NOSHORTCUTS"));
    let skip_reg = args.iter().any(|a| a.eq_ignore_ascii_case("/NOREG"));
    let launch_after = args.iter().any(|a| a.eq_ignore_ascii_case("/LAUNCH"));

    let custom_dir = args
        .iter()
        .find_map(|a| a.strip_prefix("/D=").or_else(|| a.strip_prefix("/d=")))
        .map(PathBuf::from);

    let install_dir = custom_dir.unwrap_or_else(|| {
        if all_users {
            default_all_users_install_dir()
        } else {
            default_per_user_install_dir()
        }
    });

    let self_exe =
        std::env::current_exe().map_err(|e| format!("Cannot locate installer executable: {e}"))?;
    let (_, manifest) = read_embedded_manifest(&self_exe)?;
    let total_raw_bytes: u64 = manifest.iter().map(|m| m.uncompressed_len).sum();
    let est_kb = ((total_raw_bytes / 1024).max(1)) as u32;

    if launch_after {
        let exe_path = install_dir.join("aether-browser.exe");
        if exe_path.is_file() {
            let _ = std::process::Command::new(&exe_path).spawn();
        }
    }

    if !silent {
        let prompt = format!(
            "Install {APP_NAME} v{APP_VERSION}?\n\n\
             Destination: {}\n\
             Files: {} ({:.1} MB)\n\
             Source: {REPO_URL}\n\n\
             This will install Aether Browser, register it in Windows Apps & Features, \
             create Start Menu & Desktop shortcuts, and configure a complete uninstaller.",
            install_dir.display(),
            manifest.len(),
            total_raw_bytes as f64 / (1024.0 * 1024.0)
        );
        let t = installer_common::win::to_wide(&format!("{APP_NAME} v{APP_VERSION} Setup"));
        let m = installer_common::win::to_wide(&prompt);
        // SAFETY: Valid UTF-16 null-terminated MessageBoxW prompt.
        let choice = unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                m.as_ptr(),
                t.as_ptr(),
                MB_YESNO | MB_ICONINFORMATION,
            )
        };
        if choice != IDYES {
            return Ok(());
        }
    }

    terminate_aether_processes_in_dir(&install_dir);
    extract_embedded_package(&self_exe, &install_dir, |_, _, _| {})?;

    let root_hkey = if all_users {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    if !skip_reg {
        register_windows_installation(root_hkey, &install_dir, est_kb, true)?;
    }

    if !skip_shortcuts && !skip_reg {
        let exe_path = install_dir.join("aether-browser.exe");
        let uninstall_path = install_dir.join("uninstall.exe");
        let ico_path = install_dir.join("aether.ico");
        let icon_ref = if ico_path.is_file() {
            ico_path
        } else {
            exe_path.clone()
        };

        if let Some(programs_dir) = if all_users {
            common_programs_dir().or_else(user_programs_dir)
        } else {
            user_programs_dir()
        } {
            let folder = programs_dir.join(APP_NAME);
            create_shortcut_lnk(
                &folder.join("Aether Browser.lnk"),
                &exe_path,
                &install_dir,
                "Aether Browser (Rust + Mozilla Gecko)",
                &icon_ref,
            )?;
            create_shortcut_lnk(
                &folder.join("Uninstall Aether Browser.lnk"),
                &uninstall_path,
                &install_dir,
                "Completely uninstall Aether Browser and all browser data",
                &uninstall_path,
            )?;
        }

        if let Some(desktop) = if all_users {
            public_desktop_dir().or_else(user_desktop_dir)
        } else {
            user_desktop_dir()
        } {
            create_shortcut_lnk(
                &desktop.join("Aether Browser.lnk"),
                &exe_path,
                &install_dir,
                "Aether Browser",
                &icon_ref,
            )?;
        }
    }

    if launch_after {
        let exe_path = install_dir.join("aether-browser.exe");
        if exe_path.is_file() {
            let _ = std::process::Command::new(&exe_path).spawn();
        }
    }

    if !silent {
        show_message_box(
            &format!("{APP_NAME} Setup Complete"),
            &format!(
                "{APP_NAME} v{APP_VERSION} has been installed to:\n{}\n\nLaunch it from the Start Menu or Desktop shortcut.",
                install_dir.display()
            ),
            MB_ICONINFORMATION,
        );
    }
    let _ = MB_ICONERROR;
    Ok(())
}

fn main() {
    #[cfg(target_os = "windows")]
    if let Err(err) = run_windows_setup() {
        installer_common::win::show_message_box(
            "Aether Browser Setup Error",
            &err,
            windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
        );
        std::process::exit(1);
    }

    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("Aether Windows Installer is intended for Windows hosts.");
        std::process::exit(1);
    }
}
