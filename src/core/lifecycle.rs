use crate::browser::{BrowserProfile, Tab, TabGroup};
use crate::config::{AppConfig, StartupBehavior};
use crate::core::AppState;
use crate::platform::{app_data_dir, detect_capabilities};
use crate::sidebar::{CustomWebPanel, SidebarState};
use crate::storage::{Database, StorageError, TabGroupRecord, TabSessionRecord};
use crate::updater::UpdaterUiState;
use std::collections::HashMap;
use uuid::Uuid;

pub fn bootstrap_state(db: &Database, profile: BrowserProfile) -> Result<AppState, StorageError> {
    let mut config = db.load_config()?;
    if config.workspaces.is_empty() {
        config.workspaces = crate::config::default_workspaces();
    }
    if !config
        .workspaces
        .iter()
        .any(|w| w.id == config.active_workspace_id)
    {
        config.active_workspace_id = config.workspaces[0].id.clone();
    }

    let bookmarks = db.list_bookmarks()?;
    let history = db.list_history(250)?;
    let top_visited = db.list_top_visited_history(8)?;
    let downloads = db.list_downloads()?;
    let permissions = db.list_permissions()?;
    let panel_records = db.list_web_panels()?;
    let web_panels = panel_records
        .into_iter()
        .map(CustomWebPanel::from_record)
        .collect();

    let (group_records, tab_records) = db.load_session()?;
    let tab_groups: Vec<TabGroup> = group_records
        .into_iter()
        .map(|g| TabGroup {
            id: g.id,
            title: g.title,
            color_hex: g.color,
            collapsed: g.collapsed,
            workspace_id: g.workspace_id,
        })
        .collect();

    let mut tabs = Vec::new();
    let mut active_tab_index = 0;

    let restore_all = matches!(
        config.browser.startup_behavior,
        StartupBehavior::RestoreLastSession
    ) && config.browser.restore_session;

    if !tab_records.is_empty() {
        for rec in tab_records {
            if !restore_all && !rec.pinned {
                continue;
            }
            if restore_all && rec.active {
                active_tab_index = tabs.len();
            }
            let pinned_home = rec.pinned_url.clone().or_else(|| {
                if rec.pinned {
                    Some(rec.url.clone())
                } else {
                    None
                }
            });
            // Pinned tabs ALWAYS boot back to their original pinned anchor URL cleanly.
            let boot_url = if rec.pinned {
                pinned_home.clone().unwrap_or(rec.url)
            } else {
                rec.url
            };
            let mut tab = Tab::new(rec.id, boot_url, rec.private_mode);
            tab.title = rec.title;
            tab.group_id = rec.group_id;
            tab.workspace_id = rec.workspace_id;
            tab.container_id = rec.container_id;
            tab.pinned = rec.pinned;
            tab.pinned_url = pinned_home;
            tab.suspended = rec.suspended;
            tab.scroll_y = rec.scroll_y;
            tabs.push(tab);
        }
    }

    if tabs.is_empty() || !restore_all {
        let initial_url = match config.browser.startup_behavior {
            StartupBehavior::OpenBlank => "about:blank".to_owned(),
            _ => config.browser.homepage.clone(),
        };
        let mut t = Tab::new(
            format!("tab-{}", Uuid::new_v4()),
            initial_url,
            config.privacy.private_browsing_default,
        );
        t.workspace_id = config.active_workspace_id.clone();
        tabs.push(t);
        if !restore_all {
            active_tab_index = tabs.len() - 1;
        }
    }

    let onboarding_open = !config.onboarding_completed;

    Ok(AppState {
        profile,
        sidebar: SidebarState::from_config(&config.sidebar),
        config,
        capabilities: detect_capabilities(),
        tabs,
        active_tab_index,
        tab_groups,
        closed_tabs: Vec::new(),
        bookmarks,
        history,
        top_visited,
        downloads,
        download_key_map: HashMap::new(),
        web_panels,
        permissions,
        pending_prompts: Vec::new(),
        blocked_ads_count: 0,
        recent_blocked_hosts: Vec::new(),
        extensions: Vec::new(),
        extension_error: None,
        active_extension_popup: None,
        page_context_menu: None,
        gecko_prefs: Vec::new(),
        search_index_active: true,
        onboarding_open,
        unseen_downloads: 0,
        session_downloads_count: 0,
        site_data_feedback: None,
        settings_anchor: None,
        settings_anchor_seq: 0,
        updater: UpdaterUiState::default(),
    })
}

pub fn persist_session_and_config(db: &Database, state: &AppState) -> Result<(), StorageError> {
    let mut config: AppConfig = state.config.clone();
    config.sidebar = state.sidebar.to_config();
    db.save_config(&config)?;

    let groups: Vec<TabGroupRecord> = state
        .tab_groups
        .iter()
        .enumerate()
        .map(|(i, g)| TabGroupRecord {
            id: g.id.clone(),
            title: g.title.clone(),
            color: g.color_hex.clone(),
            collapsed: g.collapsed,
            position: i as i64,
            workspace_id: g.workspace_id.clone(),
        })
        .collect();

    let tabs: Vec<TabSessionRecord> = state
        .tabs
        .iter()
        .enumerate()
        .map(|(i, t)| TabSessionRecord {
            id: t.id.clone(),
            title: t.title.clone(),
            url: t.url.clone(),
            group_id: t.group_id.clone(),
            workspace_id: t.workspace_id.clone(),
            container_id: t.container_id,
            pinned: t.pinned,
            pinned_url: t.pinned_url.clone(),
            suspended: t.suspended,
            position: i as i64,
            active: i == state.active_tab_index,
            private_mode: t.private_mode,
            scroll_y: t.scroll_y,
        })
        .collect();

    db.save_session(&groups, &tabs)
}

pub fn profile_for_id(id: &str) -> BrowserProfile {
    let safe_id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let final_id = if safe_id.is_empty() {
        "default"
    } else {
        &safe_id
    };
    BrowserProfile::from_root(final_id, &app_data_dir())
}

pub fn default_profile() -> BrowserProfile {
    profile_for_id("default")
}
