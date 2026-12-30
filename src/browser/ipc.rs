use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type SessionId = String;

fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButtonKind {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonAction {
    Down,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyAction {
    Down,
    Up,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeckoPrefInfo {
    pub name: String,
    pub pref_type: String,
    pub value_json: String,
    #[serde(default)]
    pub modified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeckoContainerSpec {
    pub id: u32,
    pub name: String,
    pub color: String,
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdblockRedirectRule {
    pub pattern: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdblockScriptletRule {
    pub domains: Vec<String>,
    pub exclude_domains: Vec<String>,
    pub scriptlet: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdblockCosmeticRule {
    pub domains: Vec<String>,
    pub exclude_domains: Vec<String>,
    pub selector: String,
}
fn default_addon_type() -> String {
    "extension".to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    #[serde(default = "default_addon_type")]
    pub addon_type: String,
    pub temporarily_installed: bool,
    #[serde(default)]
    pub has_popup: bool,
    #[serde(default)]
    pub options_url: String,
    #[serde(default)]
    pub homepage_url: String,
    #[serde(default)]
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum EngineCommand {
    CreateSession {
        session_id: SessionId,
        width: u32,
        height: u32,
        private_mode: bool,
        user_context_id: u32,
        initial_url: Option<String>,
        #[serde(default)]
        is_extension_popup: bool,
        #[serde(default)]
        extension_id: Option<String>,
        #[serde(default)]
        dark_mode: bool,
        #[serde(default)]
        adopted_browser_id: Option<String>,
    },
    DestroySession {
        session_id: SessionId,
    },
    Navigate {
        session_id: SessionId,
        url: String,
    },
    GoBack {
        session_id: SessionId,
    },
    GoForward {
        session_id: SessionId,
    },
    Reload {
        session_id: SessionId,
        bypass_cache: bool,
    },
    Stop {
        session_id: SessionId,
    },
    Resize {
        session_id: SessionId,
        width: u32,
        height: u32,
        scale_factor: f32,
    },
    SetZoom {
        session_id: SessionId,
        zoom: f64,
    },
    SetFocus {
        session_id: SessionId,
        focused: bool,
    },
    SetActive {
        session_id: SessionId,
        active: bool,
    },
    MouseMove {
        session_id: SessionId,
        x: f32,
        y: f32,
        modifiers: u32,
    },
    MouseButton {
        session_id: SessionId,
        x: f32,
        y: f32,
        button: MouseButtonKind,
        action: ButtonAction,
        modifiers: u32,
    },
    MouseWheel {
        session_id: SessionId,
        x: f32,
        y: f32,
        delta_x: f64,
        delta_y: f64,
        modifiers: u32,
    },
    KeyEvent {
        session_id: SessionId,
        action: KeyAction,
        key: String,
        code: String,
        key_code: u32,
        modifiers: u32,
    },
    TextInput {
        session_id: SessionId,
        text: String,
    },
    PasteText {
        session_id: SessionId,
        text: String,
    },
    ClipboardAction {
        session_id: SessionId,
        action: String,
    },
    ApplyPrefs {
        cookie_behavior: i32,
        https_only: bool,
        do_not_track: bool,
        download_dir: String,
        #[serde(default)]
        use_download_dir: bool,
        #[serde(default)]
        dark_theme: bool,
        #[serde(default)]
        int_prefs: BTreeMap<String, i32>,
        #[serde(default)]
        bool_prefs: BTreeMap<String, bool>,
    },
    SetAdblockRules {
        enabled: bool,
        #[serde(default = "default_true_bool")]
        spoof_enabled: bool,
        block_domains: Vec<String>,
        allow_domains: Vec<String>,
        #[serde(default)]
        site_allow_domains: Vec<String>,
        url_substrings: Vec<String>,
        #[serde(default)]
        redirect_rules: Vec<AdblockRedirectRule>,
        #[serde(default)]
        scriptlet_rules: Vec<AdblockScriptletRule>,
        #[serde(default)]
        cosmetic_rules: Vec<AdblockCosmeticRule>,
    },
    ClearBrowsingData {
        history: bool,
        cookies: bool,
        passwords: bool,
        cache: bool,
    },
    ClearSiteData {
        origin: String,
    },
    SavePageAs {
        session_id: SessionId,
        path: String,
    },
    ListGeckoPrefs {
        filter: String,
    },
    SetGeckoPref {
        name: String,
        pref_type: String,
        value_json: String,
    },
    ResetGeckoPref {
        name: String,
    },
    SyncContainers {
        containers: Vec<GeckoContainerSpec>,
    },
    ListExtensions,
    InstallExtension {
        path: String,
    },
    SetExtensionEnabled {
        id: String,
        enabled: bool,
    },
    UninstallExtension {
        id: String,
    },
    TriggerExtensionAction {
        id: String,
    },
    RespondPermissionPrompt {
        request_id: String,
        allow: bool,
        remember: bool,
    },
    SetSitePermission {
        origin: String,
        permission: String,
        decision: String,
    },
    FindInPage {
        session_id: SessionId,
        query: String,
        find_next: bool,
        backwards: bool,
        case_sensitive: bool,
    },
    CloseFindInPage {
        session_id: SessionId,
    },
    OpenDevTools {
        target_session_id: SessionId,
        devtools_session_id: SessionId,
        tool_id: String,
        inspect_element: bool,
        width: u32,
        height: u32,
        dark_mode: bool,
    },
    CloseDevTools {
        devtools_session_id: SessionId,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EngineEvent {
    Ready {
        gecko_version: String,
    },
    SessionCreated {
        session_id: SessionId,
        shm_name: String,
        shm_bytes: usize,
        width: u32,
        height: u32,
    },
    FrameReady {
        session_id: SessionId,
        seq: u64,
        width: u32,
        height: u32,
    },
    TitleChanged {
        session_id: SessionId,
        title: String,
    },
    LocationChanged {
        session_id: SessionId,
        url: String,
        can_go_back: bool,
        can_go_forward: bool,
        is_secure: bool,
    },
    FaviconChanged {
        session_id: SessionId,
        png_base64: String,
    },
    LoadingChanged {
        session_id: SessionId,
        is_loading: bool,
    },
    LoadError {
        session_id: SessionId,
        url: String,
        message: String,
    },
    DownloadStarted {
        session_id: SessionId,
        #[serde(default)]
        download_key: String,
        url: String,
        filename: String,
        #[serde(default)]
        target_path: String,
        total_bytes: Option<i64>,
    },
    DownloadUpdated {
        session_id: SessionId,
        download_key: String,
        url: String,
        filename: String,
        target_path: String,
        received_bytes: i64,
        total_bytes: Option<i64>,
        status: String,
    },
    GeckoPrefsList {
        prefs: Vec<GeckoPrefInfo>,
    },
    ClipboardCopied {
        text: String,
    },
    AdBlocked {
        session_id: SessionId,
        url: String,
        host: String,
    },
    SessionCrashed {
        session_id: SessionId,
        reason: String,
    },
    ExtensionsUpdated {
        extensions: Vec<ExtensionInfo>,
    },
    ExtensionError {
        message: String,
    },
    ExtensionOpenTab {
        url: String,
        active: bool,
    },
    ExtensionCloseTab {
        session_id: SessionId,
    },
    ExtensionPopupOpen {
        extension_id: String,
        title: String,
        url: String,
        width: u32,
        height: u32,
    },
    ExtensionPopupResized {
        session_id: SessionId,
        width: u32,
        height: u32,
    },
    SiteDataCleared {
        origin: String,
        host: String,
        summary: String,
    },
    PageSaved {
        path: String,
        ok: bool,
        message: String,
    },
    PermissionPrompt {
        request_id: String,
        origin: String,
        permission: String,
    },
    SiteNotification {
        origin: String,
        title: String,
        body: String,
    },
    CursorChanged {
        session_id: SessionId,
        cursor: String,
    },
    HoverUrlChanged {
        session_id: SessionId,
        url: String,
    },
    OpenTabRequested {
        url: String,
        #[serde(default = "default_true_bool")]
        active: bool,
        #[serde(default)]
        private_mode: bool,
        #[serde(default)]
        user_context_id: u32,
        #[serde(default)]
        pending_browser_id: String,
    },
    FindResult {
        session_id: SessionId,
        query: String,
        current: u32,
        total: i32,
        found: bool,
        wrapped: bool,
    },
    DevToolsClosed {
        session_id: SessionId,
    },
    ContextMenuRequested {
        session_id: SessionId,
        link_url: String,
        media_url: String,
        media_type: String,
        selection_text: String,
        is_editable: bool,
        page_url: String,
    },
    SecurityInfoChanged {
        session_id: SessionId,
        url: String,
        is_https: bool,
        is_secure: bool,
        is_broken: bool,
        is_insecure: bool,
        #[serde(default)]
        subject_cn: String,
        #[serde(default)]
        issuer_org: String,
        #[serde(default)]
        issuer_cn: String,
        #[serde(default)]
        sha256: String,
        #[serde(default)]
        valid_until: String,
        #[serde(default)]
        protocol: String,
        #[serde(default)]
        cipher: String,
        #[serde(default)]
        error_code: String,
        #[serde(default)]
        built_in_root: bool,
    },
    ThemeUpdated {
        active: bool,
        #[serde(default)]
        id: String,
        #[serde(default)]
        frame_color: String,
        #[serde(default)]
        toolbar_color: String,
        #[serde(default)]
        text_color: String,
        #[serde(default)]
        accent_color: String,
        #[serde(default)]
        is_dark: Option<bool>,
    },
    EngineError {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_ipc_messages() -> serde_json::Result<()> {
        let cmd = EngineCommand::Navigate {
            session_id: "tab-1".to_owned(),
            url: "https://example.org/".to_owned(),
        };
        let json = serde_json::to_string(&cmd)?;
        let decoded: EngineCommand = serde_json::from_str(&json)?;
        match decoded {
            EngineCommand::Navigate { session_id, url } => {
                assert_eq!(session_id, "tab-1");
                assert_eq!(url, "https://example.org/");
            }
            _ => panic!("unexpected variant"),
        }

        let ev = EngineEvent::LocationChanged {
            session_id: "tab-1".to_owned(),
            url: "https://example.org/".to_owned(),
            can_go_back: false,
            can_go_forward: false,
            is_secure: true,
        };
        let ev_json = serde_json::to_string(&ev)?;
        let decoded_ev: EngineEvent = serde_json::from_str(&ev_json)?;
        match decoded_ev {
            EngineEvent::LocationChanged { is_secure, .. } => assert!(is_secure),
            _ => panic!("unexpected event"),
        }

        let ctx_ev = EngineEvent::ContextMenuRequested {
            session_id: "tab-1".to_owned(),
            link_url: "https://example.org/docs".to_owned(),
            media_url: String::new(),
            media_type: String::new(),
            selection_text: "hello".to_owned(),
            is_editable: false,
            page_url: "https://example.org/".to_owned(),
        };
        let ctx_json = serde_json::to_string(&ctx_ev)?;
        let decoded_ctx: EngineEvent = serde_json::from_str(&ctx_json)?;
        match decoded_ctx {
            EngineEvent::ContextMenuRequested {
                link_url,
                selection_text,
                ..
            } => {
                assert_eq!(link_url, "https://example.org/docs");
                assert_eq!(selection_text, "hello");
            }
            _ => panic!("unexpected context event"),
        }

        let adb_cmd = EngineCommand::SetAdblockRules {
            enabled: true,
            spoof_enabled: true,
            block_domains: vec!["doubleclick.net".to_owned()],
            allow_domains: Vec::new(),
            site_allow_domains: vec!["example.com".to_owned()],
            url_substrings: vec!["/ads.js".to_owned()],
            redirect_rules: vec![AdblockRedirectRule {
                pattern: "/ads.js".to_owned(),
                target: "noop-js".to_owned(),
            }],
            scriptlet_rules: vec![AdblockScriptletRule {
                domains: Vec::new(),
                exclude_domains: Vec::new(),
                scriptlet: "set-constant".to_owned(),
                args: vec!["canRunAds".to_owned(), "true".to_owned()],
            }],
            cosmetic_rules: vec![AdblockCosmeticRule {
                domains: vec!["example.org".to_owned()],
                exclude_domains: Vec::new(),
                selector: ".adblock-modal".to_owned(),
            }],
        };
        let adb_json = serde_json::to_string(&adb_cmd)?;
        let decoded_adb: EngineCommand = serde_json::from_str(&adb_json)?;
        match decoded_adb {
            EngineCommand::SetAdblockRules {
                spoof_enabled,
                site_allow_domains,
                redirect_rules,
                ..
            } => {
                assert!(spoof_enabled);
                assert_eq!(site_allow_domains, vec!["example.com"]);
                assert_eq!(redirect_rules[0].target, "noop-js");
            }
            _ => panic!("unexpected adblock cmd"),
        }
        Ok(())
    }
}
