use crate::browser::{BrowserProfile, Tab, TabGroup};
use crate::config::{
    AppConfig, BrowserProfileEntry, StartupBehavior, default_containers, default_profiles,
};
use crate::core::state::{AppState, FindBarState};
use crate::platform::{app_data_dir, detect_capabilities};
use crate::sidebar::{CustomWebPanel, SidebarState};
use crate::storage::{Database, StorageError, TabGroupRecord, TabSessionRecord};
use crate::updater::UpdaterUiState;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Shared registry mapping available top-level Browser Profiles and which profile launches next.
/// Each profile keeps its own `browser.sqlite` (bookmarks, history, workspaces, containers) and `gecko-profile/`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ProfilesRegistry {
    pub active_profile: String,
    pub profiles: Vec<BrowserProfileEntry>,
}

impl Default for ProfilesRegistry {
    fn default() -> Self {
        Self {
            active_profile: "default".to_owned(),
            profiles: default_profiles(),
        }
    }
}

pub fn profiles_registry_path(data_dir: &Path) -> PathBuf {
    data_dir.join("profiles_registry.json")
}

pub fn normalize_profiles_registry(mut reg: ProfilesRegistry) -> ProfilesRegistry {
    let mut seen = HashSet::new();
    let mut deduped = Vec::new();
    for entry in reg.profiles {
        if !entry.id.is_empty() && seen.insert(entry.id.clone()) {
            deduped.push(entry);
        }
    }
    if !seen.contains("default") {
        deduped.insert(
            0,
            BrowserProfileEntry {
                id: "default".to_owned(),
                name: "Default Profile".to_owned(),
                default_container_id: 0,
            },
        );
    }
    if !deduped.iter().any(|p| p.id == reg.active_profile) {
        reg.active_profile = "default".to_owned();
    }
    reg.profiles = deduped;
    reg
}

pub fn load_profiles_registry_at(data_dir: &Path) -> ProfilesRegistry {
    let path = profiles_registry_path(data_dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return ProfilesRegistry::default();
    };
    let parsed = serde_json::from_str::<ProfilesRegistry>(&raw).unwrap_or_default();
    normalize_profiles_registry(parsed)
}

pub fn save_profiles_registry_at(data_dir: &Path, reg: &ProfilesRegistry) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let normalized = normalize_profiles_registry(reg.clone());
    let json = serde_json::to_string_pretty(&normalized).map_err(std::io::Error::other)?;
    std::fs::write(profiles_registry_path(data_dir), json)
}

pub fn load_profiles_registry() -> ProfilesRegistry {
    load_profiles_registry_at(&app_data_dir())
}

pub fn save_profiles_registry(reg: &ProfilesRegistry) -> std::io::Result<()> {
    save_profiles_registry_at(&app_data_dir(), reg)
}

pub fn bootstrap_state(db: &Database, profile: BrowserProfile) -> Result<AppState, StorageError> {
    bootstrap_state_with_registry(db, profile, None)
}

