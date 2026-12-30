use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Browser color and surface mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppearanceMode {
    Default,
    Dark,
    Light,
    Glass,
    /// System-matched theme with subtle Gaussian wallpaper blur through panels.
    #[default]
    DefaultExp,
    /// Dark theme with subtle Gaussian wallpaper blur through panels.
    DarkExp,
    /// Light theme with subtle Gaussian wallpaper blur through panels.
    LightExp,
}

impl AppearanceMode {
    /// Returns `true` for the blurred-wallpaper System/Dark/Light themes.
    pub fn is_experimental(self) -> bool {
        matches!(self, Self::DefaultExp | Self::DarkExp | Self::LightExp)
    }

    /// Returns `true` when panel backgrounds sample and blur the desktop/custom wallpaper.
    pub fn uses_blurred_wallpaper(self) -> bool {
        matches!(
            self,
            Self::Glass | Self::DefaultExp | Self::DarkExp | Self::LightExp
        )
    }
}

/// Backdrop style behind Liquid Glass panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BackdropKind {
    #[default]
    SystemWallpaper,
    NordicBorealis,
    ObsidianEmber,
    CyberHorizon,
    DeepOcean,
    SlateVelvet,
    CustomImage,
    CustomGradient,
}

/// Target shader & blur quality tier for `rust-glass` GPU compositor effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GpuQualityMode {
    /// Full optical quality; automatically steps down if frame time exceeds budget.
    #[default]
    Auto,
    /// Always render full optical blur, refraction, and shadows.
    Full,
    /// Drop expensive outer glass shadows while keeping crisp blur.
    Reduced,
    /// Low-end / battery-saver mode: disable heavy blur & shader passes.
    Low,
}

impl GpuQualityMode {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Full, Self::Reduced, Self::Low];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Full => "Full",
            Self::Reduced => "Reduced",
            Self::Low => "Low-End",
        }
    }
}

/// Fine-grained Liquid Glass appearance configuration persisted across restarts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlassSettings {
    /// Liquid tint strength (`0.0` crystal clear .. `1.0` deep tint).
    pub intensity: f32,
    /// Frosted blur percentage (`0.0` pure edge-refraction Liquid Glass .. `1.0` dense Frosted Glass).
    pub blur_strength: f32,
    /// Surface transparency inverse of Opacity (`transparency = 1.0 - opacity`).
    pub transparency: f32,
    /// Specular rim & optical edge refraction strength in `[0.0, 1.0]`.
    pub reflection_intensity: f32,
    /// Accessibility flag forcing opaque high-legibility surfaces even in Glass mode.
    pub reduced_transparency: bool,
    /// Whether smooth transitions and micro-animations are enabled.
    pub animations_enabled: bool,
    /// Low-end / battery-saver hardware toggle disabling heavy GPU shaders and animations.
    #[serde(default)]
    pub low_end_mode: bool,
    /// Manual `rust-glass` GPU quality tier override.
    #[serde(default)]
    pub gpu_quality: GpuQualityMode,
    /// Optional user-selected accent hex color (`#RRGGBB`).
    #[serde(default)]
    pub accent_hex: Option<String>,
    /// Selected backdrop source in Liquid Glass mode.
    #[serde(default)]
    pub backdrop_kind: BackdropKind,
    /// Optional path to a user-selected custom wallpaper image.
    #[serde(default)]
    pub custom_wallpaper_path: Option<String>,
    /// 1..=3 hex color stops for user-composed gradients.
    #[serde(default = "default_gradient_colors")]
    pub gradient_colors: Vec<String>,
    /// Custom gradient rotation angle in degrees `[0.0, 360.0]`.
    #[serde(default = "default_gradient_angle")]
    pub gradient_angle_deg: f32,
    /// Monochrome film grain overlay strength `[0.0, 1.0]`.
    #[serde(default = "default_gradient_grain")]
    pub gradient_grain: f32,
    /// Render web pages edge-to-edge without outer Liquid Glass viewport borders/insets.
    #[serde(default)]
    pub edge_to_edge_pages: bool,
}

impl GlassSettings {
    /// Opacity in `[0.0, 1.0]` (`0.0` maximally translucent .. `1.0` opaque).
    pub fn opacity_percent(&self) -> f32 {
        (1.0 - self.transparency).clamp(0.0, 1.0)
    }

    /// Updates surface transparency from a `[0.0, 1.0]` opacity value.
    pub fn set_opacity_percent(&mut self, opacity: f32) {
        self.transparency = (1.0 - opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    }
}

fn default_gradient_colors() -> Vec<String> {
    vec![
        "#0F172A".to_owned(),
        "#1D4ED8".to_owned(),
        "#BE185D".to_owned(),
    ]
}

fn default_gradient_angle() -> f32 {
    135.0
}

fn default_gradient_grain() -> f32 {
    0.16
}

impl Default for GlassSettings {
    fn default() -> Self {
        Self {
            intensity: 0.34,
            // Default to crisp optical edge-refracting Liquid Glass rather than matte frost.
            blur_strength: 0.16,
            transparency: 0.78,
            reflection_intensity: 0.88,
            reduced_transparency: false,
            animations_enabled: true,
            low_end_mode: false,
            gpu_quality: GpuQualityMode::Auto,
            accent_hex: None,
            backdrop_kind: BackdropKind::SystemWallpaper,
            custom_wallpaper_path: None,
            gradient_colors: default_gradient_colors(),
            gradient_angle_deg: default_gradient_angle(),
            gradient_grain: default_gradient_grain(),
            edge_to_edge_pages: false,
        }
    }
}

impl GlassSettings {
    /// Effective `GpuQualityMode`, forcing `Low` when `low_end_mode` is active.
    pub fn effective_gpu_quality(&self) -> GpuQualityMode {
        if self.low_end_mode {
            GpuQualityMode::Low
        } else {
            self.gpu_quality
        }
    }

    /// Clamp all normalized parameters into safe bounds.
    pub fn normalized(&self) -> Self {
        let mut colors: Vec<String> = self
            .gradient_colors
            .iter()
            .filter(|s| !s.trim().is_empty())
            .take(3)
            .cloned()
            .collect();
        if colors.is_empty() {
            colors = default_gradient_colors();
        }
        Self {
            intensity: self.intensity.clamp(0.0, 1.0),
            blur_strength: self.blur_strength.clamp(0.0, 1.0),
            transparency: self.transparency.clamp(0.0, 1.0),
            reflection_intensity: self.reflection_intensity.clamp(0.0, 1.0),
            reduced_transparency: self.reduced_transparency,
            animations_enabled: true,
            low_end_mode: self.low_end_mode,
            gpu_quality: self.gpu_quality,
            accent_hex: self.accent_hex.clone(),
            backdrop_kind: self.backdrop_kind,
            custom_wallpaper_path: self.custom_wallpaper_path.clone(),
            gradient_colors: colors,
            gradient_angle_deg: self.gradient_angle_deg.rem_euclid(360.0),
            gradient_grain: self.gradient_grain.clamp(0.0, 1.0),
            edge_to_edge_pages: self.edge_to_edge_pages,
        }
    }
}

/// Active panel displayed in the modular sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SidebarSection {
    #[default]
    Tabs,
    Bookmarks,
    History,
    Downloads,
    WebPanels,
    #[serde(other)]
    Unknown,
}

impl SidebarSection {
    pub fn normalized(self) -> Self {
        match self {
            Self::Unknown => Self::Tabs,
            other => other,
        }
    }
}

/// Sidebar configuration persisted across sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SidebarConfig {
    /// Whether the vertical sidebar subsystem is enabled (`false` = top-bar / horizontal tabs mode).
    #[serde(default = "default_true")]
    pub sidebar_enabled: bool,
    /// `true` = locked open beside compacted page; `false` = Compact hover overlay mode.
    pub visible: bool,
    /// Legacy alias preserved for compatibility.
    #[serde(default)]
    pub compact_show_top_bar: bool,
    /// Independent visibility for the top navigation & centered address bar (never auto-hidden).
    #[serde(default)]
    pub show_top_bar: bool,
    /// Horizontal tab strip right underneath the top address bar for non-sidebar workflows.
    #[serde(default)]
    pub show_top_tabs: bool,
    pub width: f32,
    pub default_section: SidebarSection,
    pub compact_tabs: bool,
}

impl Default for SidebarConfig {
    fn default() -> Self {
        Self {
            sidebar_enabled: true,
            visible: true,
            compact_show_top_bar: false,
            show_top_bar: false,
            show_top_tabs: false,
            width: 264.0,
            default_section: SidebarSection::Tabs,
            compact_tabs: false,
        }
    }
}

