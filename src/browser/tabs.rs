use crate::browser::ipc::SessionId;
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TabLoadState {
    #[default]
    Idle,
    Loading,
    Error,
    Crashed,
    Suspended,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabGroup {
    pub id: String,
    pub title: String,
    pub color_hex: String,
    pub collapsed: bool,
    pub workspace_id: String,
}

/// Verified TLS certificate & transport details reported by Gecko `nsITransportSecurityInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CertSecurityInfo {
    pub is_https: bool,
    pub is_secure: bool,
    pub is_broken: bool,
    pub is_insecure: bool,
    pub subject_cn: String,
    pub issuer_org: String,
    pub issuer_cn: String,
    pub sha256: String,
    pub valid_until: String,
    pub protocol: String,
    pub cipher: String,
    pub error_code: String,
    pub built_in_root: bool,
}

#[derive(Debug, Clone)]
pub struct Tab {
    pub id: SessionId,
    pub title: String,
    pub url: String,
    pub favicon_png: Option<Vec<u8>>,
    pub group_id: Option<String>,
    pub workspace_id: String,
    pub container_id: u32,
    pub pinned: bool,
    /// Original URL remembered when this tab was pinned; restored at startup or updated via context menu.
    pub pinned_url: Option<String>,
    pub suspended: bool,
    pub private_mode: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_secure: bool,
    pub security: Option<CertSecurityInfo>,
    pub hover_cursor: String,
    pub load_state: TabLoadState,
    pub last_error: Option<String>,
    pub scroll_y: i64,
    pub zoom_level: f32,
    pub last_active_at: Instant,
}

impl Tab {
    pub fn new(id: SessionId, url: String, private_mode: bool) -> Self {
        Self {
            id,
            title: "New Tab".to_owned(),
            url,
            favicon_png: None,
            group_id: None,
            workspace_id: "default".to_owned(),
            container_id: 0,
            pinned: false,
            pinned_url: None,
            suspended: false,
            private_mode,
            can_go_back: false,
            can_go_forward: false,
            is_secure: false,
            security: None,
            hover_cursor: "default".to_owned(),
            load_state: TabLoadState::Idle,
            last_error: None,
            scroll_y: 0,
            zoom_level: 1.0,
            last_active_at: Instant::now(),
        }
    }
}