pub fn bootstrap_state_with_registry(
    db: &Database,
    profile: BrowserProfile,
    registry: Option<&ProfilesRegistry>,
) -> Result<AppState, StorageError> {
    let _ = std::fs::create_dir_all(&profile.gecko_profile_dir);
    let mut config = db.load_config()?;
    if config.containers.is_empty() {
        config.containers = default_containers();
    }
    if let Some(reg) = registry {
        config.profiles = reg.profiles.clone();
    }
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
    let downloads = db.list_downloads()?;
    let permissions = db.list_permissions()?;
    let panel_records = db.list_web_panels()?;
    let web_panels = panel_records
        .into_iter()
        .map(CustomWebPanel::from_record)
        .collect();

    let (group_records, tab_records) = db.load_session()?;
    let mut tab_groups: Vec<TabGroup> = group_records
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

    let ws_default_container = config
        .workspaces
        .iter()
        .find(|w| w.id == config.active_workspace_id)
        .map(|w| w.container_id)
        .unwrap_or(0);

    if tabs.is_empty() || !restore_all {
        let initial_url = match config.browser.startup_behavior {
            StartupBehavior::OpenBlank => "about:blank".to_owned(),
            _ => config.browser.resolve_new_tab_url(),
        };
        let mut t = Tab::new(
            format!("tab-{}", Uuid::new_v4()),
            initial_url,
            config.privacy.private_browsing_default,
        );
        t.workspace_id = config.active_workspace_id.clone();
        t.container_id = if t.private_mode {
            1
        } else {
            ws_default_container
        };
        tabs.push(t);
        if !restore_all {
            active_tab_index = tabs.len() - 1;
        }
    }
    crate::sidebar::tabs::prune_empty_groups(&mut tab_groups, &tabs);

    let initial_container_id = tabs
        .get(active_tab_index)
        .map(|t| t.container_id)
        .unwrap_or(ws_default_container);
    let history = db.list_history_for_container(initial_container_id, 250)?;
    let top_visited = db.list_top_visited_history_for_container(initial_container_id, 8)?;

    let onboarding_open = !config.onboarding_completed;
    let boot_hardware_acceleration = config.browser.hardware_acceleration;
    let hw_webrender_active =
        cfg!(target_os = "windows") && boot_hardware_acceleration && !config.glass.low_end_mode;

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
        hover_url: String::new(),
        find_bar: FindBarState::default(),
        devtools: None,
        extensions: Vec::new(),
        extension_error: None,
        active_addon_theme: None,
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
        boot_hardware_acceleration,
        hw_webrender_active,
        gpu_adapter_label: String::new(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ContainerProfile;

    #[test]
    fn profiles_keep_independent_gecko_dirs_dbs_and_containers()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("aether-lc-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root)?;

        let mut reg = ProfilesRegistry::default();
        reg.profiles.push(BrowserProfileEntry {
            id: "research".to_owned(),
            name: "Research".to_owned(),
            default_container_id: 2,
        });
        reg.active_profile = "research".to_owned();
        save_profiles_registry_at(&root, &reg)?;
        let loaded_reg = load_profiles_registry_at(&root);
        assert_eq!(loaded_reg.active_profile, "research");
        assert!(loaded_reg.profiles.iter().any(|p| p.id == "research"));

        let prof_default = BrowserProfile::from_root("default", &root);
        let prof_research = BrowserProfile::from_root("research", &root);
        assert_ne!(prof_default.db_path, prof_research.db_path);
        assert_ne!(
            prof_default.gecko_profile_dir,
            prof_research.gecko_profile_dir
        );

        let db_default = Database::open(&prof_default.db_path)?;
        let db_research = Database::open(&prof_research.db_path)?;

        let mut state_default =
            bootstrap_state_with_registry(&db_default, prof_default.clone(), Some(&loaded_reg))?;
        state_default.config.containers.push(ContainerProfile {
            id: 99,
            name: "Default-Only Container".to_owned(),
            color_hex: "#EF4444".to_owned(),
            emoji: "🧪".to_owned(),
            icon_key: "flash".to_owned(),
            assigned_profile: "default".to_owned(),
        });
        persist_session_and_config(&db_default, &state_default)?;

        let state_research =
            bootstrap_state_with_registry(&db_research, prof_research.clone(), Some(&loaded_reg))?;

        assert!(prof_default.gecko_profile_dir.exists());
        assert!(prof_research.gecko_profile_dir.exists());
        assert!(
            state_research.config.containers.iter().all(|c| c.id != 99),
            "Containers must stay isolated per profile rather than leaking across profiles"
        );
        assert_eq!(
            state_research.config.profiles.len(),
            loaded_reg.profiles.len(),
            "Profiles roster is shared while containers/cookies/history remain isolated"
        );

        drop(db_default);
        drop(db_research);
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }
}