impl SidebarConfig {
    pub const MIN_WIDTH: f32 = 250.0;
    pub const MAX_WIDTH: f32 = 420.0;

    pub fn clamped_width(&self) -> f32 {
        self.width.clamp(Self::MIN_WIDTH, Self::MAX_WIDTH)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StartupBehavior {
    #[default]
    RestoreLastSession,
    OpenHomepage,
    OpenBlank,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NewTabBehavior {
    #[default]
    AetherStart,
    SearchEngineHome,
    BlankPage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSettings {
    pub search_engine_name: String,
    pub search_url_template: String,
    pub homepage: String,
    #[serde(default)]
    pub new_tab_behavior: NewTabBehavior,
    pub startup_behavior: StartupBehavior,
    pub restore_session: bool,
    /// Minutes of inactivity before background tabs automatically sleep (`0` disables auto-sleep).
    #[serde(default = "default_tab_sleep_minutes")]
    pub tab_sleep_minutes: u32,
    /// Enable smart domain + history + alias suggestions while typing in the search bar.
    #[serde(default = "default_true")]
    pub search_autocomplete_enabled: bool,
    /// Enable GPU hardware acceleration for Gecko WebRender, video decode, and compositor shaders.
    #[serde(default = "default_true")]
    pub hardware_acceleration: bool,
    /// Enable Developer Mode (Inspect Element, DevTools panel, F12/Ctrl+Shift+I/Ctrl+U shortcuts).
    #[serde(default)]
    pub developer_mode: bool,
}

fn default_tab_sleep_minutes() -> u32 {
    15
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            search_engine_name: "DuckDuckGo".to_owned(),
            search_url_template: "https://duckduckgo.com/?q={query}".to_owned(),
            homepage: "aether://home".to_owned(),
            new_tab_behavior: NewTabBehavior::AetherStart,
            startup_behavior: StartupBehavior::RestoreLastSession,
            restore_session: true,
            tab_sleep_minutes: default_tab_sleep_minutes(),
            search_autocomplete_enabled: true,
            hardware_acceleration: true,
            developer_mode: false,
        }
    }
}

impl BrowserSettings {
    /// Returns the clean homepage origin URL for the active search engine preset.
    pub fn search_engine_home_url(&self) -> String {
        match self.search_engine_name.as_str() {
            "DuckDuckGo" => "https://duckduckgo.com/".to_owned(),
            "Brave" => "https://search.brave.com/".to_owned(),
            "Startpage" => "https://www.startpage.com/".to_owned(),
            "Google" => "https://www.google.com/".to_owned(),
            "Ecosia" => "https://www.ecosia.org/".to_owned(),
            "Bing" => "https://www.bing.com/".to_owned(),
            _ => {
                if let Some((scheme, rest)) = self.search_url_template.split_once("://") {
                    let host = rest.split('/').next().unwrap_or("duckduckgo.com");
                    format!("{scheme}://{host}/")
                } else {
                    "https://duckduckgo.com/".to_owned()
                }
            }
        }
    }

    /// URL opened by `+` / `New Tab` according to user search engine / new-tab preference.
    pub fn resolve_new_tab_url(&self) -> String {
        match self.new_tab_behavior {
            NewTabBehavior::SearchEngineHome => self.search_engine_home_url(),
            NewTabBehavior::BlankPage => "about:blank".to_owned(),
            NewTabBehavior::AetherStart => "aether://home".to_owned(),
        }
    }

    /// URL opened by explicit `New Blank Tab` (`Ctrl+N`), following the same New Tab destination preference.
    pub fn resolve_blank_tab_url(&self) -> String {
        self.resolve_new_tab_url()
    }
}

pub fn search_engine_presets() -> [(&'static str, &'static str); 6] {
    [
        ("DuckDuckGo", "https://duckduckgo.com/?q={query}"),
        ("Brave", "https://search.brave.com/search?q={query}"),
        ("Startpage", "https://www.startpage.com/do/search?q={query}"),
        ("Google", "https://www.google.com/search?q={query}"),
        ("Ecosia", "https://www.ecosia.org/search?q={query}"),
        ("Bing", "https://www.bing.com/search?q={query}"),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CookiePolicy {
    AllowAll,
    #[default]
    BlockThirdParty,
    BlockAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDefaultDecision {
    #[default]
    Ask,
    Allow,
    Block,
}

impl PermissionDefaultDecision {
    pub fn as_pref_int(self) -> i32 {
        match self {
            Self::Ask => 0,
            Self::Allow => 1,
            Self::Block => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PermissionDefaults {
    #[serde(default)]
    pub location: PermissionDefaultDecision,
    #[serde(default)]
    pub camera: PermissionDefaultDecision,
    #[serde(default)]
    pub microphone: PermissionDefaultDecision,
    #[serde(default)]
    pub notifications: PermissionDefaultDecision,
    #[serde(default)]
    pub persistent_storage: PermissionDefaultDecision,
    #[serde(default)]
    pub midi: PermissionDefaultDecision,
    #[serde(default)]
    pub pointer_lock: PermissionDefaultDecision,
    #[serde(default)]
    pub xr: PermissionDefaultDecision,
    #[serde(default)]
    pub autoplay: PermissionDefaultDecision,
    #[serde(default)]
    pub popups: PermissionDefaultDecision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacySettings {
    pub cookie_policy: CookiePolicy,
    pub https_only: bool,
    pub private_browsing_default: bool,
    pub do_not_track: bool,
    #[serde(default = "default_true")]
    pub adblock_enabled: bool,
    #[serde(default = "default_true")]
    pub adblock_spoof_enabled: bool,
    #[serde(default = "default_true")]
    pub block_telemetry: bool,
    #[serde(default)]
    pub custom_adblock_rules: Vec<String>,
    #[serde(default)]
    pub adblock_site_exceptions: Vec<String>,
    #[serde(default)]
    pub permission_defaults: PermissionDefaults,
}

fn default_true() -> bool {
    true
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            cookie_policy: CookiePolicy::BlockThirdParty,
            https_only: true,
            private_browsing_default: false,
            do_not_track: true,
            adblock_enabled: true,
            adblock_spoof_enabled: true,
            block_telemetry: true,
            custom_adblock_rules: Vec::new(),
            adblock_site_exceptions: Vec::new(),
            permission_defaults: PermissionDefaults::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DownloadBehavior {
    #[default]
    SaveToDefault,
    AlwaysAsk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadsSettings {
    pub default_dir: PathBuf,
    pub behavior: DownloadBehavior,
}

impl Default for DownloadsSettings {
    fn default() -> Self {
        Self {
            default_dir: crate::platform::default_downloads_dir(),
            behavior: DownloadBehavior::SaveToDefault,
        }
    }
}

/// Tri-state browser experiment override matching `chrome://flags` / `edge://flags` / `about:config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FlagOverride {
    #[default]
    Default,
    Enabled,
    Disabled,
}

#[derive(Debug, Clone)]
pub struct FeatureFlagSpec {
    pub key: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub default_enabled: bool,
    pub gecko_pref: Option<(&'static str, bool)>,
}

pub fn feature_flag_catalog() -> &'static [FeatureFlagSpec] {
    &[
        FeatureFlagSpec {
            key: "ui.sidebar.compact_auto_hover",
            title: "Compact Sidebar Auto-Expand on Hover",
            description: "When Compact Mode is active, hover near the left edge to expand the sidebar (compressing page width) and collapse automatically when moving back to the page.",
            default_enabled: true,
            gecko_pref: None,
        },
        FeatureFlagSpec {
            key: "ui.liquid_glass.specular_refraction",
            title: "Liquid Glass Specular & Bevel Rim",
            description: "Enable refractive edge rim highlights and specular diagonal sheen across Aether Liquid Glass panels and floating controls.",
            default_enabled: true,
            gecko_pref: None,
        },
        FeatureFlagSpec {
            key: "gecko.privacy.strict_tracking_protection",
            title: "Gecko Enhanced Tracking & Cryptominer Protection",
            description: "Gecko `privacy.trackingprotection.enabled`: blocks known third-party tracking scripts, cryptominers, and cross-site social trackers.",
            default_enabled: true,
            gecko_pref: Some(("privacy.trackingprotection.enabled", false)),
        },
        FeatureFlagSpec {
            key: "gecko.privacy.resist_fingerprinting",
            title: "Resist Browser Fingerprinting",
            description: "Gecko `privacy.resistFingerprinting`: normalizes navigator, screen metrics, and canvas readback against fingerprinting.",
            default_enabled: false,
            gecko_pref: Some(("privacy.resistFingerprinting", false)),
        },
        FeatureFlagSpec {
            key: "gecko.privacy.beacon_disabled",
            title: "Disable Navigator.sendBeacon Ping Tracking",
            description: "Gecko `beacon.enabled` (inverted): blocks invisible analytics beacons on page unload.",
            default_enabled: true,
            gecko_pref: Some(("beacon.enabled", true)),
        },
        FeatureFlagSpec {
            key: "gecko.css.backdrop_filter",
            title: "CSS backdrop-filter Support",
            description: "Gecko `layout.css.backdrop-filter.enabled`: enables frosted glass and blur effects inside rendered web documents.",
            default_enabled: true,
            gecko_pref: Some(("layout.css.backdrop-filter.enabled", false)),
        },
        FeatureFlagSpec {
            key: "gecko.gfx.smooth_scroll",
            title: "Smooth Page Scrolling",
            description: "Gecko `general.smoothScroll`: interpolates wheel and keyboard scrolling inside web documents.",
            default_enabled: true,
            gecko_pref: Some(("general.smoothScroll", false)),
        },
        FeatureFlagSpec {
            key: "gecko.webgl.enabled",
            title: "WebGL 3D Canvas",
            description: "Gecko `webgl.disabled` (inverted): allow sites to render hardware/software WebGL scenes.",
            default_enabled: true,
            gecko_pref: Some(("webgl.disabled", true)),
        },
    ]
}

/// Isolated Gecko container space (`userContextId`) with separate cookies, storage & logins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerProfile {
    pub id: u32,
    pub name: String,
    pub color_hex: String,
    #[serde(default)]
    pub emoji: String,
    #[serde(default = "default_container_icon_key")]
    pub icon_key: String,
    #[serde(default = "default_profile_name")]
    pub assigned_profile: String,
}

/// Auto-routing rule mapping matching domains to a container (`e.g. github.com -> Work`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerRule {
    pub pattern: String,
    pub container_id: u32,
}

/// User-facing browser workspace separating groups/tabs & linked profile/container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    pub id: String,
    pub name: String,
    pub color_hex: String,
    #[serde(default)]
    pub container_id: u32,
    #[serde(default = "default_profile_name")]
    pub profile_name: String,
}

/// Top-level browser profile metadata assignable to workspaces and containers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserProfileEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub default_container_id: u32,
}

fn default_profile_name() -> String {
    "default".to_owned()
}

fn default_container_icon_key() -> String {
    "user".to_owned()
}

pub const CONTAINER_COLOR_PRESETS: &[&str] = &[
    "#3B82F6", "#8B5CF6", "#F59E0B", "#10B981", "#EC4899", "#06B6D4", "#EF4444", "#6366F1",
];

pub const CONTAINER_ICON_PRESETS: &[(&str, &str)] = &[
    ("globe", "Globe"),
    ("layers", "Work Layers"),
    ("star", "Star"),
    ("shield", "Shield"),
    ("lock", "Vault"),
    ("flash", "Flash"),
    ("heart", "Heart"),
    ("folder", "Folder"),
    ("calendar", "Calendar"),
    ("pin", "Pin"),
    ("flag", "Flag"),
    ("user", "Person"),
];

pub const CONTAINER_EMOJI_PRESETS: &[&str] = &[
    "🌐", "💼", "🛒", "🏦", "🔒", "⚡", "🎮", "📚", "🧪", "🎨", "🏠", "💬",
];

pub fn default_containers() -> Vec<ContainerProfile> {
    vec![
        ContainerProfile {
            id: 0,
            name: "Everyday".to_owned(),
            color_hex: "#3B82F6".to_owned(),
            emoji: "🌐".to_owned(),
            icon_key: "globe".to_owned(),
            assigned_profile: "default".to_owned(),
        },
        ContainerProfile {
            id: 2,
            name: "Work".to_owned(),
            color_hex: "#8B5CF6".to_owned(),
            emoji: "💼".to_owned(),
            icon_key: "layers".to_owned(),
            assigned_profile: "work".to_owned(),
        },
        ContainerProfile {
            id: 3,
            name: "Shopping".to_owned(),
            color_hex: "#F59E0B".to_owned(),
            emoji: "🛒".to_owned(),
            icon_key: "star".to_owned(),
            assigned_profile: "default".to_owned(),
        },
        ContainerProfile {
            id: 4,
            name: "Banking".to_owned(),
            color_hex: "#10B981".to_owned(),
            emoji: "🏦".to_owned(),
            icon_key: "shield".to_owned(),
            assigned_profile: "default".to_owned(),
        },
    ]
}

pub fn default_workspaces() -> Vec<WorkspaceConfig> {
    vec![
        WorkspaceConfig {
            id: "default".to_owned(),
            name: "Everyday".to_owned(),
            color_hex: "#3B82F6".to_owned(),
            container_id: 0,
            profile_name: "default".to_owned(),
        },
        WorkspaceConfig {
            id: "work".to_owned(),
            name: "Work".to_owned(),
            color_hex: "#8B5CF6".to_owned(),
            container_id: 2,
            profile_name: "work".to_owned(),
        },
    ]
}

pub fn default_profiles() -> Vec<BrowserProfileEntry> {
    vec![
        BrowserProfileEntry {
            id: "default".to_owned(),
            name: "Default Profile".to_owned(),
            default_container_id: 0,
        },
        BrowserProfileEntry {
            id: "work".to_owned(),
            name: "Work Profile".to_owned(),
            default_container_id: 2,
        },
    ]
}

fn default_active_workspace() -> String {
    "default".to_owned()
}

/// User-customizable Omnisearch alias rule (`@wiki query` -> URL template with `{query}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomSearchAlias {
    pub prefix: String,
    pub name: String,
    pub url_template: String,
    #[serde(default)]
    pub example: String,
}

pub fn default_search_aliases() -> Vec<CustomSearchAlias> {
    vec![
        CustomSearchAlias {
            prefix: "w/".to_owned(),
            name: "Wikipedia".to_owned(),
            url_template: "https://en.wikipedia.org/wiki/Special:Search?search={query}".to_owned(),
            example: "w/Quantum computing".to_owned(),
        },
        CustomSearchAlias {
            prefix: "y/".to_owned(),
            name: "YouTube".to_owned(),
            url_template: "https://www.youtube.com/results?search_query={query}".to_owned(),
            example: "y/WebGPU shaders".to_owned(),
        },
        CustomSearchAlias {
            prefix: "r/".to_owned(),
            name: "Reddit".to_owned(),
            url_template: "https://www.reddit.com/search/?q={query}".to_owned(),
            example: "r/rust".to_owned(),
        },
        CustomSearchAlias {
            prefix: "gh/".to_owned(),
            name: "GitHub".to_owned(),
            url_template: "https://github.com/search?q={query}".to_owned(),
            example: "gh/rust-glass".to_owned(),
        },
        CustomSearchAlias {
            prefix: "mdn/".to_owned(),
            name: "MDN Web Docs".to_owned(),
            url_template: "https://developer.mozilla.org/en-US/search?q={query}".to_owned(),
            example: "mdn/backdrop-filter".to_owned(),
        },
        CustomSearchAlias {
            prefix: "pkg/".to_owned(),
            name: "Crates.io".to_owned(),
            url_template: "https://crates.io/search?q={query}".to_owned(),
            example: "pkg/wgpu".to_owned(),
        },
        CustomSearchAlias {
            prefix: "d/".to_owned(),
            name: "DuckDuckGo".to_owned(),
            url_template: "https://duckduckgo.com/?q={query}".to_owned(),
            example: "d/privacy browser".to_owned(),
        },
        CustomSearchAlias {
            prefix: "g/".to_owned(),
            name: "Google".to_owned(),
            url_template: "https://www.google.com/search?q={query}".to_owned(),
            example: "g/weather forecast".to_owned(),
        },
    ]
}

/// Curated Liquid Glass appearance presets (switching frostiness, opacity, tint, and edge refraction together).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlassPreset {
    CrystalClear,
    AppleLiquid,
    FrostedMist,
    TintedStudio,
    SubtleVeil,
}

impl GlassPreset {
    pub const ALL: [Self; 5] = [
        Self::CrystalClear,
        Self::AppleLiquid,
        Self::FrostedMist,
        Self::TintedStudio,
        Self::SubtleVeil,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CrystalClear => "Crystal",
            Self::AppleLiquid => "Liquid",
            Self::FrostedMist => "Frosted",
            Self::TintedStudio => "Tinted",
            Self::SubtleVeil => "Subtle",
        }
    }

    pub fn apply_to(self, glass: &mut GlassSettings) {
        match self {
            Self::CrystalClear => {
                glass.blur_strength = 0.04;
                glass.set_opacity_percent(0.14);
                glass.intensity = 0.20;
                glass.reflection_intensity = 0.96;
            }
            Self::AppleLiquid => {
                let def = GlassSettings::default();
                glass.blur_strength = def.blur_strength;
                glass.transparency = def.transparency;
                glass.intensity = def.intensity;
                glass.reflection_intensity = def.reflection_intensity;
            }
            Self::FrostedMist => {
                glass.blur_strength = 0.78;
                glass.set_opacity_percent(0.42);
                glass.intensity = 0.52;
                glass.reflection_intensity = 0.46;
            }
            Self::TintedStudio => {
                glass.blur_strength = 0.28;
                glass.set_opacity_percent(0.58);
                glass.intensity = 0.76;
                glass.reflection_intensity = 0.72;
            }
            Self::SubtleVeil => {
                glass.blur_strength = 0.10;
                glass.set_opacity_percent(0.10);
                glass.intensity = 0.14;
                glass.reflection_intensity = 0.52;
            }
        }
    }

    pub fn matches(self, glass: &GlassSettings) -> bool {
        let mut target = glass.clone();
        self.apply_to(&mut target);
        (target.blur_strength - glass.blur_strength).abs() < 0.03
            && (target.transparency - glass.transparency).abs() < 0.03
            && (target.intensity - glass.intensity).abs() < 0.03
            && (target.reflection_intensity - glass.reflection_intensity).abs() < 0.03
    }
}

/// Release branch monitored by the built-in updater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UpdateChannel {
    Dev,
    Beta,
    #[default]
    Main,
}

impl UpdateChannel {
    pub const fn branch_name(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Beta => "beta",
            Self::Main => "main",
        }
    }

    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Dev => "Dev",
            Self::Beta => "Beta",
            Self::Main => "Stable (main)",
        }
    }

    /// Returns whether this channel updates by pulling & rebuilding source code rather than binary installers.
    pub const fn is_source_channel(self) -> bool {
        matches!(self, Self::Dev | Self::Beta)
    }

    /// Returns whether a GitHub release/tag matches this branch channel.
    pub fn allows_release(self, clean_ver: &str, github_prerelease: bool) -> bool {
        let lower = clean_ver.to_ascii_lowercase();
        match self {
            Self::Dev => true,
            Self::Beta => {
                !lower.contains("-alpha")
                    && !lower.contains("-dev")
                    && !lower.contains("-nightly")
                    && !lower.contains("-test")
            }
            Self::Main => {
                !github_prerelease
                    && !lower.contains("-alpha")
                    && !lower.contains("-beta")
                    && !lower.contains("-dev")
                    && !lower.contains("-rc")
                    && !lower.contains("-test")
                    && !lower.contains("-nightly")
            }
        }
    }
}

