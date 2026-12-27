#[path = "../installer_common.rs"]
mod installer_common;
#[path = "../version.rs"]
mod version;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        eprintln!(
            "Usage: aether-packager <base-setup.exe> <staged-release-dir> <output-installer.exe>"
        );
        std::process::exit(2);
    }
    let base = PathBuf::from(&args[0]);
    let stage = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);

    match installer_common::pack_stage_into_setup(&base, &stage, &out) {
        Ok((count, raw_bytes)) => {
            println!(
                "Packed {} clean release files ({:.2} MB uncompressed) -> {}",
                count,
                raw_bytes as f64 / (1024.0 * 1024.0),
                out.display()
            );
        }
        Err(err) => {
            eprintln!("Packager error: {err}");
            std::process::exit(1);
        }
    }
}
