#![allow(dead_code)]

use crate::version::{APP_NAME, APP_VERSION, AUTHOR_NAME, REPO_URL};
use flate2::{Compression, Crc, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

pub const PKG_MAGIC: &[u8; 10] = b"AETHERPKG1";
pub const UNINSTALL_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherBrowser";
pub const APP_STATE_SUBKEY: &str = r"Software\AetherBrowser";
pub const APP_PATHS_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\App Paths\aether-browser.exe";
pub const STARTMENU_CLIENT_SUBKEY: &str = r"Software\Clients\StartMenuInternet\AetherBrowser";
pub const STARTMENU_CAPS_SUBKEY: &str =
    r"Software\Clients\StartMenuInternet\AetherBrowser\Capabilities";
pub const REGISTERED_APPS_SUBKEY: &str = r"Software\RegisteredApplications";
pub const REGISTERED_APPS_VALUE: &str = "AetherBrowser";
pub const PROGID_NAME: &str = "AetherHTML";
pub const PROGID_SUBKEY: &str = r"Software\Classes\AetherHTML";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageFileEntry {
    pub rel_path: String,
    pub uncompressed_len: u64,
    pub compressed_offset: u64,
    pub compressed_len: u64,
    pub crc32: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallPlan {
    pub install_dir: Option<PathBuf>,
    pub data_and_cache_dirs: Vec<PathBuf>,
    pub temp_entries: Vec<PathBuf>,
    pub shortcut_files: Vec<PathBuf>,
    pub shortcut_dirs: Vec<PathBuf>,
    pub registry_keys_to_delete: Vec<&'static str>,
    pub registry_values_to_delete: Vec<(&'static str, &'static str)>,
}

/// Filters out developer, symbol, test, and telemetry-harness artifacts from stable release staging.
pub fn is_excluded_dev_artifact(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/").to_ascii_lowercase();
    let file_name = norm.rsplit('/').next().unwrap_or(&norm);

    if matches!(
        file_name,
        "xpcshell.exe"
            | "certutil.exe"
            | "pk12util.exe"
            | "pingsender.exe"
            | "default-browser-agent.exe"
            | ".lldbinit"
            | ".mkdir.done"
            | "dependentlibs.list.gtest"
            | "scalarartifactdefinitions.json"
            | "eventartifactdefinitions.json"
            | "thumbs.db"
            | ".ds_store"
    ) {
        return true;
    }

    if [
        ".pdb",
        ".ilk",
        ".exp",
        ".lib",
        ".iobj",
        ".ipdb",
        ".sqlite",
        ".sqlite-wal",
        ".sqlite-shm",
        ".log",
    ]
    .iter()
    .any(|ext| file_name.ends_with(ext))
    {
        return true;
    }

    norm.split('/').any(|seg| {
        matches!(
            seg,
            "gmp-fake" | "gmp-fakeopenh264" | "screenshots" | "tests" | "uninstall"
        )
    })
}

/// Validates and normalizes relative archive paths to block path traversal (`..`, drive roots, NUL).
pub fn sanitize_rel_path(rel_path: &str) -> Result<PathBuf, String> {
    if rel_path.is_empty() || rel_path.contains('\0') {
        return Err("Empty or invalid archive path".to_owned());
    }
    let clean_str = rel_path.replace('\\', "/");
    let mut out = PathBuf::new();
    for comp in Path::new(&clean_str).components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.contains(':') {
                    return Err(format!("Blocked drive prefix in archive path: {rel_path}"));
                }
                out.push(part);
            }
            _ => {
                return Err(format!(
                    "Blocked unsafe path traversal in archive: {rel_path}"
                ));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err("Resolved archive path is empty".to_owned());
    }
    Ok(out)
}

/// Appends compressed clean payload + manifest trailer onto `base_setup_exe` -> `out_setup_exe`.
pub fn pack_stage_into_setup(
    base_setup_exe: &Path,
    stage_dir: &Path,
    out_setup_exe: &Path,
) -> Result<(usize, u64), String> {
    let base_bytes =
        fs::read(base_setup_exe).map_err(|e| format!("Failed reading setup stub: {e}"))?;
    if let Some(parent) = out_setup_exe.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating output dir: {e}"))?;
    }

    let mut files = Vec::new();
    collect_files_recursive(stage_dir, stage_dir, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.is_empty() {
        return Err("Stage directory contained zero packable release files".to_owned());
    }

    let out_file =
        File::create(out_setup_exe).map_err(|e| format!("Failed creating output exe: {e}"))?;
    let mut writer = BufWriter::new(out_file);
    writer
        .write_all(&base_bytes)
        .map_err(|e| format!("Failed writing setup stub: {e}"))?;

    let blobs_start_offset = base_bytes.len() as u64;
    let mut cur_rel_offset: u64 = 0;
    let mut manifest: Vec<PackageFileEntry> = Vec::with_capacity(files.len());
    let mut total_uncompressed: u64 = 0;

    for (rel_str, full_path) in &files {
        let mut src =
            BufReader::new(File::open(full_path).map_err(|e| format!("Open {rel_str}: {e}"))?);
        let mut raw_buf = Vec::new();
        src.read_to_end(&mut raw_buf)
            .map_err(|e| format!("Read {rel_str}: {e}"))?;

        let uncompressed_len = raw_buf.len() as u64;
        total_uncompressed = total_uncompressed.saturating_add(uncompressed_len);

        let mut crc = Crc::new();
        crc.update(&raw_buf);
        let crc32 = crc.sum();

        let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&raw_buf)
            .map_err(|e| format!("Compress {rel_str}: {e}"))?;
        let compressed = enc
            .finish()
            .map_err(|e| format!("Finish compress {rel_str}: {e}"))?;

        let compressed_len = compressed.len() as u64;
        writer
            .write_all(&compressed)
            .map_err(|e| format!("Write blob {rel_str}: {e}"))?;

        manifest.push(PackageFileEntry {
            rel_path: rel_str.clone(),
            uncompressed_len,
            compressed_offset: cur_rel_offset,
            compressed_len,
            crc32,
        });
        cur_rel_offset = cur_rel_offset.saturating_add(compressed_len);
    }

    let manifest_bytes =
        serde_json::to_vec(&manifest).map_err(|e| format!("Serialize manifest: {e}"))?;
    let manifest_len = manifest_bytes.len() as u64;
    writer
        .write_all(&manifest_bytes)
        .map_err(|e| format!("Write manifest: {e}"))?;
    writer
        .write_all(&manifest_len.to_le_bytes())
        .map_err(|e| format!("Write manifest len: {e}"))?;
    writer
        .write_all(&blobs_start_offset.to_le_bytes())
        .map_err(|e| format!("Write blobs offset: {e}"))?;
    writer
        .write_all(PKG_MAGIC)
        .map_err(|e| format!("Write magic: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("Flush setup exe: {e}"))?;

    Ok((manifest.len(), total_uncompressed))
}

fn collect_files_recursive(
    root: &Path,
    cur: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries =
        fs::read_dir(cur).map_err(|e| format!("Failed reading {}: {e}", cur.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_files_recursive(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| format!("Strip prefix: {e}"))?
                .to_string_lossy()
                .replace('\\', "/");
            if !is_excluded_dev_artifact(&rel) {
                out.push((rel, p));
            }
        }
    }
    Ok(())
}

/// Reads embedded `AETHERPKG1` manifest from a packaged installer executable.
pub fn read_embedded_manifest(pkg_path: &Path) -> Result<(u64, Vec<PackageFileEntry>), String> {
    let mut file = File::open(pkg_path).map_err(|e| format!("Open package: {e}"))?;
    let total_len = file
        .metadata()
        .map_err(|e| format!("Metadata error: {e}"))?
        .len();
    const TRAILER_LEN: u64 = 26;
    if total_len < TRAILER_LEN {
        return Err(
            "Installer executable does not contain an embedded release payload.".to_owned(),
        );
    }
    file.seek(SeekFrom::End(-(TRAILER_LEN as i64)))
        .map_err(|e| format!("Seek trailer: {e}"))?;
    let mut trailer = [0u8; 26];
    file.read_exact(&mut trailer)
        .map_err(|e| format!("Read trailer: {e}"))?;
    if &trailer[16..26] != PKG_MAGIC {
        return Err("Embedded package signature missing (standalone setup requires packaged release payload).".to_owned());
    }
    let manifest_len = u64::from_le_bytes(trailer[0..8].try_into().map_err(|_| "bad header")?);
    let blobs_start = u64::from_le_bytes(trailer[8..16].try_into().map_err(|_| "bad offset")?);
    if manifest_len == 0
        || manifest_len > 32 * 1024 * 1024
        || blobs_start + manifest_len + TRAILER_LEN > total_len
    {
        return Err("Corrupt embedded installer manifest bounds".to_owned());
    }
    let manifest_pos = total_len - TRAILER_LEN - manifest_len;
    file.seek(SeekFrom::Start(manifest_pos))
        .map_err(|e| format!("Seek manifest: {e}"))?;
    let mut manifest_buf = vec![0u8; manifest_len as usize];
    file.read_exact(&mut manifest_buf)
        .map_err(|e| format!("Read manifest: {e}"))?;
    let manifest: Vec<PackageFileEntry> =
        serde_json::from_slice(&manifest_buf).map_err(|e| format!("Parse manifest: {e}"))?;
    Ok((blobs_start, manifest))
}

/// Extracts and CRC-verifies all files from `pkg_path` into `target_dir`.
pub fn extract_embedded_package<F>(
    pkg_path: &Path,
    target_dir: &Path,
    mut on_progress: F,
) -> Result<usize, String>
where
    F: FnMut(usize, usize, &str),
{
    let (blobs_start, manifest) = read_embedded_manifest(pkg_path)?;
    fs::create_dir_all(target_dir).map_err(|e| format!("Create install dir: {e}"))?;
    let mut file = File::open(pkg_path).map_err(|e| format!("Open package: {e}"))?;
    let total = manifest.len();

    for (idx, entry) in manifest.iter().enumerate() {
        let rel = sanitize_rel_path(&entry.rel_path)?;
        let dest = target_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Create parent: {e}"))?;
        }

        file.seek(SeekFrom::Start(blobs_start + entry.compressed_offset))
            .map_err(|e| format!("Seek blob {}: {e}", entry.rel_path))?;
        let mut comp_buf = vec![0u8; entry.compressed_len as usize];
        file.read_exact(&mut comp_buf)
            .map_err(|e| format!("Read blob {}: {e}", entry.rel_path))?;

        let mut dec = DeflateDecoder::new(&comp_buf[..]);
        let mut out_bytes = Vec::with_capacity(entry.uncompressed_len as usize);
        dec.read_to_end(&mut out_bytes)
            .map_err(|e| format!("Decompress {}: {e}", entry.rel_path))?;

        let mut crc = Crc::new();
        crc.update(&out_bytes);
        if crc.sum() != entry.crc32 || out_bytes.len() as u64 != entry.uncompressed_len {
            return Err(format!(
                "Integrity verification failed for {}",
                entry.rel_path
            ));
        }

        let mut written = false;
        for attempt in 0..20 {
            match fs::write(&dest, &out_bytes) {
                Ok(()) => {
                    written = true;
                    break;
                }
                Err(e)
                    if attempt < 19
                        && matches!(
                            e.kind(),
                            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::WouldBlock
                        ) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(e) => return Err(format!("Write {}: {e}", dest.display())),
            }
        }
        if !written {
            return Err(format!("Timed out replacing {}", dest.display()));
        }
        on_progress(idx + 1, total, &entry.rel_path);
    }
    Ok(total)
}

#[derive(Debug, Clone, Default)]
pub struct UninstallPlanContext<'a> {
    pub install_dir: Option<PathBuf>,
    pub local_app_data: Option<&'a Path>,
    pub roaming_app_data: Option<&'a Path>,
    pub temp_dir: Option<&'a Path>,
    pub user_programs_dir: Option<&'a Path>,
    pub common_programs_dir: Option<&'a Path>,
    pub user_desktop_dir: Option<&'a Path>,
    pub public_desktop_dir: Option<&'a Path>,
}