/// GitHub Release and branch update checker settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdaterSettings {
    #[serde(default = "default_true")]
    pub auto_check_on_startup: bool,
    #[serde(default)]
    pub channel: UpdateChannel,
    #[serde(default)]
    pub last_checked_at: Option<i64>,
    #[serde(default)]
    pub last_known_main_sha: Option<String>,
    #[serde(default)]
    pub last_known_shas: BTreeMap<String, String>,
    #[serde(default)]
    pub source_repo_dir: Option<String>,
}

impl Default for UpdaterSettings {
    fn default() -> Self {
        Self {
            auto_check_on_startup: true,
            channel: UpdateChannel::Main,
            last_checked_at: None,
            last_known_main_sha: None,
            last_known_shas: BTreeMap::new(),
            source_repo_dir: None,
        }
    }
}

/// Logical key token for customizable keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKey {
    Enter,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Char(char),
}

impl ShortcutKey {
    pub fn label(self) -> String {
        match self {
            Self::Enter => "Enter".to_owned(),
            Self::Escape => "Esc".to_owned(),
            Self::Tab => "Tab".to_owned(),
            Self::Space => "Space".to_owned(),
            Self::Backspace => "Backspace".to_owned(),
            Self::Delete => "Delete".to_owned(),
            Self::Left => "Left".to_owned(),
            Self::Right => "Right".to_owned(),
            Self::Up => "Up".to_owned(),
            Self::Down => "Down".to_owned(),
            Self::Home => "Home".to_owned(),
            Self::End => "End".to_owned(),
            Self::PageUp => "PageUp".to_owned(),
            Self::PageDown => "PageDown".to_owned(),
            Self::F1 => "F1".to_owned(),
            Self::F2 => "F2".to_owned(),
            Self::F3 => "F3".to_owned(),
            Self::F4 => "F4".to_owned(),
            Self::F5 => "F5".to_owned(),
            Self::F6 => "F6".to_owned(),
            Self::F7 => "F7".to_owned(),
            Self::F8 => "F8".to_owned(),
            Self::F9 => "F9".to_owned(),
            Self::F10 => "F10".to_owned(),
            Self::F11 => "F11".to_owned(),
            Self::F12 => "F12".to_owned(),
            Self::Char(' ') => "Space".to_owned(),
            Self::Char(c) => c.to_ascii_uppercase().to_string(),
        }
    }
}

