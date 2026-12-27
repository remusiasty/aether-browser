use crate::browser::tabs::CertSecurityInfo;
use crate::browser::{
    AdblockEngine, EngineCommand, EngineEvent, EngineStatus, GeckoContainerSpec, GeckoEngineHost,
    Tab, TabLoadState, discover_gecko_runtime,
    navigation::{build_omnibox_suggestions_with_aliases, prepare_navigation_url_with_aliases},
};
use crate::config::{
    AppConfig, AppearanceMode, BrowserProfileEntry, ContainerProfile, ContainerRule,
    DownloadBehavior, GpuQualityMode, InternalPage, SidebarSection, WorkspaceConfig,
    parse_internal_page, resolve_container_for_url,
};
use crate::core::lifecycle::{
    bootstrap_state, default_profile, persist_session_and_config, profile_for_id,
};
use crate::core::state::{ActiveExtensionPopup, PageContextMenuState, PendingPermissionPrompt};
use crate::core::{AppCommand, AppState, SettingsAnchor};
use crate::platform::{
    RawFrame, apply_window_chrome, open_directory, open_downloaded_file, pick_save_file,
    sanitize_external_url, show_in_file_manager,
};
use crate::sidebar::CustomWebPanel;
use crate::sidebar::bookmarks::toggle_bookmark;
use crate::sidebar::downloads::{mark_progress, register_download};
use crate::sidebar::tabs::{
    close_tab, create_tab_group, duplicate_tab, group_tabs_via_drop, move_tab_to_pinned_slot,
    prune_empty_groups, reorder_tab, toggle_pin_tab,
};
use crate::storage::models::PermissionDecision;
use crate::storage::{Database, DownloadStatus, WebPanelRecord};
use crate::ui::appearance::{BackdropRenderer, is_dark_appearance, sync_theme_to_glass};
use crate::ui::browser_view::{
    BrowserViewportProps, ExtensionPopupOverlayProps, SessionImageCache, render_browser_viewport,
    render_extension_popup_overlay, render_webpage_context_menu,
};
use crate::ui::components::sidebar_view::{SidebarInputs, SidebarProps, render_sidebar};
use crate::ui::home::{HomePageProps, render_home_start_page};
use crate::ui::logos::invalidate_logo_cache;
use crate::ui::navigation::{
    NavBarProps, render_nav_bar, render_top_tab_strip, render_winui_hover_titlebar, suggestion_icon,
};
use crate::ui::onboarding::render_onboarding_studio;
use crate::ui::settings::{SettingsInputs, SettingsPageProps, render_internal_settings_page};
use crate::updater::UpdateCheckResult;
use rust_glass::Waker;
use rust_glass::animation::Tuning;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::material::Corner;
use rust_glass::prelude::*;
use rust_glass::widgets::text_edit::{TextEdit, focus_and_select_all};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc as std_mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use uuid::Uuid;

const EXT_POPUP_SESSION_ID: &str = "aether-ext-popup";

enum UpdaterBgMsg {
    CheckFinished(Box<UpdateCheckResult>),
    DownloadProgress { received: u64, total: Option<u64> },
    DownloadFinished(Result<PathBuf, String>),
}

struct ClosingTabVisual {
    id: String,
    title: String,
    workspace_id: String,
    group_id: Option<String>,
    started: Instant,
}

pub struct AetherBrowserApp {
    state: AppState,
    db: Database,
    engine: GeckoEngineHost,
    adblock: AdblockEngine,
    raw_event_rx: Option<mpsc::UnboundedReceiver<EngineEvent>>,
    ui_event_tx: std_mpsc::Sender<EngineEvent>,
    ui_event_rx: std_mpsc::Receiver<EngineEvent>,
    updater_tx: std_mpsc::Sender<UpdaterBgMsg>,
    updater_rx: std_mpsc::Receiver<UpdaterBgMsg>,
    ui_waker: Arc<Mutex<Option<Waker>>>,
    active_sid_for_pump: Arc<Mutex<Option<String>>>,
    pump_interval_ms: Arc<AtomicU32>,
    pump_stop: Arc<AtomicBool>,
    backdrop: BackdropRenderer,
    image_cache: SessionImageCache,
    tab_favicons: HashMap<String, ImageId>,
    host_favicons: HashMap<String, ImageId>,
    closing_tabs: Vec<ClosingTabVisual>,
    frames: HashMap<String, RawFrame>,
    session_sizes: HashMap<String, (u32, u32)>,
    last_sent_size: Option<(u32, u32)>,
    url_input: String,
    launcher_input: String,
    panel_name_input: String,
    panel_url_input: String,
    settings_filter_input: String,
    adblock_rule_input: String,
    homepage_input: String,
    gecko_pref_filter_input: String,
    container_name_input: String,
    container_rule_pattern_input: String,
    new_profile_input: String,
    alias_prefix_input: String,
    alias_name_input: String,
    alias_url_input: String,
    home_query_input: String,
    web_panel_cursors: HashMap<String, String>,
    url_field_id: Option<Id>,
    focus_url_next_frame: bool,
    viewport_id: Id,
    focus_viewport_next_frame: bool,
    center_launcher_open: bool,
    center_launcher_just_opened: bool,
    launcher_selected_idx: usize,
    launcher_prev_query: String,
    titlebar_open: bool,
    titlebar_leave_since: Option<Instant>,
    hover_leave_since: Option<Instant>,
    hover_suppress_until: Option<Instant>,
    sidebar_resizing: bool,
    sidebar_popup_open: bool,
    nav_popup_open: bool,
    home_popup_open: bool,
    last_right_click_pos: Option<Vec2>,
    pending_config_save: bool,
    download_anim_started: Option<(Instant, String)>,
    downloads_tab_rect: Option<Rect>,
    last_gecko_resize_at: Option<Instant>,
    last_sleep_check: Instant,
    hwnd_raw: Option<isize>,
    last_error: Option<String>,
    status_toast: Option<(String, Instant)>,
    shutting_down: bool,
}

