use crate::config::{SidebarConfig, SidebarSection};

/// Independent modular state for the Aether vertical sidebar.
#[derive(Debug, Clone)]
pub struct SidebarState {
    /// Whether the vertical sidebar is enabled (`false` = top-bar & horizontal tabs mode).
    pub sidebar_enabled: bool,
    /// When `true`, sidebar stays permanently visible (compacting website width).
    /// When `false`, Compact Mode is active (hover left edge to overlay without resizing websites).
    pub visible: bool,
    /// Legacy alias kept in sync with `show_top_bar`.
    pub compact_show_top_bar: bool,
    /// Independent toggle for showing the centered Top Address Bar (never auto-hidden).
    pub show_top_bar: bool,
    /// Show horizontal tab strip under the Top Address Bar when sidebar is disabled or requested.
    pub show_top_tabs: bool,
    /// Ephemeral hover expansion state active only when `sidebar_enabled && !visible`.
    pub hover_open: bool,
    pub width: f32,
    pub active_section: SidebarSection,
    pub default_section: SidebarSection,
    pub compact_tabs: bool,
    pub active_web_panel_id: Option<String>,
}

impl SidebarState {
    pub fn from_config(cfg: &SidebarConfig) -> Self {
        let def = cfg.default_section.normalized();
        Self {
            sidebar_enabled: cfg.sidebar_enabled,
            visible: cfg.visible,
            compact_show_top_bar: cfg.compact_show_top_bar || cfg.show_top_bar,
            show_top_bar: cfg.show_top_bar,
            show_top_tabs: cfg.show_top_tabs,
            hover_open: false,
            width: cfg.clamped_width(),
            active_section: def,
            default_section: def,
            compact_tabs: cfg.compact_tabs,
            active_web_panel_id: None,
        }
    }

    pub fn to_config(&self) -> SidebarConfig {
        SidebarConfig {
            sidebar_enabled: self.sidebar_enabled,
            visible: self.visible,
            compact_show_top_bar: self.show_top_bar,
            show_top_bar: self.show_top_bar,
            show_top_tabs: self.show_top_tabs,
            width: self
                .width
                .clamp(SidebarConfig::MIN_WIDTH, SidebarConfig::MAX_WIDTH),
            default_section: self.default_section.normalized(),
            compact_tabs: self.compact_tabs,
        }
    }

    pub fn toggle_visibility(&mut self) {
        if !self.sidebar_enabled {
            self.sidebar_enabled = true;
            self.visible = true;
        } else {
            self.visible = !self.visible;
        }
        self.hover_open = false;
    }

    pub fn set_width(&mut self, width: f32) {
        self.width = width.clamp(SidebarConfig::MIN_WIDTH, SidebarConfig::MAX_WIDTH);
    }

    pub fn select_section(&mut self, section: SidebarSection) {
        self.active_section = section.normalized();
    }
}