/// Bound modifier + key chord for a [`ShortcutAction`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: ShortcutKey,
}

impl ShortcutBinding {
    pub const fn new(command: bool, shift: bool, alt: bool, key: ShortcutKey) -> Self {
        Self {
            command,
            shift,
            alt,
            key,
        }
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.command {
            parts.push(
                if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Ctrl"
                }
                .to_owned(),
            );
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        if self.alt {
            parts.push(
                if cfg!(target_os = "macos") {
                    "Option"
                } else {
                    "Alt"
                }
                .to_owned(),
            );
        }
        parts.push(self.key.label());
        parts.join("+")
    }
}

/// Customizable browser keyboard shortcut actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutAction {
    NewTab,
    NewBlankTab,
    NewPrivateTab,
    RestoreClosedTab,
    CloseTab,
    DuplicateTab,
    NextTab,
    PrevTab,
    SwitchTab1,
    SwitchTab2,
    SwitchTab3,
    SwitchTab4,
    SwitchTab5,
    SwitchTab6,
    SwitchTab7,
    SwitchTab8,
    SwitchLastTab,
    FocusAddressBar,
    Reload,
    HardReload,
    GoBack,
    GoForward,
    GoHome,
    BookmarkPage,
    PinTab,
    ToggleFind,
    FindNext,
    FindPrev,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleFullscreen,
    ToggleSidebar,
    OpenBookmarks,
    OpenHistory,
    OpenDownloads,
    SavePageAs,
    ToggleDevTools,
    OpenWebConsole,
    ViewPageSource,
    OpenSettings,
    QuitApp,
}