/// Builds the complete uninstall deletion plan (program files, profiles, caches, temp files, shortcuts, registry).
pub fn build_uninstall_plan(ctx: UninstallPlanContext<'_>) -> UninstallPlan {
    let mut data_and_cache_dirs = Vec::new();
    for base in [ctx.local_app_data, ctx.roaming_app_data]
        .into_iter()
        .flatten()
    {
        for sub in [
            "AetherBrowser",
            "AetherBrowser-CrashReports",
            "AetherProject",
            "AetherGeckoRuntime",
            "Aether",
        ] {
            data_and_cache_dirs.push(base.join(sub));
        }
    }

    let mut temp_entries = Vec::new();
    if let Some(td) = ctx.temp_dir
        && let Ok(read_dir) = fs::read_dir(td)
    {
        for entry in read_dir.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with("aetherbrowser")
                || name.starts_with("aether-")
                || name.starts_with("aether_")
            {
                temp_entries.push(entry.path());
            }
        }
    }

    let mut shortcut_files = Vec::new();
    let mut shortcut_dirs = Vec::new();
    for prog in [ctx.user_programs_dir, ctx.common_programs_dir]
        .into_iter()
        .flatten()
    {
        let dir = prog.join(APP_NAME);
        shortcut_files.push(dir.join("Aether Browser.lnk"));
        shortcut_files.push(dir.join("Uninstall Aether Browser.lnk"));
        shortcut_dirs.push(dir);
    }
    for desk in [ctx.user_desktop_dir, ctx.public_desktop_dir]
        .into_iter()
        .flatten()
    {
        shortcut_files.push(desk.join("Aether Browser.lnk"));
    }

    UninstallPlan {
        install_dir: ctx.install_dir,
        data_and_cache_dirs,
        temp_entries,
        shortcut_files,
        shortcut_dirs,
        registry_keys_to_delete: vec![
            UNINSTALL_SUBKEY,
            APP_STATE_SUBKEY,
            APP_PATHS_SUBKEY,
            STARTMENU_CLIENT_SUBKEY,
            PROGID_SUBKEY,
        ],
        registry_values_to_delete: vec![
            (REGISTERED_APPS_SUBKEY, REGISTERED_APPS_VALUE),
            (r"Software\Classes\.html\OpenWithProgids", PROGID_NAME),
            (r"Software\Classes\.htm\OpenWithProgids", PROGID_NAME),
            (r"Software\Classes\.xhtml\OpenWithProgids", PROGID_NAME),
            (r"Software\Classes\.webp\OpenWithProgids", PROGID_NAME),
        ],
    }
}

