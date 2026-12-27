use crate::browser::ipc::SessionId;
use crate::storage::WebPanelRecord;

/// A custom website pinned inside the sidebar, rendered by genuine Gecko.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomWebPanel {
    pub record: WebPanelRecord,
    /// Dedicated Gecko session ID (isolated container context where supported).
    pub gecko_session_id: SessionId,
    pub current_url: String,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_secure: bool,
    pub is_loading: bool,
    pub current_title: String,
    pub last_error: Option<String>,
}

impl CustomWebPanel {
    pub fn from_record(record: WebPanelRecord) -> Self {
        let gecko_session_id = format!("panel-{}", record.id);
        let is_secure = record.url.starts_with("https://");
        Self {
            current_title: record.name.clone(),
            current_url: record.url.clone(),
            can_go_back: false,
            can_go_forward: false,
            is_secure,
            record,
            gecko_session_id,
            is_loading: false,
            last_error: None,
        }
    }
}