impl ShortcutAction {
    pub const ALL: &'static [ShortcutAction] = &[
        Self::ToggleFind,
        Self::FindNext,
        Self::FindPrev,
        Self::NewTab,
        Self::NewBlankTab,
        Self::NewPrivateTab,
        Self::RestoreClosedTab,
        Self::CloseTab,
        Self::DuplicateTab,
        Self::NextTab,
        Self::PrevTab,
        Self::SwitchTab1,
        Self::SwitchTab2,
        Self::SwitchTab3,
        Self::SwitchTab4,
        Self::SwitchTab5,
        Self::SwitchTab6,
        Self::SwitchTab7,
        Self::SwitchTab8,
        Self::SwitchLastTab,
        Self::FocusAddressBar,
        Self::Reload,
        Self::HardReload,
        Self::GoBack,
        Self::GoForward,
        Self::GoHome,
        Self::BookmarkPage,
        Self::PinTab,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ZoomReset,
        Self::ToggleFullscreen,
        Self::ToggleSidebar,
        Self::OpenBookmarks,
        Self::OpenHistory,
        Self::OpenDownloads,
        Self::SavePageAs,
        Self::ToggleDevTools,
        Self::OpenWebConsole,
        Self::ViewPageSource,
        Self::OpenSettings,
        Self::QuitApp,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::ToggleFind => "Toggle Find in Page",
            Self::FindNext => "Find Next Match",
            Self::FindPrev => "Find Previous Match",
            Self::NewTab => "Open Command Launcher / New Tab",
            Self::NewBlankTab => "Open New Blank Tab",
            Self::NewPrivateTab => "Open Private Tab",
            Self::RestoreClosedTab => "Reopen Last Closed Tab",
            Self::CloseTab => "Close Current Tab",
            Self::DuplicateTab => "Duplicate Current Tab",
            Self::NextTab => "Switch to Next Tab",
            Self::PrevTab => "Switch to Previous Tab",
            Self::SwitchTab1 => "Jump to Tab 1",
            Self::SwitchTab2 => "Jump to Tab 2",
            Self::SwitchTab3 => "Jump to Tab 3",
            Self::SwitchTab4 => "Jump to Tab 4",
            Self::SwitchTab5 => "Jump to Tab 5",
            Self::SwitchTab6 => "Jump to Tab 6",
            Self::SwitchTab7 => "Jump to Tab 7",
            Self::SwitchTab8 => "Jump to Tab 8",
            Self::SwitchLastTab => "Jump to Last Tab",
            Self::FocusAddressBar => "Focus Address Bar",
            Self::Reload => "Reload Page",
            Self::HardReload => "Hard Reload (Bypass Cache)",
            Self::GoBack => "Navigate Back",
            Self::GoForward => "Navigate Forward",
            Self::GoHome => "Open Homepage",
            Self::BookmarkPage => "Bookmark / Unbookmark Page",
            Self::PinTab => "Pin / Unpin Favorite Tab",
            Self::ZoomIn => "Zoom In",
            Self::ZoomOut => "Zoom Out",
            Self::ZoomReset => "Reset Zoom (100%)",
            Self::ToggleFullscreen => "Toggle Fullscreen Window",
            Self::ToggleSidebar => "Toggle Sidebar",
            Self::OpenBookmarks => "Open Bookmarks Sidebar",
            Self::OpenHistory => "Open History Sidebar",
            Self::OpenDownloads => "Open Downloads Sidebar",
            Self::SavePageAs => "Save Page As…",
            Self::ToggleDevTools => "Toggle Developer Tools",
            Self::OpenWebConsole => "Open Web Console (Dev Mode)",
            Self::ViewPageSource => "View Page Source (Dev Mode)",
            Self::OpenSettings => "Open Browser Settings",
            Self::QuitApp => "Quit Aether Browser",
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            Self::ToggleFind | Self::FindNext | Self::FindPrev => "Search",
            Self::NewTab
            | Self::NewBlankTab
            | Self::NewPrivateTab
            | Self::RestoreClosedTab
            | Self::CloseTab
            | Self::DuplicateTab
            | Self::NextTab
            | Self::PrevTab
            | Self::SwitchTab1
            | Self::SwitchTab2
            | Self::SwitchTab3
            | Self::SwitchTab4
            | Self::SwitchTab5
            | Self::SwitchTab6
            | Self::SwitchTab7
            | Self::SwitchTab8
            | Self::SwitchLastTab
            | Self::PinTab => "Tabs",
            Self::FocusAddressBar
            | Self::Reload
            | Self::HardReload
            | Self::GoBack
            | Self::GoForward
            | Self::GoHome
            | Self::BookmarkPage => "Navigation",
            Self::ZoomIn | Self::ZoomOut | Self::ZoomReset | Self::ToggleFullscreen => "View",
            Self::ToggleSidebar
            | Self::OpenBookmarks
            | Self::OpenHistory
            | Self::OpenDownloads
            | Self::SavePageAs
            | Self::OpenSettings
            | Self::QuitApp => "Browser & Sidebar",
            Self::ToggleDevTools | Self::OpenWebConsole | Self::ViewPageSource => "Developer",
        }
    }

    pub fn default_binding(self) -> ShortcutBinding {
        use ShortcutKey as K;
        match self {
            Self::ToggleFind => ShortcutBinding::new(true, false, false, K::Char('f')),
            Self::FindNext => ShortcutBinding::new(false, false, false, K::F3),
            Self::FindPrev => ShortcutBinding::new(false, true, false, K::F3),
            Self::NewTab => ShortcutBinding::new(true, false, false, K::Char('t')),
            Self::NewBlankTab => ShortcutBinding::new(true, false, false, K::Char('n')),
            Self::NewPrivateTab => ShortcutBinding::new(true, true, false, K::Char('p')),
            Self::RestoreClosedTab => ShortcutBinding::new(true, true, false, K::Char('t')),
            Self::CloseTab => ShortcutBinding::new(true, false, false, K::Char('w')),
            Self::DuplicateTab => ShortcutBinding::new(true, true, false, K::Char('d')),
            Self::NextTab => ShortcutBinding::new(true, false, false, K::Tab),
            Self::PrevTab => ShortcutBinding::new(true, true, false, K::Tab),
            Self::SwitchTab1 => ShortcutBinding::new(true, false, false, K::Char('1')),
            Self::SwitchTab2 => ShortcutBinding::new(true, false, false, K::Char('2')),
            Self::SwitchTab3 => ShortcutBinding::new(true, false, false, K::Char('3')),
            Self::SwitchTab4 => ShortcutBinding::new(true, false, false, K::Char('4')),
            Self::SwitchTab5 => ShortcutBinding::new(true, false, false, K::Char('5')),
            Self::SwitchTab6 => ShortcutBinding::new(true, false, false, K::Char('6')),
            Self::SwitchTab7 => ShortcutBinding::new(true, false, false, K::Char('7')),
            Self::SwitchTab8 => ShortcutBinding::new(true, false, false, K::Char('8')),
            Self::SwitchLastTab => ShortcutBinding::new(true, false, false, K::Char('9')),
            Self::FocusAddressBar => ShortcutBinding::new(true, false, false, K::Char('l')),
            Self::Reload => ShortcutBinding::new(true, false, false, K::Char('r')),
            Self::HardReload => ShortcutBinding::new(true, true, false, K::Char('r')),
            Self::GoBack => ShortcutBinding::new(false, false, true, K::Left),
            Self::GoForward => ShortcutBinding::new(false, false, true, K::Right),
            Self::GoHome => ShortcutBinding::new(false, false, true, K::Home),
            Self::BookmarkPage => ShortcutBinding::new(true, false, false, K::Char('d')),
            Self::PinTab => ShortcutBinding::new(false, false, true, K::Char('p')),
            Self::ZoomIn => ShortcutBinding::new(true, false, false, K::Char('=')),
            Self::ZoomOut => ShortcutBinding::new(true, false, false, K::Char('-')),
            Self::ZoomReset => ShortcutBinding::new(true, false, false, K::Char('0')),
            Self::ToggleFullscreen => ShortcutBinding::new(false, false, false, K::F11),
            Self::ToggleSidebar => ShortcutBinding::new(true, false, false, K::Char('b')),
            Self::OpenBookmarks => ShortcutBinding::new(true, true, false, K::Char('o')),
            Self::OpenHistory => ShortcutBinding::new(true, false, false, K::Char('h')),
            Self::OpenDownloads => ShortcutBinding::new(true, false, false, K::Char('j')),
            Self::SavePageAs => ShortcutBinding::new(true, false, false, K::Char('s')),
            Self::ToggleDevTools => ShortcutBinding::new(false, false, false, K::F12),
            Self::OpenWebConsole => ShortcutBinding::new(true, true, false, K::Char('j')),
            Self::ViewPageSource => ShortcutBinding::new(true, false, false, K::Char('u')),
            Self::OpenSettings => ShortcutBinding::new(true, false, false, K::Char(',')),
            Self::QuitApp => ShortcutBinding::new(true, false, false, K::Char('q')),
        }
    }
}

pub fn default_shortcuts() -> BTreeMap<ShortcutAction, ShortcutBinding> {
    ShortcutAction::ALL
        .iter()
        .copied()
        .map(|a| (a, a.default_binding()))
        .collect()
}

/// Complete persisted browser configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub appearance_mode: AppearanceMode,
    pub glass: GlassSettings,
    pub sidebar: SidebarConfig,
    pub browser: BrowserSettings,
    pub privacy: PrivacySettings,
    pub downloads: DownloadsSettings,
    #[serde(default)]
    pub flags: BTreeMap<String, FlagOverride>,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default = "default_containers")]
    pub containers: Vec<ContainerProfile>,
    #[serde(default)]
    pub container_rules: Vec<ContainerRule>,
    #[serde(default = "default_workspaces")]
    pub workspaces: Vec<WorkspaceConfig>,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<BrowserProfileEntry>,
    #[serde(default = "default_active_workspace")]
    pub active_workspace_id: String,
    #[serde(default)]
    pub pinned_extensions: Vec<String>,
    #[serde(default = "default_search_aliases")]
    pub search_aliases: Vec<CustomSearchAlias>,
    #[serde(default)]
    pub hardware_tuned: bool,
    #[serde(default)]
    pub updater: UpdaterSettings,
    #[serde(default = "default_shortcuts")]
    pub shortcuts: BTreeMap<ShortcutAction, ShortcutBinding>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            appearance_mode: AppearanceMode::DefaultExp,
            glass: GlassSettings::default(),
            sidebar: SidebarConfig::default(),
            browser: BrowserSettings::default(),
            privacy: PrivacySettings::default(),
            downloads: DownloadsSettings::default(),
            flags: BTreeMap::new(),
            onboarding_completed: false,
            containers: default_containers(),
            container_rules: Vec::new(),
            workspaces: default_workspaces(),
            profiles: default_profiles(),
            active_workspace_id: default_active_workspace(),
            pinned_extensions: Vec::new(),
            search_aliases: default_search_aliases(),
            hardware_tuned: false,
            updater: UpdaterSettings::default(),
            shortcuts: default_shortcuts(),
        }
    }
}