impl AetherBrowserApp {
    fn new(db: Database, state: AppState) -> Self {
        let initial_url = state
            .active_tab()
            .map(|t| t.url.clone())
            .unwrap_or_else(|| state.config.browser.homepage.clone());
        let homepage = state.config.browser.homepage.clone();
        let adblock =
            AdblockEngine::from_bundled_and_custom(&state.config.privacy.custom_adblock_rules, &[]);
        let (raw_tx, raw_rx) = mpsc::unbounded_channel();
        let (ui_event_tx, ui_event_rx) = std_mpsc::channel();
        let (updater_tx, updater_rx) = std_mpsc::channel();

        let engine = match discover_gecko_runtime(&state.profile.gecko_profile_dir) {
            Ok(paths) => match GeckoEngineHost::spawn(&paths, raw_tx) {
                Ok(host) => host,
                Err(err) => {
                    tracing::error!("Failed starting Gecko runtime: {err}");
                    GeckoEngineHost::disconnected(format!("{err}"))
                }
            },
            Err(err) => {
                tracing::error!("Gecko runtime unavailable: {err}");
                GeckoEngineHost::disconnected(format!("{err}"))
            }
        };

        let active_sid = state.active_session_id().map(str::to_owned);
        Self {
            state,
            db,
            engine,
            adblock,
            raw_event_rx: Some(raw_rx),
            ui_event_tx,
            ui_event_rx,
            updater_tx,
            updater_rx,
            ui_waker: Arc::new(Mutex::new(None)),
            active_sid_for_pump: Arc::new(Mutex::new(active_sid)),
            pump_interval_ms: Arc::new(AtomicU32::new(8)),
            pump_stop: Arc::new(AtomicBool::new(false)),
            backdrop: BackdropRenderer::new(),
            image_cache: SessionImageCache::default(),
            tab_favicons: HashMap::new(),
            host_favicons: HashMap::new(),
            closing_tabs: Vec::new(),
            frames: HashMap::new(),
            session_sizes: HashMap::new(),
            last_sent_size: None,
            url_input: initial_url,
            launcher_input: String::new(),
            panel_name_input: String::new(),
            panel_url_input: String::new(),
            settings_filter_input: String::new(),
            adblock_rule_input: String::new(),
            homepage_input: homepage,
            gecko_pref_filter_input: String::new(),
            container_name_input: String::new(),
            container_rule_pattern_input: String::new(),
            new_profile_input: String::new(),
            alias_prefix_input: String::new(),
            alias_name_input: String::new(),
            alias_url_input: String::new(),
            home_query_input: String::new(),
            web_panel_cursors: HashMap::new(),
            url_field_id: None,
            focus_url_next_frame: false,
            viewport_id: Id::new("gecko-viewport-surface"),
            focus_viewport_next_frame: false,
            center_launcher_open: false,
            center_launcher_just_opened: false,
            launcher_selected_idx: 0,
            launcher_prev_query: String::new(),
            titlebar_open: false,
            titlebar_leave_since: None,
            hover_leave_since: None,
            hover_suppress_until: None,
            sidebar_resizing: false,
            sidebar_popup_open: false,
            nav_popup_open: false,
            home_popup_open: false,
            last_right_click_pos: None,
            pending_config_save: false,
            download_anim_started: None,
            downloads_tab_rect: None,
            last_gecko_resize_at: None,
            last_sleep_check: Instant::now(),
            hwnd_raw: None,
            last_error: None,
            status_toast: None,
            shutting_down: false,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, ctx: &mut Context) {
        self.status_toast = Some((msg.into(), Instant::now()));
        ctx.request_repaint();
    }

    fn restore_saved_favicons(&mut self, ctx: &mut Context) {
        if let Ok(saved) = self.db.list_site_favicons() {
            for (host, bytes) in saved {
                if !self.host_favicons.contains_key(&host)
                    && let Some(img_id) = decode_png_bytes_to_image(ctx, &bytes)
                {
                    self.host_favicons.insert(host, img_id);
                }
            }
        }
        for tab in &self.state.tabs {
            if let Some(bytes) = &tab.favicon_png
                && !self.tab_favicons.contains_key(&tab.id)
                && let Some(img_id) = decode_png_bytes_to_image(ctx, bytes)
            {
                self.tab_favicons.insert(tab.id.clone(), img_id);
            }
        }
    }

    fn send_create_tab_session(
        &self,
        session_id: String,
        width: u32,
        height: u32,
        private_mode: bool,
        user_context_id: u32,
        initial_url: Option<String>,
    ) {
        let _ = self.engine.send(EngineCommand::CreateSession {
            session_id,
            width,
            height,
            private_mode,
            user_context_id,
            initial_url,
            is_extension_popup: false,
            extension_id: None,
            dark_mode: is_dark_appearance(self.state.config.appearance_mode),
        });
    }

    fn close_extension_popup(&mut self, ctx: &mut Context) {
        if self.state.active_extension_popup.take().is_some() {
            let _ = self.engine.send(EngineCommand::DestroySession {
                session_id: EXT_POPUP_SESSION_ID.to_owned(),
            });
            self.engine.remove_session_reader(EXT_POPUP_SESSION_ID);
            self.frames.remove(EXT_POPUP_SESSION_ID);
            self.session_sizes.remove(EXT_POPUP_SESSION_ID);
            self.image_cache.remove_session(ctx, EXT_POPUP_SESSION_ID);
            self.focus_viewport_next_frame = true;
        }
    }

    fn launch_and_apply_installer(&mut self, path: &std::path::Path, ctx: &mut Context) -> bool {
        match crate::updater::launch_update_installer(path) {
            Ok(crate::updater::UpdateLaunchOutcome::SilentInPlaceRelaunching) => {
                self.state.updater.status_message = Some(format!(
                    "Installing update from {} and restarting Aether…",
                    path.display()
                ));
                self.show_toast("Installing update and restarting Aether…", ctx);
                self.shutdown();
                ctx.close_window();
                true
            }
            Ok(crate::updater::UpdateLaunchOutcome::InteractiveLaunched) => {
                self.state.updater.status_message =
                    Some(format!("Update installer launched from {}", path.display()));
                self.show_toast("Update installer launched cleanly", ctx);
                false
            }
            Err(err) => {
                self.state.updater.status_message = Some(err.clone());
                self.show_toast(err, ctx);
                false
            }
        }
    }

    fn drain_engine_and_frames(&mut self, ctx: &mut Context) {
        while let Ok(event) = self.ui_event_rx.try_recv() {
            self.handle_engine_event(event, ctx);
        }
        while let Ok(msg) = self.updater_rx.try_recv() {
            match msg {
                UpdaterBgMsg::CheckFinished(res) => {
                    let res = *res;
                    self.state.updater.checking = false;
                    self.state.config.updater.last_checked_at = Some(res.checked_at_unix);
                    if let Some(ref c) = res.main_commit {
                        self.state
                            .config
                            .updater
                            .last_known_shas
                            .insert(res.branch_name.clone(), c.sha.clone());
                        if res.channel == crate::config::UpdateChannel::Main {
                            self.state.config.updater.last_known_main_sha = Some(c.sha.clone());
                        }
                    }
                    self.state.updater.status_message = if res.update_available {
                        res.latest_release.as_ref().map(|r| {
                            format!(
                                "Update available: {} — open Settings → About & Updates to install",
                                r.tag_name
                            )
                        })
                    } else if let Some(ref c) = res.main_commit
                        && (c.changed_vs_last || c.changed_vs_build)
                    {
                        Some(format!(
                            "New commit on {} branch: {}",
                            res.branch_name, c.short_sha
                        ))
                    } else {
                        None
                    };
                    if res.update_available
                        && let Some(ref toast_msg) = self.state.updater.status_message
                    {
                        self.show_toast(toast_msg.clone(), ctx);
                    }
                    self.state.updater.result = Some(res);
                    self.save_config_now();
                }
                UpdaterBgMsg::DownloadProgress { received, total } => {
                    self.state.updater.download_progress = Some((received, total));
                }
                UpdaterBgMsg::DownloadFinished(Ok(path)) => {
                    self.state.updater.downloading = false;
                    self.state.updater.download_progress = None;
                    self.state.updater.downloaded_installer = Some(path.clone());
                    if self.launch_and_apply_installer(&path, ctx) {
                        return;
                    }
                }
                UpdaterBgMsg::DownloadFinished(Err(err)) => {
                    self.state.updater.downloading = false;
                    self.state.updater.download_progress = None;
                    self.state.updater.status_message = Some(err.clone());
                    self.show_toast(err, ctx);
                }
            }
        }

        if let Some(active_sid) = self.state.active_session_id().map(str::to_owned) {
            if let Ok(mut guard) = self.active_sid_for_pump.lock() {
                *guard = Some(active_sid.clone());
            }
            if let Some(snap) = self.engine.poll_frame(&active_sid) {
                self.frames.insert(active_sid.clone(), RawFrame::from(snap));
            }
        }

        if self.state.active_extension_popup.is_some() {
            if let Some(snap) = self.engine.poll_frame(EXT_POPUP_SESSION_ID) {
                self.frames
                    .insert(EXT_POPUP_SESSION_ID.to_owned(), RawFrame::from(snap));
            }
            ctx.request_repaint_after(Duration::from_millis(32));
        }

        let active_keep = self.state.active_session_id().map(str::to_owned);
        let mut keep_ids = Vec::with_capacity(2);
        if let Some(ref sid) = active_keep {
            keep_ids.push(sid.as_str());
        }
        if self.state.active_extension_popup.is_some() {
            keep_ids.push(EXT_POPUP_SESSION_ID);
        }
        for evicted in self.image_cache.prune_inactive(ctx, &keep_ids, 5) {
            self.frames.remove(&evicted);
        }

        self.closing_tabs
            .retain(|c| c.started.elapsed().as_secs_f32() < 0.18);
        if !self.closing_tabs.is_empty() {
            ctx.request_repaint();
        }
    }

    fn handle_engine_event(&mut self, event: EngineEvent, ctx: &mut Context) {
        match event {
            EngineEvent::Ready { gecko_version } => {
                self.engine
                    .set_status(EngineStatus::Running { gecko_version });
                self.sync_runtime_prefs_to_gecko();
                self.sync_adblock_rules_to_gecko();
                self.sync_containers_to_gecko();
                let _ = self.engine.send(EngineCommand::ListExtensions);
                let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                for (idx, tab) in self.state.tabs.iter().enumerate() {
                    if tab.suspended && idx != self.state.active_tab_index {
                        continue;
                    }
                    let initial_url = if parse_internal_page(&tab.url).is_some() {
                        Some("about:blank".to_owned())
                    } else {
                        Some(tab.url.clone())
                    };
                    self.send_create_tab_session(
                        tab.id.clone(),
                        w,
                        h,
                        tab.private_mode,
                        if tab.private_mode {
                            1
                        } else {
                            tab.container_id
                        },
                        initial_url,
                    );
                }
                for (idx, panel) in self.state.web_panels.iter().enumerate() {
                    self.send_create_tab_session(
                        panel.gecko_session_id.clone(),
                        w,
                        h,
                        false,
                        if panel.record.isolated_context {
                            100 + idx as u32
                        } else {
                            0
                        },
                        Some(panel.record.url.clone()),
                    );
                }
                if let Some(active_sid) = self.state.active_session_id().map(str::to_owned) {
                    let _ = self.engine.send(EngineCommand::SetActive {
                        session_id: active_sid,
                        active: true,
                    });
                }
            }
            EngineEvent::SessionCreated { .. } | EngineEvent::FrameReady { .. } => {}
            EngineEvent::TitleChanged { session_id, title } => {
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == session_id) {
                    if parse_internal_page(&tab.url).is_some() {
                        return;
                    }
                    tab.title = if title.trim().is_empty() {
                        tab.url.clone()
                    } else {
                        title.clone()
                    };
                    tab.last_active_at = Instant::now();
                    if !tab.private_mode && tab.url != "about:blank" {
                        let _ = self.db.record_history_visit(&tab.url, &tab.title);
                        if let Ok(hist) = self.db.list_history(250) {
                            self.state.history = hist;
                        }
                        if let Ok(top) = self.db.list_top_visited_history(8) {
                            self.state.top_visited = top;
                        }
                    }
                } else if let Some(panel) = self
                    .state
                    .web_panels
                    .iter_mut()
                    .find(|p| p.gecko_session_id == session_id)
                {
                    panel.current_title = title;
                }
            }
            EngineEvent::LocationChanged {
                session_id,
                url,
                can_go_back,
                can_go_forward,
                is_secure,
            } => {
                let mut active_url_updated = None;
                let mut container_switch: Option<(String, u32, bool)> = None;
                if let Some(idx) = self.state.tabs.iter().position(|t| t.id == session_id) {
                    if parse_internal_page(&self.state.tabs[idx].url).is_some()
                        && url == "about:blank"
                    {
                        return;
                    }
                    let auto_cid = if !self.state.tabs[idx].private_mode
                        && parse_internal_page(&url).is_none()
                    {
                        resolve_container_for_url(&url, &self.state.config.container_rules)
                    } else {
                        None
                    };
                    let tab = &mut self.state.tabs[idx];
                    if tab.url != url {
                        tab.security = None;
                        tab.hover_cursor = "default".to_owned();
                    }
                    tab.url = url.clone();
                    tab.can_go_back = can_go_back;
                    tab.can_go_forward = can_go_forward;
                    tab.is_secure = is_secure;
                    tab.last_error = None;
                    tab.last_active_at = Instant::now();
                    if let Some(target_cid) = auto_cid
                        && tab.container_id != target_cid
                    {
                        tab.container_id = target_cid;
                        container_switch = Some((
                            tab.id.clone(),
                            target_cid,
                            idx == self.state.active_tab_index,
                        ));
                    }
                    if !tab.private_mode && url != "about:blank" {
                        let _ = self.db.record_history_visit(&tab.url, &tab.title);
                        if let Ok(hist) = self.db.list_history(250) {
                            self.state.history = hist;
                        }
                        if let Ok(top) = self.db.list_top_visited_history(8) {
                            self.state.top_visited = top;
                        }
                    }
                    if idx == self.state.active_tab_index
                        && self.state.sidebar.active_web_panel_id.is_none()
                    {
                        active_url_updated = Some(url.clone());
                    }
                } else if let Some(panel) = self
                    .state
                    .web_panels
                    .iter_mut()
                    .find(|p| p.gecko_session_id == session_id)
                {
                    panel.current_url = url.clone();
                    panel.can_go_back = can_go_back;
                    panel.can_go_forward = can_go_forward;
                    panel.is_secure = is_secure;
                    panel.last_error = None;
                    if self.state.sidebar.active_web_panel_id.as_deref()
                        == Some(panel.record.id.as_str())
                    {
                        active_url_updated = Some(url.clone());
                    }
                }

                if let Some((tab_id, cid, is_active)) = container_switch {
                    let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                    let _ = self.engine.send(EngineCommand::DestroySession {
                        session_id: tab_id.clone(),
                    });
                    self.send_create_tab_session(tab_id.clone(), w, h, false, cid, Some(url));
                    if is_active {
                        self.activate_gecko_session(None, &tab_id, ctx.pixels_per_point);
                    }
                }

                if let Some(new_url) = active_url_updated {
                    let url_focused = self.url_field_id.is_some_and(|id| ctx.is_focused(id));
                    if !url_focused {
                        self.url_input = new_url;
                    }
                }
            }
            EngineEvent::FaviconChanged {
                session_id,
                png_base64,
            } => {
                if let Some(raw_bytes) = decode_base64_bytes(&png_base64)
                    && let Some(img_id) = decode_png_bytes_to_image(ctx, &raw_bytes)
                {
                    if let Some(old_id) = self.tab_favicons.insert(session_id.clone(), img_id) {
                        ctx.remove_image(old_id);
                    }
                    let mut site_host = String::new();
                    if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == session_id) {
                        site_host = short_host_key(&tab.url);
                        tab.favicon_png = Some(raw_bytes.clone());
                    } else if let Some(panel) = self
                        .state
                        .web_panels
                        .iter()
                        .find(|p| p.gecko_session_id == session_id)
                    {
                        site_host = short_host_key(&panel.current_url);
                    }
                    if !site_host.is_empty() {
                        let _ = self.db.upsert_site_favicon(&site_host, &raw_bytes);
                        if let Some(host_img) = decode_png_bytes_to_image(ctx, &raw_bytes)
                            && let Some(old_host_img) =
                                self.host_favicons.insert(site_host, host_img)
                        {
                            ctx.remove_image(old_host_img);
                        }
                    }
                    ctx.request_repaint();
                }
            }
            EngineEvent::LoadingChanged {
                session_id,
                is_loading,
            } => {
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == session_id) {
                    if parse_internal_page(&tab.url).is_some() {
                        tab.load_state = TabLoadState::Idle;
                        return;
                    }
                    tab.load_state = if is_loading {
                        TabLoadState::Loading
                    } else if tab.last_error.is_some() {
                        TabLoadState::Error
                    } else {
                        TabLoadState::Idle
                    };
                } else if let Some(panel) = self
                    .state
                    .web_panels
                    .iter_mut()
                    .find(|p| p.gecko_session_id == session_id)
                {
                    panel.is_loading = is_loading;
                }
            }
            EngineEvent::LoadError {
                session_id,
                url,
                message,
            } => {
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == session_id) {
                    tab.load_state = TabLoadState::Error;
                    tab.last_error = Some(format!("{url}: {message}"));
                } else if let Some(panel) = self
                    .state
                    .web_panels
                    .iter_mut()
                    .find(|p| p.gecko_session_id == session_id)
                {
                    panel.last_error = Some(format!("{url}: {message}"));
                }
                self.last_error = Some(message);
            }
            EngineEvent::DownloadStarted {
                session_id: _,
                download_key,
                url,
                filename,
                target_path,
                total_bytes,
            } => {
                let target_dir = self.state.config.downloads.default_dir.clone();
                if let Ok(rec) = register_download(
                    &self.db,
                    &url,
                    &filename,
                    &target_path,
                    &target_dir,
                    total_bytes,
                ) && !download_key.is_empty()
                {
                    self.state.download_key_map.insert(download_key, rec.id);
                }
                if let Ok(dls) = self.db.list_downloads() {
                    self.state.downloads = dls;
                }
                self.state.unseen_downloads = self.state.unseen_downloads.saturating_add(1);
                self.state.session_downloads_count =
                    self.state.session_downloads_count.saturating_add(1);
                self.download_anim_started = Some((Instant::now(), filename));
                ctx.request_repaint();
            }
            EngineEvent::DownloadUpdated {
                session_id: _,
                download_key,
                url,
                filename,
                target_path,
                received_bytes,
                total_bytes,
                status,
            } => {
                let st = match status.as_str() {
                    "completed" => DownloadStatus::Completed,
                    "failed" => DownloadStatus::Failed,
                    "cancelled" => DownloadStatus::Cancelled,
                    _ => DownloadStatus::InProgress,
                };
                let existing_id = if !download_key.is_empty() {
                    self.state.download_key_map.get(&download_key).copied()
                } else {
                    None
                }
                .or_else(|| {
                    self.state
                        .downloads
                        .iter()
                        .find(|d| {
                            (!target_path.is_empty() && d.target_path == target_path)
                                || d.url == url
                        })
                        .map(|d| d.id)
                });

                if let Some(rec_id) = existing_id {
                    let _ = mark_progress(
                        &self.db,
                        rec_id,
                        &target_path,
                        &filename,
                        received_bytes,
                        total_bytes,
                        st,
                    );
                } else if !url.is_empty() {
                    let target_dir = self.state.config.downloads.default_dir.clone();
                    if let Ok(rec) = register_download(
                        &self.db,
                        &url,
                        &filename,
                        &target_path,
                        &target_dir,
                        total_bytes,
                    ) {
                        if !download_key.is_empty() {
                            self.state.download_key_map.insert(download_key, rec.id);
                        }
                        let _ = mark_progress(
                            &self.db,
                            rec.id,
                            &target_path,
                            &filename,
                            received_bytes,
                            total_bytes,
                            st,
                        );
                    }
                }
                if let Ok(dls) = self.db.list_downloads() {
                    self.state.downloads = dls;
                }
                if st == DownloadStatus::InProgress || st == DownloadStatus::Completed {
                    let fname = if filename.is_empty() {
                        self.state
                            .downloads
                            .first()
                            .map(|d| d.filename.clone())
                            .unwrap_or_else(|| "Download".to_owned())
                    } else {
                        filename
                    };
                    self.download_anim_started = Some((Instant::now(), fname));
                }
                ctx.request_repaint();
            }
            EngineEvent::GeckoPrefsList { prefs } => {
                self.state.gecko_prefs = prefs;
                ctx.request_repaint();
            }
            EngineEvent::ClipboardCopied { text } => {
                if !text.is_empty() {
                    ctx.copy_text(text);
                }
            }
            EngineEvent::AdBlocked { host, .. } => {
                self.state.blocked_ads_count = self.state.blocked_ads_count.saturating_add(1);
                if !host.is_empty() && !self.state.recent_blocked_hosts.contains(&host) {
                    self.state.recent_blocked_hosts.insert(0, host);
                    self.state.recent_blocked_hosts.truncate(8);
                }
            }
            EngineEvent::SessionCrashed { session_id, reason } => {
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == session_id) {
                    tab.load_state = TabLoadState::Crashed;
                    tab.last_error = Some(reason);
                }
            }
            EngineEvent::ExtensionsUpdated { extensions } => {
                self.state.extensions = extensions;
                self.state.extension_error = None;
            }
            EngineEvent::ExtensionError { message } => {
                tracing::warn!("Gecko extension notice: {message}");
                self.state.extension_error = Some(message);
            }
            EngineEvent::ExtensionOpenTab { url, active } => {
                if active && is_safe_extension_tab_url(&url) {
                    self.handle_command(
                        AppCommand::NewTab {
                            url: Some(url),
                            private_mode: false,
                        },
                        ctx,
                    );
                }
            }
            EngineEvent::ExtensionPopupOpen {
                extension_id,
                title,
                url,
                width,
                height,
            } => {
                self.close_extension_popup(ctx);
                let pop_w = width.clamp(260, 960);
                let pop_h = height.clamp(180, 780);
                self.state.active_extension_popup = Some(ActiveExtensionPopup {
                    session_id: EXT_POPUP_SESSION_ID.to_owned(),
                    extension_id: extension_id.clone(),
                    title,
                    url: url.clone(),
                    width: pop_w,
                    height: pop_h,
                });
                let scale = ctx.pixels_per_point.max(1.0);
                let px_w = ((pop_w as f32) * scale).round() as u32;
                let px_h = ((pop_h as f32) * scale).round() as u32;
                let _ = self.engine.send(EngineCommand::CreateSession {
                    session_id: EXT_POPUP_SESSION_ID.to_owned(),
                    width: px_w,
                    height: px_h,
                    private_mode: false,
                    user_context_id: 0,
                    initial_url: Some(url),
                    is_extension_popup: true,
                    extension_id: Some(extension_id),
                    dark_mode: is_dark_appearance(self.state.config.appearance_mode),
                });
                let _ = self.engine.send(EngineCommand::Resize {
                    session_id: EXT_POPUP_SESSION_ID.to_owned(),
                    width: px_w,
                    height: px_h,
                    scale_factor: scale,
                });
                self.session_sizes
                    .insert(EXT_POPUP_SESSION_ID.to_owned(), (pop_w, pop_h));
                let _ = self.engine.send(EngineCommand::SetActive {
                    session_id: EXT_POPUP_SESSION_ID.to_owned(),
                    active: true,
                });
                ctx.request_repaint();
            }
            EngineEvent::ExtensionPopupResized {
                session_id,
                width,
                height,
            } => {
                if session_id == EXT_POPUP_SESSION_ID
                    && let Some(pop) = &mut self.state.active_extension_popup
                {
                    let pop_w = width.clamp(260, 960);
                    let pop_h = height.clamp(180, 780);
                    if pop.width != pop_w || pop.height != pop_h {
                        pop.width = pop_w;
                        pop.height = pop_h;
                        ctx.request_repaint();
                    }
                }
            }
            EngineEvent::SiteDataCleared {
                origin,
                host: _,
                summary,
            } => {
                self.state.site_data_feedback = Some((origin, summary.clone()));
                self.show_toast(summary, ctx);
            }
            EngineEvent::PageSaved { path, ok, message } => {
                let text = if ok {
                    format!("Saved page to {path}")
                } else {
                    message
                };
                self.show_toast(text, ctx);
            }
            EngineEvent::PermissionPrompt {
                request_id,
                origin,
                permission,
            } => {
                if !self
                    .state
                    .pending_prompts
                    .iter()
                    .any(|p| p.request_id == request_id)
                {
                    self.state.pending_prompts.push(PendingPermissionPrompt {
                        request_id,
                        origin,
                        permission,
                    });
                }
                if !self.state.sidebar.show_top_bar && self.state.sidebar.sidebar_enabled {
                    if !self.state.sidebar.visible {
                        self.state.sidebar.hover_open = true;
                    }
                    ctx.set_popup(Id::new("aether-sidebar-site-privacy"), true);
                } else {
                    if !self.state.sidebar.show_top_bar {
                        self.state.sidebar.show_top_bar = true;
                    }
                    ctx.set_popup(Id::new("aether-nav-site-privacy"), true);
                }
                ctx.request_repaint();
            }
            EngineEvent::CursorChanged { session_id, cursor } => {
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == session_id) {
                    tab.hover_cursor = cursor;
                } else {
                    self.web_panel_cursors.insert(session_id, cursor);
                }
                ctx.request_repaint();
            }
            EngineEvent::ContextMenuRequested {
                session_id,
                link_url,
                media_url,
                media_type,
                selection_text,
                is_editable,
                page_url,
            } => {
                if self.state.active_session_id() == Some(session_id.as_str())
                    && !self.center_launcher_open
                    && !self.state.onboarding_open
                {
                    let pt = self
                        .last_right_click_pos
                        .or(ctx.input.pointer)
                        .unwrap_or_else(|| ctx.screen.center());
                    self.state.page_context_menu = Some(PageContextMenuState {
                        session_id,
                        link_url,
                        media_url,
                        media_type,
                        selection_text,
                        is_editable,
                        page_url,
                        anchor_pos: (pt.x, pt.y),
                    });
                    ctx.set_popup(Id::new("aether-web-context-menu"), true);
                    ctx.request_repaint();
                }
            }
            EngineEvent::SecurityInfoChanged {
                session_id,
                url: _,
                is_https,
                is_secure,
                is_broken,
                is_insecure,
                subject_cn,
                issuer_org,
                issuer_cn,
                sha256,
                valid_until,
                protocol,
                cipher,
                error_code,
                built_in_root,
            } => {
                let sec = CertSecurityInfo {
                    is_https,
                    is_secure,
                    is_broken,
                    is_insecure,
                    subject_cn,
                    issuer_org,
                    issuer_cn,
                    sha256,
                    valid_until,
                    protocol,
                    cipher,
                    error_code,
                    built_in_root,
                };
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == session_id) {
                    tab.is_secure = is_secure && !is_broken;
                    tab.security = Some(sec);
                } else if let Some(panel) = self
                    .state
                    .web_panels
                    .iter_mut()
                    .find(|p| p.gecko_session_id == session_id)
                {
                    panel.is_secure = is_secure && !is_broken;
                }
                ctx.request_repaint();
            }
            EngineEvent::EngineError { message } => {
                tracing::error!("Gecko engine error: {message}");
                self.last_error = Some(message);
            }
        }
    }

    fn handle_commands(&mut self, commands: Vec<AppCommand>, ctx: &mut Context) {
        for cmd in commands {
            self.handle_command(cmd, ctx);
        }
    }

    fn handle_command(&mut self, cmd: AppCommand, ctx: &mut Context) {
        match cmd {
            AppCommand::NewBlankTab => {
                let ws_id = self.state.config.active_workspace_id.clone();
                let ws_container = self
                    .state
                    .config
                    .workspaces
                    .iter()
                    .find(|w| w.id == ws_id)
                    .map(|w| w.container_id)
                    .unwrap_or(0);
                let private_mode = self.state.config.privacy.private_browsing_default;
                let container_id = if private_mode { 1 } else { ws_container };
                let sid = format!("tab-{}", Uuid::new_v4());
                let mut tab = Tab::new(sid.clone(), "aether://home".to_owned(), private_mode);
                tab.title = "Aether Start".to_owned();
                tab.is_secure = true;
                tab.workspace_id = ws_id;
                tab.container_id = container_id;
                self.state.tabs.push(tab);
                self.state.active_tab_index = self.state.tabs.len() - 1;
                self.state.sidebar.active_web_panel_id = None;
                let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                self.send_create_tab_session(
                    sid.clone(),
                    w,
                    h,
                    private_mode,
                    container_id,
                    Some("about:blank".to_owned()),
                );
                let _ = self.engine.send(EngineCommand::SetActive {
                    session_id: sid,
                    active: true,
                });
                self.home_query_input.clear();
                self.url_input = "aether://home".to_owned();
                self.focus_url_next_frame = true;
            }
            AppCommand::NewTab { url, private_mode } => {
                let effective_private =
                    private_mode || self.state.config.privacy.private_browsing_default;
                let target_url = url.unwrap_or_else(|| self.state.config.browser.homepage.clone());
                let ws_id = self.state.config.active_workspace_id.clone();
                let ws_container = self
                    .state
                    .config
                    .workspaces
                    .iter()
                    .find(|w| w.id == ws_id)
                    .map(|w| w.container_id)
                    .unwrap_or(0);
                let container_id = if effective_private {
                    1
                } else {
                    resolve_container_for_url(&target_url, &self.state.config.container_rules)
                        .unwrap_or(ws_container)
                };

                let sid = format!("tab-{}", Uuid::new_v4());
                let mut tab = Tab::new(sid.clone(), target_url.clone(), effective_private);
                tab.workspace_id = ws_id;
                tab.container_id = container_id;
                if let Some(page) = parse_internal_page(&target_url) {
                    tab.title = internal_page_title(page).to_owned();
                    tab.is_secure = true;
                }
                self.state.tabs.push(tab);
                self.state.active_tab_index = self.state.tabs.len() - 1;
                self.state.sidebar.active_web_panel_id = None;

                let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                let gecko_initial = if parse_internal_page(&target_url).is_some() {
                    Some("about:blank".to_owned())
                } else {
                    Some(target_url.clone())
                };
                self.send_create_tab_session(
                    sid.clone(),
                    w,
                    h,
                    effective_private,
                    if effective_private { 1 } else { container_id },
                    gecko_initial,
                );
                let _ = self.engine.send(EngineCommand::SetActive {
                    session_id: sid,
                    active: true,
                });
                self.url_input = target_url;
                self.focus_viewport_next_frame = true;
                self.save_config_now();
            }
            AppCommand::CloseTab { tab_id } => {
                let is_pinned = self
                    .state
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .is_some_and(|t| t.pinned);
                if is_pinned {
                    // Pinned tabs are never removed on Ctrl+W / Close: sleep them and move focus
                    // to the most recently used unpinned tab in this workspace (or Start Page).
                    if let Some(pin_idx) = self.state.tabs.iter().position(|t| t.id == tab_id) {
                        let was_active = pin_idx == self.state.active_tab_index
                            && self.state.sidebar.active_web_panel_id.is_none();
                        let ws_id = self.state.tabs[pin_idx].workspace_id.clone();
                        self.suspend_tab_at(pin_idx, ctx);
                        if was_active {
                            let next_idx = self
                                .state
                                .tabs
                                .iter()
                                .enumerate()
                                .filter(|(_, t)| {
                                    t.id != tab_id && t.workspace_id == ws_id && !t.pinned
                                })
                                .max_by_key(|(_, t)| (!t.suspended, t.last_active_at))
                                .map(|(i, _)| i);
                            if let Some(target_idx) = next_idx {
                                self.state.active_tab_index = target_idx;
                                let target_id = self.state.tabs[target_idx].id.clone();
                                if self.state.tabs[target_idx].suspended {
                                    self.handle_command(
                                        AppCommand::SelectTab { tab_id: target_id },
                                        ctx,
                                    );
                                } else {
                                    self.activate_gecko_session(
                                        None,
                                        &target_id,
                                        ctx.pixels_per_point,
                                    );
                                    self.sync_url_to_active_tab();
                                }
                            } else {
                                self.handle_command(AppCommand::NewBlankTab, ctx);
                            }
                        }
                        self.save_config_now();
                    }
                } else if let Some((removed, next_idx)) = close_tab(
                    &mut self.state.tabs,
                    &mut self.state.closed_tabs,
                    self.state.active_tab_index,
                    &tab_id,
                ) {
                    self.closing_tabs.push(ClosingTabVisual {
                        id: removed.id.clone(),
                        title: removed.title.clone(),
                        workspace_id: removed.workspace_id.clone(),
                        group_id: removed.group_id.clone(),
                        started: Instant::now(),
                    });
                    let _ = self.engine.send(EngineCommand::DestroySession {
                        session_id: removed.id.clone(),
                    });
                    self.engine.remove_session_reader(&removed.id);
                    self.frames.remove(&removed.id);
                    self.session_sizes.remove(&removed.id);
                    self.image_cache.remove_session(ctx, &removed.id);
                    if let Some(img) = self.tab_favicons.remove(&removed.id) {
                        ctx.remove_image(img);
                    }

                    let grp_count_before = self.state.tab_groups.len();
                    prune_empty_groups(&mut self.state.tab_groups, &self.state.tabs);
                    if self.state.tab_groups.len() != grp_count_before {
                        self.save_config_now();
                    }

                    let ws_id = self.state.config.active_workspace_id.clone();
                    let active_ws_empty = !self.state.tabs.iter().any(|t| t.workspace_id == ws_id);
                    if self.state.tabs.is_empty() || active_ws_empty {
                        self.handle_command(AppCommand::NewBlankTab, ctx);
                    } else {
                        self.state.active_tab_index = next_idx;
                        self.sync_url_to_active_tab();
                    }
                    self.save_config_now();
                }
            }
            AppCommand::DuplicateTab { tab_id } => {
                let prev_sid = self.state.active_session_id().map(str::to_owned);
                if let Some((idx, cloned)) = duplicate_tab(&mut self.state.tabs, &tab_id) {
                    self.state.active_tab_index = idx;
                    let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                    let gecko_initial = if parse_internal_page(&cloned.url).is_some() {
                        Some("about:blank".to_owned())
                    } else {
                        Some(cloned.url.clone())
                    };
                    self.send_create_tab_session(
                        cloned.id.clone(),
                        w,
                        h,
                        cloned.private_mode,
                        if cloned.private_mode {
                            1
                        } else {
                            cloned.container_id
                        },
                        gecko_initial,
                    );
                    self.activate_gecko_session(
                        prev_sid.as_deref(),
                        &cloned.id,
                        ctx.pixels_per_point,
                    );
                    self.sync_url_to_active_tab();
                }
            }
            AppCommand::SelectTab { tab_id } => {
                if let Some(idx) = self.state.tabs.iter().position(|t| t.id == tab_id) {
                    let prev_sid = self.state.active_session_id().map(str::to_owned);
                    if let Some(prev_tab) = self.state.tabs.get_mut(self.state.active_tab_index) {
                        prev_tab.last_active_at = Instant::now();
                    }
                    self.state.active_tab_index = idx;
                    self.state.sidebar.active_web_panel_id = None;
                    let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                    let ws_id = self.state.tabs[idx].workspace_id.clone();
                    if self.state.config.workspaces.iter().any(|w| w.id == ws_id) {
                        self.state.config.active_workspace_id = ws_id;
                    }
                    self.state.tabs[idx].last_active_at = Instant::now();
                    if self.state.tabs[idx].suspended {
                        let (t_id, t_priv, t_cid, t_init) = {
                            let tab = &mut self.state.tabs[idx];
                            tab.suspended = false;
                            let is_internal = parse_internal_page(&tab.url).is_some();
                            tab.load_state = if is_internal {
                                TabLoadState::Idle
                            } else {
                                TabLoadState::Loading
                            };
                            (
                                tab.id.clone(),
                                tab.private_mode,
                                tab.container_id,
                                Some(if is_internal {
                                    "about:blank".to_owned()
                                } else {
                                    tab.url.clone()
                                }),
                            )
                        };
                        self.send_create_tab_session(
                            t_id,
                            w,
                            h,
                            t_priv,
                            if t_priv { 1 } else { t_cid },
                            t_init,
                        );
                    }
                    self.activate_gecko_session(prev_sid.as_deref(), &tab_id, ctx.pixels_per_point);
                    self.sync_url_to_active_tab();
                    if self
                        .state
                        .active_url()
                        .and_then(parse_internal_page)
                        .is_none()
                    {
                        self.focus_viewport_next_frame = true;
                    }
                }
            }
            AppCommand::ToggleSuspendTab { tab_id } => {
                if let Some(idx) = self.state.tabs.iter().position(|t| t.id == tab_id) {
                    let was_suspended = self.state.tabs[idx].suspended;
                    if was_suspended {
                        let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                        let (t_id, t_priv, t_cid, t_init) = {
                            let tab = &mut self.state.tabs[idx];
                            tab.suspended = false;
                            tab.last_active_at = Instant::now();
                            let is_internal = parse_internal_page(&tab.url).is_some();
                            tab.load_state = if is_internal {
                                TabLoadState::Idle
                            } else {
                                TabLoadState::Loading
                            };
                            (
                                tab.id.clone(),
                                tab.private_mode,
                                tab.container_id,
                                Some(if is_internal {
                                    "about:blank".to_owned()
                                } else {
                                    tab.url.clone()
                                }),
                            )
                        };
                        self.send_create_tab_session(
                            t_id,
                            w,
                            h,
                            t_priv,
                            if t_priv { 1 } else { t_cid },
                            t_init,
                        );
                    } else if idx != self.state.active_tab_index
                        || self.state.sidebar.active_web_panel_id.is_some()
                    {
                        self.suspend_tab_at(idx, ctx);
                    }
                }
            }
            AppCommand::SleepInactiveTabsNow => {
                let mut indices = Vec::new();
                for (idx, tab) in self.state.tabs.iter().enumerate() {
                    if !tab.pinned
                        && !tab.suspended
                        && idx != self.state.active_tab_index
                        && parse_internal_page(&tab.url).is_none()
                    {
                        indices.push(idx);
                    }
                }
                for idx in indices {
                    self.suspend_tab_at(idx, ctx);
                }
            }
            AppCommand::TogglePinTab { tab_id } => {
                let active_id = self.state.active_tab().map(|t| t.id.clone());
                if toggle_pin_tab(&mut self.state.tabs, &tab_id).is_some() {
                    if let Some(aid) = active_id
                        && let Some(idx) = self.state.tabs.iter().position(|t| t.id == aid)
                    {
                        self.state.active_tab_index = idx;
                    }
                    self.save_config_now();
                }
            }
            AppCommand::UpdatePinnedUrl { tab_id } => {
                let mut updated = None;
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.pinned = true;
                    tab.pinned_url = Some(tab.url.clone());
                    updated = Some(tab.url.clone());
                }
                if let Some(u) = updated {
                    self.save_config_now();
                    self.show_toast(format!("Updated pinned startup URL to {u}"), ctx);
                }
            }
            AppCommand::ReorderTabs { from_idx, to_idx } => {
                let active_id = self.state.active_tab().map(|t| t.id.clone());
                if reorder_tab(&mut self.state.tabs, from_idx, to_idx) {
                    if let Some(aid) = active_id
                        && let Some(idx) = self.state.tabs.iter().position(|t| t.id == aid)
                    {
                        self.state.active_tab_index = idx;
                    }
                    self.save_config_now();
                }
            }
            AppCommand::MovePinnedTab {
                dragged_id,
                target_id,
                after,
            } => {
                let active_id = self.state.active_tab().map(|t| t.id.clone());
                if move_tab_to_pinned_slot(&mut self.state.tabs, &dragged_id, &target_id, after) {
                    if let Some(aid) = active_id
                        && let Some(idx) = self.state.tabs.iter().position(|t| t.id == aid)
                    {
                        self.state.active_tab_index = idx;
                    }
                    self.save_config_now();
                }
            }
            AppCommand::GroupTabsViaDrop {
                dragged_id,
                target_id,
            } => {
                group_tabs_via_drop(
                    &mut self.state.tab_groups,
                    &mut self.state.tabs,
                    &dragged_id,
                    &target_id,
                );
                self.save_config_now();
            }
            AppCommand::SetTabGroup { tab_id, group_id } => {
                let grp_ws = group_id.as_deref().and_then(|gid| {
                    self.state
                        .tab_groups
                        .iter()
                        .find(|g| g.id == gid)
                        .map(|g| g.workspace_id.clone())
                });
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.group_id = group_id;
                    if let Some(ws) = grp_ws {
                        tab.workspace_id = ws;
                    }
                }
                prune_empty_groups(&mut self.state.tab_groups, &self.state.tabs);
                self.save_config_now();
            }
            AppCommand::SetTabContainer {
                tab_id,
                container_id,
            } => {
                if let Some(idx) = self.state.tabs.iter().position(|t| t.id == tab_id) {
                    let is_active = idx == self.state.active_tab_index;
                    let url = self.state.tabs[idx].url.clone();
                    let private_mode = self.state.tabs[idx].private_mode;
                    if self.state.tabs[idx].container_id != container_id {
                        self.state.tabs[idx].container_id = container_id;
                        if parse_internal_page(&url).is_none() && !self.state.tabs[idx].suspended {
                            let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                            let _ = self.engine.send(EngineCommand::DestroySession {
                                session_id: tab_id.clone(),
                            });
                            self.send_create_tab_session(
                                tab_id.clone(),
                                w,
                                h,
                                private_mode,
                                if private_mode { 1 } else { container_id },
                                Some(url),
                            );
                            if is_active {
                                self.activate_gecko_session(None, &tab_id, ctx.pixels_per_point);
                            }
                        }
                        self.save_config_now();
                    }
                }
            }
            AppCommand::MoveTabToWorkspace {
                tab_id,
                workspace_id,
            } => {
                if let Some(tab) = self.state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.workspace_id = workspace_id;
                    tab.group_id = None;
                }
                prune_empty_groups(&mut self.state.tab_groups, &self.state.tabs);
                self.save_config_now();
            }
            AppCommand::CreateGroup {
                title,
                color_hex,
                tab_id,
            } => {
                let target_tab = tab_id.or_else(|| self.state.active_tab().map(|t| t.id.clone()));
                create_tab_group(
                    &mut self.state.tab_groups,
                    &mut self.state.tabs,
                    title,
                    color_hex,
                    self.state.config.active_workspace_id.clone(),
                    target_tab.as_deref(),
                );
                self.save_config_now();
            }
            AppCommand::ToggleGroupCollapsed { group_id } => {
                if let Some(grp) = self.state.tab_groups.iter_mut().find(|g| g.id == group_id) {
                    grp.collapsed = !grp.collapsed;
                }
            }
            AppCommand::RenameTabGroup { group_id, title } => {
                let clean = title.trim();
                if !clean.is_empty()
                    && let Some(grp) = self.state.tab_groups.iter_mut().find(|g| g.id == group_id)
                {
                    grp.title = clean.to_owned();
                    self.save_config_now();
                }
            }
            AppCommand::SetGroupColor {
                group_id,
                color_hex,
            } => {
                if let Some(grp) = self.state.tab_groups.iter_mut().find(|g| g.id == group_id) {
                    grp.color_hex = color_hex;
                    self.save_config_now();
                }
            }
            AppCommand::UngroupTabGroup { group_id } => {
                for tab in &mut self.state.tabs {
                    if tab.group_id.as_deref() == Some(group_id.as_str()) {
                        tab.group_id = None;
                    }
                }
                self.state.tab_groups.retain(|g| g.id != group_id);
                self.save_config_now();
            }
            AppCommand::DeleteGroupAndTabs { group_id } => {
                let ids: Vec<String> = self
                    .state
                    .tabs
                    .iter()
                    .filter(|t| t.group_id.as_deref() == Some(group_id.as_str()))
                    .map(|t| t.id.clone())
                    .collect();
                for id in ids {
                    self.handle_command(AppCommand::CloseTab { tab_id: id }, ctx);
                }
                self.state.tab_groups.retain(|g| g.id != group_id);
                self.save_config_now();
            }
            AppCommand::SelectWorkspace { workspace_id } => {
                if self
                    .state
                    .config
                    .workspaces
                    .iter()
                    .any(|w| w.id == workspace_id)
                {
                    self.state.config.active_workspace_id = workspace_id.clone();
                    let active_in_ws = self
                        .state
                        .active_tab()
                        .is_some_and(|t| t.workspace_id == workspace_id);
                    if !active_in_ws {
                        if let Some(first_id) = self
                            .state
                            .tabs
                            .iter()
                            .find(|t| t.workspace_id == workspace_id)
                            .map(|t| t.id.clone())
                        {
                            self.handle_command(AppCommand::SelectTab { tab_id: first_id }, ctx);
                        } else {
                            self.handle_command(
                                AppCommand::NewTab {
                                    url: None,
                                    private_mode: false,
                                },
                                ctx,
                            );
                        }
                    }
                    self.save_config_now();
                }
            }
            AppCommand::CreateWorkspace {
                name,
                color_hex,
                container_id,
                profile_name,
            } => {
                let ws_id = format!("ws-{}", Uuid::new_v4());
                let clean = if name.trim().is_empty() {
                    format!("Space {}", self.state.config.workspaces.len() + 1)
                } else {
                    name.trim().to_owned()
                };
                let prof = if profile_name.trim().is_empty() {
                    self.state.profile.name.clone()
                } else {
                    profile_name
                };
                self.state.config.workspaces.push(WorkspaceConfig {
                    id: ws_id.clone(),
                    name: clean,
                    color_hex,
                    container_id,
                    profile_name: prof,
                });
                self.handle_command(
                    AppCommand::SelectWorkspace {
                        workspace_id: ws_id,
                    },
                    ctx,
                );
            }
            AppCommand::RenameWorkspace { workspace_id, name } => {
                let clean = name.trim();
                if !clean.is_empty()
                    && let Some(ws) = self
                        .state
                        .config
                        .workspaces
                        .iter_mut()
                        .find(|w| w.id == workspace_id)
                {
                    ws.name = clean.to_owned();
                    self.save_config_now();
                }
            }
            AppCommand::SetWorkspaceContainer {
                workspace_id,
                container_id,
            } => {
                if let Some(ws) = self
                    .state
                    .config
                    .workspaces
                    .iter_mut()
                    .find(|w| w.id == workspace_id)
                {
                    ws.container_id = container_id;
                    self.save_config_now();
                }
            }
            AppCommand::SetWorkspaceProfile {
                workspace_id,
                profile_name,
            } => {
                if let Some(ws) = self
                    .state
                    .config
                    .workspaces
                    .iter_mut()
                    .find(|w| w.id == workspace_id)
                {
                    ws.profile_name = profile_name;
                    self.save_config_now();
                }
            }
            AppCommand::DeleteWorkspace { workspace_id } => {
                if self.state.config.workspaces.len() > 1 {
                    let fallback = self
                        .state
                        .config
                        .workspaces
                        .iter()
                        .find(|w| w.id != workspace_id)
                        .map(|w| w.id.clone())
                        .unwrap_or_else(|| "default".to_owned());
                    for tab in &mut self.state.tabs {
                        if tab.workspace_id == workspace_id {
                            tab.workspace_id = fallback.clone();
                        }
                    }
                    for grp in &mut self.state.tab_groups {
                        if grp.workspace_id == workspace_id {
                            grp.workspace_id = fallback.clone();
                        }
                    }
                    self.state
                        .config
                        .workspaces
                        .retain(|w| w.id != workspace_id);
                    if self.state.config.active_workspace_id == workspace_id {
                        self.handle_command(
                            AppCommand::SelectWorkspace {
                                workspace_id: fallback,
                            },
                            ctx,
                        );
                    } else {
                        self.save_config_now();
                    }
                }
            }
            AppCommand::AddContainer {
                name,
                color_hex,
                assigned_profile,
            } => {
                let next_id = self
                    .state
                    .config
                    .containers
                    .iter()
                    .map(|c| c.id)
                    .max()
                    .unwrap_or(4)
                    .max(4)
                    + 1;
                self.state.config.containers.push(ContainerProfile {
                    id: next_id,
                    name: name.trim().to_owned(),
                    color_hex,
                    assigned_profile,
                });
                self.sync_containers_to_gecko();
                self.save_config_now();
            }
            AppCommand::RemoveContainer { id } => {
                if id >= 5 {
                    self.state.config.containers.retain(|c| c.id != id);
                    self.state
                        .config
                        .container_rules
                        .retain(|r| r.container_id != id);
                    for tab in &mut self.state.tabs {
                        if tab.container_id == id {
                            tab.container_id = 0;
                        }
                    }
                    self.sync_containers_to_gecko();
                    self.save_config_now();
                }
            }
            AppCommand::AddContainerRule {
                pattern,
                container_id,
            } => {
                let pat = pattern.trim().to_ascii_lowercase();
                if !pat.is_empty() {
                    self.state.config.container_rules.push(ContainerRule {
                        pattern: pat,
                        container_id,
                    });
                    self.save_config_now();
                }
            }
            AppCommand::RemoveContainerRule { index } => {
                if index < self.state.config.container_rules.len() {
                    self.state.config.container_rules.remove(index);
                    self.save_config_now();
                }
            }
            AppCommand::AddProfile { name } => {
                let clean = name.trim();
                if !clean.is_empty() {
                    let safe_id: String = clean
                        .to_ascii_lowercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                        .collect();
                    let final_id = if safe_id.is_empty() {
                        format!("prof-{}", self.state.config.profiles.len() + 1)
                    } else {
                        safe_id
                    };
                    if !self.state.config.profiles.iter().any(|p| p.id == final_id) {
                        self.state.config.profiles.push(BrowserProfileEntry {
                            id: final_id,
                            name: clean.to_owned(),
                            default_container_id: 2,
                        });
                        self.save_config_now();
                    }
                }
            }
            AppCommand::SwitchProfile { profile_id } => {
                self.save_config_now();
                let target_prof = profile_for_id(&profile_id);
                if let Ok(new_db) = Database::open(&target_prof.db_path)
                    && let Ok(mut new_state) = bootstrap_state(&new_db, target_prof)
                {
                    new_state.config.profiles = self.state.config.profiles.clone();
                    new_state.config.containers = self.state.config.containers.clone();
                    new_state.extensions = self.state.extensions.clone();
                    for old in &self.state.tabs {
                        let _ = self.engine.send(EngineCommand::DestroySession {
                            session_id: old.id.clone(),
                        });
                        self.engine.remove_session_reader(&old.id);
                    }
                    self.frames.clear();
                    self.session_sizes.clear();
                    self.image_cache.clear_all(ctx);
                    for (_, img) in self.tab_favicons.drain() {
                        ctx.remove_image(img);
                    }
                    self.db = new_db;
                    self.state = new_state;
                    self.restore_saved_favicons(ctx);
                    let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                    for (idx, tab) in self.state.tabs.iter().enumerate() {
                        if tab.suspended && idx != self.state.active_tab_index {
                            continue;
                        }
                        let init = if parse_internal_page(&tab.url).is_some() {
                            Some("about:blank".to_owned())
                        } else {
                            Some(tab.url.clone())
                        };
                        self.send_create_tab_session(
                            tab.id.clone(),
                            w,
                            h,
                            tab.private_mode,
                            if tab.private_mode {
                                1
                            } else {
                                tab.container_id
                            },
                            init,
                        );
                    }
                    self.sync_url_to_active_tab();
                    apply_window_chrome(
                        self.hwnd_raw,
                        self.state.config.appearance_mode,
                        &self.state.config.glass,
                    );
                }
            }
            AppCommand::RestoreLastClosedTab => {
                if let Some(snap) = self.state.closed_tabs.pop() {
                    self.restore_closed_snapshot(snap);
                }
            }
            AppCommand::RestoreClosedTabAt { rev_index } => {
                let len = self.state.closed_tabs.len();
                if rev_index < len {
                    let snap = self.state.closed_tabs.remove(len - 1 - rev_index);
                    self.restore_closed_snapshot(snap);
                }
            }
            AppCommand::NavigateActive { input } => {
                let resolved = prepare_navigation_url_with_aliases(
                    &input,
                    &self.state.config.browser,
                    &self.state.config.search_aliases,
                );
                self.url_input = resolved.clone();
                self.state.search_index_active = true;

                if let Some(page) = parse_internal_page(&resolved)
                    && self.state.active_web_panel().is_none()
                {
                    if let Some(tab) = self.state.active_tab_mut() {
                        tab.url = resolved;
                        tab.title = internal_page_title(page).to_owned();
                        tab.is_secure = true;
                        tab.load_state = TabLoadState::Idle;
                        tab.last_error = None;
                        tab.last_active_at = Instant::now();
                    }
                    ctx.request_repaint();
                    return;
                }

                if let Some(panel) = self.state.active_web_panel_mut() {
                    panel.current_url = resolved.clone();
                    panel.is_loading = true;
                    panel.last_error = None;
                    if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                        let _ = self.engine.send(EngineCommand::Navigate {
                            session_id: sid,
                            url: resolved,
                        });
                    }
                } else {
                    let rule_cid =
                        resolve_container_for_url(&resolved, &self.state.config.container_rules);
                    let mut switched_cid = None;
                    if let Some(tab) = self.state.active_tab_mut() {
                        tab.url = resolved.clone();
                        tab.load_state = TabLoadState::Loading;
                        tab.last_error = None;
                        tab.last_active_at = Instant::now();
                        if !tab.private_mode
                            && let Some(target_cid) = rule_cid
                            && tab.container_id != target_cid
                        {
                            tab.container_id = target_cid;
                            switched_cid = Some((tab.id.clone(), target_cid));
                        }
                    }
                    if let Some((tab_id, cid)) = switched_cid {
                        let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                        let _ = self.engine.send(EngineCommand::DestroySession {
                            session_id: tab_id.clone(),
                        });
                        self.send_create_tab_session(
                            tab_id.clone(),
                            w,
                            h,
                            false,
                            cid,
                            Some(resolved),
                        );
                        self.activate_gecko_session(None, &tab_id, ctx.pixels_per_point);
                    } else if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                        let _ = self.engine.send(EngineCommand::Navigate {
                            session_id: sid,
                            url: resolved,
                        });
                    }
                }
                self.focus_viewport_next_frame = true;
            }
            AppCommand::GoBack => {
                if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                    let _ = self.engine.send(EngineCommand::GoBack { session_id: sid });
                }
            }
            AppCommand::GoForward => {
                if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                    let _ = self
                        .engine
                        .send(EngineCommand::GoForward { session_id: sid });
                }
            }
            AppCommand::Reload { bypass_cache } => {
                if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                    let _ = self.engine.send(EngineCommand::Reload {
                        session_id: sid,
                        bypass_cache,
                    });
                }
            }
            AppCommand::StopLoading => {
                if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                    let _ = self.engine.send(EngineCommand::Stop { session_id: sid });
                }
            }
            AppCommand::ToggleBookmarkActive => {
                let currently = self.state.is_active_url_bookmarked();
                if let Some(panel) = self.state.active_web_panel() {
                    if let Ok(list) = toggle_bookmark(
                        &self.db,
                        &panel.current_title,
                        &panel.current_url,
                        "Bookmarks",
                        currently,
                    ) {
                        self.state.bookmarks = list;
                        self.show_toast(
                            if currently {
                                "Removed from Bookmarks"
                            } else {
                                "Saved to Bookmarks"
                            },
                            ctx,
                        );
                    }
                } else if let Some(tab) = self.state.active_tab()
                    && let Ok(list) =
                        toggle_bookmark(&self.db, &tab.title, &tab.url, "Bookmarks", currently)
                {
                    self.state.bookmarks = list;
                    self.show_toast(
                        if currently {
                            "Removed from Bookmarks"
                        } else {
                            "Saved to Bookmarks"
                        },
                        ctx,
                    );
                }
            }
            AppCommand::ToggleSidebar => {
                let was_visible = self.state.sidebar.visible;
                self.state.sidebar.toggle_visibility();
                self.hover_leave_since = None;
                if was_visible {
                    self.hover_suppress_until = Some(Instant::now() + Duration::from_millis(220));
                } else {
                    self.hover_suppress_until = None;
                }
                self.save_config_now();
            }
            AppCommand::SetSidebarEnabled(enabled) => {
                self.state.sidebar.sidebar_enabled = enabled;
                self.state.sidebar.hover_open = false;
                if !enabled && !self.state.sidebar.show_top_bar {
                    self.state.sidebar.show_top_bar = true;
                    self.state.sidebar.compact_show_top_bar = true;
                    self.state.sidebar.show_top_tabs = true;
                }
                self.save_config_now();
            }
            AppCommand::SetSidebarWidth(width) => {
                self.state.sidebar.set_width(width);
                self.schedule_config_save(ctx);
            }
            AppCommand::SetShowTopBar(show) => {
                self.state.sidebar.show_top_bar = show;
                self.state.sidebar.compact_show_top_bar = show;
                self.save_config_now();
            }
            AppCommand::SetShowTopTabs(show) => {
                self.state.sidebar.show_top_tabs = show;
                self.save_config_now();
            }
            AppCommand::SetSidebarCompactTabs(compact) => {
                self.state.sidebar.compact_tabs = compact;
                self.save_config_now();
            }
            AppCommand::SelectSidebarSection(section) => {
                self.state.sidebar.select_section(section);
                self.state.config.sidebar.default_section = section.normalized();
                if section.normalized() == SidebarSection::Downloads {
                    self.state.unseen_downloads = 0;
                }
                if !self.state.sidebar.sidebar_enabled {
                    self.state.sidebar.sidebar_enabled = true;
                    self.state.sidebar.visible = true;
                } else if !self.state.sidebar.visible {
                    self.state.sidebar.hover_open = true;
                }
                self.save_config_now();
            }
            AppCommand::AddWebPanel { name, url } => {
                let Ok(clean_url) = sanitize_external_url(&url) else {
                    self.last_error =
                        Some("Web panels only accept http:// or https:// URLs.".to_owned());
                    ctx.request_repaint();
                    return;
                };
                let clean_name = if name.trim().is_empty() {
                    clean_url.clone()
                } else {
                    name.trim().to_owned()
                };
                let rec = WebPanelRecord {
                    id: format!("wp-{}", Uuid::new_v4()),
                    name: clean_name,
                    url: clean_url.clone(),
                    position: self.state.web_panels.len() as i64,
                    isolated_context: true,
                    created_at: now_unix_secs(),
                };
                if self.db.upsert_web_panel(&rec).is_ok() {
                    let panel = CustomWebPanel::from_record(rec);
                    let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                    self.send_create_tab_session(
                        panel.gecko_session_id.clone(),
                        w,
                        h,
                        false,
                        100 + self.state.web_panels.len() as u32,
                        Some(clean_url),
                    );
                    self.state.web_panels.push(panel);
                }
            }
            AppCommand::RemoveWebPanel { panel_id } => {
                if self.db.remove_web_panel(&panel_id).is_ok()
                    && let Some(pos) = self
                        .state
                        .web_panels
                        .iter()
                        .position(|p| p.record.id == panel_id)
                {
                    let removed = self.state.web_panels.remove(pos);
                    let _ = self.engine.send(EngineCommand::DestroySession {
                        session_id: removed.gecko_session_id.clone(),
                    });
                    self.engine.remove_session_reader(&removed.gecko_session_id);
                    self.frames.remove(&removed.gecko_session_id);
                    self.session_sizes.remove(&removed.gecko_session_id);
                    self.image_cache
                        .remove_session(ctx, &removed.gecko_session_id);
                    if self.state.sidebar.active_web_panel_id.as_deref() == Some(&panel_id) {
                        self.state.sidebar.active_web_panel_id = None;
                    }
                }
            }
            AppCommand::ActivateWebPanel { panel_id } => {
                let prev_sid = self.state.active_session_id().map(str::to_owned);
                self.state.sidebar.active_web_panel_id = panel_id;
                if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                    self.activate_gecko_session(prev_sid.as_deref(), &sid, ctx.pixels_per_point);
                }
                self.sync_url_to_active_tab();
            }
            AppCommand::OpenSettingsPage { flags } => {
                self.state.settings_anchor = None;
                let target = if flags {
                    "aether://flags".to_owned()
                } else {
                    "aether://settings".to_owned()
                };
                self.open_or_focus_internal_page(target, ctx);
            }
            AppCommand::OpenSettingsAnchored { anchor } => {
                self.state.settings_anchor = Some(anchor);
                self.state.settings_anchor_seq = self.state.settings_anchor_seq.wrapping_add(1);
                let target = match anchor {
                    SettingsAnchor::Extensions => "aether://extensions".to_owned(),
                    _ => "aether://settings".to_owned(),
                };
                self.open_or_focus_internal_page(target, ctx);
            }
            AppCommand::MarkDownloadsSeen => {
                self.state.unseen_downloads = 0;
            }
            AppCommand::OpenExtensionsPage => {
                let _ = self.engine.send(EngineCommand::ListExtensions);
                self.open_or_focus_internal_page("aether://extensions".to_owned(), ctx);
            }
            AppCommand::OpenExtensionsMarketplace => {
                self.handle_command(
                    AppCommand::NewTab {
                        url: Some("https://addons.mozilla.org/en-US/firefox/".to_owned()),
                        private_mode: false,
                    },
                    ctx,
                );
            }
            AppCommand::RefreshExtensions => {
                let _ = self.engine.send(EngineCommand::ListExtensions);
            }
            AppCommand::InstallExtension { path } => {
                self.state.extension_error = None;
                let _ = self.engine.send(EngineCommand::InstallExtension { path });
            }
            AppCommand::SetExtensionEnabled { id, enabled } => {
                self.state.extension_error = None;
                if let Some(ext) = self.state.extensions.iter_mut().find(|e| e.id == id) {
                    ext.enabled = enabled;
                }
                let _ = self
                    .engine
                    .send(EngineCommand::SetExtensionEnabled { id, enabled });
            }
            AppCommand::UninstallExtension { id } => {
                self.state.extension_error = None;
                self.state.extensions.retain(|e| e.id != id);
                self.state.config.pinned_extensions.retain(|p| p != &id);
                if self
                    .state
                    .active_extension_popup
                    .as_ref()
                    .is_some_and(|p| p.extension_id == id)
                {
                    self.close_extension_popup(ctx);
                }
                let _ = self.engine.send(EngineCommand::UninstallExtension { id });
                self.save_config_now();
            }
            AppCommand::ToggleExtensionPinned { id } => {
                if let Some(pos) = self
                    .state
                    .config
                    .pinned_extensions
                    .iter()
                    .position(|p| p == &id)
                {
                    self.state.config.pinned_extensions.remove(pos);
                } else {
                    self.state.config.pinned_extensions.push(id);
                }
                self.save_config_now();
            }
            AppCommand::TriggerExtensionAction { id } => {
                let _ = self
                    .engine
                    .send(EngineCommand::TriggerExtensionAction { id });
            }
            AppCommand::OpenCenteredLauncher => {
                self.center_launcher_open = !self.center_launcher_open;
                if self.center_launcher_open {
                    self.launcher_input.clear();
                    self.center_launcher_just_opened = true;
                } else {
                    self.focus_viewport_next_frame = true;
                }
            }
            AppCommand::OpenSidebarAtSection(section) => {
                self.state.sidebar.select_section(section);
                if section.normalized() == SidebarSection::Downloads {
                    self.state.unseen_downloads = 0;
                }
                if !self.state.sidebar.sidebar_enabled {
                    self.state.sidebar.sidebar_enabled = true;
                    self.state.sidebar.visible = true;
                } else if !self.state.sidebar.visible {
                    self.state.sidebar.hover_open = true;
                    self.hover_suppress_until = None;
                }
                ctx.request_repaint();
            }
            AppCommand::SavePageAs => {
                if let Some(sid) = self.state.active_session_id().map(str::to_owned) {
                    let raw_title = self
                        .state
                        .active_tab()
                        .map(|t| t.title.as_str())
                        .unwrap_or("page");
                    let clean_name: String = raw_title
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                                c
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    let default_file = format!(
                        "{}.html",
                        clean_name.trim().trim_matches('_').if_empty_default("page")
                    );
                    if let Some(dest) = pick_save_file(
                        &default_file,
                        Some(&self.state.config.downloads.default_dir),
                    ) {
                        let _ = self.engine.send(EngineCommand::SavePageAs {
                            session_id: sid,
                            path: dest.to_string_lossy().into_owned(),
                        });
                    }
                }
            }
            AppCommand::SetAppearanceMode(mode) => {
                self.state.config.appearance_mode = mode;
                apply_window_chrome(self.hwnd_raw, mode, &self.state.config.glass);
                self.sync_runtime_prefs_to_gecko();
                self.save_config_now();
            }
            AppCommand::UpdateGlassSettings(glass) => {
                self.state.config.glass = glass.normalized();
                ctx.quality = to_glass_quality(self.state.config.glass.effective_gpu_quality());
                apply_window_chrome(
                    self.hwnd_raw,
                    self.state.config.appearance_mode,
                    &self.state.config.glass,
                );
                self.schedule_config_save(ctx);
            }
            AppCommand::UpdateBrowserSettings(browser) => {
                self.state.config.browser = browser;
                self.sync_runtime_prefs_to_gecko();
                self.save_config_now();
            }
            AppCommand::UpdatePrivacySettings(privacy) => {
                self.state.config.privacy = privacy;
                self.rebuild_adblock_and_sync();
                self.sync_runtime_prefs_to_gecko();
                self.save_config_now();
            }
            AppCommand::SetAdblockEnabled(enabled) => {
                self.state.config.privacy.adblock_enabled = enabled;
                self.sync_adblock_rules_to_gecko();
                self.save_config_now();
            }
            AppCommand::AddCustomAdblockRule(rule) => {
                let trimmed = rule.trim().to_owned();
                if !trimmed.is_empty()
                    && !self
                        .state
                        .config
                        .privacy
                        .custom_adblock_rules
                        .contains(&trimmed)
                {
                    self.state.config.privacy.custom_adblock_rules.push(trimmed);
                    self.rebuild_adblock_and_sync();
                    self.save_config_now();
                }
            }
            AppCommand::RemoveCustomAdblockRule(idx) => {
                if idx < self.state.config.privacy.custom_adblock_rules.len() {
                    self.state.config.privacy.custom_adblock_rules.remove(idx);
                    self.rebuild_adblock_and_sync();
                    self.save_config_now();
                }
            }
            AppCommand::UpdateDownloadsSettings(downloads) => {
                self.state.config.downloads = downloads;
                self.sync_runtime_prefs_to_gecko();
                self.save_config_now();
            }
            AppCommand::OpenDownloadsFolder => {
                open_directory(&self.state.config.downloads.default_dir);
            }
            AppCommand::OpenDownloadedFile { path } => {
                open_downloaded_file(&path);
            }
            AppCommand::RevealDownloadedFile { path } => {
                show_in_file_manager(&path);
            }
            AppCommand::ClearDownloads => {
                let _ = self.db.clear_all_downloads();
                self.state.downloads.clear();
                self.state.download_key_map.clear();
                self.state.unseen_downloads = 0;
            }
            AppCommand::SetFeatureFlag { key, value } => {
                if value == crate::config::FlagOverride::Default {
                    self.state.config.flags.remove(&key);
                } else {
                    self.state.config.flags.insert(key, value);
                }
                self.sync_runtime_prefs_to_gecko();
                self.save_config_now();
            }
            AppCommand::ResetFeatureFlags => {
                self.state.config.flags.clear();
                self.sync_runtime_prefs_to_gecko();
                self.save_config_now();
            }
            AppCommand::QueryGeckoPrefs { filter } => {
                let _ = self.engine.send(EngineCommand::ListGeckoPrefs { filter });
            }
            AppCommand::SetGeckoPref {
                name,
                pref_type,
                value_json,
            } => {
                let _ = self.engine.send(EngineCommand::SetGeckoPref {
                    name,
                    pref_type,
                    value_json,
                });
                let _ = self.engine.send(EngineCommand::ListGeckoPrefs {
                    filter: self.gecko_pref_filter_input.trim().to_owned(),
                });
            }
            AppCommand::ResetGeckoPref { name } => {
                let _ = self.engine.send(EngineCommand::ResetGeckoPref { name });
                let _ = self.engine.send(EngineCommand::ListGeckoPrefs {
                    filter: self.gecko_pref_filter_input.trim().to_owned(),
                });
            }
            AppCommand::AddSearchAlias(alias) => {
                let p_low = alias.prefix.trim().to_ascii_lowercase();
                if !p_low.is_empty() && !alias.url_template.trim().is_empty() {
                    if let Some(existing) = self
                        .state
                        .config
                        .search_aliases
                        .iter_mut()
                        .find(|a| a.prefix.eq_ignore_ascii_case(&p_low))
                    {
                        *existing = alias;
                    } else {
                        self.state.config.search_aliases.push(alias);
                    }
                    self.save_config_now();
                }
            }
            AppCommand::RemoveSearchAlias(idx) => {
                if self.state.config.search_aliases.len() > 1
                    && idx < self.state.config.search_aliases.len()
                {
                    self.state.config.search_aliases.remove(idx);
                    self.save_config_now();
                }
            }
            AppCommand::ApplyOnboardingLayout {
                sidebar_enabled,
                sidebar_locked,
                show_top_bar,
                show_top_tabs,
            } => {
                self.state.sidebar.sidebar_enabled = sidebar_enabled;
                self.state.sidebar.visible = sidebar_locked;
                self.state.sidebar.show_top_bar = show_top_bar;
                self.state.sidebar.compact_show_top_bar = show_top_bar;
                self.state.sidebar.show_top_tabs = show_top_tabs;
                self.state.sidebar.hover_open = false;
                self.save_config_now();
            }
            AppCommand::ClearBrowsingData {
                history,
                cookies,
                passwords,
                cache,
                search_index,
            } => {
                if history && self.db.clear_history().is_ok() {
                    self.state.history.clear();
                    self.state.top_visited.clear();
                }
                if search_index {
                    self.state.search_index_active = false;
                    self.launcher_input.clear();
                }
                let _ = self.engine.send(EngineCommand::ClearBrowsingData {
                    history,
                    cookies,
                    passwords,
                    cache,
                });
                let feedback = "Clearing selected browsing data…".to_owned();
                self.state.site_data_feedback = Some(("all".to_owned(), feedback.clone()));
                self.show_toast(feedback, ctx);
            }
            AppCommand::CompleteOnboarding { mode } => {
                self.state.config.appearance_mode = mode;
                self.state.config.onboarding_completed = true;
                self.state.onboarding_open = false;
                apply_window_chrome(self.hwnd_raw, mode, &self.state.config.glass);
                self.sync_runtime_prefs_to_gecko();
                self.save_config_now();
            }
            AppCommand::ResetBrowserFirstLaunch => {
                for old in &self.state.tabs {
                    let _ = self.engine.send(EngineCommand::DestroySession {
                        session_id: old.id.clone(),
                    });
                    self.engine.remove_session_reader(&old.id);
                }
                self.frames.clear();
                self.session_sizes.clear();
                self.image_cache.clear_all(ctx);
                for (_, img) in self.tab_favicons.drain() {
                    ctx.remove_image(img);
                }
                for (_, img) in self.host_favicons.drain() {
                    ctx.remove_image(img);
                }
                self.state.page_context_menu = None;
                let _ = self.db.reset_all_for_first_run();
                let fresh_cfg = AppConfig::default();
                let sid = format!("tab-{}", Uuid::new_v4());
                let home = fresh_cfg.browser.homepage.clone();
                let fresh_tab = Tab::new(sid.clone(), home.clone(), false);
                self.state.config = fresh_cfg;
                self.state.sidebar =
                    crate::sidebar::SidebarState::from_config(&self.state.config.sidebar);
                self.state.tabs = vec![fresh_tab];
                self.state.active_tab_index = 0;
                self.state.tab_groups.clear();
                self.state.closed_tabs.clear();
                self.state.bookmarks.clear();
                self.state.history.clear();
                self.state.top_visited.clear();
                self.state.downloads.clear();
                self.state.download_key_map.clear();
                self.state.unseen_downloads = 0;
                self.state.settings_anchor = None;
                self.state.web_panels.clear();
                self.state.blocked_ads_count = 0;
                self.state.recent_blocked_hosts.clear();
                self.state.search_index_active = true;
                self.state.onboarding_open = true;
                self.url_input = home.clone();
                self.homepage_input = home.clone();

                let _ = self.engine.send(EngineCommand::ClearBrowsingData {
                    history: true,
                    cookies: true,
                    passwords: true,
                    cache: true,
                });
                let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                self.send_create_tab_session(sid.clone(), w, h, false, 0, Some(home));
                let _ = self.engine.send(EngineCommand::SetActive {
                    session_id: sid,
                    active: true,
                });
                self.sync_runtime_prefs_to_gecko();
                self.sync_adblock_rules_to_gecko();
                self.sync_containers_to_gecko();
                apply_window_chrome(
                    self.hwnd_raw,
                    self.state.config.appearance_mode,
                    &self.state.config.glass,
                );
                self.save_config_now();
            }
            AppCommand::RespondPermissionPrompt {
                request_id,
                allow,
                remember,
            } => {
                if let Some(pos) = self
                    .state
                    .pending_prompts
                    .iter()
                    .position(|p| p.request_id == request_id)
                {
                    let prompt = self.state.pending_prompts.remove(pos);
                    if remember {
                        let dec = if allow {
                            PermissionDecision::Allow
                        } else {
                            PermissionDecision::Deny
                        };
                        if prompt.permission == "camera-mic" {
                            let _ = self.db.set_permission(&prompt.origin, "camera", dec);
                            let _ = self.db.set_permission(&prompt.origin, "microphone", dec);
                        } else {
                            let _ = self
                                .db
                                .set_permission(&prompt.origin, &prompt.permission, dec);
                        }
                        if let Ok(perms) = self.db.list_permissions() {
                            self.state.permissions = perms;
                        }
                    }
                }
                let _ = self.engine.send(EngineCommand::RespondPermissionPrompt {
                    request_id,
                    allow,
                    remember,
                });
            }
            AppCommand::SetSitePermission {
                origin,
                permission,
                decision,
            } => {
                let _ = self.db.set_permission(&origin, &permission, decision);
                if let Ok(perms) = self.db.list_permissions() {
                    self.state.permissions = perms;
                }
                let dec_str = match decision {
                    PermissionDecision::Allow => "allow",
                    PermissionDecision::Deny => "deny",
                    PermissionDecision::Prompt => "prompt",
                };
                let _ = self.engine.send(EngineCommand::SetSitePermission {
                    origin,
                    permission,
                    decision: dec_str.to_owned(),
                });
            }
            AppCommand::ClearSiteDataActive { origin } => {
                self.state.pending_prompts.retain(|p| p.origin != origin);
                self.state.permissions.retain(|p| p.origin != origin);
                let _ = self.db.delete_site_permissions(&origin);
                let _ = self.engine.send(EngineCommand::ClearSiteData {
                    origin: origin.clone(),
                });
                let msg = format!("Clearing cookies & site data for {origin}…");
                self.state.site_data_feedback = Some((origin, msg.clone()));
                self.show_toast(msg, ctx);
            }
            AppCommand::CopyActiveUrl => {
                if let Some(url) = self.state.active_url() {
                    ctx.copy_text(url.to_owned());
                }
            }
            AppCommand::CopyTextToClipboard { text, notice } => {
                if !text.is_empty() {
                    ctx.copy_text(text);
                    if !notice.is_empty() {
                        self.show_toast(notice, ctx);
                    }
                }
            }
            AppCommand::GeckoClipboardAction { session_id, action } => {
                if action == "paste" {
                    let _ = self.engine.send(EngineCommand::PasteText {
                        session_id,
                        text: String::new(),
                    });
                } else {
                    let _ = self
                        .engine
                        .send(EngineCommand::ClipboardAction { session_id, action });
                }
            }
            AppCommand::ReloadTabById { tab_id } => {
                if let Some(idx) = self.state.tabs.iter().position(|t| t.id == tab_id) {
                    let was_crashed = self.state.tabs[idx].load_state == TabLoadState::Crashed;
                    let url = self.state.tabs[idx].url.clone();
                    let private_mode = self.state.tabs[idx].private_mode;
                    let container_id = self.state.tabs[idx].container_id;
                    self.state.tabs[idx].last_error = None;
                    self.state.tabs[idx].load_state = TabLoadState::Loading;
                    self.last_error = None;
                    if was_crashed {
                        let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
                        let _ = self.engine.send(EngineCommand::DestroySession {
                            session_id: tab_id.clone(),
                        });
                        self.send_create_tab_session(
                            tab_id.clone(),
                            w,
                            h,
                            private_mode,
                            if private_mode { 1 } else { container_id },
                            Some(url),
                        );
                        self.activate_gecko_session(None, &tab_id, ctx.pixels_per_point);
                    } else {
                        let _ = self.engine.send(EngineCommand::Reload {
                            session_id: tab_id,
                            bypass_cache: false,
                        });
                    }
                }
            }
            AppCommand::CheckForUpdates => {
                if !self.state.updater.checking {
                    let channel = self.state.config.updater.channel;
                    self.state.updater.checking = true;
                    self.state.updater.status_message = Some(format!(
                        "Checking GitHub {} branch & releases…",
                        channel.display_label()
                    ));
                    let tx = self.updater_tx.clone();
                    let waker_arc = Arc::clone(&self.ui_waker);
                    let last_sha = self
                        .state
                        .config
                        .updater
                        .last_known_shas
                        .get(channel.branch_name())
                        .cloned()
                        .or_else(|| {
                            (channel == crate::config::UpdateChannel::Main)
                                .then(|| self.state.config.updater.last_known_main_sha.clone())
                                .flatten()
                        });
                    let _ = std::thread::Builder::new()
                        .name("aether-updater".to_owned())
                        .spawn(move || {
                            let res =
                                crate::updater::check_github_updates(channel, last_sha.as_deref());
                            let _ = tx.send(UpdaterBgMsg::CheckFinished(Box::new(res)));
                            if let Ok(guard) = waker_arc.lock()
                                && let Some(ref w) = *guard
                            {
                                w.wake();
                            }
                        });
                }
            }
            AppCommand::DownloadAndInstallUpdate => {
                if let Some(existing) = self
                    .state
                    .updater
                    .downloaded_installer
                    .clone()
                    .filter(|p| p.is_file())
                {
                    let _ = self.launch_and_apply_installer(&existing, ctx);
                } else if !self.state.updater.downloading
                    && let Some(rel) = self
                        .state
                        .updater
                        .result
                        .as_ref()
                        .and_then(|r| r.latest_release.as_ref())
                    && let Some(dl_url) = rel.windows_installer_url.clone()
                {
                    let file_name = rel
                        .windows_installer_name
                        .clone()
                        .unwrap_or_else(|| "AetherBrowserSetup-update.exe".to_owned());
                    self.state.updater.downloading = true;
                    self.state.updater.download_progress = Some((0, None));
                    self.state.updater.status_message = Some(format!("Downloading {file_name}…"));
                    let tx = self.updater_tx.clone();
                    let waker_arc = Arc::clone(&self.ui_waker);
                    let _ = std::thread::Builder::new()
                        .name("aether-update-dl".to_owned())
                        .spawn(move || {
                            let res = crate::updater::download_update_installer_with_progress(
                                &dl_url,
                                &file_name,
                                |received, total| {
                                    let _ =
                                        tx.send(UpdaterBgMsg::DownloadProgress { received, total });
                                    if let Ok(guard) = waker_arc.lock()
                                        && let Some(ref w) = *guard
                                    {
                                        w.wake();
                                    }
                                },
                            );
                            let _ = tx.send(UpdaterBgMsg::DownloadFinished(res));
                            if let Ok(guard) = waker_arc.lock()
                                && let Some(ref w) = *guard
                            {
                                w.wake();
                            }
                        });
                }
            }
            AppCommand::InstallUpdateFromFile => {
                if !self.state.updater.downloading {
                    let initial_dir = Some(self.state.config.downloads.default_dir.as_path())
                        .filter(|p| p.is_dir());
                    if let Some(path) = crate::platform::pick_update_installer_file(initial_dir) {
                        self.state.updater.downloaded_installer = Some(path.clone());
                        let _ = self.launch_and_apply_installer(&path, ctx);
                    }
                }
            }
            AppCommand::SetAutoCheckUpdates(enabled) => {
                self.state.config.updater.auto_check_on_startup = enabled;
                self.save_config_now();
            }
            AppCommand::SetUpdateChannel(channel) => {
                if self.state.config.updater.channel != channel {
                    self.state.config.updater.channel = channel;
                    self.state.updater.result = None;
                    self.state.updater.downloaded_installer = None;
                    self.save_config_now();
                    self.handle_command(AppCommand::CheckForUpdates, ctx);
                }
            }
        }
        ctx.request_repaint();
    }

    fn suspend_tab_at(&mut self, idx: usize, ctx: &mut Context) {
        if let Some(tab) = self.state.tabs.get_mut(idx) {
            tab.suspended = true;
            tab.load_state = TabLoadState::Suspended;
            let _ = self.engine.send(EngineCommand::DestroySession {
                session_id: tab.id.clone(),
            });
            self.engine.remove_session_reader(&tab.id);
            self.frames.remove(&tab.id);
            self.session_sizes.remove(&tab.id);
            self.image_cache.remove_session(ctx, &tab.id);
        }
    }

    fn check_auto_sleep_tabs(&mut self, ctx: &mut Context) {
        if self.last_sleep_check.elapsed() < Duration::from_secs(10) {
            return;
        }
        self.last_sleep_check = Instant::now();
        let mins = self.state.config.browser.tab_sleep_minutes;
        if mins == 0 {
            return;
        }
        let cutoff_secs = u64::from(mins) * 60;
        let mut to_sleep = Vec::new();
        for (idx, tab) in self.state.tabs.iter().enumerate() {
            if idx != self.state.active_tab_index
                && !tab.pinned
                && !tab.suspended
                && parse_internal_page(&tab.url).is_none()
                && tab.last_active_at.elapsed() >= Duration::from_secs(cutoff_secs)
            {
                to_sleep.push(idx);
            }
        }
        for idx in to_sleep {
            self.suspend_tab_at(idx, ctx);
        }
    }

    fn process_shortcuts(&mut self, ctx: &mut Context) {
        let mut cmds = Vec::new();
        if self.center_launcher_open && ctx.input.take_key(Key::Escape) {
            self.center_launcher_open = false;
            self.focus_viewport_next_frame = true;
            ctx.request_repaint();
            return;
        }
        if self.state.active_extension_popup.is_some() && ctx.input.take_key(Key::Escape) {
            self.close_extension_popup(ctx);
            ctx.request_repaint();
            return;
        }
        if ctx
            .input
            .take_shortcut(Key::Char('p'), |m| m.command && m.shift && !m.alt)
        {
            cmds.push(AppCommand::NewTab {
                url: None,
                private_mode: true,
            });
        }
        if ctx
            .input
            .take_shortcut(Key::Char('t'), |m| m.command && m.shift && !m.alt)
        {
            cmds.push(AppCommand::RestoreLastClosedTab);
        }
        if ctx
            .input
            .take_shortcut(Key::Char('t'), |m| m.command && !m.shift && !m.alt)
        {
            cmds.push(AppCommand::OpenCenteredLauncher);
        }
        if ctx
            .input
            .take_shortcut(Key::Char('w'), |m| m.command && !m.alt)
            && let Some(tab_id) = self.state.active_tab().map(|t| t.id.clone())
        {
            cmds.push(AppCommand::CloseTab { tab_id });
        }
        if ctx
            .input
            .take_shortcut(Key::Char('d'), |m| m.command && m.shift && !m.alt)
            && let Some(tab_id) = self.state.active_tab().map(|t| t.id.clone())
        {
            cmds.push(AppCommand::DuplicateTab { tab_id });
        }
        if ctx
            .input
            .take_shortcut(Key::Char('d'), |m| m.command && !m.shift && !m.alt)
        {
            cmds.push(AppCommand::ToggleBookmarkActive);
        }
        if ctx
            .input
            .take_shortcut(Key::Char('j'), |m| m.command && !m.shift && !m.alt)
        {
            cmds.push(AppCommand::OpenSidebarAtSection(SidebarSection::Downloads));
        }
        if ctx
            .input
            .take_shortcut(Key::Char('h'), |m| m.command && !m.shift && !m.alt)
        {
            cmds.push(AppCommand::OpenSidebarAtSection(SidebarSection::History));
        }
        if ctx
            .input
            .take_shortcut(Key::Char('o'), |m| m.command && m.shift && !m.alt)
        {
            cmds.push(AppCommand::OpenSidebarAtSection(SidebarSection::Bookmarks));
        }
        if ctx
            .input
            .take_shortcut(Key::Char('s'), |m| m.command && m.shift && m.alt)
        {
            cmds.push(AppCommand::SavePageAs);
        }
        if ctx
            .input
            .take_shortcut(Key::Char('l'), |m| m.command && !m.alt)
        {
            let show_top = self.state.sidebar.show_top_bar;
            let sidebar_expanded = self.state.sidebar.sidebar_enabled
                && (self.state.sidebar.visible || self.state.sidebar.hover_open);
            if show_top || sidebar_expanded {
                self.focus_url_next_frame = true;
                ctx.request_repaint();
            } else {
                cmds.push(AppCommand::OpenCenteredLauncher);
            }
        }
        if ctx
            .input
            .take_shortcut(Key::Char('b'), |m| m.command && !m.alt)
            || ctx
                .input
                .take_shortcut(Key::Char('s'), |m| m.command && !m.alt && !m.shift)
        {
            cmds.push(AppCommand::ToggleSidebar);
        }
        if ctx
            .input
            .take_shortcut(Key::Char('r'), |m| m.command && !m.alt)
            || ctx.input.take_key(Key::F5)
        {
            cmds.push(AppCommand::Reload {
                bypass_cache: false,
            });
        }
        if ctx
            .input
            .take_shortcut(Key::Char(','), |m| m.command && !m.alt)
        {
            cmds.push(AppCommand::OpenSettingsPage { flags: false });
        }
        if ctx
            .input
            .take_shortcut(Key::Char('q'), |m| m.command && !m.shift && !m.alt)
        {
            self.shutdown();
            ctx.close_window();
            return;
        }
        if ctx.input.take_shortcut(Key::Left, |m| m.alt && !m.command) || ctx.input.take_nav_back()
        {
            cmds.push(AppCommand::GoBack);
        }
        if ctx.input.take_shortcut(Key::Right, |m| m.alt && !m.command)
            || ctx.input.take_nav_forward()
        {
            cmds.push(AppCommand::GoForward);
        }

        if !cmds.is_empty() {
            self.handle_commands(cmds, ctx);
        }
    }

    fn update_titlebar_hover(&mut self, ctx: &mut Context) {
        if self.state.onboarding_open {
            self.titlebar_open = false;
            return;
        }
        let ptr = ctx.input.pointer;
        if !self.titlebar_open {
            if ptr.is_some_and(|p| p.y <= 9.0) {
                self.titlebar_open = true;
                self.titlebar_leave_since = None;
                ctx.request_repaint();
            }
            return;
        }
        if ptr.is_some_and(|p| p.y <= 48.0) {
            self.titlebar_leave_since = None;
        } else {
            match self.titlebar_leave_since {
                None => {
                    self.titlebar_leave_since = Some(Instant::now());
                    ctx.request_repaint_after(Duration::from_millis(220));
                }
                Some(since) => {
                    if since.elapsed() >= Duration::from_millis(210) {
                        self.titlebar_open = false;
                        self.titlebar_leave_since = None;
                        ctx.request_repaint();
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(40));
                    }
                }
            }
        }
    }

    fn update_compact_hover(&mut self, ctx: &mut Context, body_top: f32) {
        if !self.state.sidebar.sidebar_enabled
            || self.state.sidebar.visible
            || self.state.onboarding_open
            || !self
                .state
                .config
                .is_flag_enabled("ui.sidebar.compact_auto_hover")
        {
            self.hover_leave_since = None;
            return;
        }

        let ptr = ctx.input.pointer;
        if !self.state.sidebar.hover_open {
            self.hover_leave_since = None;
            let suppress_ok = self
                .hover_suppress_until
                .is_none_or(|until| Instant::now() >= until);
            if suppress_ok && ptr.is_some_and(|p| p.x <= 14.0 && p.y >= body_top.max(24.0)) {
                self.state.sidebar.hover_open = true;
                ctx.request_repaint();
            }
            return;
        }

        let keep_open = self.sidebar_resizing
            || self.sidebar_popup_open
            || self.nav_popup_open
            || ptr
                .is_some_and(|p| p.x <= 12.0 + self.state.sidebar.width + 24.0 && p.y >= body_top);
        if keep_open {
            self.hover_leave_since = None;
        } else {
            match self.hover_leave_since {
                None => {
                    self.hover_leave_since = Some(Instant::now());
                    ctx.request_repaint_after(Duration::from_millis(160));
                }
                Some(since) => {
                    if since.elapsed() >= Duration::from_millis(150) {
                        self.state.sidebar.hover_open = false;
                        // Default user back to Tabs on next hover reveal after closing History/Bookmarks/etc.
                        self.state.sidebar.active_section = SidebarSection::Tabs;
                        self.hover_leave_since = None;
                        ctx.request_repaint();
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(40));
                    }
                }
            }
        }
    }

    fn render_centered_launcher(&mut self, ctx: &mut Context) -> Option<Rect> {
        let anim_id = Id::new("aether-launcher-anim");
        let tuning = if self.center_launcher_open {
            Tuning::new(0.12, 0.96)
        } else {
            Tuning::new(0.08, 1.0)
        };
        let t = ctx
            .animate_bool(anim_id, self.center_launcher_open, tuning)
            .clamp(0.0, 1.0);
        if !self.center_launcher_open && t <= 0.02 {
            return None;
        }

        let interactive = self.center_launcher_open;
        let screen = ctx.screen;
        if interactive {
            let scrim_layer = ctx.layer(Id::new("aether-launcher-scrim"), Order::Window);
            let scrim_col = if ctx.theme.dark {
                Color::rgba(0.02, 0.03, 0.05, 0.34)
            } else {
                Color::rgba(0.88, 0.90, 0.94, 0.32)
            };
            ctx.painter(scrim_layer, screen)
                .fill(screen, 0.0, scrim_col);
            let scrim_resp = ctx.interact(
                Id::new("aether-launcher-scrim-hit"),
                screen,
                screen,
                scrim_layer,
                Sense::Click,
            );
            let box_w_preview = 620.0f32.min(screen.width() - 40.0).max(280.0);
            let approx_rect = Rect::from_center_size(screen.center(), vec2(box_w_preview, 440.0));
            if scrim_resp.clicked && !ctx.input.pointer.is_some_and(|p| approx_rect.contains(p)) {
                self.center_launcher_open = false;
                self.focus_viewport_next_frame = true;
                ctx.request_repaint();
            }
        }

        let suggestions = if self.state.config.browser.search_autocomplete_enabled {
            build_omnibox_suggestions_with_aliases(
                &self.launcher_input,
                &self.state.config.browser,
                &self.state.config.search_aliases,
                &self.state.bookmarks,
                &self.state.history,
                self.state.search_index_active,
            )
        } else {
            Vec::new()
        };

        if self.launcher_input != self.launcher_prev_query {
            self.launcher_prev_query = self.launcher_input.clone();
            self.launcher_selected_idx = 0;
        }
        let max_rows = suggestions.len().min(6);
        if interactive && max_rows > 0 {
            if ctx.input.take_key(Key::Down) {
                self.launcher_selected_idx = (self.launcher_selected_idx + 1).min(max_rows - 1);
            }
            if ctx.input.take_key(Key::Up) {
                self.launcher_selected_idx = self.launcher_selected_idx.saturating_sub(1);
            }
            self.launcher_selected_idx = self.launcher_selected_idx.min(max_rows - 1);
        } else {
            self.launcher_selected_idx = 0;
        }

        let box_w = 620.0f32.min(screen.width() - 40.0).max(280.0);
        let extra_h = if suggestions.is_empty() {
            0.0
        } else {
            14.0 + (suggestions.len().min(6) as f32 * 38.0)
        };
        let full_h = 164.0 + extra_h;
        let top_y = (screen.center().y - full_h * 0.5).max(28.0) - 16.0 * (1.0 - t);
        let box_rect = Rect::from_min_size(
            vec2(screen.center().x - box_w * 0.5, top_y),
            vec2(box_w, full_h),
        );

        let mut pending = Vec::new();
        let mut close_now = false;
        let homepage = self.state.config.browser.homepage.clone();
        let browser_cfg = self.state.config.browser.clone();
        let custom_aliases = self.state.config.search_aliases.clone();
        let input_ref = &mut self.launcher_input;
        let just_opened = &mut self.center_launcher_just_opened;
        let selected_idx = &mut self.launcher_selected_idx;

        Panel::new("aether-centered-launcher-panel", box_rect)
            .corner(Corner::Radius(20.0))
            .padding(16.0)
            .presence(t)
            .order(Order::Popup)
            .show(ctx, |ui| {
                ui.opacity = t;
                ui.clip = box_rect;
                ui.spacing = 10.0;
                ui.horizontal(|ui| {
                    ui.spacing = 10.0;
                    let badge = ui.allocate(Vec2::splat(30.0));
                    {
                        let accent = ui.ctx.theme.accent;
                        let is_dark = ui.surface.darkness() > 0.5;
                        let mut p = ui.painter();
                        p.fill(badge, Corner::Radius(8.0), accent.alpha(0.20));
                        p.stroke(badge, Corner::Radius(8.0), 1.0, Color::white(0.26));
                        p.icon(
                            badge.center(),
                            16.0,
                            Icon::Command,
                            if is_dark {
                                accent.ensure_contrast_on(true)
                            } else {
                                accent.ensure_contrast_on(false)
                            },
                        );
                    }
                    ui.scope(|ui| {
                        ui.spacing = 1.0;
                        ui.strong("Search web, or use Omnisearch");
                        ui.caption(
                            "Ctrl+T • Type URLs, 'you', w/Quantum, r/rust, y/WebGPU • Use Up/Down arrows",
                        );
                    });
                    ui.spacer();
                    if ui
                        .add(Button::icon_only(Icon::Close).small().static_press())
                        .clicked
                    {
                        close_now = true;
                    }
                });

                let resp = ui.add(
                    TextEdit::new(input_ref)
                        .search()
                        .hint("Search web, or type w/ y/ r/ Omnisearch…")
                        .width(ui.available_width()),
                );
                if interactive && *just_opened {
                    focus_and_select_all(ui.ctx, resp.id, input_ref.len());
                    *just_opened = false;
                }
                if interactive
                    && let Some(comp) = suggestions
                        .get(*selected_idx)
                        .and_then(|s| s.inline_completion.as_ref())
                        .or_else(|| {
                            suggestions
                                .iter()
                                .find_map(|s| s.inline_completion.as_ref())
                        })
                    && ui.ctx.input.take_key(Key::Tab)
                {
                    *input_ref = comp.clone();
                    *selected_idx = 0;
                    focus_and_select_all(ui.ctx, resp.id, input_ref.len());
                }
                if interactive && ui.ctx.input.take_key(Key::Enter) {
                    if let Some(chosen) = suggestions.get(*selected_idx) {
                        if let Some(comp) = &chosen.inline_completion
                            && (chosen.target_input.ends_with('/') || chosen.target_input.ends_with(' '))
                            && chosen.kind == crate::browser::navigation::SuggestionKind::Alias
                        {
                            *input_ref = comp.clone();
                            focus_and_select_all(ui.ctx, resp.id, input_ref.len());
                        } else {
                            let target = prepare_navigation_url_with_aliases(
                                &chosen.target_input,
                                &browser_cfg,
                                &custom_aliases,
                            );
                            pending.push(AppCommand::NewTab {
                                url: Some(target),
                                private_mode: false,
                            });
                            close_now = true;
                        }
                    } else {
                        let trimmed = input_ref.trim();
                        let target = if trimmed.is_empty() {
                            homepage.clone()
                        } else {
                            prepare_navigation_url_with_aliases(trimmed, &browser_cfg, &custom_aliases)
                        };
                        pending.push(AppCommand::NewTab {
                            url: Some(target),
                            private_mode: false,
                        });
                        close_now = true;
                    }
                }

                ui.grid(4, 8.0, |ui, col| match col {
                    0 => {
                        if ui
                            .add(
                                Button::new("Home Tab")
                                    .icon(Icon::Home)
                                    .small()
                                    .static_press()
                                    .width(ui.available_width()),
                            )
                            .clicked
                            && interactive
                        {
                            pending.push(AppCommand::NewTab {
                                url: Some(homepage.clone()),
                                private_mode: false,
                            });
                            close_now = true;
                        }
                    }
                    1 => {
                        if ui
                            .add(
                                Button::new("Private Tab")
                                    .icon(Icon::Incognito)
                                    .small()
                                    .static_press()
                                    .width(ui.available_width()),
                            )
                            .clicked
                            && interactive
                        {
                            pending.push(AppCommand::NewTab {
                                url: None,
                                private_mode: true,
                            });
                            close_now = true;
                        }
                    }
                    2 => {
                        if ui
                            .add(
                                Button::new("Settings")
                                    .icon(Icon::Gear)
                                    .small()
                                    .static_press()
                                    .width(ui.available_width()),
                            )
                            .clicked
                            && interactive
                        {
                            pending.push(AppCommand::OpenSettingsPage { flags: false });
                            close_now = true;
                        }
                    }
                    _ => {
                        if ui
                            .add(
                                Button::new("about:config")
                                    .icon(Icon::Sliders)
                                    .small()
                                    .static_press()
                                    .width(ui.available_width()),
                            )
                            .clicked
                            && interactive
                        {
                            pending.push(AppCommand::OpenSettingsPage { flags: true });
                            close_now = true;
                        }
                    }
                });

                if !suggestions.is_empty() {
                    ui.separator();
                    for (i, sug) in suggestions.iter().take(6).enumerate() {
                        let w = ui.available_width();
                        let pill_r = ui.allocate(vec2(w, 32.0));
                        let row_resp = ui.interact(
                            Id::new(("ctrl-t-pill", i)),
                            pill_r,
                            if interactive {
                                Sense::Click
                            } else {
                                Sense::Hover
                            },
                        );
                        if row_resp.hovered && interactive {
                            ui.ctx.cursor = Cursor::Pointer;
                        }
                        let is_selected = i == *selected_idx;
                        let is_hot = (row_resp.hovered || is_selected) && interactive;
                        let link_text = if sug.subtitle.is_empty() || sug.subtitle == sug.title {
                            sug.title.clone()
                        } else {
                            format!("{} — {}", sug.title, sug.subtitle)
                        };
                        let avail = (w - 36.0).max(40.0);
                        let lbl = ui.layout_text(
                            &link_text,
                            &TextStyle::new(12.0).weight(Weight::Medium).truncate(avail),
                        );
                        let accent = ui.ctx.theme.accent;
                        let dark = ui.surface.darkness() > 0.5;
                        let fill = if is_selected && interactive {
                            accent.alpha(if dark { 0.24 } else { 0.16 })
                        } else if is_hot {
                            ui.surface.strong_fill_color()
                        } else {
                            ui.surface.fill_color()
                        };
                        let border = if is_hot {
                            if dark {
                                Color::white(0.42)
                            } else {
                                Color::gray(0.50)
                            }
                        } else {
                            Color::white(0.14)
                        };
                        let icon = suggestion_icon(sug.kind);
                        let icon_col = accent.ensure_contrast_on(dark);
                        let txt_col = ui.surface.text_color();
                        {
                            let mut p = ui.painter();
                            p.fill(pill_r, Corner::Radius(10.0), fill);
                            p.stroke(pill_r, Corner::Radius(10.0), 1.0, border);
                            p.icon(
                                vec2(pill_r.min.x + 15.0, pill_r.center().y),
                                13.5,
                                icon,
                                icon_col,
                            );
                            p.text(
                                vec2(pill_r.min.x + 30.0, pill_r.center().y - lbl.size.y * 0.5),
                                &lbl,
                                txt_col,
                            );
                        }
                        if row_resp.clicked && interactive {
                            if let Some(comp) = &sug.inline_completion
                                && comp.ends_with(' ')
                            {
                                *input_ref = comp.clone();
                            } else {
                                pending.push(AppCommand::NewTab {
                                    url: Some(sug.target_input.clone()),
                                    private_mode: false,
                                });
                                close_now = true;
                            }
                        }
                    }
                }
            });

        if close_now && self.center_launcher_open {
            self.center_launcher_open = false;
            self.focus_viewport_next_frame = true;
        }
        if !pending.is_empty() {
            self.handle_commands(pending, ctx);
        }
        Some(screen)
    }

    fn rebuild_adblock_and_sync(&mut self) {
        self.adblock = AdblockEngine::from_bundled_and_custom(
            &self.state.config.privacy.custom_adblock_rules,
            &[],
        );
        self.sync_adblock_rules_to_gecko();
    }

    fn sync_adblock_rules_to_gecko(&self) {
        let compiled = self.adblock.export_for_gecko();
        let _ = self.engine.send(EngineCommand::SetAdblockRules {
            enabled: self.state.config.privacy.adblock_enabled,
            block_domains: compiled.block_domains,
            allow_domains: compiled.allow_domains,
            url_substrings: compiled.url_substrings,
        });
    }

    fn sync_containers_to_gecko(&self) {
        let specs: Vec<GeckoContainerSpec> = self
            .state
            .config
            .containers
            .iter()
            .filter(|c| c.id >= 2)
            .map(|c| GeckoContainerSpec {
                id: c.id,
                name: c.name.clone(),
                color: c.color_hex.clone(),
                icon: "circle".to_owned(),
            })
            .collect();
        let _ = self
            .engine
            .send(EngineCommand::SyncContainers { containers: specs });
    }

    fn sync_runtime_prefs_to_gecko(&self) {
        let cookie_behavior = match self.state.config.privacy.cookie_policy {
            crate::config::CookiePolicy::AllowAll => 0,
            crate::config::CookiePolicy::BlockThirdParty => 5,
            crate::config::CookiePolicy::BlockAll => 2,
        };
        let dark_theme = is_dark_appearance(self.state.config.appearance_mode);
        let _ = self.engine.send(EngineCommand::ApplyPrefs {
            cookie_behavior,
            https_only: self.state.config.privacy.https_only,
            do_not_track: self.state.config.privacy.do_not_track,
            download_dir: self
                .state
                .config
                .downloads
                .default_dir
                .to_string_lossy()
                .into_owned(),
            use_download_dir: self.state.config.downloads.behavior
                == DownloadBehavior::SaveToDefault,
            dark_theme,
            int_prefs: self.state.config.gecko_int_prefs(dark_theme),
            bool_prefs: self.state.config.gecko_bool_prefs(),
        });
    }

    fn activate_gecko_session(&self, prev_sid: Option<&str>, next_sid: &str, scale_factor: f32) {
        if let Some(prev) = prev_sid
            && prev != next_sid
        {
            let _ = self.engine.send(EngineCommand::SetActive {
                session_id: prev.to_owned(),
                active: false,
            });
        }
        let _ = self.engine.send(EngineCommand::SetActive {
            session_id: next_sid.to_owned(),
            active: true,
        });
        if let Some((w, h)) = self.last_sent_size {
            let _ = self.engine.send(EngineCommand::Resize {
                session_id: next_sid.to_owned(),
                width: w,
                height: h,
                scale_factor,
            });
        }
    }

    fn sync_url_to_active_tab(&mut self) {
        if let Some(url) = self.state.active_url().map(str::to_owned) {
            self.url_input = url;
        }
    }

    fn save_config_now(&self) {
        let _ = persist_session_and_config(&self.db, &self.state);
    }

    fn restore_closed_snapshot(&mut self, snap: crate::browser::ClosedTabSnapshot) {
        let sid = format!("tab-{}", Uuid::new_v4());
        let mut restored = Tab::new(sid.clone(), snap.url.clone(), snap.private_mode);
        restored.title = if snap.url == "about:blank" && snap.title.is_empty() {
            "Blank Tab".to_owned()
        } else {
            snap.title
        };
        restored.pinned = snap.pinned;
        restored.group_id = snap
            .group_id
            .filter(|gid| self.state.tab_groups.iter().any(|g| g.id == gid.as_str()));
        restored.workspace_id = if self
            .state
            .config
            .workspaces
            .iter()
            .any(|w| w.id == snap.workspace_id)
        {
            snap.workspace_id
        } else {
            self.state.config.active_workspace_id.clone()
        };
        restored.container_id = snap.container_id;
        let cid = if snap.private_mode {
            1
        } else {
            snap.container_id
        };
        let idx = snap.original_index.min(self.state.tabs.len());
        self.state.tabs.insert(idx, restored);
        self.state.active_tab_index = idx;
        if let Some(ws) = self.state.tabs.get(idx).map(|t| t.workspace_id.clone()) {
            self.state.config.active_workspace_id = ws;
        }
        let (w, h) = self.last_sent_size.unwrap_or((1024, 720));
        let gecko_initial = if parse_internal_page(&snap.url).is_some() {
            Some("about:blank".to_owned())
        } else {
            Some(snap.url)
        };
        self.send_create_tab_session(sid.clone(), w, h, snap.private_mode, cid, gecko_initial);
        let _ = self.engine.send(EngineCommand::SetActive {
            session_id: sid,
            active: true,
        });
        self.sync_url_to_active_tab();
    }

    fn schedule_config_save(&mut self, ctx: &Context) {
        if ctx.input.down {
            self.pending_config_save = true;
        } else {
            self.pending_config_save = false;
            self.save_config_now();
        }
    }

    fn open_or_focus_internal_page(&mut self, target: String, ctx: &mut Context) {
        self.state.sidebar.active_web_panel_id = None;
        if let Some(existing_idx) = self.state.tabs.iter().position(|t| {
            matches!(
                parse_internal_page(&t.url),
                Some(InternalPage::Settings | InternalPage::Flags | InternalPage::Extensions)
            )
        }) {
            let prev_sid = self.state.active_session_id().map(str::to_owned);
            self.state.active_tab_index = existing_idx;
            let sid = self.state.tabs[existing_idx].id.clone();
            if let Some(tab) = self.state.tabs.get_mut(existing_idx) {
                if let Some(page) = parse_internal_page(&target) {
                    tab.title = internal_page_title(page).to_owned();
                }
                tab.url = target;
                tab.is_secure = true;
                tab.load_state = TabLoadState::Idle;
            }
            self.activate_gecko_session(prev_sid.as_deref(), &sid, ctx.pixels_per_point);
            self.sync_url_to_active_tab();
        } else {
            self.handle_command(
                AppCommand::NewTab {
                    url: Some(target),
                    private_mode: false,
                },
                ctx,
            );
        }
    }

    fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.pump_stop.store(true, Ordering::Release);
        let _ = persist_session_and_config(&self.db, &self.state);
        self.engine.shutdown();
    }
}

