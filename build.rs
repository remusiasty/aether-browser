use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=liquid-glass/aether.ico");
    println!("cargo:rerun-if-changed=liquid-glass/png/aether-256.png");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs/heads/main");

    let git_commit = std::process::Command::new("git")
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "main".to_owned());
    println!("cargo:rustc-env=AETHER_GIT_COMMIT={git_commit}");

    let display_ver = read_display_version_from_manifest().unwrap_or_else(|| {
        std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.1".to_owned())
    });
    println!("cargo:rustc-env=AETHER_DISPLAY_VERSION={display_ver}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let ico = PathBuf::from("liquid-glass/aether.ico");
    if !ico.exists() {
        return;
    }
    let abs_ico = match std::fs::canonicalize(&ico) {
        Ok(p) => p,
        Err(_) => ico,
    };
    let ico_str = abs_ico
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_owned()));
    let rc_path = out_dir.join("aether_icon.rc");
    let res_path = out_dir.join("aether_icon.res");

    let pkg_ver = display_ver;
    let mut parts = pkg_ver.split(['.', '-', '+']).filter_map(|p| {
        let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<u16>().ok()
    });
    let maj = parts.next().unwrap_or(0);
    let min = parts.next().unwrap_or(1);
    let pat = parts.next().unwrap_or(1);
    let rc_content = format!(
        "1 ICON \"{ico_str}\"\n\
1 VERSIONINFO\n\
FILEVERSION {maj},{min},{pat},0\n\
PRODUCTVERSION {maj},{min},{pat},0\n\
FILEFLAGSMASK 0x3fL\n\
FILEFLAGS 0x0L\n\
FILEOS 0x40004L\n\
FILETYPE 0x1L\n\
FILESUBTYPE 0x0L\n\
BEGIN\n\
    BLOCK \"StringFileInfo\"\n\
    BEGIN\n\
        BLOCK \"040904B0\"\n\
        BEGIN\n\
            VALUE \"CompanyName\", \"Aether Project\\0\"\n\
            VALUE \"FileDescription\", \"Aether Browser\\0\"\n\
            VALUE \"FileVersion\", \"{pkg_ver}\\0\"\n\
            VALUE \"ProductName\", \"Aether Browser\\0\"\n\
            VALUE \"ProductVersion\", \"{pkg_ver}\\0\"\n\
        END\n\
    END\n\
    BLOCK \"VarFileInfo\"\n\
    BEGIN\n\
        VALUE \"Translation\", 0x0409, 1200\n\
    END\n\
END\n"
    );
    if std::fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    if let Some(rc_exe) = find_windows_rc() {
        let status = std::process::Command::new(rc_exe)
            .args(["/nologo", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status();
        if let Ok(st) = status
            && st.success()
            && res_path.exists()
        {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
    }
}

fn find_windows_rc() -> Option<PathBuf> {
    if let Ok(output) = std::process::Command::new("where.exe")
        .arg("rc.exe")
        .output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(first) = stdout.lines().next() {
            let p = PathBuf::from(first.trim());
            if p.exists() {
                return Some(p);
            }
        }
    }

    let kits_bin = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = std::fs::read_dir(&kits_bin).ok()?;
    let mut best: Option<(String, PathBuf)> = None;
    for entry in entries.flatten() {
        let ver = entry.file_name().to_string_lossy().into_owned();
        let candidate = entry.path().join("x64").join("rc.exe");
        if candidate.is_file() {
            match &best {
                Some((cur_ver, _)) if *cur_ver >= ver => {}
                _ => best = Some((ver, candidate)),
            }
        }
    }
    best.map(|(_, p)| p)
}

fn read_display_version_from_manifest() -> Option<String> {
    let raw = std::fs::read_to_string("Cargo.toml").ok()?;
    let mut in_meta = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_meta = trimmed == "[package.metadata.aether]";
            continue;
        }
        if in_meta
            && let Some(rest) = trimmed.strip_prefix("display_version")
            && let Some((_, val)) = rest.split_once('=')
        {
            let clean = val.trim().trim_matches('"').trim_matches('\'').trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}