impl AppConfig {
    pub fn shortcut(&self, action: ShortcutAction) -> ShortcutBinding {
        self.shortcuts
            .get(&action)
            .copied()
            .unwrap_or_else(|| action.default_binding())
    }

    pub fn set_shortcut(&mut self, action: ShortcutAction, binding: ShortcutBinding) {
        let prev = self.shortcut(action);
        if let Some(other) = ShortcutAction::ALL
            .iter()
            .copied()
            .find(|&a| a != action && self.shortcut(a) == binding)
        {
            self.shortcuts.insert(other, prev);
        }
        self.shortcuts.insert(action, binding);
    }

    pub fn reset_shortcut(&mut self, action: ShortcutAction) {
        let def = action.default_binding();
        self.set_shortcut(action, def);
    }

    pub fn is_binding_in_use(&self, binding: &ShortcutBinding) -> bool {
        ShortcutAction::ALL
            .iter()
            .any(|&a| &self.shortcut(a) == binding)
    }

    pub fn flag_state(&self, key: &str) -> FlagOverride {
        self.flags
            .get(key)
            .copied()
            .unwrap_or(FlagOverride::Default)
    }

    pub fn is_flag_enabled(&self, key: &str) -> bool {
        let override_val = self.flag_state(key);
        let default_val = feature_flag_catalog()
            .iter()
            .find(|f| f.key == key)
            .is_some_and(|f| f.default_enabled);
        match override_val {
            FlagOverride::Default => default_val,
            FlagOverride::Enabled => true,
            FlagOverride::Disabled => false,
        }
    }

    pub fn gecko_bool_prefs(&self) -> BTreeMap<String, bool> {
        let mut prefs = BTreeMap::new();
        for spec in feature_flag_catalog() {
            if let Some((pref_name, inverted)) = spec.gecko_pref {
                let enabled = self.is_flag_enabled(spec.key);
                prefs.insert(
                    pref_name.to_owned(),
                    if inverted { !enabled } else { enabled },
                );
            }
        }
        // Always enforce zero Mozilla telemetry when privacy telemetry block is active.
        if self.privacy.block_telemetry {
            prefs.insert("toolkit.telemetry.enabled".to_owned(), false);
            prefs.insert("toolkit.telemetry.unified".to_owned(), false);
            prefs.insert("datareporting.healthreport.uploadEnabled".to_owned(), false);
            prefs.insert(
                "datareporting.policy.dataSubmissionEnabled".to_owned(),
                false,
            );
            prefs.insert("app.normandy.enabled".to_owned(), false);
            prefs.insert("app.shield.optoutstudies.enabled".to_owned(), false);
            prefs.insert("network.prefetch-next".to_owned(), false);
            prefs.insert("network.dns.disablePrefetch".to_owned(), true);
        }
        prefs.insert("devtools.inspector.enabled".to_owned(), true);
        prefs.insert("devtools.webconsole.enabled".to_owned(), true);
        prefs.insert(
            "devtools.chrome.enabled".to_owned(),
            self.browser.developer_mode,
        );
        prefs.insert(
            "dom.disable_open_during_load".to_owned(),
            self.privacy.permission_defaults.popups == PermissionDefaultDecision::Block,
        );
        prefs.insert(
            "dom.webmidi.enabled".to_owned(),
            self.privacy.permission_defaults.midi != PermissionDefaultDecision::Block,
        );
        prefs.insert(
            "full-screen-api.pointer-lock.enabled".to_owned(),
            self.privacy.permission_defaults.pointer_lock != PermissionDefaultDecision::Block,
        );
        prefs.insert(
            "devtools.debugger.remote-enabled".to_owned(),
            self.browser.developer_mode,
        );
        // Modern & legacy CSS compatibility + SpiderMonkey JIT / HTTP/3 / animation defaults.
        prefs.insert("layout.css.backdrop-filter.enabled".to_owned(), true);
        prefs.insert("layout.css.backdrop-filter.force-enabled".to_owned(), true);
        prefs.insert(
            "layout.css.webkit-fill-available.all-size-properties.enabled".to_owned(),
            true,
        );
        prefs.insert(
            "layout.css.scroll-driven-animations.enabled".to_owned(),
            true,
        );
        prefs.insert(
            "layout.css.grid-template-masonry-value.enabled".to_owned(),
            true,
        );
        prefs.insert("layout.css.view-transitions.enabled".to_owned(), true);
        prefs.insert(
            "layout.css.starting-style-at-rules.enabled".to_owned(),
            true,
        );
        prefs.insert("layout.css.at-scope.enabled".to_owned(), true);
        prefs.insert("layout.css.anchor-positioning.enabled".to_owned(), true);
        prefs.insert("layout.css.relative-color-syntax.enabled".to_owned(), true);
        prefs.insert("layout.css.light-dark.images.enabled".to_owned(), true);
        prefs.insert("layout.css.zoom.enabled".to_owned(), true);
        prefs.insert("toolkit.cosmeticAnimations.enabled".to_owned(), true);
        prefs.insert("general.smoothScroll.msdPhysics.enabled".to_owned(), true);
        prefs.insert("apz.overscroll.enabled".to_owned(), true);
        prefs.insert("javascript.options.ion".to_owned(), true);
        prefs.insert("javascript.options.baselinejit".to_owned(), true);
        prefs.insert("javascript.options.wasm_optimizingjit".to_owned(), true);
        prefs.insert("network.http.http3.enable".to_owned(), true);
        // Hardware acceleration preference synced to Gecko WebRender & media decode.
        let hw = self.browser.hardware_acceleration && !self.glass.low_end_mode;
        prefs.insert("layers.acceleration.disabled".to_owned(), !hw);
        prefs.insert("gfx.webrender.all".to_owned(), hw);
        prefs.insert("gfx.webrender.software".to_owned(), !hw);
        prefs.insert("layers.gpu-process.enabled".to_owned(), hw);
        prefs.insert("media.hardware-video-decoding.enabled".to_owned(), hw);
        prefs
    }

    /// Integer Gecko preferences synced on apply (theme color-scheme override + animations + frame rate cap).
    pub fn gecko_int_prefs(&self, effective_dark: bool) -> BTreeMap<String, i32> {
        let mut prefs = BTreeMap::new();
        // `0` = prefer dark color-scheme, `1` = prefer light color-scheme (`layout.css.prefers-color-scheme.content-override`).
        let scheme = if effective_dark { 0 } else { 1 };
        prefs.insert(
            "layout.css.prefers-color-scheme.content-override".to_owned(),
            scheme,
        );
        prefs.insert("browser.theme.content-theme".to_owned(), scheme);
        prefs.insert(
            "ui.systemUsesDarkTheme".to_owned(),
            if effective_dark { 1 } else { 0 },
        );
        // Guarantee CSS animations, transitions, hover queries (`hover: hover`, `pointer: fine`) work cleanly.
        prefs.insert("ui.prefersReducedMotion".to_owned(), 0);
        prefs.insert("ui.primaryPointerCapabilities".to_owned(), 6);
        prefs.insert("ui.allPointerCapabilities".to_owned(), 6);
        prefs.insert("ui.pointingDeviceKinds".to_owned(), 1);
        prefs.insert("ui.panelAnimations".to_owned(), 1);
        prefs.insert("ui.swipeAnimationEnabled".to_owned(), 1);
        prefs.insert("ui.scrollbarDisplayOnMouseMove".to_owned(), 1);
        // Cap refresh rate to 60 Hz on Low-End mode; use native display VSync (`-1`) otherwise (never `0` ASAP stress mode).
        prefs.insert(
            "layout.frame_rate".to_owned(),
            if self.glass.low_end_mode { 60 } else { -1 },
        );
        prefs.insert(
            "permissions.default.geo".to_owned(),
            self.privacy.permission_defaults.location.as_pref_int(),
        );
        prefs.insert(
            "permissions.default.camera".to_owned(),
            self.privacy.permission_defaults.camera.as_pref_int(),
        );
        prefs.insert(
            "permissions.default.microphone".to_owned(),
            self.privacy.permission_defaults.microphone.as_pref_int(),
        );
        prefs.insert(
            "permissions.default.desktop-notification".to_owned(),
            self.privacy.permission_defaults.notifications.as_pref_int(),
        );
        prefs.insert(
            "permissions.default.xr".to_owned(),
            self.privacy.permission_defaults.xr.as_pref_int(),
        );
        prefs.insert(
            "aether.perm.default.persistent-storage".to_owned(),
            self.privacy
                .permission_defaults
                .persistent_storage
                .as_pref_int(),
        );
        prefs.insert(
            "aether.perm.default.midi".to_owned(),
            self.privacy.permission_defaults.midi.as_pref_int(),
        );
        prefs.insert(
            "aether.perm.default.pointerLock".to_owned(),
            self.privacy.permission_defaults.pointer_lock.as_pref_int(),
        );
        prefs.insert(
            "media.autoplay.default".to_owned(),
            match self.privacy.permission_defaults.autoplay {
                PermissionDefaultDecision::Allow => 0,
                PermissionDefaultDecision::Ask => 1,
                PermissionDefaultDecision::Block => 5,
            },
        );
        prefs
    }
}