pub fn default_per_user_install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
        .join("Programs")
        .join(APP_NAME)
}

pub fn default_all_users_install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join(APP_NAME)
}

#[cfg(target_os = "windows")]
pub mod win {
    use super::*;
    use core::ffi::c_void;
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, MAX_PATH};
    use windows_sys::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
        REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW,
        RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
        SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_OK, MessageBoxW};
    use windows_sys::core::GUID;

    pub fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn show_message_box(title: &str, text: &str, flags: u32) -> i32 {
        let t = to_wide(title);
        let m = to_wide(text);
        // SAFETY: Standard modal Win32 MessageBoxW with stack UTF-16 null-terminated buffers.
        unsafe { MessageBoxW(0 as HWND, m.as_ptr(), t.as_ptr(), flags | MB_OK) }
    }

    pub fn known_folder_path(folder_id: &GUID) -> Option<PathBuf> {
        let mut ptr: *mut u16 = std::ptr::null_mut();
        // SAFETY: Valid KNOWNFOLDERID GUID; freed cleanly with CoTaskMemFree.
        let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, std::ptr::null_mut(), &mut ptr) };
        if hr < 0 || ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        // SAFETY: Win32 null-terminated UTF-16 string returned when hr >= 0.
        unsafe {
            while *ptr.add(len) != 0 && len < 32_768 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let p = PathBuf::from(String::from_utf16_lossy(slice));
            CoTaskMemFree(ptr.cast());
            Some(p)
        }
    }

    pub fn user_programs_dir() -> Option<PathBuf> {
        known_folder_path(&FOLDERID_Programs)
    }

    pub fn common_programs_dir() -> Option<PathBuf> {
        known_folder_path(&FOLDERID_CommonPrograms)
    }

    pub fn user_desktop_dir() -> Option<PathBuf> {
        known_folder_path(&FOLDERID_Desktop)
    }

    pub fn public_desktop_dir() -> Option<PathBuf> {
        known_folder_path(&FOLDERID_PublicDesktop)
    }

    pub fn reg_set_sz(
        root: HKEY,
        subkey: &str,
        value_name: Option<&str>,
        data: &str,
    ) -> Result<(), String> {
        let subkey_w = to_wide(subkey);
        let mut hkey: HKEY = std::ptr::null_mut();
        // SAFETY: Standard RegCreateKeyExW/RegSetValueExW with null-terminated UTF-16 strings.
        unsafe {
            let err = RegCreateKeyExW(
                root,
                subkey_w.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &raw mut hkey,
                std::ptr::null_mut(),
            );
            if err != ERROR_SUCCESS {
                return Err(format!("RegCreateKeyExW({subkey}) failed: {err}"));
            }
            let name_w = value_name.map(to_wide);
            let data_w = to_wide(data);
            let rc = RegSetValueExW(
                hkey,
                name_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                0,
                REG_SZ,
                data_w.as_ptr().cast(),
                (data_w.len() * 2) as u32,
            );
            let _ = RegCloseKey(hkey);
            if rc != ERROR_SUCCESS {
                return Err(format!("RegSetValueExW({subkey}) failed: {rc}"));
            }
        }
        Ok(())
    }

    pub fn reg_set_dword(
        root: HKEY,
        subkey: &str,
        value_name: &str,
        data: u32,
    ) -> Result<(), String> {
        let subkey_w = to_wide(subkey);
        let name_w = to_wide(value_name);
        let mut hkey: HKEY = std::ptr::null_mut();
        // SAFETY: Standard RegCreateKeyExW/RegSetValueExW with 4-byte REG_DWORD payload.
        unsafe {
            let err = RegCreateKeyExW(
                root,
                subkey_w.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &raw mut hkey,
                std::ptr::null_mut(),
            );
            if err != ERROR_SUCCESS {
                return Err(format!("RegCreateKeyExW({subkey}) failed: {err}"));
            }
            let rc = RegSetValueExW(
                hkey,
                name_w.as_ptr(),
                0,
                REG_DWORD,
                (&raw const data).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = RegCloseKey(hkey);
            if rc != ERROR_SUCCESS {
                return Err(format!("RegSetValueExW({subkey}) failed: {rc}"));
            }
        }
        Ok(())
    }

    pub fn reg_read_sz(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
        use windows_sys::Win32::System::Registry::RegQueryValueExW;

        let subkey_w = to_wide(subkey);
        let name_w = to_wide(value_name);
        let mut hkey: HKEY = std::ptr::null_mut();
        // SAFETY: Reads UTF-16 REG_SZ value safely into stack buffer.
        unsafe {
            if RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &raw mut hkey) != ERROR_SUCCESS {
                return None;
            }
            let mut val_type: u32 = 0;
            let mut buf = [0u16; MAX_PATH as usize * 2];
            let mut bytes = (buf.len() * 2) as u32;
            let rc = RegQueryValueExW(
                hkey,
                name_w.as_ptr(),
                std::ptr::null(),
                &raw mut val_type,
                buf.as_mut_ptr().cast(),
                &raw mut bytes,
            );
            let _ = RegCloseKey(hkey);
            if rc != ERROR_SUCCESS || val_type != REG_SZ {
                return None;
            }
            let u16_len = (bytes as usize / 2).min(buf.len());
            let trim_len = buf[..u16_len]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(u16_len);
            Some(String::from_utf16_lossy(&buf[..trim_len]))
        }
    }

    pub fn reg_delete_tree(root: HKEY, subkey: &str) {
        let subkey_w = to_wide(subkey);
        // SAFETY: Standard RegDeleteTreeW; safely ignored if absent or read-only.
        unsafe {
            let _ = RegDeleteTreeW(root, subkey_w.as_ptr());
        }
    }

    pub fn reg_delete_value(root: HKEY, subkey: &str, value_name: &str) {
        let subkey_w = to_wide(subkey);
        let name_w = to_wide(value_name);
        let mut hkey: HKEY = std::ptr::null_mut();
        // SAFETY: Standard RegOpenKeyExW + RegDeleteValueW.
        unsafe {
            if RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_WRITE, &raw mut hkey) == ERROR_SUCCESS
            {
                let _ = RegDeleteValueW(hkey, name_w.as_ptr());
                let _ = RegCloseKey(hkey);
            }
        }
    }

    pub fn reg_delete_values_with_prefix(root: HKEY, subkey: &str, prefix: &str) {
        let subkey_w = to_wide(subkey);
        let mut hkey: HKEY = std::ptr::null_mut();
        // SAFETY: Enumerates values read-only first, then deletes matching names safely.
        unsafe {
            if RegOpenKeyExW(
                root,
                subkey_w.as_ptr(),
                0,
                KEY_READ | KEY_WRITE,
                &raw mut hkey,
            ) != ERROR_SUCCESS
            {
                return;
            }
            let mut to_remove = Vec::new();
            let mut idx = 0u32;
            loop {
                let mut name_buf = [0u16; 512];
                let mut name_len = name_buf.len() as u32;
                let rc = RegEnumValueW(
                    hkey,
                    idx,
                    name_buf.as_mut_ptr(),
                    &raw mut name_len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                if rc != ERROR_SUCCESS {
                    break;
                }
                let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                if name
                    .to_ascii_lowercase()
                    .starts_with(&prefix.to_ascii_lowercase())
                {
                    to_remove.push(name);
                }
                idx += 1;
            }
            for val_name in to_remove {
                let w = to_wide(&val_name);
                let _ = RegDeleteValueW(hkey, w.as_ptr());
            }
            let _ = RegCloseKey(hkey);
        }
    }

    /// Creates a Windows `.lnk` Shell shortcut natively through `CLSID_ShellLink` COM.
    pub fn create_shortcut_lnk(
        lnk_path: &Path,
        target_exe: &Path,
        work_dir: &Path,
        description: &str,
        icon_path: &Path,
    ) -> Result<(), String> {
        const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
        const IID_ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
        const IID_IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

        if let Some(parent) = lnk_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Create shortcut dir: {e}"))?;
        }

        let target_w = to_wide(&target_exe.to_string_lossy());
        let dir_w = to_wide(&work_dir.to_string_lossy());
        let desc_w = to_wide(description);
        let icon_w = to_wide(&icon_path.to_string_lossy());
        let lnk_w = to_wide(&lnk_path.to_string_lossy());

        // SAFETY: Standard documented COM vtable layout for IUnknown / IShellLinkW / IPersistFile.
        unsafe {
            let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let need_uninit = co_hr >= 0;

            let mut shell_link: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &raw mut shell_link,
            );
            if hr < 0 || shell_link.is_null() {
                if need_uninit {
                    CoUninitialize();
                }
                return Err(format!("CoCreateInstance(ShellLink) failed: {hr:#x}"));
            }

            let sl_vtable = *(shell_link as *const *const *const c_void);
            let query_iface: unsafe extern "system" fn(
                *mut c_void,
                *const GUID,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(*sl_vtable.add(0));
            let release_sl: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*sl_vtable.add(2));
            let set_desc: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                std::mem::transmute(*sl_vtable.add(7));
            let set_workdir: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                std::mem::transmute(*sl_vtable.add(9));
            let set_icon: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
                std::mem::transmute(*sl_vtable.add(17));
            let set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                std::mem::transmute(*sl_vtable.add(20));

            let _ = set_path(shell_link, target_w.as_ptr());
            let _ = set_workdir(shell_link, dir_w.as_ptr());
            let _ = set_desc(shell_link, desc_w.as_ptr());
            let _ = set_icon(shell_link, icon_w.as_ptr(), 0);

            let mut persist_file: *mut c_void = std::ptr::null_mut();
            let qi_hr = query_iface(shell_link, &IID_IPERSIST_FILE, &raw mut persist_file);
            let mut save_ok = false;
            if qi_hr >= 0 && !persist_file.is_null() {
                let pf_vtable = *(persist_file as *const *const *const c_void);
                let release_pf: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*pf_vtable.add(2));
                let save_fn: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
                    std::mem::transmute(*pf_vtable.add(6));
                save_ok = save_fn(persist_file, lnk_w.as_ptr(), 1) >= 0;
                release_pf(persist_file);
            }
            release_sl(shell_link);
            if need_uninit {
                CoUninitialize();
            }
            if !save_ok {
                return Err("IPersistFile::Save failed for shortcut".to_owned());
            }
        }
        Ok(())
    }

    pub fn register_windows_installation(
        root: HKEY,
        install_dir: &Path,
        estimated_kb: u32,
        register_default_browser: bool,
    ) -> Result<(), String> {
        let exe_path = install_dir.join("aether-browser.exe");
        let uninstall_exe = install_dir.join("uninstall.exe");
        let exe_str = exe_path.to_string_lossy().into_owned();
        let dir_str = install_dir.to_string_lossy().into_owned();
        let uninstall_cmd = format!("\"{}\"", uninstall_exe.to_string_lossy());
        let quiet_uninstall_cmd = format!("\"{}\" /S", uninstall_exe.to_string_lossy());
        let open_cmd = format!("\"{exe_str}\" \"%1\"");

        reg_set_sz(root, APP_STATE_SUBKEY, Some("InstallDir"), &dir_str)?;
        reg_set_sz(root, APP_STATE_SUBKEY, Some("Version"), APP_VERSION)?;

        reg_set_sz(root, UNINSTALL_SUBKEY, Some("DisplayName"), APP_NAME)?;
        reg_set_sz(root, UNINSTALL_SUBKEY, Some("DisplayVersion"), APP_VERSION)?;
        reg_set_sz(root, UNINSTALL_SUBKEY, Some("Publisher"), AUTHOR_NAME)?;
        reg_set_sz(root, UNINSTALL_SUBKEY, Some("URLInfoAbout"), REPO_URL)?;
        reg_set_sz(root, UNINSTALL_SUBKEY, Some("InstallLocation"), &dir_str)?;
        reg_set_sz(
            root,
            UNINSTALL_SUBKEY,
            Some("DisplayIcon"),
            &format!("{exe_str},0"),
        )?;
        reg_set_sz(
            root,
            UNINSTALL_SUBKEY,
            Some("UninstallString"),
            &uninstall_cmd,
        )?;
        reg_set_sz(
            root,
            UNINSTALL_SUBKEY,
            Some("QuietUninstallString"),
            &quiet_uninstall_cmd,
        )?;
        reg_set_dword(root, UNINSTALL_SUBKEY, "EstimatedSize", estimated_kb)?;
        reg_set_dword(root, UNINSTALL_SUBKEY, "NoModify", 1)?;
        reg_set_dword(root, UNINSTALL_SUBKEY, "NoRepair", 1)?;

        reg_set_sz(root, APP_PATHS_SUBKEY, None, &exe_str)?;
        reg_set_sz(root, APP_PATHS_SUBKEY, Some("Path"), &dir_str)?;

        if register_default_browser {
            reg_set_sz(root, STARTMENU_CLIENT_SUBKEY, None, APP_NAME)?;
            reg_set_sz(
                root,
                &format!(r"{STARTMENU_CLIENT_SUBKEY}\DefaultIcon"),
                None,
                &format!("{exe_str},0"),
            )?;
            reg_set_sz(
                root,
                &format!(r"{STARTMENU_CLIENT_SUBKEY}\shell\open\command"),
                None,
                &format!("\"{exe_str}\""),
            )?;
            reg_set_sz(
                root,
                STARTMENU_CAPS_SUBKEY,
                Some("ApplicationName"),
                APP_NAME,
            )?;
            reg_set_sz(
                root,
                STARTMENU_CAPS_SUBKEY,
                Some("ApplicationDescription"),
                "Minimalist Gecko-powered web browser built in Rust with Liquid Glass UI.",
            )?;
            reg_set_sz(
                root,
                STARTMENU_CAPS_SUBKEY,
                Some("ApplicationIcon"),
                &format!("{exe_str},0"),
            )?;
            reg_set_sz(
                root,
                &format!(r"{STARTMENU_CAPS_SUBKEY}\URLAssociations"),
                Some("http"),
                PROGID_NAME,
            )?;
            reg_set_sz(
                root,
                &format!(r"{STARTMENU_CAPS_SUBKEY}\URLAssociations"),
                Some("https"),
                PROGID_NAME,
            )?;
            for ext in [".html", ".htm", ".xhtml", ".webp"] {
                reg_set_sz(
                    root,
                    &format!(r"{STARTMENU_CAPS_SUBKEY}\FileAssociations"),
                    Some(ext),
                    PROGID_NAME,
                )?;
                reg_set_sz(
                    root,
                    &format!(r"Software\Classes\{ext}\OpenWithProgids"),
                    Some(PROGID_NAME),
                    "",
                )?;
            }
            reg_set_sz(
                root,
                REGISTERED_APPS_SUBKEY,
                Some(REGISTERED_APPS_VALUE),
                STARTMENU_CAPS_SUBKEY,
            )?;

            reg_set_sz(root, PROGID_SUBKEY, None, "Aether HTML Document")?;
            reg_set_sz(
                root,
                &format!(r"{PROGID_SUBKEY}\DefaultIcon"),
                None,
                &format!("{exe_str},0"),
            )?;
            reg_set_sz(
                root,
                &format!(r"{PROGID_SUBKEY}\shell\open\command"),
                None,
                &open_cmd,
            )?;
        }

        // SAFETY: Broadcasts shell icon/association refresh cleanly.
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
        Ok(())
    }

    pub fn cleanup_all_registry_keys() {
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            for key in [
                UNINSTALL_SUBKEY,
                APP_STATE_SUBKEY,
                APP_PATHS_SUBKEY,
                STARTMENU_CLIENT_SUBKEY,
                PROGID_SUBKEY,
            ] {
                reg_delete_tree(root, key);
            }
            for (sub, val) in [
                (REGISTERED_APPS_SUBKEY, REGISTERED_APPS_VALUE),
                (r"Software\Classes\.html\OpenWithProgids", PROGID_NAME),
                (r"Software\Classes\.htm\OpenWithProgids", PROGID_NAME),
                (r"Software\Classes\.xhtml\OpenWithProgids", PROGID_NAME),
                (r"Software\Classes\.webp\OpenWithProgids", PROGID_NAME),
            ] {
                reg_delete_value(root, sub, val);
            }
            reg_delete_values_with_prefix(
                root,
                r"Software\Microsoft\Windows\CurrentVersion\ApplicationAssociationToasts",
                "AetherHTML_",
            );
        }
        // SAFETY: Notifies Windows Explorer of removed shortcuts/associations.
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
    }

    pub fn resolve_installed_dir_fallback(current_exe: Option<&Path>) -> Option<PathBuf> {
        if let Some(dir) = reg_read_sz(HKEY_CURRENT_USER, APP_STATE_SUBKEY, "InstallDir")
            .or_else(|| reg_read_sz(HKEY_LOCAL_MACHINE, APP_STATE_SUBKEY, "InstallDir"))
            .or_else(|| reg_read_sz(HKEY_CURRENT_USER, UNINSTALL_SUBKEY, "InstallLocation"))
            .or_else(|| reg_read_sz(HKEY_LOCAL_MACHINE, UNINSTALL_SUBKEY, "InstallLocation"))
        {
            return Some(PathBuf::from(dir));
        }
        current_exe
            .and_then(|p| p.parent())
            .filter(|dir| dir.join("aether-browser.exe").is_file())
            .map(Path::to_path_buf)
    }

    /// Terminates running Aether Browser and bundled Gecko processes strictly inside `install_dir`.
    pub fn terminate_aether_processes_in_dir(install_dir: &Path) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let norm_dir = install_dir
            .to_string_lossy()
            .replace('\'', "''")
            .trim_end_matches('\\')
            .to_owned();
        if norm_dir.is_empty() {
            return;
        }
        let ps = format!(
            "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath.StartsWith('{norm_dir}', [System.StringComparison]::OrdinalIgnoreCase) -and $_.ProcessId -ne {pid} }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}",
            pid = std::process::id()
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        std::thread::sleep(std::time::Duration::from_millis(350));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_developer_and_debug_artifacts_from_stable_release() {
        assert!(is_excluded_dev_artifact("gecko/xpcshell.exe"));
        assert!(is_excluded_dev_artifact("gecko/certutil.exe"));
        assert!(is_excluded_dev_artifact("gecko/pingsender.exe"));
        assert!(is_excluded_dev_artifact("gecko/default-browser-agent.exe"));
        assert!(is_excluded_dev_artifact("gecko/xul.pdb"));
        assert!(is_excluded_dev_artifact("gecko/gmp-fake/fake.dll"));
        assert!(is_excluded_dev_artifact("aether-browser.pdb"));
        assert!(is_excluded_dev_artifact("screenshots/01.png"));

        assert!(!is_excluded_dev_artifact("aether-browser.exe"));
        assert!(!is_excluded_dev_artifact("uninstall.exe"));
        assert!(!is_excluded_dev_artifact("gecko/firefox.exe"));
        assert!(!is_excluded_dev_artifact("gecko/xul.dll"));
        assert!(!is_excluded_dev_artifact("gecko-app/application.ini"));
    }

    #[test]
    fn blocks_unsafe_archive_path_traversal() {
        assert!(sanitize_rel_path("../evil.exe").is_err());
        assert!(sanitize_rel_path(r"..\..\Windows\System32\cmd.exe").is_err());
        assert!(sanitize_rel_path(r"C:\evil.exe").is_err());
        assert!(sanitize_rel_path("/abs/path").is_err());
        assert_eq!(
            sanitize_rel_path("gecko/xul.dll").ok(),
            Some(PathBuf::from("gecko").join("xul.dll"))
        );
    }

    #[test]
    fn roundtrips_pe_overlay_package_and_verifies_crc() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("aether_pkg_test_{}", std::process::id()));
        let stage = root.join("stage");
        let extracted = root.join("extracted");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(stage.join("gecko-app"))?;
        fs::write(stage.join("aether-browser.exe"), b"MZ_STUB_EXE")?;
        fs::write(
            stage.join("gecko-app/application.ini"),
            b"[App]\nVersion=0.1.0\n",
        )?;
        // Verify dev file gets filtered out during packing:
        fs::write(stage.join("xpcshell.exe"), b"DEV_ONLY")?;

        let stub_exe = root.join("base_setup.exe");
        let out_exe = root.join("packed_setup.exe");
        fs::write(&stub_exe, b"MZ_BASE_INSTALLER_HEADER_BYTES")?;

        let (count, bytes) = pack_stage_into_setup(&stub_exe, &stage, &out_exe)?;
        assert_eq!(count, 2);
        assert!(bytes > 20);

        let unpacked = extract_embedded_package(&out_exe, &extracted, |_, _, _| {})?;
        assert_eq!(unpacked, 2);
        assert_eq!(
            fs::read(extracted.join("aether-browser.exe"))?,
            b"MZ_STUB_EXE"
        );
        assert!(!extracted.join("xpcshell.exe").exists());

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn uninstall_plan_covers_install_data_caches_temp_shortcuts_and_registry()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("aether_uninst_plan_{}", std::process::id()));
        let local = root.join("LocalAppData");
        let roaming = root.join("RoamingAppData");
        let temp = root.join("Temp");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&temp)?;
        fs::write(temp.join("AetherBrowser-Update-0.1.1.exe"), b"x")?;
        fs::write(temp.join("unrelated.tmp"), b"keep")?;

        let user_progs = roaming.join("Programs");
        let common_progs = root.join("CommonPrograms");
        let user_desk = root.join("Desktop");
        let public_desk = root.join("PublicDesktop");

        let plan = build_uninstall_plan(UninstallPlanContext {
            install_dir: Some(root.join("ProgramFiles/Aether Browser")),
            local_app_data: Some(&local),
            roaming_app_data: Some(&roaming),
            temp_dir: Some(&temp),
            user_programs_dir: Some(&user_progs),
            common_programs_dir: Some(&common_progs),
            user_desktop_dir: Some(&user_desk),
            public_desktop_dir: Some(&public_desk),
        });

        assert!(plan.install_dir.is_some());
        assert!(
            plan.data_and_cache_dirs
                .contains(&local.join("AetherBrowser"))
        );
        assert!(
            plan.data_and_cache_dirs
                .contains(&roaming.join("AetherBrowser"))
        );
        assert!(
            plan.data_and_cache_dirs
                .contains(&local.join("AetherProject"))
        );
        assert_eq!(plan.temp_entries.len(), 1);
        assert!(plan.shortcut_files.len() >= 6);
        assert!(plan.registry_keys_to_delete.contains(&UNINSTALL_SUBKEY));
        assert!(plan.registry_keys_to_delete.contains(&PROGID_SUBKEY));
        assert!(
            plan.registry_values_to_delete
                .iter()
                .any(|(k, v)| *k == REGISTERED_APPS_SUBKEY && *v == REGISTERED_APPS_VALUE)
        );

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }
}
