use crate::browser::{
    BrowserProfile, ClosedTabSnapshot, ExtensionInfo, GeckoPrefInfo, Tab, TabGroup,
};
use crate::config::AppConfig;
use crate::platform::PlatformCapabilities;
use crate::sidebar::{CustomWebPanel, SidebarState};
use crate::storage::{BookmarkRecord, DownloadRecord, HistoryEntry, PermissionRecord};
use crate::updater::UpdaterUiState;
use std::collections::HashMap;

/// Active live Gecko site permission prompt awaiting user Allow/Deny.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPermissionPrompt {
    pub request_id: String,
    pub origin: String,
    pub permission: String,
}

/// Active rendered Mozilla extension popup window state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveExtensionPopup {
    pub extension_id: String,
    pub session_id: String,
    pub title: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub just_opened: bool,
}

/// Active native right-click context menu over the Gecko web viewport.
#[derive(Debug, Clone)]
pub struct PageContextMenuState {
    pub session_id: String,
    pub link_url: String,
    pub media_url: String,
    pub media_type: String,
    pub selection_text: String,
    pub is_editable: bool,
    pub page_url: String,
    pub anchor_pos: (f32, f32),
}

#[derive(Debug, Clone, Default)]
pub struct FindBarState {
    pub open: bool,
    pub query: String,
    pub case_sensitive: bool,
    pub current: u32,
    pub total: i32,
    pub found: bool,
    pub focus_requested: bool,
}

#[derive(Debug, Clone)]
pub struct DevToolsPaneState {
    pub open: bool,
    pub target_session_id: String,
    pub devtools_session_id: String,
    pub tool_id: String,
    pub dock_right: bool,
    pub split_ratio: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActiveAddonTheme {
    pub id: String,
    pub frame_color: String,
    pub toolbar_color: String,
    pub text_color: String,
    pub accent_color: String,
    pub is_dark: Option<bool>,
}

/// Central application state owned strictly by Rust.
pub struct AppState {
    pub profile: BrowserProfile,
    pub config: AppConfig,
    pub capabilities: PlatformCapabilities,
    pub sidebar: SidebarState,
    pub tabs: Vec<Tab>,
    pub active_tab_index: usize,
    pub tab_groups: Vec<TabGroup>,
    pub closed_tabs: Vec<ClosedTabSnapshot>,
    pub bookmarks: Vec<BookmarkRecord>,
    pub history: Vec<HistoryEntry>,
    pub top_visited: Vec<HistoryEntry>,
    pub downloads: Vec<DownloadRecord>,
    pub download_key_map: HashMap<String, i64>,
    pub web_panels: Vec<CustomWebPanel>,
    pub permissions: Vec<PermissionRecord>,
    pub pending_prompts: Vec<PendingPermissionPrompt>,
    pub blocked_ads_count: u64,
    pub recent_blocked_hosts: Vec<String>,
    pub hover_url: String,
    pub find_bar: FindBarState,
    pub devtools: Option<DevToolsPaneState>,
    pub extensions: Vec<ExtensionInfo>,
    pub extension_error: Option<String>,
    pub active_addon_theme: Option<ActiveAddonTheme>,
    pub active_extension_popup: Option<ActiveExtensionPopup>,
    pub page_context_menu: Option<PageContextMenuState>,
    pub gecko_prefs: Vec<GeckoPrefInfo>,
    pub search_index_active: bool,
    pub onboarding_open: bool,
    pub unseen_downloads: usize,
    pub session_downloads_count: usize,
    pub site_data_feedback: Option<(String, String)>,
    pub settings_anchor: Option<crate::core::events::SettingsAnchor>,
    pub settings_anchor_seq: u64,
    pub updater: UpdaterUiState,
    pub boot_hardware_acceleration: bool,
    pub hw_webrender_active: bool,
    pub gpu_adapter_label: String,
}

impl AppState {
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active_tab_index)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active_tab_index)
    }

    pub fn active_web_panel(&self) -> Option<&CustomWebPanel> {
        let panel_id = self.sidebar.active_web_panel_id.as_deref()?;
        self.web_panels.iter().find(|p| p.record.id == panel_id)
    }

    pub fn active_web_panel_mut(&mut self) -> Option<&mut CustomWebPanel> {
        let panel_id = self.sidebar.active_web_panel_id.as_deref()?;
        self.web_panels.iter_mut().find(|p| p.record.id == panel_id)
    }

    pub fn active_session_id(&self) -> Option<&str> {
        if let Some(panel) = self.active_web_panel() {
            return Some(panel.gecko_session_id.as_str());
        }
        self.active_tab().map(|t| t.id.as_str())
    }

    pub fn active_url(&self) -> Option<&str> {
        if let Some(panel) = self.active_web_panel() {
            return Some(panel.current_url.as_str());
        }
        self.active_tab().map(|t| t.url.as_str())
    }

    pub fn active_container_id(&self) -> u32 {
        if let Some(panel) = self.active_web_panel() {
            return panel.record.container_id;
        }
        if let Some(tab) = self.active_tab() {
            return tab.container_id;
        }
        self.config
            .workspaces
            .iter()
            .find(|w| w.id == self.config.active_workspace_id)
            .map(|w| w.container_id)
            .unwrap_or(0)
    }

    pub fn is_active_url_bookmarked(&self) -> bool {
        let Some(url) = self.active_url() else {
            return false;
        };
        let cid = self.active_container_id();
        self.bookmarks
            .iter()
            .any(|b| b.url == url && b.container_id == cid)
    }

    pub fn active_origin(&self) -> Option<String> {
        let url = self.active_url()?;
        let lower = url.trim().to_ascii_lowercase();
        let rest = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))?;
        let scheme = if lower.starts_with("https://") {
            "https"
        } else {
            "http"
        };
        let authority = rest.split(['/', '?', '#']).next()?;
        if authority.is_empty() {
            None
        } else {
            Some(format!("{scheme}://{authority}"))
        }
    }

    pub fn active_host(&self) -> Option<String> {
        let origin = self.active_origin()?;
        let after_scheme = origin.split_once("://")?.1;
        let host = if let Some(rest) = after_scheme.strip_prefix('[') {
            rest.split(']').next().unwrap_or(rest)
        } else {
            after_scheme.split(':').next().unwrap_or(after_scheme)
        };
        (!host.is_empty()).then(|| host.to_owned())
    }

    pub fn is_active_site_adblock_paused(&self) -> bool {
        let Some(host) = self.active_host() else {
            return false;
        };
        crate::browser::adblock::host_in_exceptions(
            &host,
            &self.config.privacy.adblock_site_exceptions,
        )
    }
}
