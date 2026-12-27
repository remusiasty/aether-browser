use crate::sidebar::downloads::format_download_bytes;
use crate::storage::{DownloadRecord, DownloadStatus};
use rust_glass::prelude::*;
use std::path::Path;

/// Choose a file-type icon and short badge based on filename extension instead of a generic download arrow.
pub fn file_icon_for_name(name: &str) -> (Icon, &'static str) {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" => (Icon::Photo, "IMG"),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => (Icon::Music, "AUD"),
        "mp4" | "mkv" | "webm" | "mov" => (Icon::Camera, "VID"),
        "zip" | "7z" | "rar" | "tar" | "gz" => (Icon::Folder, "ARC"),
        "xpi" => (Icon::Grid, "XPI"),
        "pdf" => (Icon::File, "PDF"),
        "exe" | "msi" => (Icon::Flash, "APP"),
        _ => (Icon::File, "FILE"),
    }
}

pub fn download_progress_and_label(dl: &DownloadRecord, active_count: usize) -> (f32, String) {
    match dl.status {
        DownloadStatus::Completed => {
            let size = dl
                .total_bytes
                .filter(|&b| b > 0)
                .unwrap_or(dl.received_bytes);
            (1.0, format!("Completed • {}", format_download_bytes(size)))
        }
        DownloadStatus::Failed => (1.0, "Download failed".to_owned()),
        DownloadStatus::Cancelled => (0.0, "Cancelled".to_owned()),
        DownloadStatus::InProgress => {
            let pct = dl
                .total_bytes
                .filter(|&t| t > 0)
                .map(|t| (dl.received_bytes as f32 / t as f32).clamp(0.05, 0.99));
            let prefix = if active_count > 1 {
                format!("{active_count} active • ")
            } else {
                String::new()
            };
            match pct {
                Some(p) => (
                    p,
                    format!(
                        "{prefix}{:.0}% • {}",
                        p * 100.0,
                        format_download_bytes(dl.received_bytes)
                    ),
                ),
                None => (
                    0.45,
                    format!("{prefix}{}", format_download_bytes(dl.received_bytes)),
                ),
            }
        }
    }
}