impl App for AetherBrowserApp {
    fn setup(&mut self, ctx: &mut Context) {
        if !self.state.config.hardware_tuned {
            let hw = crate::platform::detect_hardware_profile(&ctx.gpu_name, ctx.gpu_is_low_end);
            self.state.config.hardware_tuned = true;
            if hw.is_old_hardware {
                tracing::info!(
                    gpu = %hw.gpu_name,
                    threads = hw.cpu_threads,
                    ram_mb = hw.total_ram_mb,
                    "Old/low-spec hardware detected — disabling heavy Glass blur & animation effects by default"
                );
                self.state.config.glass.animations_enabled = false;
                self.state.config.glass.low_end_mode = true;
                self.state.config.glass.gpu_quality = GpuQualityMode::Low;
                self.state.config.glass.blur_strength = 0.0;
                self.state.config.glass.reflection_intensity = 0.0;
                self.state.config.glass.reduced_transparency = true;
                if self.state.config.appearance_mode.uses_blurred_wallpaper() {
                    self.state.config.appearance_mode = AppearanceMode::Default;
                }
            }
            self.save_config_now();
        }
        ctx.quality = to_glass_quality(self.state.config.glass.effective_gpu_quality());
        self.restore_saved_favicons(ctx);
        let waker = ctx.waker();
        if let Ok(mut guard) = self.ui_waker.lock() {
            *guard = waker.clone();
        }
        if self.state.config.onboarding_completed && self.state.config.updater.auto_check_on_startup
        {
            self.handle_command(AppCommand::CheckForUpdates, ctx);
        }
        if let Some(mut raw_rx) = self.raw_event_rx.take() {
            let tx = self.ui_event_tx.clone();
            let stop = Arc::clone(&self.pump_stop);
            let w_ev = waker.clone();
            let _ = std::thread::Builder::new()
                .name("gecko-event-bridge".to_owned())
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let Some(ev) = raw_rx.blocking_recv() else {
                            break;
                        };
                        if tx.send(ev).is_err() {
                            break;
                        }
                        if let Some(ref w) = w_ev {
                            w.wake();
                        }
                    }
                });
        }

        let readers = self.engine.readers_handle();
        let active_sid = Arc::clone(&self.active_sid_for_pump);
        let interval_ms = Arc::clone(&self.pump_interval_ms);
        let stop = Arc::clone(&self.pump_stop);
        let _ = std::thread::Builder::new()
            .name("gecko-shm-watcher".to_owned())
            .spawn(move || {
                let mut last_seq = 0u64;
                let mut last_sid: Option<String> = None;
                while !stop.load(Ordering::Acquire) {
                    let ms = u64::from(interval_ms.load(Ordering::Relaxed).clamp(2, 16));
                    std::thread::sleep(Duration::from_millis(ms));
                    let sid_opt = active_sid.lock().ok().and_then(|g| g.clone());
                    let Some(sid) = sid_opt else {
                        continue;
                    };
                    if last_sid.as_deref() != Some(&sid) {
                        last_sid = Some(sid.clone());
                        last_seq = 0;
                    }
                    let cur_seq = readers
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&sid).map(|r| r.current_seq()))
                        .unwrap_or(0);
                    if cur_seq != 0 && cur_seq != last_seq {
                        last_seq = cur_seq;
                        if let Some(ref w) = waker {
                            w.wake();
                        }
                    }
                }
            });
    }

    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        #[cfg(target_os = "windows")]
        {
            use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                self.hwnd_raw = Some(win32.hwnd.get());
                apply_window_chrome(
                    self.hwnd_raw,
                    self.state.config.appearance_mode,
                    &self.state.config.glass,
                );
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = window;
    }

    fn images_lost(&mut self, ctx: &mut Context) {
        self.backdrop.invalidate();
        invalidate_logo_cache(ctx);
        self.image_cache.clear_all(ctx);
        for (_, img) in self.tab_favicons.drain() {
            ctx.remove_image(img);
        }
        for (_, img) in self.host_favicons.drain() {
            ctx.remove_image(img);
        }
        self.restore_saved_favicons(ctx);
        ctx.request_repaint();
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        if (ctx.input.secondary_clicked || ctx.input.secondary_released)
            && let Some(ptr) = ctx.input.pointer
        {
            self.last_right_click_pos = Some(ptr);
        }
        let hz = ctx.monitor_hz();
        let target_ms = (1000.0 / hz).round().clamp(2.0, 16.0) as u32;
        self.pump_interval_ms.store(target_ms, Ordering::Relaxed);

        self.drain_engine_and_frames(ctx);
        self.check_auto_sleep_tabs(ctx);
        self.process_shortcuts(ctx);

        if self.pending_config_save && !ctx.input.down {
            self.pending_config_save = false;
            self.save_config_now();
        }

        let glass_active = self.state.config.appearance_mode.uses_blurred_wallpaper()
            && !self.state.config.glass.reduced_transparency
            && !self.state.config.glass.low_end_mode;
        let specular_refraction = self
            .state
            .config
            .is_flag_enabled("ui.liquid_glass.specular_refraction");
        sync_theme_to_glass(
            ctx,
            self.state.config.appearance_mode,
            &self.state.config.glass,
            specular_refraction,
        );
        self.backdrop.paint_background(
            ctx,
            self.state.config.appearance_mode,
            &self.state.config.glass,
        );

        let screen = ctx.screen.size();
        let pad = 12.0;
        let gap = 10.0;
        let top_h = 52.0;
        let top_tabs_h = 38.0;
        // Top Bar stays strictly independent — never hidden when Sidebar opens.
        let show_top_chrome = self.state.sidebar.show_top_bar;
        let show_top_tabs = self.state.sidebar.show_top_tabs || !self.state.sidebar.sidebar_enabled;
        let mut body_top = pad;
        if show_top_chrome {
            body_top += top_h + gap;
        }
        let top_tabs_y = body_top;
        if show_top_tabs {
            body_top += top_tabs_h + gap;
        }

        self.update_titlebar_hover(ctx);
        self.update_compact_hover(ctx, body_top);

        let sidebar_locked_open = self.state.sidebar.sidebar_enabled && self.state.sidebar.visible;
        let sidebar_target_open = self.state.sidebar.sidebar_enabled
            && (self.state.sidebar.visible || self.state.sidebar.hover_open);
        let reveal_t = ctx
            .animate_bool(
                Id::new("aether-sidebar-reveal"),
                sidebar_target_open,
                Tuning::new(0.24, 0.88),
            )
            .clamp(0.0, 1.0);
        let sidebar_shown =
            self.state.sidebar.sidebar_enabled && (reveal_t > 0.01 || sidebar_target_open);
        let sidebar_w = self.state.sidebar.width;
        let slide_x = pad - (sidebar_w + pad) * (1.0 - reveal_t);

        // Websites compact ONLY when the Sidebar is locked open permanently (`visible == true`).
        // Compact hover mode NEVER shrinks/reflows websites and floats cleanly over full width!
        let gecko_left = if sidebar_locked_open {
            pad + sidebar_w + gap
        } else {
            pad
        };
        let gecko_content_rect = Rect {
            min: vec2(gecko_left, body_top),
            max: vec2(
                (screen.x - pad).max(gecko_left + 120.0),
                (screen.y - pad).max(body_top + 120.0),
            ),
        };
        let settings_left = if sidebar_shown {
            pad + (sidebar_w + gap) * reveal_t
        } else {
            pad
        };
        let settings_rect = Rect {
            min: vec2(settings_left, body_top),
            max: vec2(
                (screen.x - pad).max(settings_left + 120.0),
                (screen.y - pad).max(body_top + 120.0),
            ),
        };

        let gecko_layout_w = gecko_content_rect.width().round().max(120.0) as u32;
        let gecko_layout_h = gecko_content_rect.height().round().max(120.0) as u32;

        let (
            can_back,
            can_fwd,
            is_loading,
            is_secure,
            load_state,
            tab_err,
            private_mode,
            active_cid,
        ) = if let Some(panel) = self.state.active_web_panel() {
            (
                panel.can_go_back,
                panel.can_go_forward,
                panel.is_loading,
                panel.is_secure,
                if panel.is_loading {
                    TabLoadState::Loading
                } else if panel.last_error.is_some() {
                    TabLoadState::Error
                } else {
                    TabLoadState::Idle
                },
                panel.last_error.clone(),
                false,
                0u32,
            )
        } else if let Some(tab) = self.state.active_tab() {
            (
                tab.can_go_back,
                tab.can_go_forward,
                tab.load_state == TabLoadState::Loading,
                tab.is_secure,
                tab.load_state,
                tab.last_error.clone(),
                tab.private_mode,
                tab.container_id,
            )
        } else {
            (
                false,
                false,
                false,
                false,
                TabLoadState::Idle,
                None,
                false,
                0u32,
            )
        };

        let active_container = self
            .state
            .config
            .containers
            .iter()
            .find(|c| c.id == active_cid && active_cid != 0);

        let internal_page = if self.state.sidebar.active_web_panel_id.is_some() {
            None
        } else {
            self.state.active_url().and_then(parse_internal_page)
        };

        let mut all_cmds = Vec::new();
        let mut blocked_rects = Vec::new();

        // Top Navigation Bar (independent, geometrically centered).
        if show_top_chrome {
            let nav_rect = Rect::from_min_size(
                vec2(pad, pad),
                vec2((screen.x - pad * 2.0).max(200.0), top_h),
            );
            let nav_res = render_nav_bar(
                ctx,
                NavBarProps {
                    rect: nav_rect,
                    state: &self.state,
                    sidebar_enabled: self.state.sidebar.sidebar_enabled,
                    sidebar_visible: self.state.sidebar.visible,
                    can_go_back: can_back,
                    can_go_forward: can_fwd,
                    is_loading,
                    is_secure,
                    internal_page,
                    is_bookmarked: self.state.is_active_url_bookmarked(),
                    private_mode,
                    active_container,
                    adblock_enabled: self.state.config.privacy.adblock_enabled,
                    adblock_rule_count: self.adblock.rule_count(),
                    custom_adblock_count: self.state.config.privacy.custom_adblock_rules.len(),
                    blocked_ads_count: self.state.blocked_ads_count,
                    telemetry_blocked: self.state.config.privacy.block_telemetry,
                    recent_blocked_hosts: &self.state.recent_blocked_hosts,
                    extensions: &self.state.extensions,
                    pinned_extensions: &self.state.config.pinned_extensions,
                    glass_active,
                    browser_settings: &self.state.config.browser,
                    custom_aliases: &self.state.config.search_aliases,
                    bookmarks: &self.state.bookmarks,
                    history: &self.state.history,
                    search_index_active: self.state.search_index_active,
                },
                &mut self.url_input,
            );
            self.url_field_id = nav_res.url_field_id;
            self.nav_popup_open = nav_res.popup_open;
            if self.focus_url_next_frame
                && let Some(id) = self.url_field_id
            {
                focus_and_select_all(ctx, id, self.url_input.len());
                self.focus_url_next_frame = false;
            }
            blocked_rects.extend(nav_res.blocked_rects);
            all_cmds.extend(nav_res.commands);
        } else {
            self.nav_popup_open = false;
        }

        // Horizontal Tab Strip underneath Top Address Bar for top-bar users.
        if show_top_tabs {
            let strip_rect = Rect::from_min_size(
                vec2(pad, top_tabs_y),
                vec2((screen.x - pad * 2.0).max(200.0), top_tabs_h),
            );
            let (strip_cmds, strip_block, strip_popup_open) =
                render_top_tab_strip(ctx, strip_rect, &self.state, &self.tab_favicons);
            self.nav_popup_open |= strip_popup_open;
            blocked_rects.push(strip_block);
            all_cmds.extend(strip_cmds);
        }

        let (dl_fly_progress, dl_fly_name, dl_pulse_t) = match &self.download_anim_started {
            Some((started, fname)) => {
                let el = started.elapsed().as_secs_f32();
                let total_dur = 1.45;
                if el < total_dur {
                    ctx.request_repaint();
                    let fly = (el / 1.05).clamp(0.0, 1.0);
                    let pulse = if el > 0.45 {
                        (1.0 - (el - 0.45) / (total_dur - 0.45)).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    (Some(fly), fname.clone(), pulse)
                } else {
                    self.download_anim_started = None;
                    (None, String::new(), 0.0)
                }
            }
            None => (None, String::new(), 0.0),
        };

        let closing_views: Vec<(String, String, String, Option<String>, f32)> = self
            .closing_tabs
            .iter()
            .map(|c| {
                let p = (c.started.elapsed().as_secs_f32() / 0.18).clamp(0.0, 1.0);
                (
                    c.id.clone(),
                    c.title.clone(),
                    c.workspace_id.clone(),
                    c.group_id.clone(),
                    p,
                )
            })
            .collect();

        // Sidebar: compacts page when locked open, floats without resizing on compact hover.
        if sidebar_shown {
            let sidebar_rect = Rect::from_min_size(
                vec2(slide_x, body_top),
                vec2(sidebar_w, (screen.y - body_top - pad).max(160.0)),
            );
            let sb_res = render_sidebar(
                ctx,
                SidebarProps {
                    rect: sidebar_rect,
                    state: &self.state,
                    tab_favicons: &self.tab_favicons,
                    closing_tabs: &closing_views,
                    show_top_chrome,
                    can_go_back: can_back,
                    can_go_forward: can_fwd,
                    is_loading,
                    adblock_rule_count: self.adblock.rule_count(),
                    focus_url_requested: !show_top_chrome && self.focus_url_next_frame,
                    download_pulse_t: dl_pulse_t,
                },
                SidebarInputs {
                    url_input: &mut self.url_input,
                    panel_name_input: &mut self.panel_name_input,
                    panel_url_input: &mut self.panel_url_input,
                },
            );
            if !show_top_chrome {
                self.url_field_id = sb_res.url_field_id;
                if self.focus_url_next_frame {
                    self.focus_url_next_frame = false;
                }
            }
            self.downloads_tab_rect = sb_res.downloads_tab_rect;
            self.sidebar_resizing = sb_res.resizing;
            self.sidebar_popup_open = sb_res.popup_open;
            if let Some(new_w) = sb_res.new_width {
                self.state.sidebar.set_width(new_w);
            }
            if sb_res.resize_finished {
                self.save_config_now();
            }
            blocked_rects.extend(sb_res.blocked_rects);
            all_cmds.extend(sb_res.commands);
        } else {
            self.sidebar_resizing = false;
            self.sidebar_popup_open = false;
            if self.state.sidebar.sidebar_enabled
                && self
                    .state
                    .config
                    .is_flag_enabled("ui.sidebar.compact_auto_hover")
            {
                let bg = ctx.layer(Id::new("aether-compact-edge-hint"), Order::Bar);
                let pill = Rect::from_min_size(
                    vec2(
                        3.0,
                        body_top + (gecko_content_rect.height() - 64.0).max(0.0) * 0.5,
                    ),
                    vec2(3.0, 64.0),
                );
                let hint_color = ctx.theme.accent.alpha(0.35);
                ctx.painter(bg, pill.expand(2.0))
                    .fill(pill, Corner::Capsule, hint_color);
            }
        }

        // WinUI3 Auto-Reveal Floating Title Bar on top-edge hover.
        let titlebar_t = ctx
            .animate_bool(
                Id::new("aether-winui-titlebar-anim"),
                self.titlebar_open,
                Tuning::new(0.24, 0.90),
            )
            .clamp(0.0, 1.0);
        let active_title = self
            .state
            .active_web_panel()
            .map(|p| p.current_title.as_str())
            .or_else(|| self.state.active_tab().map(|t| t.title.as_str()))
            .unwrap_or("Aether");
        if let Some(tb_rect) = render_winui_hover_titlebar(
            ctx,
            titlebar_t,
            active_title,
            active_container,
            glass_active,
        ) {
            blocked_rects.push(tb_rect);
        }

        // Animated Download File Pop-In gliding smoothly into the Downloads bar icon.
        if let Some(fly_p) = dl_fly_progress
            && !dl_fly_name.is_empty()
        {
            let target_c = self
                .downloads_tab_rect
                .map(|r| r.center())
                .unwrap_or_else(|| vec2(128.0, screen.y - 34.0));
            let pop_c = vec2((screen.x * 0.5).max(260.0), (screen.y - 84.0).max(80.0));
            let (cur_c, cur_scale, alpha) = if fly_p < 0.32 {
                let k = (fly_p / 0.32).clamp(0.0, 1.0);
                let s = 0.70 + 0.36 * (1.0 - (1.0 - k).powi(3));
                (pop_c, s, k)
            } else {
                let k = ((fly_p - 0.32) / 0.68).clamp(0.0, 1.0);
                let ease = k * k * (3.0 - 2.0 * k);
                let arc_lift = -44.0 * (4.0 * k * (1.0 - k));
                let cx = pop_c.x + (target_c.x - pop_c.x) * ease;
                let cy = pop_c.y + (target_c.y - pop_c.y) * ease + arc_lift;
                let s = (1.0 - 0.66 * ease).max(0.32);
                (vec2(cx, cy), s, (1.0 - k * 0.65).clamp(0.0, 1.0))
            };
            let pill_size = vec2(216.0, 36.0) * cur_scale;
            let pill_rect = Rect::from_center_size(cur_c, pill_size);
            let layer = ctx.layer(Id::new("aether-dl-fly-layer"), Order::Tooltip);
            let (ficon, _fext) = crate::ui::downloads_pill::file_icon_for_name(&dl_fly_name);
            let accent = ctx.theme.accent;
            let bg = if ctx.theme.dark {
                Color::rgba(0.11, 0.13, 0.18, 0.92 * alpha)
            } else {
                Color::rgba(0.97, 0.98, 1.0, 0.95 * alpha)
            };
            let tc = if ctx.theme.dark {
                Color::white(alpha)
            } else {
                Color::black(0.88 * alpha)
            };
            let lbl = ctx.text.layout(
                &dl_fly_name,
                &TextStyle::new((12.0 * cur_scale).max(8.0))
                    .weight(Weight::Semibold)
                    .truncate((pill_size.x - 36.0).max(16.0)),
            );
            let mut p = ctx.painter(layer, pill_rect.expand(4.0));
            p.fill(pill_rect, Corner::Capsule, bg);
            p.stroke(pill_rect, Corner::Capsule, 1.5, accent.alpha(0.88 * alpha));
            p.icon(
                vec2(pill_rect.min.x + 16.0 * cur_scale, cur_c.y),
                (14.5 * cur_scale).max(8.0),
                ficon,
                accent.alpha(alpha),
            );
            p.text(
                vec2(
                    pill_rect.min.x + 30.0 * cur_scale,
                    cur_c.y - lbl.size.y * 0.5,
                ),
                &lbl,
                tc,
            );
        }

        // First-Boot Multi-Window Onboarding Wizard.
        let (onboard_cmds, onboard_block) = render_onboarding_studio(ctx, &self.state);
        if let Some(ob_rect) = onboard_block {
            blocked_rects.push(ob_rect);
        }
        all_cmds.extend(onboard_cmds);

        // Animated Centered Search Launcher (`Ctrl+T`).
        if let Some(launcher_block) = self.render_centered_launcher(ctx) {
            blocked_rects.push(launcher_block);
        }

        // Interactive WebExtension Popup Window Overlay (retains original/dynamic extension popup dimensions).
        if let Some(ext_pop) = self.state.active_extension_popup.clone() {
            let pop_w = (ext_pop.width as f32).clamp(260.0, (screen.x - 40.0).max(260.0));
            let pop_h = (ext_pop.height as f32 + 34.0).clamp(214.0, (screen.y - 60.0).max(214.0));
            let anchor_x = if !show_top_chrome && sidebar_shown {
                (slide_x + sidebar_w + 10.0).min(screen.x - pop_w - pad)
            } else {
                (screen.x - pop_w - pad).max(pad)
            };
            let anchor_y = if show_top_chrome {
                pad + top_h + 6.0
            } else {
                body_top + 42.0
            };
            let pop_rect = Rect::from_min_size(vec2(anchor_x, anchor_y), vec2(pop_w, pop_h));
            blocked_rects.push(pop_rect);
            let content_w_pts = (pop_rect.width() - 2.0).round().max(120.0) as u32;
            let content_h_pts = (pop_rect.height() - 35.0).round().max(120.0) as u32;
            if self.session_sizes.get(EXT_POPUP_SESSION_ID).copied()
                != Some((content_w_pts, content_h_pts))
            {
                self.session_sizes.insert(
                    EXT_POPUP_SESSION_ID.to_owned(),
                    (content_w_pts, content_h_pts),
                );
                let _ = self.engine.send(EngineCommand::Resize {
                    session_id: EXT_POPUP_SESSION_ID.to_owned(),
                    width: content_w_pts,
                    height: content_h_pts,
                    scale_factor: ctx.pixels_per_point,
                });
            }
            let pop_frame = self.frames.get_mut(EXT_POPUP_SESSION_ID);
            let (pop_cmds, close_pop, _) = render_extension_popup_overlay(
                ctx,
                ExtensionPopupOverlayProps {
                    title: &ext_pop.title,
                    rect: pop_rect,
                    session_id: EXT_POPUP_SESSION_ID,
                    frame: pop_frame,
                },
                &mut self.image_cache,
            );
            for pcmd in pop_cmds {
                let _ = self.engine.send(pcmd);
            }
            if close_pop {
                self.close_extension_popup(ctx);
            }
        }

        if let Some(InternalPage::Home) = internal_page {
            self.state.page_context_menu = None;
            let overlays_open = self.center_launcher_open
                || self.state.onboarding_open
                || self.sidebar_popup_open
                || self.nav_popup_open
                || self.home_popup_open
                || self.state.active_extension_popup.is_some();
            let (home_cmds, home_pop) = render_home_start_page(
                ctx,
                HomePageProps {
                    rect: settings_rect,
                    appearance_mode: self.state.config.appearance_mode,
                    glass_active,
                    can_go_back: can_back,
                    can_go_forward: can_fwd,
                    browser_settings: &self.state.config.browser,
                    custom_aliases: &self.state.config.search_aliases,
                    tabs: &self.state.tabs,
                    tab_favicons: &self.tab_favicons,
                    host_favicons: &self.host_favicons,
                    bookmarks: &self.state.bookmarks,
                    web_panels: &self.state.web_panels,
                    top_visited: &self.state.top_visited,
                    history: &self.state.history,
                    search_index_active: self.state.search_index_active,
                    overlays_open,
                },
                &mut self.home_query_input,
            );
            self.home_popup_open = home_pop;
            all_cmds.extend(home_cmds);
        } else if let Some(page) = internal_page {
            self.home_popup_open = false;
            self.state.page_context_menu = None;
            let settings_res = render_internal_settings_page(
                ctx,
                SettingsPageProps {
                    rect: settings_rect,
                    page,
                    state: &self.state,
                    adblock_rule_count: self.adblock.rule_count(),
                    glass_active,
                },
                SettingsInputs {
                    filter_query: &mut self.settings_filter_input,
                    adblock_rule_input: &mut self.adblock_rule_input,
                    homepage_input: &mut self.homepage_input,
                    gecko_pref_filter_input: &mut self.gecko_pref_filter_input,
                    container_name_input: &mut self.container_name_input,
                    container_rule_pattern_input: &mut self.container_rule_pattern_input,
                    new_profile_input: &mut self.new_profile_input,
                    alias_prefix_input: &mut self.alias_prefix_input,
                    alias_name_input: &mut self.alias_name_input,
                    alias_url_input: &mut self.alias_url_input,
                },
            );
            all_cmds.extend(settings_res.commands);
        } else {
            self.home_popup_open = false;
            let active_sid = self.state.active_session_id().map(str::to_owned);
            let active_url_str = self.state.active_url().map(str::to_owned);
            self.last_sent_size = Some((gecko_layout_w, gecko_layout_h));
            if let Some(ref sid) = active_sid
                && self.session_sizes.get(sid).copied() != Some((gecko_layout_w, gecko_layout_h))
            {
                self.session_sizes
                    .insert(sid.clone(), (gecko_layout_w, gecko_layout_h));
                self.last_gecko_resize_at = Some(Instant::now());
                let _ = self.engine.send(EngineCommand::Resize {
                    session_id: sid.clone(),
                    width: gecko_layout_w,
                    height: gecko_layout_h,
                    scale_factor: ctx.pixels_per_point,
                });
            }

            let hover_cursor = active_sid
                .as_deref()
                .and_then(|sid| {
                    self.state
                        .tabs
                        .iter()
                        .find(|t| t.id == sid)
                        .map(|t| t.hover_cursor.clone())
                        .or_else(|| self.web_panel_cursors.get(sid).cloned())
                })
                .unwrap_or_else(|| "default".to_owned());
            let current_frame = active_sid
                .as_deref()
                .and_then(|sid| self.frames.get_mut(sid));
            let err_msg = tab_err.or_else(|| self.last_error.clone());
            let overlays_open = self.center_launcher_open
                || self.state.onboarding_open
                || self.sidebar_popup_open
                || self.nav_popup_open
                || self.state.active_extension_popup.is_some()
                || self.state.page_context_menu.is_some();
            let (vp_cmds, vp_app_cmds, vp_id) = render_browser_viewport(
                ctx,
                BrowserViewportProps {
                    rect: gecko_content_rect,
                    engine_status: self.engine.status(),
                    current_frame,
                    load_state,
                    last_error: err_msg.as_deref(),
                    page_url: active_url_str.as_deref(),
                    session_id: active_sid.as_deref(),
                    is_loading,
                    hover_cursor: &hover_cursor,
                    glass_active,
                    overlays_open,
                    blocked_rects: &blocked_rects,
                },
                &mut self.image_cache,
            );
            self.viewport_id = vp_id;
            all_cmds.extend(vp_app_cmds);
            if self.focus_viewport_next_frame
                && !self.center_launcher_open
                && !self.state.onboarding_open
            {
                ctx.set_focus(Some(self.viewport_id));
                self.focus_viewport_next_frame = false;
            }
            for cmd in vp_cmds {
                let _ = self.engine.send(cmd);
            }
            if let Some(menu_state) = self.state.page_context_menu.clone() {
                let (menu_cmds, open) =
                    render_webpage_context_menu(ctx, &menu_state, can_back, can_fwd);
                all_cmds.extend(menu_cmds);
                if !open {
                    self.state.page_context_menu = None;
                }
            }
        }

        // Render temporary bottom-center status feedback toast (Site Data cleared, Page Saved, Bookmarks, Pinned URL).
        if let Some((msg, started)) = self.status_toast.clone() {
            let elapsed = started.elapsed().as_secs_f32();
            if elapsed < 3.4 {
                ctx.request_repaint_after(Duration::from_millis(80));
                let l = ctx
                    .text
                    .layout(&msg, &TextStyle::new(13.0).weight(Weight::Medium));
                let pill_w = (l.size.x + 44.0).clamp(200.0, (screen.x - 64.0).max(220.0));
                let pill_r = Rect::from_center_size(
                    vec2(screen.x * 0.5, (screen.y - 38.0).max(40.0)),
                    vec2(pill_w, 34.0),
                );
                let layer = ctx.layer(Id::new("aether-status-toast"), Order::Tooltip);
                let dark = ctx.theme.dark;
                let (bg, border, fg) = if dark {
                    (
                        Color::rgba(0.09, 0.11, 0.16, 0.94),
                        ctx.theme.accent.alpha(0.65),
                        Color::gray(0.97),
                    )
                } else {
                    (
                        Color::rgba(0.97, 0.98, 0.995, 0.96),
                        ctx.theme.accent.alpha(0.65),
                        Color::gray(0.08),
                    )
                };
                let toast_accent = ctx.theme.accent.ensure_contrast_on(dark);
                let mut p = ctx.painter(layer, Rect::EVERYTHING);
                p.fill(pill_r, Corner::Capsule, bg);
                p.stroke(pill_r, Corner::Capsule, 1.2, border);
                p.icon(
                    vec2(pill_r.min.x + 17.0, pill_r.center().y),
                    13.5,
                    Icon::Check,
                    toast_accent,
                );
                p.text(
                    vec2(pill_r.min.x + 31.0, pill_r.center().y - l.size.y * 0.5),
                    &l,
                    fg,
                );
            } else {
                self.status_toast = None;
            }
        }

        if !all_cmds.is_empty() {
            self.handle_commands(all_cmds, ctx);
        }
    }

    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        self.shutdown();
        true
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn short_host_key(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.starts_with("aether://") || trimmed.starts_with("about:") {
        return String::new();
    }
    let without = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without.split(['/', '?', '#']).next().unwrap_or(without);
    host.strip_prefix("www.")
        .unwrap_or(host)
        .to_ascii_lowercase()
}

trait StrEmptyFallback {
    fn if_empty_default<'a>(&'a self, fallback: &'a str) -> &'a str;
}

impl StrEmptyFallback for str {
    fn if_empty_default<'a>(&'a self, fallback: &'a str) -> &'a str {
        if self.is_empty() { fallback } else { self }
    }
}

fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity((input.len() * 3) / 4);
    let mut val = 0u32;
    let mut bits = -8i32;
    for b in input.bytes() {
        let d = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        val = (val << 6) | u32::from(d);
        bits += 6;
        if bits >= 0 {
            buf.push(((val >> bits) & 0xFF) as u8);
            bits -= 8;
        }
    }
    Some(buf)
}

