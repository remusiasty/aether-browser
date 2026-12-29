use crate::config::{
    AppearanceMode, BrowserSettings, CustomSearchAlias, DownloadsSettings, FlagOverride,
    GlassSettings, PrivacySettings, ShortcutAction, ShortcutBinding, SidebarSection,
};

/// Specific section anchor to reveal & focus inside `aether://settings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAnchor {
    Appearance,
    Adblock,
    ClearData,
    SiteSettings,
    Extensions,
    About,
}

/// High-level commands dispatched from UI components to the application core.
#[derive(Debug, Clone)]
pub enum AppCommand {
    NewTab {
        url: Option<String>,
        private_mode: bool,
    },
    NewBlankTab,
    CloseTab {
        tab_id: String,
    },
    DuplicateTab {
        tab_id: String,
    },
    SelectTab {
        tab_id: String,
    },
    TogglePinTab {
        tab_id: String,
    },
    UpdatePinnedUrl {
        tab_id: String,
    },
    ToggleSuspendTab {
        tab_id: String,
    },
    SleepInactiveTabsNow,
    ReorderTabs {
        from_idx: usize,
        to_idx: usize,
    },
    MovePinnedTab {
        dragged_id: String,
        target_id: String,
        after: bool,
    },
    GroupTabsViaDrop {
        dragged_id: String,
        target_id: String,
    },
    SetTabGroup {
        tab_id: String,
        group_id: Option<String>,
    },
    SetTabContainer {
        tab_id: String,
        container_id: u32,
    },
    MoveTabToWorkspace {
        tab_id: String,
        workspace_id: String,
    },
    CreateGroup {
        title: String,
        color_hex: String,
        tab_id: Option<String>,
    },
    ToggleGroupCollapsed {
        group_id: String,
    },
    RenameTabGroup {
        group_id: String,
        title: String,
    },
    SetGroupColor {
        group_id: String,
        color_hex: String,
    },
    UngroupTabGroup {
        group_id: String,
    },
    DeleteGroupAndTabs {
        group_id: String,
    },
    SelectWorkspace {
        workspace_id: String,
    },
    CreateWorkspace {
        name: String,
        color_hex: String,
        container_id: u32,
        profile_name: String,
    },
    RenameWorkspace {
        workspace_id: String,
        name: String,
    },
    SetWorkspaceContainer {
        workspace_id: String,
        container_id: u32,
    },
    DeleteWorkspace {
        workspace_id: String,
    },
    AddContainer {
        name: String,
        color_hex: String,
        emoji: String,
        icon_key: String,
        assigned_profile: String,
    },
    UpdateContainer {
        id: u32,
        name: String,
        color_hex: String,
        emoji: String,
        icon_key: String,
        assigned_profile: String,
    },
    RemoveContainer {
        id: u32,
    },
    AddContainerRule {
        pattern: String,
        container_id: u32,
    },
    RemoveContainerRule {
        index: usize,
    },
    AddProfile {
        name: String,
    },
    SwitchProfile {
        profile_id: String,
    },
    DeleteProfile {
        profile_id: String,
    },
    RestoreLastClosedTab,
    RestoreClosedTabAt {
        rev_index: usize,
    },
    NavigateActive {
        input: String,
    },
    GoBack,
    GoForward,
    Reload {
        bypass_cache: bool,
    },
    StopLoading,
    ToggleBookmarkActive,
    OpenBookmark {
        url: String,
        container_id: u32,
    },
    ToggleSidebar,
    SetSidebarEnabled(bool),
    SetSidebarWidth(f32),
    SetShowTopBar(bool),
    SetShowTopTabs(bool),
    SetSidebarCompactTabs(bool),
    SelectSidebarSection(SidebarSection),
    SetDefaultSidebarSection(SidebarSection),
    AddWebPanel {
        name: String,
        url: String,
        container_id: u32,
    },
    SetWebPanelContainer {
        panel_id: String,
        container_id: u32,
    },
    RemoveWebPanel {
        panel_id: String,
    },
    ActivateWebPanel {
        panel_id: Option<String>,
    },
    OpenSettingsPage {
        flags: bool,
    },
    OpenSettingsAnchored {
        anchor: SettingsAnchor,
    },
    MarkDownloadsSeen,
    OpenExtensionsPage,
    OpenExtensionsMarketplace,
    RefreshExtensions,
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
    ToggleExtensionPinned {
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
        decision: crate::storage::models::PermissionDecision,
    },
    ResetAllSitePermissions,
    ClearSiteDataActive {
        origin: String,
    },
    CopyActiveUrl,
    CopyTextToClipboard {
        text: String,
        notice: String,
    },
    GeckoClipboardAction {
        session_id: String,
        action: String,
    },
    ReloadTabById {
        tab_id: String,
    },
    OpenCenteredLauncher,
    OpenSidebarAtSection(SidebarSection),
    SavePageAs,
    SetAppearanceMode(AppearanceMode),
    UpdateGlassSettings(GlassSettings),
    UpdateBrowserSettings(BrowserSettings),
    RelaunchBrowser,
    UpdatePrivacySettings(PrivacySettings),
    SetAdblockEnabled(bool),
    SetAdblockSpoofEnabled(bool),
    ToggleAdblockSiteException(String),
    AddCustomAdblockRule(String),
    RemoveCustomAdblockRule(usize),
    UpdateDownloadsSettings(DownloadsSettings),
    OpenDownloadsFolder,
    OpenDownloadedFile {
        path: String,
    },
    RevealDownloadedFile {
        path: String,
    },
    ClearDownloads,
    SetFeatureFlag {
        key: String,
        value: FlagOverride,
    },
    ResetFeatureFlags,
    QueryGeckoPrefs {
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
    AddSearchAlias(CustomSearchAlias),
    RemoveSearchAlias(usize),
    ApplyOnboardingLayout {
        sidebar_enabled: bool,
        sidebar_locked: bool,
        show_top_bar: bool,
        show_top_tabs: bool,
    },
    ClearBrowsingData {
        history: bool,
        cookies: bool,
        passwords: bool,
        cache: bool,
        search_index: bool,
    },
    CompleteOnboarding {
        mode: AppearanceMode,
    },
    ResetBrowserFirstLaunch,
    CheckForUpdates,
    DownloadAndInstallUpdate,
    InstallUpdateFromFile,
    UpdateFromSource,
    BrowseSourceRepoDir,
    SetAutoCheckUpdates(bool),
    SetUpdateChannel(crate::config::UpdateChannel),
    OpenFindBar,
    ToggleFindBar,
    CloseFindBar,
    UpdateFindQuery(String),
    FindNext {
        backwards: bool,
    },
    ToggleFindCaseSensitive,
    OpenDevTools {
        tool_id: String,
        inspect_element: bool,
    },
    CloseDevTools,
    ToggleDevToolsDock,
    ResizeDevTools {
        split_ratio: f32,
    },
    SetDeveloperMode(bool),
    ViewPageSource,
    CycleTab {
        backwards: bool,
    },
    SwitchToTabIndex(usize),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleFullscreen,
    GoHome,
    TogglePinActiveTab,
    UpdateShortcut {
        action: ShortcutAction,
        binding: ShortcutBinding,
    },
    ResetShortcut(ShortcutAction),
    ResetAllShortcuts,
}
