use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkRecord {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub folder: String,
    #[serde(default)]
    pub container_id: u32,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visited_at: i64,
    pub visit_count: i64,
    #[serde(default)]
    pub container_id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    InProgress,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::InProgress,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: i64,
    pub url: String,
    pub filename: String,
    pub target_path: String,
    pub total_bytes: Option<i64>,
    pub received_bytes: i64,
    pub status: DownloadStatus,
    pub started_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPanelRecord {
    pub id: String,
    pub name: String,
    pub url: String,
    pub position: i64,
    pub isolated_context: bool,
    #[serde(default)]
    pub container_id: u32,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabGroupRecord {
    pub id: String,
    pub title: String,
    pub color: String,
    pub collapsed: bool,
    pub position: i64,
    #[serde(default = "default_ws_id")]
    pub workspace_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabSessionRecord {
    pub id: String,
    pub title: String,
    pub url: String,
    pub group_id: Option<String>,
    #[serde(default = "default_ws_id")]
    pub workspace_id: String,
    #[serde(default)]
    pub container_id: u32,
    pub pinned: bool,
    #[serde(default)]
    pub pinned_url: Option<String>,
    pub suspended: bool,
    pub position: i64,
    pub active: bool,
    pub private_mode: bool,
    pub scroll_y: i64,
}

fn default_ws_id() -> String {
    "default".to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionDecision {
    Allow,
    Deny,
    Prompt,
}

impl PermissionDecision {
    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Prompt => "prompt",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "allow" => Self::Allow,
            "deny" => Self::Deny,
            _ => Self::Prompt,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRecord {
    pub origin: String,
    pub permission: String,
    pub decision: PermissionDecision,
    pub updated_at: i64,
}