fn decode_png_bytes_to_image(ctx: &mut Context, raw: &[u8]) -> Option<ImageId> {
    let dyn_img = image::load_from_memory(raw).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    Some(ctx.add_image(w, h, rgba.into_raw()))
}

fn to_glass_quality(mode: GpuQualityMode) -> rust_glass::Quality {
    match mode {
        GpuQualityMode::Auto => rust_glass::Quality::Auto,
        GpuQualityMode::Full => rust_glass::Quality::Full,
        GpuQualityMode::Reduced => rust_glass::Quality::Reduced,
        GpuQualityMode::Low => rust_glass::Quality::Low,
    }
}

fn is_safe_extension_tab_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower == "about:blank"
        || lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("moz-extension://")
}

fn internal_page_title(page: InternalPage) -> &'static str {
    match page {
        InternalPage::Home => "Aether Start",
        InternalPage::Settings => "Aether Settings",
        InternalPage::Flags => "Aether Flags & about:config",
        InternalPage::Extensions => "Aether Mozilla Extensions",
    }
}

pub fn run_browser(reset_first_run: bool) -> anyhow::Result<()> {
    let profile = default_profile();
    let db = Database::open(&profile.db_path)?;
    if reset_first_run {
        db.reset_all_for_first_run()?;
    }
    let state = bootstrap_state(&db, profile)?;
    let initial_mode = state.config.appearance_mode;
    let initial_dark = crate::ui::appearance::is_dark_appearance(initial_mode);
    let prefer_low_power = !state.config.browser.hardware_acceleration;
    let window_icon = crate::ui::logos::aether_window_icon_rgba().map(|(width, height, rgba)| {
        rust_glass::WindowIcon {
            width,
            height,
            rgba,
        }
    });

    let app = AetherBrowserApp::new(db, state);
    let options = Options {
        title: "Aether".to_owned(),
        size: (1280.0, 820.0),
        min_size: Some((640.0, 480.0)),
        vsync: true,
        // Prioritize Dedicated/Discrete GPU over Integrated GPU when hardware acceleration is enabled.
        low_power: prefer_low_power,
        decorations: false,
        maximized: true,
        icon: window_icon,
        title_bar_follows_theme: initial_dark,
        title_bar_colors: None,
        ..Default::default()
    };

    rust_glass::run(options, app).map_err(|err| anyhow::anyhow!("Window runtime error: {err}"))?;
    Ok(())
}
