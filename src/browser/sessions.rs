use crate::browser::tabs::Tab;

/// Snapshot saved when closing a tab so `Ctrl+Shift+T` can restore it in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTabSnapshot {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub group_id: Option<String>,
    pub workspace_id: String,
    pub container_id: u32,
    pub private_mode: bool,
    pub original_index: usize,
}

impl ClosedTabSnapshot {
    pub fn from_tab(tab: &Tab, index: usize) -> Self {
        Self {
            url: tab.url.clone(),
            title: tab.title.clone(),
            pinned: tab.pinned,
            group_id: tab.group_id.clone(),
            workspace_id: tab.workspace_id.clone(),
            container_id: tab.container_id,
            private_mode: tab.private_mode,
            original_index: index,
        }
    }
}
