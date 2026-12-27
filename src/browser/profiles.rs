use std::path::{Path, PathBuf};

/// Isolated Gecko profile paths (default, private-ephemeral, or named workspace profile).
#[derive(Debug, Clone)]
pub struct BrowserProfile {
    #[allow(dead_code)]
    pub name: String,
    #[allow(dead_code)]
    pub root_dir: PathBuf,
    pub gecko_profile_dir: PathBuf,
    pub db_path: PathBuf,
}

impl BrowserProfile {
    pub fn from_root(name: &str, root: &Path) -> Self {
        let root_dir = root.join("profiles").join(name);
        Self {
            name: name.to_owned(),
            gecko_profile_dir: root_dir.join("gecko-profile"),
            db_path: root_dir.join("browser.sqlite"),
            root_dir,
        }
    }
}
