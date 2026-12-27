use crate::storage::{Database, DownloadRecord, DownloadStatus, StorageError};
use std::path::Path;

pub fn register_download(
    db: &Database,
    url: &str,
    filename: &str,
    explicit_target: &str,
    default_dir: &Path,
    total_bytes: Option<i64>,
) -> Result<DownloadRecord, StorageError> {
    let sanitized_name = Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("download.bin");
    let target_path = if !explicit_target.trim().is_empty() {
        explicit_target.to_owned()
    } else {
        default_dir
            .join(sanitized_name)
            .to_string_lossy()
            .into_owned()
    };
    db.add_download(url, sanitized_name, &target_path, total_bytes)
}

pub fn format_download_bytes(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn mark_progress(
    db: &Database,
    id: i64,
    target_path: &str,
    filename: &str,
    bytes: i64,
    total: Option<i64>,
    status: DownloadStatus,
) -> Result<(), StorageError> {
    db.update_download_details(id, target_path, filename, bytes, total, status)
}