/// Internal browser pages (`aether://home`, `aether://settings`, `aether://flags`, `aether://extensions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalPage {
    Home,
    Settings,
    Flags,
    Extensions,
}

pub fn parse_internal_page(url: &str) -> Option<InternalPage> {
    let lower = url.trim().to_ascii_lowercase();
    let base = lower.split(['?', '#']).next().unwrap_or(&lower);
    match base {
        "aether://home" | "aether://newtab" | "about:home" | "about:newtab" => {
            Some(InternalPage::Home)
        }
        "aether://settings" | "about:settings" | "about:preferences" => {
            Some(InternalPage::Settings)
        }
        "aether://flags" | "about:flags" | "about:config" => Some(InternalPage::Flags),
        "aether://extensions" | "about:addons" => Some(InternalPage::Extensions),
        _ => None,
    }
}

/// Resolve user-defined and built-in Omnisearch aliases (`@wiki query`, `@red rust`, `r/rust`).
pub fn resolve_custom_alias(
    trimmed: &str,
    custom_aliases: &[CustomSearchAlias],
) -> Option<(String, String)> {
    let lower = trimmed.to_ascii_lowercase();
    for alias in custom_aliases {
        let p = alias.prefix.trim();
        if p.is_empty() {
            continue;
        }
        let pl = p.to_ascii_lowercase();
        let exact_match = lower == pl;
        let has_sep = pl.ends_with('/') || pl.ends_with(':');
        let arg_match = if has_sep {
            lower.starts_with(&pl)
        } else {
            lower.starts_with(&pl)
                && trimmed[p.len()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace)
        };
        if exact_match || arg_match {
            let query = trimmed[p.len()..].trim();
            if query.is_empty() {
                let base = alias
                    .url_template
                    .split('/')
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("/");
                return Some((alias.name.clone(), format!("{base}/")));
            }
            if (pl == "@red" || pl == "r/")
                && !query.chars().any(char::is_whitespace)
                && !query.contains('/')
            {
                return Some((
                    alias.name.clone(),
                    format!("https://www.reddit.com/r/{query}/"),
                ));
            }
            if pl == "gh/" && query.contains('/') && !query.chars().any(char::is_whitespace) {
                return Some((alias.name.clone(), format!("https://github.com/{query}")));
            }
            let encoded = percent_encode_query(query);
            let url = if alias.url_template.contains("{query}") {
                alias.url_template.replace("{query}", &encoded)
            } else {
                format!("{}{}", alias.url_template, encoded)
            };
            return Some((alias.name.clone(), url));
        }
    }
    resolve_alias_navigation(trimmed).map(|(n, u)| (n.to_owned(), u))
}

/// Convert omnibox user input with custom Omnisearch aliases into a URL or search query URL.
pub fn resolve_navigation_input_with_aliases(
    raw: &str,
    settings: &BrowserSettings,
    custom_aliases: &[CustomSearchAlias],
) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return settings.homepage.clone();
    }
    if let Some(page) = parse_internal_page(trimmed) {
        return match page {
            InternalPage::Home => "aether://home".to_owned(),
            InternalPage::Settings => "aether://settings".to_owned(),
            InternalPage::Flags => "aether://flags".to_owned(),
            InternalPage::Extensions => "aether://extensions".to_owned(),
        };
    }
    if let Some((_name, alias_url)) = resolve_custom_alias(trimmed, custom_aliases) {
        return alias_url;
    }
    resolve_navigation_input(trimmed, settings)
}

/// Resolve bang/slash search aliases (`w/1940`, `y/...`, `r/Minecraft`).
pub fn resolve_alias_navigation(trimmed: &str) -> Option<(&'static str, String)> {
    let lower = trimmed.to_ascii_lowercase();
    let extract = |prefix_len: usize| trimmed[prefix_len..].trim();

    if lower.starts_with("w/") || lower.starts_with("wiki/") {
        let len = if lower.starts_with("wiki/") { 5 } else { 2 };
        let q = extract(len);
        return Some((
            "Wikipedia",
            if q.is_empty() {
                "https://en.wikipedia.org/".to_owned()
            } else {
                format!(
                    "https://en.wikipedia.org/wiki/Special:Search?search={}",
                    percent_encode_query(q)
                )
            },
        ));
    }
    if lower.starts_with("y/") || lower.starts_with("yt/") {
        let len = if lower.starts_with("yt/") { 3 } else { 2 };
        let q = extract(len);
        return Some((
            "YouTube",
            if q.is_empty() {
                "https://www.youtube.com/".to_owned()
            } else {
                format!(
                    "https://www.youtube.com/results?search_query={}",
                    percent_encode_query(q)
                )
            },
        ));
    }
    if lower.starts_with("r/") {
        let q = extract(2);
        return Some((
            "Reddit",
            if q.is_empty() {
                "https://www.reddit.com/".to_owned()
            } else if !q.chars().any(char::is_whitespace) && !q.contains('/') {
                format!("https://www.reddit.com/r/{q}/")
            } else {
                format!(
                    "https://www.reddit.com/search/?q={}",
                    percent_encode_query(q)
                )
            },
        ));
    }
    if lower.starts_with("gh/") {
        let q = extract(3);
        return Some((
            "GitHub",
            if q.is_empty() {
                "https://github.com/".to_owned()
            } else if q.contains('/') && !q.chars().any(char::is_whitespace) {
                format!("https://github.com/{q}")
            } else {
                format!("https://github.com/search?q={}", percent_encode_query(q))
            },
        ));
    }
    if lower.starts_with("g/") {
        let q = extract(2);
        return Some((
            "Google",
            if q.is_empty() {
                "https://www.google.com/".to_owned()
            } else {
                format!(
                    "https://www.google.com/search?q={}",
                    percent_encode_query(q)
                )
            },
        ));
    }
    if lower.starts_with("d/") {
        let q = extract(2);
        return Some((
            "DuckDuckGo",
            if q.is_empty() {
                "https://duckduckgo.com/".to_owned()
            } else {
                format!("https://duckduckgo.com/?q={}", percent_encode_query(q))
            },
        ));
    }
    if lower.starts_with("mdn/") {
        let q = extract(4);
        return Some((
            "MDN Web Docs",
            if q.is_empty() {
                "https://developer.mozilla.org/".to_owned()
            } else {
                format!(
                    "https://developer.mozilla.org/en-US/search?q={}",
                    percent_encode_query(q)
                )
            },
        ));
    }
    if lower.starts_with("tw/") {
        let q = extract(3);
        return Some((
            "Twitch",
            if q.is_empty() {
                "https://www.twitch.tv/".to_owned()
            } else {
                format!(
                    "https://www.twitch.tv/search?term={}",
                    percent_encode_query(q)
                )
            },
        ));
    }
    if lower.starts_with("pkg/") {
        let q = extract(4);
        return Some((
            "Crates.io",
            if q.is_empty() {
                "https://crates.io/".to_owned()
            } else {
                format!("https://crates.io/search?q={}", percent_encode_query(q))
            },
        ));
    }
    if lower.starts_with("a/") {
        let q = extract(2);
        return Some((
            "Amazon",
            if q.is_empty() {
                "https://www.amazon.com/".to_owned()
            } else {
                format!("https://www.amazon.com/s?k={}", percent_encode_query(q))
            },
        ));
    }
    if lower.starts_with("b/") {
        let q = extract(2);
        return Some((
            "Bing",
            if q.is_empty() {
                "https://www.bing.com/".to_owned()
            } else {
                format!("https://www.bing.com/search?q={}", percent_encode_query(q))
            },
        ));
    }
    if lower.starts_with("maps/") {
        let q = extract(5);
        return Some((
            "OpenStreetMap",
            if q.is_empty() {
                "https://www.openstreetmap.org/".to_owned()
            } else {
                format!(
                    "https://www.openstreetmap.org/search?query={}",
                    percent_encode_query(q)
                )
            },
        ));
    }
    None
}

/// Match a navigated URL against configured Container auto-routing domain patterns.
pub fn resolve_container_for_url(url: &str, rules: &[ContainerRule]) -> Option<u32> {
    let lower = url.trim().to_ascii_lowercase();
    let without_scheme = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host_port = without_scheme.split(['/', '?', '#']).next()?;
    let host = host_port.split(':').next()?.trim();
    if host.is_empty() {
        return None;
    }
    for rule in rules {
        let pat = rule
            .pattern
            .trim()
            .to_ascii_lowercase()
            .trim_start_matches("*.")
            .to_owned();
        if pat.is_empty() {
            continue;
        }
        if host == pat || host.ends_with(&format!(".{pat}")) {
            return Some(rule.container_id);
        }
    }
    None
}

/// Convert omnibox user input into an absolute URL or a search query URL.
pub fn resolve_navigation_input(raw: &str, settings: &BrowserSettings) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return settings.homepage.clone();
    }

    if let Some(page) = parse_internal_page(trimmed) {
        return match page {
            InternalPage::Home => "aether://home".to_owned(),
            InternalPage::Settings => "aether://settings".to_owned(),
            InternalPage::Flags => "aether://flags".to_owned(),
            InternalPage::Extensions => "aether://extensions".to_owned(),
        };
    }

    if let Some((_name, alias_url)) = resolve_alias_navigation(trimmed) {
        return alias_url;
    }

    if let Some((scheme, _)) = trimmed.split_once("://")
        && !scheme.is_empty()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return trimmed.to_owned();
    }

    if trimmed.starts_with("about:") {
        return trimmed.to_owned();
    }

    let has_whitespace = trimmed.chars().any(char::is_whitespace);
    let looks_like_host = !has_whitespace
        && (trimmed.starts_with("localhost")
            || trimmed.starts_with("[::1]")
            || trimmed
                .split('/')
                .next()
                .is_some_and(|host| host.contains('.') && !host.starts_with('.')));

    if looks_like_host {
        let default_scheme = if trimmed.starts_with("localhost")
            || trimmed.starts_with("127.")
            || trimmed.starts_with("[::1]")
        {
            "http://"
        } else {
            "https://"
        };
        return format!("{default_scheme}{trimmed}");
    }

    let encoded = percent_encode_query(trimmed);
    settings.search_url_template.replace("{query}", &encoded)
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls_hosts_and_queries() {
        let settings = BrowserSettings::default();
        assert_eq!(
            resolve_navigation_input("https://mozilla.org/en-US/", &settings),
            "https://mozilla.org/en-US/"
        );
        assert_eq!(
            resolve_navigation_input("example.org/docs", &settings),
            "https://example.org/docs"
        );
        assert_eq!(
            resolve_navigation_input("localhost:8080/test", &settings),
            "http://localhost:8080/test"
        );
        assert_eq!(
            resolve_navigation_input("aether://settings", &settings),
            "aether://settings"
        );
        assert_eq!(
            resolve_navigation_input("about:config", &settings),
            "aether://flags"
        );
        assert_eq!(
            resolve_navigation_input("about:blank", &settings),
            "about:blank"
        );
        assert_eq!(
            resolve_navigation_input("rust gecko browser", &settings),
            "https://duckduckgo.com/?q=rust+gecko+browser"
        );
        assert_eq!(
            resolve_navigation_input("w/1940", &settings),
            "https://en.wikipedia.org/wiki/Special:Search?search=1940"
        );
        assert_eq!(
            resolve_navigation_input("y/Minecraft best hacks", &settings),
            "https://www.youtube.com/results?search_query=Minecraft+best+hacks"
        );
        assert_eq!(
            resolve_navigation_input("r/Minecraft", &settings),
            "https://www.reddit.com/r/Minecraft/"
        );

        let rules = vec![ContainerRule {
            pattern: "github.com".to_owned(),
            container_id: 2,
        }];
        assert_eq!(
            resolve_container_for_url("https://gist.github.com/user", &rules),
            Some(2)
        );
        assert_eq!(
            resolve_container_for_url("https://example.org/", &rules),
            None
        );
    }

    #[test]
    fn clamps_glass_and_sidebar_bounds() {
        let glass = GlassSettings {
            intensity: 2.5,
            blur_strength: -1.0,
            transparency: 0.4,
            reflection_intensity: 1.5,
            reduced_transparency: false,
            animations_enabled: true,
            ..GlassSettings::default()
        }
        .normalized();
        assert_eq!(glass.intensity, 1.0);
        assert_eq!(glass.blur_strength, 0.0);
        assert_eq!(glass.transparency, 0.4);
        assert_eq!(glass.reflection_intensity, 1.0);

        let sidebar = SidebarConfig {
            width: 999.0,
            ..Default::default()
        };
        assert_eq!(sidebar.clamped_width(), SidebarConfig::MAX_WIDTH);
    }

    #[test]
    fn privacy_settings_defaults_spoof_enabled_for_legacy_configs() -> serde_json::Result<()> {
        let legacy_json = r#"{
            "cookie_policy": "BlockThirdParty",
            "https_only": true,
            "private_browsing_default": false,
            "do_not_track": true,
            "adblock_enabled": true,
            "block_telemetry": true,
            "custom_adblock_rules": []
        }"#;
        let parsed: PrivacySettings = serde_json::from_str(legacy_json)?;
        assert!(parsed.adblock_spoof_enabled);
        assert!(parsed.adblock_site_exceptions.is_empty());
        Ok(())
    }

    #[test]
    fn shortcuts_support_customization_conflict_swap_and_reset() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.shortcut(ShortcutAction::ToggleFind).label(), "Ctrl+F");
        let original_reload = cfg.shortcut(ShortcutAction::Reload);
        let find_binding = cfg.shortcut(ShortcutAction::ToggleFind);

        // Assigning ToggleFind's binding to Reload swaps instead of duplicating.
        cfg.set_shortcut(ShortcutAction::Reload, find_binding);
        assert_eq!(cfg.shortcut(ShortcutAction::Reload), find_binding);
        assert_eq!(cfg.shortcut(ShortcutAction::ToggleFind), original_reload);

        // Resetting restores defaults cleanly.
        cfg.shortcuts = default_shortcuts();
        assert_eq!(
            cfg.shortcut(ShortcutAction::ToggleFind),
            ShortcutBinding::new(true, false, false, ShortcutKey::Char('f'))
        );
        assert_eq!(
            cfg.shortcut(ShortcutAction::ToggleFullscreen),
            ShortcutBinding::new(false, false, false, ShortcutKey::F11)
        );
    }

    #[test]
    fn new_tab_and_blank_tab_url_resolution_respects_duckduckgo_and_mode() {
        let mut settings = BrowserSettings::default();
        assert_eq!(settings.resolve_new_tab_url(), "aether://home");
        assert_eq!(settings.resolve_blank_tab_url(), "aether://home");

        // Choosing SearchEngineHome opens the selected search engine homepage for both New Tab and Ctrl+N.
        settings.new_tab_behavior = NewTabBehavior::SearchEngineHome;
        assert_eq!(settings.resolve_new_tab_url(), "https://duckduckgo.com/");
        assert_eq!(settings.resolve_blank_tab_url(), "https://duckduckgo.com/");

        settings.search_engine_name = "Brave".to_owned();
        settings.search_url_template = "https://search.brave.com/search?q={query}".to_owned();
        assert_eq!(settings.resolve_new_tab_url(), "https://search.brave.com/");
        assert_eq!(
            settings.resolve_blank_tab_url(),
            "https://search.brave.com/"
        );

        // Explicit BlankPage destination opens about:blank for both New Tab and Ctrl+N.
        settings.new_tab_behavior = NewTabBehavior::BlankPage;
        assert_eq!(settings.resolve_new_tab_url(), "about:blank");
        assert_eq!(settings.resolve_blank_tab_url(), "about:blank");
    }
}
