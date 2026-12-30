use crate::browser::navigation::{SuggestionKind, build_omnibox_suggestions_with_aliases};
use crate::browser::{ExtensionInfo, TabLoadState};
use crate::config::{
    BrowserSettings, ContainerProfile, CustomSearchAlias, InternalPage, SidebarSection,
};
use crate::core::{AppCommand, AppState, SettingsAnchor};
use crate::storage::{BookmarkRecord, HistoryEntry};
use crate::ui::appearance::parse_hex_color;
use crate::ui::site_popup::{render_extensions_action_rows, render_site_privacy_popup};
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::material::Corner;
use rust_glass::paint::ImageId;
use rust_glass::prelude::*;
use rust_glass::widgets::menu::{MenuItem, context_menu};
use rust_glass::widgets::popup::{popup_below, popup_shown};
use rust_glass::widgets::text_edit::{TextEdit, focus_and_select_all};
use std::collections::HashMap;

#[derive(Clone)]
struct TopTabDrag(usize, String);

#[derive(Clone, Default)]
struct TopGroupRenameState {
    group_id: Option<String>,
    draft: String,
    needs_focus: bool,
    saw_focus: bool,
}

pub struct NavBarProps<'a> {
    pub rect: Rect,
    pub state: &'a AppState,
    pub sidebar_enabled: bool,
    pub sidebar_visible: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_loading: bool,
    pub is_secure: bool,
    pub internal_page: Option<InternalPage>,
    pub is_bookmarked: bool,
    pub private_mode: bool,
    pub active_container: Option<&'a ContainerProfile>,
    pub adblock_enabled: bool,
    pub adblock_spoof_enabled: bool,
    pub active_site_host: Option<String>,
    pub site_adblock_paused: bool,
    pub adblock_rule_count: usize,
    pub custom_adblock_count: usize,
    pub blocked_ads_count: u64,
    pub telemetry_blocked: bool,
    pub recent_blocked_hosts: &'a [String],
    pub extensions: &'a [ExtensionInfo],
    pub pinned_extensions: &'a [String],
    pub glass_active: bool,
    pub browser_settings: &'a BrowserSettings,
    pub custom_aliases: &'a [CustomSearchAlias],
    pub bookmarks: &'a [BookmarkRecord],
    pub history: &'a [HistoryEntry],
    pub host_favicons: &'a std::collections::HashMap<String, ImageId>,
    pub search_index_active: bool,
}

pub struct NavBarResult {
    pub commands: Vec<AppCommand>,
    pub url_field_id: Option<Id>,
    pub popup_open: bool,
    pub blocked_rects: Vec<Rect>,
}

pub struct AdblockPopupInfo<'a> {
    pub id_source: &'static str,
    pub adblock_enabled: bool,
    pub spoof_enabled: bool,
    pub active_host: Option<&'a str>,
    pub site_paused: bool,
    pub blocked_ads_count: u64,
    pub rule_count: usize,
    pub custom_rule_count: usize,
    pub telemetry_blocked: bool,
    pub recent_blocked_hosts: &'a [String],
}

/// Auto-reveal WinUI3-style floating top window bar that slides down only when hovering the top edge.
pub fn render_winui_hover_titlebar(
    ctx: &mut Context,
    reveal_t: f32,
    title: &str,
    container: Option<&ContainerProfile>,
    glass_active: bool,
) -> Option<Rect> {
    if reveal_t <= 0.02 {
        return None;
    }
    let w = (ctx.screen.size().x - 24.0).max(240.0);
    let bar_h = 36.0;
    let y = -bar_h + (bar_h + 6.0) * reveal_t;
    let bar_rect = Rect::from_min_size(vec2(12.0, y), vec2(w, bar_h));
    let _ = glass_active;

    Panel::new("aether-winui-titlebar", bar_rect)
        .corner(Corner::Radius(14.0))
        .padding(5.0)
        .order(Order::Window)
        .show(ctx, |ui| {
            let drag_w = (ui.available_width() - 126.0).max(80.0);
            let drag_rect =
                Rect::from_min_size(ui.max_rect.min, vec2(drag_w, ui.max_rect.height()));
            let drag_resp = ui.ctx.interact(
                Id::new("aether-winui-drag-area"),
                drag_rect,
                drag_rect,
                ui.layer,
                Sense::Drag,
            );
            if drag_resp.double_clicked {
                ui.ctx.toggle_maximize_window();
            } else if drag_resp.pressed {
                ui.ctx.drag_window();
            }

            ui.row_in_rect("aether-winui-row", ui.max_rect, |ui| {
                ui.spacing = 6.0;
                if let Some(c) = container
                    && c.id > 0
                {
                    let dot_col = crate::ui::appearance::parse_hex_color(&c.color_hex)
                        .unwrap_or(ui.ctx.theme.accent);
                    let icon = crate::ui::appearance::container_vector_icon(&c.icon_key);
                    let lbl = if c.emoji.trim().is_empty() {
                        c.name.clone()
                    } else {
                        format!("{} {}", c.emoji.trim(), c.name)
                    };
                    let badge = ui.add(
                        Button::new(&lbl)
                            .icon(icon)
                            .small()
                            .tinted(dot_col)
                            .static_press(),
                    );
                    let _ = badge;
                }
                let title_l = ui.layout_text(
                    title,
                    &TextStyle::new(12.0)
                        .weight(Weight::Semibold)
                        .truncate((drag_w - 110.0).max(40.0)),
                );
                let title_box = ui.allocate(vec2((drag_w - 100.0).max(40.0), 22.0));
                let title_col = ui.surface.text_color();
                ui.painter().text(
                    vec2(
                        title_box.min.x + 4.0,
                        title_box.center().y - title_l.size.y * 0.5,
                    ),
                    &title_l,
                    title_col,
                );

                ui.spacer();

                if ui
                    .add(
                        Button::icon_only(Icon::Minus)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .static_press(),
                    )
                    .on_hover_text(ui, "Minimize")
                    .clicked
                {
                    ui.ctx.minimize_window();
                }
                let max_tip = if ui.ctx.is_maximized() {
                    "Restore Down"
                } else {
                    "Maximize"
                };
                if ui
                    .add(
                        Button::icon_only(Icon::Window)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .static_press(),
                    )
                    .on_hover_text(ui, max_tip)
                    .clicked
                {
                    ui.ctx.toggle_maximize_window();
                }
                if ui
                    .add(
                        Button::icon_only(Icon::Close)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .tinted(Color::rgb(0.84, 0.22, 0.26))
                            .static_press(),
                    )
                    .on_hover_text(ui, "Close Aether")
                    .clicked
                {
                    ui.ctx.close_window();
                }
            });
        });

    Some(bar_rect)
}

/// Renders a refractive Liquid Glass popover showing active blocklists and tracker counts.
pub fn render_adblock_popup(
    ctx: &mut Context,
    anchor: Rect,
    info: AdblockPopupInfo<'_>,
    commands: &mut Vec<AppCommand>,
) -> bool {
    let pop_id = Id::new(info.id_source);
    let mut enabled = info.adblock_enabled;
    let mut spoof_enabled = info.spoof_enabled;

    popup_below(ctx, pop_id, anchor, Corner::Radius(8.0), 356.0, |ui| {
        ui.spacing = 10.0;
        ui.horizontal(|ui| {
            ui.spacing = 10.0;
            let badge = ui.allocate(Vec2::splat(32.0));
            let shield_col = if enabled && !info.site_paused {
                Color::rgb(0.88, 0.24, 0.36)
            } else {
                ui.surface.secondary_color()
            };
            {
                let mut p = ui.painter();
                p.fill(badge, Corner::Radius(10.0), shield_col.alpha(0.18));
                p.stroke(badge, Corner::Radius(10.0), 1.0, Color::white(0.28));
                p.icon(badge.center(), 17.0, Icon::Shield, shield_col);
            }
            ui.scope(|ui| {
                ui.spacing = 2.0;
                ui.strong("Adblock & Tracker Shield");
                ui.caption(if !enabled {
                    "Paused • Bypassing filters"
                } else if info.site_paused {
                    "Paused on this site"
                } else if spoof_enabled {
                    "Active • Spoofing Anti-Adblock"
                } else {
                    "Active • Filtering in Gecko"
                });
            });
            ui.spacer();
            if ui.add(Toggle::new(&mut enabled)).changed() {
                commands.push(AppCommand::SetAdblockEnabled(enabled));
            }
        });

        ui.horizontal(|ui| {
            ui.spacing = 8.0;
            ui.scope(|ui| {
                ui.spacing = 2.0;
                ui.label("Anti-Adblock Spoofing");
                ui.caption("Serve safe ad stubs & hide blocker probes");
            });
            ui.spacer();
            if ui.add(Toggle::new(&mut spoof_enabled)).changed() {
                commands.push(AppCommand::SetAdblockSpoofEnabled(spoof_enabled));
            }
        });

        if let Some(host) = info.active_host
            && !host.is_empty()
        {
            let btn_label = if info.site_paused {
                format!("Resume Shield on {host}")
            } else {
                format!("Pause Shield on {host}")
            };
            if ui
                .add(
                    Button::new(&btn_label)
                        .icon(Icon::Shield)
                        .small()
                        .static_press()
                        .width(ui.available_width()),
                )
                .clicked
            {
                commands.push(AppCommand::ToggleAdblockSiteException(host.to_owned()));
            }
        }

        ui.separator();

        ui.grid(2, 8.0, |ui, col| {
            if col == 0 {
                stat_tile(
                    ui,
                    &format!("{}", info.blocked_ads_count),
                    "Ads & trackers blocked",
                    Color::rgb(0.88, 0.24, 0.36),
                );
            } else {
                stat_tile(
                    ui,
                    &format!("{}", info.rule_count),
                    "Active filter rules",
                    ui.ctx.theme.accent,
                );
            }
        });

        ui.scope(|ui| {
            ui.spacing = 4.0;
            ui.caption("ACTIVE BLOCKLISTS");
            ui.horizontal(|ui| {
                ui.label("EasyList Core + EasyPrivacy");
                ui.spacer();
                ui.caption("Bundled");
            });
            ui.horizontal(|ui| {
                ui.label("Anti-Adblock Surrogates");
                ui.spacer();
                ui.caption(if info.spoof_enabled { "Active" } else { "Off" });
            });
            if info.custom_rule_count > 0 {
                ui.horizontal(|ui| {
                    ui.label("Custom User Filters");
                    ui.spacer();
                    ui.caption(&format!("{} rules", info.custom_rule_count));
                });
            }
            ui.horizontal(|ui| {
                ui.label("Mozilla Telemetry Pings");
                ui.spacer();
                ui.caption(if info.telemetry_blocked {
                    "Blocked"
                } else {
                    "Relaxed"
                });
            });
        });

        ui.separator();

        ui.scope(|ui| {
            ui.spacing = 4.0;
            ui.caption("RECENTLY BLOCKED HOSTS");
            if info.recent_blocked_hosts.is_empty() {
                ui.caption("No trackers or ad hosts blocked in this session yet.");
            } else {
                for host in info.recent_blocked_hosts.iter().take(5) {
                    ui.horizontal(|ui| {
                        ui.spacing = 6.0;
                        let dot = ui.allocate(Vec2::splat(8.0));
                        ui.painter()
                            .fill(dot, Corner::Capsule, Color::rgb(0.88, 0.24, 0.36));
                        ui.caption(host);
                    });
                }
            }
        });

        if ui
            .add(
                Button::new("Adblock & Privacy Settings")
                    .icon(Icon::Sliders)
                    .small()
                    .static_press()
                    .width(ui.available_width()),
            )
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenSettingsAnchored {
                anchor: SettingsAnchor::Adblock,
            });
        }
    });

    popup_shown(ctx, pop_id) || ctx.popup_open(pop_id)
}

/// Renders the separate Extensions Hamburger menu popover placed cleanly below its anchor.
pub fn render_extensions_menu_popup(
    ctx: &mut Context,
    id_source: &'static str,
    anchor: Rect,
    extensions: &[ExtensionInfo],
    pinned_extensions: &[String],
    commands: &mut Vec<AppCommand>,
) -> bool {
    let pop_id = Id::new(id_source);
    popup_below(ctx, pop_id, anchor, Corner::Radius(8.0), 396.0, |ui| {
        ui.spacing = 10.0;
        ui.horizontal(|ui| {
            ui.strong("Mozilla Extensions");
            ui.spacer();
            if ui
                .add(
                    Button::new("AMO Store")
                        .icon(Icon::Globe)
                        .small()
                        .prominent()
                        .static_press(),
                )
                .on_hover_text(ui, "Open addons.mozilla.org in Gecko")
                .clicked
            {
                ui.ctx.set_popup(pop_id, false);
                commands.push(AppCommand::OpenExtensionsMarketplace);
            }
        });
        ui.separator();

        render_extensions_action_rows(ui, pop_id, extensions, pinned_extensions, commands);

        ui.separator();
        if ui
            .add(
                Button::new("Manage Extensions (aether://extensions)")
                    .icon(Icon::Sliders)
                    .small()
                    .static_press()
                    .width(ui.available_width()),
            )
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenExtensionsPage);
        }
    });

    popup_shown(ctx, pop_id) || ctx.popup_open(pop_id)
}

#[allow(clippy::too_many_arguments)]
fn render_nav_more_menu_popup(
    ctx: &mut Context,
    anchor: Rect,
    state: &AppState,
    is_bookmarked: bool,
    sidebar_enabled: bool,
    commands: &mut Vec<AppCommand>,
) -> bool {
    let pop_id = Id::new("aether-nav-more-menu");
    popup_below(ctx, pop_id, anchor, Corner::Radius(8.0), 276.0, |ui| {
        ui.spacing = 4.0;
        if ui
            .add(MenuItem::new("New Tab (Ctrl+T)").icon(Icon::Plus))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::NewTab {
                url: None,
                private_mode: false,
            });
        }
        if ui
            .add(MenuItem::new("New Blank Tab (Ctrl+N)").icon(Icon::File))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::NewBlankTab);
        }
        if ui
            .add(MenuItem::new("New Private Tab (Ctrl+Shift+P)").icon(Icon::Incognito))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::NewTab {
                url: None,
                private_mode: true,
            });
        }
        ui.separator();
        let bm_label = if is_bookmarked {
            "Remove Bookmark (Ctrl+D)"
        } else {
            "Bookmark This Page (Ctrl+D)"
        };
        if ui.add(MenuItem::new(bm_label).icon(Icon::Bookmark)).clicked {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::ToggleBookmarkActive);
        }
        if ui
            .add(MenuItem::new("Save Page As… (Ctrl+Shift+Alt+S)").icon(Icon::Download))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::SavePageAs);
        }
        if ui
            .add(MenuItem::new("Bookmarks (Ctrl+Shift+O)").icon(Icon::Bookmark))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenSidebarAtSection(SidebarSection::Bookmarks));
        }
        if ui
            .add(MenuItem::new("History (Ctrl+H)").icon(Icon::Clock))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenSidebarAtSection(SidebarSection::History));
        }
        if ui
            .add(MenuItem::new("Downloads (Ctrl+J)").icon(Icon::Download))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenSidebarAtSection(SidebarSection::Downloads));
        }
        ui.separator();
        if ui
            .add(MenuItem::new("Extensions Manager").icon(Icon::Grid))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenExtensionsPage);
        }
        if ui
            .add(MenuItem::new("Mozilla Add-ons Store").icon(Icon::Globe))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenExtensionsMarketplace);
        }
        if ui
            .add(MenuItem::new("Find in Page (Ctrl+F)").icon(Icon::Search))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenFindBar);
        }
        if ui
            .add(MenuItem::new("Developer Tools (F12)").icon(Icon::Sliders))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenDevTools {
                tool_id: "inspector".to_owned(),
                inspect_element: false,
            });
        }
        if ui
            .add(MenuItem::new("Gecko Engine Flags").icon(Icon::Sliders))
            .clicked
        {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenSettingsPage { flags: true });
        }
        if ui.add(MenuItem::new("Settings").icon(Icon::Gear)).clicked {
            ui.ctx.set_popup(pop_id, false);
            commands.push(AppCommand::OpenSettingsPage { flags: false });
        }
        ui.separator();
        let sb_lbl = if !sidebar_enabled {
            "Enable Vertical Sidebar"
        } else if state.sidebar.visible {
            "Compact Sidebar (Ctrl+S)"
        } else {
            "Dock Sidebar Open (Ctrl+S)"
        };
        if ui.add(MenuItem::new(sb_lbl).icon(Icon::Sidebar)).clicked {
            ui.ctx.set_popup(pop_id, false);
            if !sidebar_enabled {
                commands.push(AppCommand::SetSidebarEnabled(true));
            } else {
                commands.push(AppCommand::ToggleSidebar);
            }
        }
    });
    popup_shown(ctx, pop_id) || ctx.popup_open(pop_id)
}

fn stat_tile(ui: &mut Ui, value: &str, label: &str, tint: Color) {
    let w = ui.available_width();
    let r = ui.allocate(vec2(w, 48.0));
    let text_col = ui.surface.text_color();
    let muted = ui.surface.secondary_color();
    let val_l = ui.layout_text(value, &TextStyle::new(18.0).weight(Weight::Bold));
    let cap_l = ui.layout_text(label, &TextStyle::new(10.5).truncate((w - 14.0).max(20.0)));
    let mut p = ui.painter();
    p.fill(r, Corner::Radius(12.0), tint.alpha(0.12));
    p.stroke(r, Corner::Radius(12.0), 1.0, tint.alpha(0.32));
    p.text(vec2(r.min.x + 10.0, r.min.y + 6.0), &val_l, text_col);
    p.text(vec2(r.min.x + 10.0, r.min.y + 28.0), &cap_l, muted);
}

/// Renders the geometrically centered floating top navigation & search bar.
pub fn render_nav_bar(
    ctx: &mut Context,
    props: NavBarProps<'_>,
    url_input: &mut String,
) -> NavBarResult {
    let mut commands = Vec::new();
    let mut url_field_id = None;
    let mut shield_anchor = None;
    let mut ext_anchor = None;
    let mut more_anchor = None;
    let mut site_anchor = None;
    let mut url_rect = None;
    let mut url_focused = false;
    let mut blocked_rects = vec![props.rect];
    let corner = Corner::Radius(18.0);
    let _ = props.glass_active;

    let nav_sug_idx_mem = Id::new("aether-nav-sug-idx");
    let nav_prev_q_mem = Id::new("aether-nav-sug-prev-q");
    let nav_focus_mem = Id::new("aether-nav-url-was-focused");
    let was_nav_url_focused: bool = ctx.get(nav_focus_mem);
    let mut nav_sug_idx: usize = ctx.get(nav_sug_idx_mem);
    let prev_q: String = ctx.get(nav_prev_q_mem);
    if prev_q != *url_input {
        nav_sug_idx = 0;
        ctx.set(nav_prev_q_mem, url_input.clone());
    }
    let prev_q_mem = Id::new("aether-nav-sug-prev-q");
    let prev_q: String = ctx.get(prev_q_mem);
    if *url_input != prev_q {
        nav_sug_idx = 0;
        ctx.set(prev_q_mem, url_input.clone());
    }
    let prev_drop_rect: Option<Rect> = ctx.get(Id::new("aether-nav-drop-rect"));
    let drop_pointer_hot =
        prev_drop_rect.is_some_and(|r| ctx.input.pointer.is_some_and(|p| r.contains(p)));
    let mut pre_suggestions = Vec::new();
    if (was_nav_url_focused || drop_pointer_hot)
        && props.browser_settings.search_autocomplete_enabled
        && !url_input.trim().is_empty()
    {
        pre_suggestions = build_omnibox_suggestions_with_aliases(
            url_input,
            props.browser_settings,
            props.custom_aliases,
            props.bookmarks,
            props.history,
            props.search_index_active,
        );
        if !pre_suggestions.is_empty() {
            let max_i = pre_suggestions.len() - 1;
            if was_nav_url_focused && ctx.input.take_key(Key::Down) {
                nav_sug_idx = (nav_sug_idx + 1).min(max_i);
            }
            if was_nav_url_focused && ctx.input.take_key(Key::Up) {
                nav_sug_idx = nav_sug_idx.saturating_sub(1);
            }
            nav_sug_idx = nav_sug_idx.min(max_i);
        } else {
            nav_sug_idx = 0;
        }
    } else {
        nav_sug_idx = 0;
    }
    ctx.set(nav_sug_idx_mem, nav_sug_idx);

    Panel::new("aether-nav-bar", props.rect)
        .corner(corner)
        .padding(6.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            let inner = ui.max_rect.shrink2(vec2(6.0, 0.0));
            let btn_sz = 29.0;
            let gap = 6.0;

            let shield_w = 56.0;
            let right_w = shield_w + gap * 2.0 + btn_sz * 2.0 + 4.0;
            let right_rect = Rect::from_min_size(
                vec2(
                    (inner.max.x - right_w).max(inner.min.x + 120.0),
                    inner.min.y,
                ),
                vec2(right_w, inner.height()),
            );

            // Left navigation cluster fixed allocation: Sidebar toggle + Back + Forward + Refresh always stay here.
            let extra_badge_w = if props.private_mode || props.active_container.is_some() {
                88.0
            } else {
                0.0
            };
            let left_w = btn_sz * 4.0 + gap * 3.0 + extra_badge_w;
            let left_rect = Rect::from_min_size(
                inner.min,
                vec2(
                    left_w.min((inner.width() - right_w - 180.0).max(96.0)),
                    inner.height(),
                ),
            );

            ui.in_rect("nav-left-cluster", left_rect, |ui| {
                ui.row_in_rect("nav-left-row", ui.max_rect, |ui| {
                    ui.spacing = gap;
                    let mut sidebar_btn = Button::icon_only(Icon::Sidebar)
                        .corner(Corner::Radius(9.0))
                        .small()
                        .static_press();
                    if props.sidebar_enabled && props.sidebar_visible {
                        sidebar_btn = sidebar_btn.selected(true);
                    }
                    if ui
                        .add(sidebar_btn)
                        .on_hover_text(
                            ui,
                            if !props.sidebar_enabled {
                                "Enable Vertical Sidebar"
                            } else if props.sidebar_visible {
                                "Switch to Hover Compact Sidebar (Ctrl+B)"
                            } else {
                                "Lock Sidebar Open (Ctrl+B)"
                            },
                        )
                        .clicked
                    {
                        commands.push(AppCommand::ToggleSidebar);
                    }

                    ui.add_enabled(props.can_go_back, |ui| {
                        if ui
                            .add(
                                Button::icon_only(Icon::ArrowLeft)
                                    .corner(Corner::Radius(9.0))
                                    .small()
                                    .static_press(),
                            )
                            .clicked
                        {
                            commands.push(AppCommand::GoBack);
                        }
                    });
                    ui.add_enabled(props.can_go_forward, |ui| {
                        if ui
                            .add(
                                Button::icon_only(Icon::ArrowRight)
                                    .corner(Corner::Radius(9.0))
                                    .small()
                                    .static_press(),
                            )
                            .clicked
                        {
                            commands.push(AppCommand::GoForward);
                        }
                    });

                    let reload_icon = if props.is_loading {
                        Icon::Close
                    } else {
                        Icon::RotateCw
                    };
                    if ui
                        .add(
                            Button::icon_only(reload_icon)
                                .corner(Corner::Radius(9.0))
                                .small()
                                .static_press(),
                        )
                        .clicked
                    {
                        if props.is_loading {
                            commands.push(AppCommand::StopLoading);
                        } else {
                            commands.push(AppCommand::Reload {
                                bypass_cache: false,
                            });
                        }
                    }

                    if props.private_mode {
                        let _ = ui.add(
                            Button::new("Private")
                                .corner(Corner::Radius(9.0))
                                .small()
                                .tinted(Color::rgb(0.45, 0.35, 0.90))
                                .static_press(),
                        );
                    } else if let Some(c) = props.active_container
                        && c.id > 0
                    {
                        let vis = crate::ui::appearance::resolve_container_visual(
                            &props.state.config.containers,
                            c.id,
                        );
                        let lbl = if vis.emoji.trim().is_empty() {
                            vis.name
                        } else {
                            format!("{} {}", vis.emoji.trim(), vis.name)
                        };
                        let _ = ui.add(
                            Button::new(&lbl)
                                .icon(vis.icon)
                                .corner(Corner::Radius(9.0))
                                .small()
                                .tinted(vis.color)
                                .static_press(),
                        );
                    }
                });
            });

            // True geometric centering both horizontally and vertically inside the top navigation bar.
            let min_x = left_rect.max.x + 12.0;
            let max_x = right_rect.min.x - 12.0;
            let avail_mid = (max_x - min_x).max(160.0);
            let url_w = (props.rect.width() * 0.44)
                .clamp(200.0, 560.0)
                .min(avail_mid);
            let centered_x =
                (props.rect.center().x - url_w * 0.5).clamp(min_x, (max_x - url_w).max(min_x));
            let field_h = ui.ctx.theme.control_height.min(inner.height());
            let center_rect = Rect::from_min_size(
                vec2(centered_x, inner.center().y - field_h * 0.5),
                vec2(url_w, field_h),
            );

            ui.in_rect("nav-center-address", center_rect, |ui| {
                let active_url = props.state.active_url().unwrap_or("");
                let active_sec = props.state.active_tab().and_then(|t| t.security.as_ref());
                let is_unverified = props.internal_page.is_none()
                    && !active_url.starts_with("about:")
                    && (active_sec.is_some_and(|s| s.is_broken || (s.is_insecure && !s.is_https))
                        || (!props.is_secure && active_url.starts_with("http://")));
                let url_icon = if props.internal_page.is_some() {
                    Icon::Gear
                } else if is_unverified {
                    Icon::Warning
                } else if props.is_secure {
                    Icon::Lock
                } else {
                    Icon::Globe
                };
                let prev_focus = ui.ctx.focused_widget();
                let dark = ui.surface.darkness() > 0.5;
                let has_prompt = !props.state.pending_prompts.is_empty();
                let site_open = popup_shown(ui.ctx, Id::new("aether-nav-site-privacy"));
                let site_r = Rect::from_center_size(
                    vec2(center_rect.min.x + 17.0, center_rect.center().y),
                    Vec2::splat(24.0),
                );
                let site_resp = ui.interact(Id::new("nav-url-site-settings"), site_r, Sense::Click);
                if site_resp.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                site_anchor = Some(site_r);
                let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
                let warn_col = Color::rgb(0.92, 0.34, 0.24).ensure_contrast_on(dark);
                let muted = ui.surface.secondary_color();
                let strong_fill = ui.surface.strong_fill_color();
                let text_col = ui.surface.text_color();
                let field_focused_prev =
                    url_field_id.is_some_and(|id| prev_focus == Some(id)) || was_nav_url_focused;
                let pill_fill = if dark {
                    Color::white(0.08)
                } else {
                    Color::black(0.05)
                };
                let pill_border = if field_focused_prev {
                    accent.alpha(0.75)
                } else if is_unverified {
                    warn_col.alpha(0.78)
                } else if dark {
                    Color::white(0.18)
                } else {
                    Color::gray(0.68)
                };
                {
                    let mut p = ui.painter();
                    p.fill(center_rect, Corner::Radius(11.0), pill_fill);
                    p.stroke(center_rect, Corner::Radius(11.0), 1.0, pill_border);
                    if is_unverified {
                        p.fill(site_r, Corner::Radius(7.5), warn_col.alpha(0.22));
                    } else if site_open || has_prompt {
                        p.fill(site_r, Corner::Radius(7.5), accent.alpha(0.24));
                    } else if site_resp.hovered {
                        p.fill(site_r, Corner::Radius(7.5), strong_fill);
                    }
                    p.icon(
                        site_r.center(),
                        13.5,
                        if is_unverified {
                            Icon::Warning
                        } else {
                            Icon::Sliders
                        },
                        if is_unverified {
                            warn_col
                        } else if site_open || has_prompt {
                            accent
                        } else if site_resp.hovered {
                            text_col
                        } else {
                            muted
                        },
                    );
                    if has_prompt {
                        let dot_r = Rect::from_center_size(
                            vec2(site_r.max.x - 3.0, site_r.min.y + 3.0),
                            Vec2::splat(6.5),
                        );
                        p.fill(dot_r, Corner::Capsule, accent);
                    }
                }
                if site_resp
                    .on_hover_text(
                        ui,
                        if is_unverified {
                            "Not Secure — Click to inspect certificate & permissions"
                        } else {
                            "Website Security, Signer & Permissions"
                        },
                    )
                    .clicked
                {
                    ui.ctx.toggle_popup(Id::new("aether-nav-site-privacy"));
                }

                let text_area_min_x = site_r.max.x + 6.0;
                let text_area_w = (center_rect.max.x - 12.0 - text_area_min_x).max(80.0);
                let text_box = Rect::from_min_size(
                    vec2(text_area_min_x, center_rect.min.y),
                    vec2(text_area_w, center_rect.height()),
                );
                ui.in_rect("nav-center-url-text", text_box, |ui| {
                    let url_resp = ui.add(
                        TextEdit::new(url_input)
                            .frameless()
                            .hint("Search web, or type w/ y/ r/ Omnisearch…")
                            .icon(url_icon)
                            .width(text_area_w)
                            .select_on_click(),
                    );
                    url_field_id = Some(url_resp.id);
                    url_rect = Some(center_rect);
                    url_focused = url_resp.focused || prev_focus == Some(url_resp.id);
                });
            });

            ui.in_rect("nav-right-cluster", right_rect, |ui| {
                ui.row_in_rect("nav-right-row", ui.max_rect, |ui| {
                    ui.spacing = gap;
                    ui.spacer();
                    let shield_label = format!("{}", props.blocked_ads_count);
                    let shield_color = if props.adblock_enabled {
                        Color::rgb(0.88, 0.25, 0.36)
                    } else {
                        Color::gray(0.45)
                    };
                    let shield_resp = ui.add(
                        Button::new(&shield_label)
                            .icon(Icon::Shield)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .tinted(shield_color)
                            .static_press(),
                    );
                    shield_anchor = Some(shield_resp.rect);
                    if shield_resp.clicked {
                        ui.ctx.toggle_popup(Id::new("aether-adblock-popup"));
                    }

                    let ext_resp = ui.add(
                        Button::icon_only(Icon::Grid)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .static_press(),
                    );
                    ext_anchor = Some(ext_resp.rect);
                    if ext_resp.on_hover_text(ui, "Extensions Menu").clicked {
                        ui.ctx.toggle_popup(Id::new("aether-extensions-hamburger"));
                    }

                    let more_open = popup_shown(ui.ctx, Id::new("aether-nav-more-menu"));
                    let mut more_btn = Button::icon_only(Icon::Ellipsis)
                        .corner(Corner::Radius(9.0))
                        .small()
                        .static_press();
                    if more_open {
                        more_btn = more_btn.selected(true);
                    }
                    let more_resp = ui.add(more_btn);
                    more_anchor = Some(more_resp.rect);
                    let more_clicked = if more_open {
                        more_resp.clicked
                    } else {
                        more_resp
                            .on_hover_text(ui, "Tabs, Bookmarks, History & Settings")
                            .clicked
                    };
                    if more_clicked {
                        ui.ctx.toggle_popup(Id::new("aether-nav-more-menu"));
                    }
                });
            });
        });

    let suggestions = if (url_focused || was_nav_url_focused || drop_pointer_hot)
        && props.browser_settings.search_autocomplete_enabled
        && !url_input.trim().is_empty()
    {
        if pre_suggestions.is_empty() {
            build_omnibox_suggestions_with_aliases(
                url_input,
                props.browser_settings,
                props.custom_aliases,
                props.bookmarks,
                props.history,
                props.search_index_active,
            )
        } else {
            pre_suggestions
        }
    } else {
        Vec::new()
    };
    ctx.set(nav_focus_mem, url_focused);

    if (url_focused || was_nav_url_focused) && !url_input.trim().is_empty() {
        if let Some(comp) = suggestions
            .get(nav_sug_idx)
            .and_then(|s| s.inline_completion.as_ref())
            .or_else(|| {
                suggestions
                    .iter()
                    .find_map(|s| s.inline_completion.as_ref())
            })
            && ctx.input.take_key(Key::Tab)
        {
            *url_input = comp.clone();
            ctx.request_repaint();
        }
        if ctx.input.take_key(Key::Enter) {
            if let Some(chosen) = suggestions.get(nav_sug_idx) {
                *url_input = chosen.target_input.clone();
                if let Some(cid) = chosen.container_id {
                    commands.push(AppCommand::OpenBookmark {
                        url: chosen.target_input.clone(),
                        container_id: cid,
                    });
                } else {
                    commands.push(AppCommand::NavigateActive {
                        input: chosen.target_input.clone(),
                    });
                }
            } else {
                commands.push(AppCommand::NavigateActive {
                    input: url_input.clone(),
                });
            }
            ctx.set(nav_focus_mem, false);
            ctx.set_focus(None);
        }
    } else if (url_focused || was_nav_url_focused) && ctx.input.take_key(Key::Enter) {
        commands.push(AppCommand::NavigateActive {
            input: url_input.clone(),
        });
        ctx.set(nav_focus_mem, false);
        ctx.set_focus(None);
    }

    let show_drop = (url_focused || drop_pointer_hot) && !suggestions.is_empty();
    if !show_drop {
        ctx.set(Id::new("aether-nav-drop-rect"), None::<Rect>);
    }
    if show_drop && let Some(u_rect) = url_rect {
        let drop_h = (suggestions.len() as f32 * 38.0 + 12.0).min(280.0);
        let drop_w = u_rect.width().max(320.0);
        let drop_x = (u_rect.center().x - drop_w * 0.5)
            .clamp(8.0, (ctx.screen.max.x - drop_w - 8.0).max(8.0));
        let drop_rect = Rect::from_min_size(vec2(drop_x, u_rect.max.y + 6.0), vec2(drop_w, drop_h));
        ctx.set(Id::new("aether-nav-drop-rect"), Some(drop_rect));
        blocked_rects.push(drop_rect);
        let prev_ptr_mem = Id::new("aether-nav-sug-prev-ptr");
        let prev_ptr: Option<Vec2> = ctx.get(prev_ptr_mem);
        let cur_ptr = ctx.input.pointer;
        let ptr_moved = cur_ptr.is_some() && cur_ptr != prev_ptr;
        if ptr_moved {
            ctx.set(prev_ptr_mem, cur_ptr);
        }
        Panel::new("aether-omnibox-dropdown", drop_rect)
            .corner(Corner::Radius(16.0))
            .padding(8.0)
            .order(Order::Popup)
            .show(ctx, |ui| {
                // Soft frosted backing so underlying Top Tab Strip labels never bleed through.
                let dark = ui.surface.darkness() > 0.5;
                let scrim = if dark {
                    Color::rgba(0.075, 0.085, 0.115, 0.86)
                } else {
                    Color::rgba(0.95, 0.96, 0.98, 0.92)
                };
                ui.painter().fill(drop_rect, Corner::Radius(16.0), scrim);
                ui.spacing = 4.0;
                for (i, sug) in suggestions.iter().enumerate() {
                    let row_r = ui.allocate(vec2(ui.available_width(), 34.0));
                    let resp = ui.interact(Id::new(("nav-sug", i)), row_r, Sense::Click);
                    if resp.hovered {
                        ui.ctx.cursor = Cursor::Pointer;
                        if ptr_moved {
                            nav_sug_idx = i;
                            ui.ctx.set(nav_sug_idx_mem, i);
                        }
                    }
                    let selected = i == nav_sug_idx;
                    let accent = ui.ctx.theme.accent;
                    let bg = if selected {
                        accent.alpha(if dark { 0.22 } else { 0.14 })
                    } else if resp.hovered {
                        ui.surface.strong_fill_color()
                    } else {
                        Color::TRANSPARENT
                    };
                    let (icon, icon_col, title_txt) = if let Some(cid) = sug.container_id {
                        let vis = crate::ui::appearance::resolve_container_visual(
                            &props.state.config.containers,
                            cid,
                        );
                        let tag = if vis.emoji.trim().is_empty() {
                            vis.name
                        } else {
                            format!("{} {}", vis.emoji.trim(), vis.name)
                        };
                        (
                            vis.icon,
                            vis.color.ensure_contrast_on(dark),
                            format!("[{}] {}", tag, sug.title),
                        )
                    } else {
                        (
                            suggestion_icon(sug.kind),
                            ui.ctx.theme.accent.ensure_contrast_on(dark),
                            sug.title.clone(),
                        )
                    };
                    let tw = (row_r.width() - 34.0).max(40.0);
                    let t_l = ui.layout_text(
                        &title_txt,
                        &TextStyle::new(12.0).weight(Weight::Medium).truncate(tw),
                    );
                    let s_l = ui.layout_text(&sug.subtitle, &TextStyle::new(10.0).truncate(tw));
                    let block_h = t_l.size.y + 1.0 + s_l.size.y;
                    let top_y = row_r.center().y - block_h * 0.5;
                    {
                        let text_col = ui.surface.text_color();
                        let sec_col = ui.surface.secondary_color();
                        let mut p = ui.painter();
                        p.fill(row_r, Corner::Radius(8.0), bg);
                        let sug_fav = crate::ui::appearance::lookup_favicon_for_session_or_url(
                            None,
                            &sug.target_input,
                            &std::collections::HashMap::new(),
                            props.host_favicons,
                        );
                        let ic_center = vec2(row_r.min.x + 14.0, row_r.center().y);
                        if let Some(fav_img) = sug_fav {
                            p.image(
                                Rect::from_center_size(ic_center, Vec2::splat(13.5)),
                                Corner::Radius(3.5),
                                fav_img,
                                rect(0.0, 0.0, 1.0, 1.0),
                                Color::WHITE,
                            );
                        } else {
                            p.icon(ic_center, 13.0, icon, icon_col);
                        }
                        p.text(vec2(row_r.min.x + 28.0, top_y), &t_l, text_col);
                        p.text(
                            vec2(row_r.min.x + 28.0, top_y + t_l.size.y + 1.0),
                            &s_l,
                            sec_col,
                        );
                    }
                    if resp.clicked {
                        *url_input = sug.target_input.clone();
                        if let Some(cid) = sug.container_id {
                            commands.push(AppCommand::OpenBookmark {
                                url: sug.target_input.clone(),
                                container_id: cid,
                            });
                        } else {
                            commands.push(AppCommand::NavigateActive {
                                input: sug.target_input.clone(),
                            });
                        }
                        ui.ctx.set_focus(None);
                    }
                }
            });
    }

    let mut popup_open = false;
    if let Some(anchor) = shield_anchor {
        popup_open |= render_adblock_popup(
            ctx,
            anchor,
            AdblockPopupInfo {
                id_source: "aether-adblock-popup",
                adblock_enabled: props.adblock_enabled,
                spoof_enabled: props.adblock_spoof_enabled,
                active_host: props.active_site_host.as_deref(),
                site_paused: props.site_adblock_paused,
                blocked_ads_count: props.blocked_ads_count,
                rule_count: props.adblock_rule_count,
                custom_rule_count: props.custom_adblock_count,
                telemetry_blocked: props.telemetry_blocked,
                recent_blocked_hosts: props.recent_blocked_hosts,
            },
            &mut commands,
        );
    }
    if let Some(anchor) = ext_anchor {
        popup_open |= render_extensions_menu_popup(
            ctx,
            "aether-extensions-hamburger",
            anchor,
            props.extensions,
            props.pinned_extensions,
            &mut commands,
        );
    }
    if let Some(anchor) = site_anchor {
        popup_open |= render_site_privacy_popup(
            ctx,
            "aether-nav-site-privacy",
            anchor,
            props.state,
            &mut commands,
        );
    }
    if let Some(anchor) = more_anchor {
        popup_open |= render_nav_more_menu_popup(
            ctx,
            anchor,
            props.state,
            props.is_bookmarked,
            props.sidebar_enabled,
            &mut commands,
        );
    }

    NavBarResult {
        commands,
        url_field_id,
        popup_open,
        blocked_rects,
    }
}

pub fn suggestion_icon(kind: SuggestionKind) -> Icon {
    match kind {
        SuggestionKind::Alias => Icon::Command,
        SuggestionKind::Bookmark => Icon::Bookmark,
        SuggestionKind::History => Icon::Clock,
        SuggestionKind::PopularSite => Icon::Globe,
        SuggestionKind::Search => Icon::Search,
    }
}

/// Renders the optional horizontal Tab Strip right beneath the Top Address Bar when users prefer top tabs,
/// with drag-and-drop reordering/grouping, right-click context menus, sleep/group/incognito indicators, and horizontal scroll.
pub fn render_top_tab_strip(
    ctx: &mut Context,
    strip_rect: Rect,
    state: &AppState,
    tab_favicons: &HashMap<String, ImageId>,
    host_favicons: &HashMap<String, ImageId>,
) -> (Vec<AppCommand>, Rect, bool) {
    let mut commands = Vec::new();
    let mut popup_open = false;
    Panel::new("aether-top-tab-strip", strip_rect)
        .corner(Corner::Radius(15.0))
        .padding(6.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            let inner_strip = ui.max_rect.shrink2(vec2(6.0, 0.0));
            let active_ws = state.config.active_workspace_id.as_str();
            let ws_tabs: Vec<(usize, &_)> = state
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.workspace_id == active_ws)
                .collect();
            let pinned_tabs: Vec<(usize, &_)> =
                ws_tabs.iter().copied().filter(|(_, t)| t.pinned).collect();
            let regular_tabs: Vec<(usize, &_)> =
                ws_tabs.iter().copied().filter(|(_, t)| !t.pinned).collect();
            let ws_groups: Vec<&crate::browser::TabGroup> = state
                .tab_groups
                .iter()
                .filter(|g| g.workspace_id == active_ws)
                .collect();

            let visible_regular_count = ws_groups
                .iter()
                .map(|g| {
                    if g.collapsed {
                        0
                    } else {
                        regular_tabs
                            .iter()
                            .filter(|(_, t)| t.group_id.as_deref() == Some(g.id.as_str()))
                            .count()
                    }
                })
                .sum::<usize>()
                + regular_tabs
                    .iter()
                    .filter(|(_, t)| {
                        t.group_id
                            .as_deref()
                            .is_none_or(|gid| !ws_groups.iter().any(|g| g.id == gid))
                    })
                    .count();

            let grp_seen_mem = Id::new("aether-top-grp-born-map");
            let mut grp_born: HashMap<String, f64> = ui.ctx.get(grp_seen_mem);
            let init_seed = grp_born.is_empty() && !ws_groups.is_empty();
            for grp in &ws_groups {
                grp_born.entry(grp.id.clone()).or_insert(if init_seed {
                    -10.0
                } else {
                    ui.ctx.time
                });
            }
            grp_born.retain(|gid, _| state.tab_groups.iter().any(|g| &g.id == gid));
            ui.ctx.set(grp_seen_mem, grp_born.clone());

            let add_w = 34.0;
            let pins_w = if pinned_tabs.is_empty() {
                0.0
            } else {
                pinned_tabs.len() as f32 * 38.0 + 12.0
            };
            let tabs_area_w = (inner_strip.width() - add_w - 6.0).max(120.0);
            let pill_h = inner_strip.height().clamp(24.0, 30.0);
            let folders_w = ws_groups.len() as f32 * 108.0;
            let rem_w = (tabs_area_w - pins_w - folders_w).max(120.0);
            let pill_w = ((rem_w - (visible_regular_count.max(1) as f32) * 6.0)
                / visible_regular_count.max(1) as f32)
                .clamp(124.0, 206.0);

            let tabs_area_r =
                Rect::from_min_size(inner_strip.min, vec2(tabs_area_w, inner_strip.height()));
            let add_r = Rect::from_min_size(
                vec2(tabs_area_r.max.x + 6.0, inner_strip.min.y),
                vec2(add_w, inner_strip.height()),
            );

            let rename_store_id = Id::new("aether-top-grp-rename-state");

            ui.in_rect("top-tabs-scroll-wrap", tabs_area_r, |ui| {
                ScrollArea::horizontal()
                    .id("aether-top-tabs-scroll")
                    .height(ui.max_rect.height())
                    .fade(6.0, 6.0)
                    .show(ui, |ui| {
                        ui.spacing = 6.0;

                        // 1. Compact Pinned App Icon Chips at the start of the Top Tab Strip.
                        for (idx, tab) in &pinned_tabs {
                            let is_active = *idx == state.active_tab_index;
                            let pin_r = ui.allocate(vec2(32.0, pill_h));
                            let pin_uid = Id::new(("top-pin-tab", tab.id.as_str()));
                            let resp = ui.interact(pin_uid, pin_r, Sense::Drag);
                            if resp.hovered {
                                ui.ctx.cursor = Cursor::Pointer;
                            }
                            let dark = ui.surface.darkness() > 0.5;
                            let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
                            let fill = if is_active {
                                if dark && ui.surface.is_glass() {
                                    Color::rgba(0.04, 0.06, 0.10, 0.52).lerp(accent, 0.30)
                                } else {
                                    accent.alpha(if dark { 0.28 } else { 0.18 })
                                }
                            } else if dark && ui.surface.is_glass() {
                                if resp.hovered {
                                    Color::rgba(0.07, 0.09, 0.14, 0.56)
                                } else {
                                    Color::rgba(0.035, 0.045, 0.07, 0.42)
                                }
                            } else if resp.hovered {
                                ui.surface.strong_fill_color()
                            } else {
                                ui.surface.fill_color()
                            };
                            let border = if is_active {
                                accent.alpha(0.75)
                            } else if resp.hovered {
                                ui.surface.text_color().alpha(0.30)
                            } else {
                                ui.surface.text_color().alpha(0.14)
                            };
                            let fav = crate::ui::appearance::lookup_favicon_for_session_or_url(
                                Some(&tab.id),
                                &tab.url,
                                tab_favicons,
                                host_favicons,
                            );
                            let pin_fg = if is_active {
                                accent
                            } else {
                                ui.surface.text_color()
                            };
                            {
                                let mut p = ui.painter();
                                p.fill(pin_r, Corner::Radius(9.0), fill);
                                p.stroke(pin_r, Corner::Radius(9.0), 1.0, border);
                                if let Some(img) = fav {
                                    p.image(
                                        Rect::from_center_size(pin_r.center(), Vec2::splat(16.0)),
                                        Corner::Radius(4.0),
                                        img,
                                        rect(0.0, 0.0, 1.0, 1.0),
                                        Color::WHITE,
                                    );
                                } else {
                                    p.icon(
                                        pin_r.center(),
                                        14.0,
                                        if tab.is_secure {
                                            Icon::Lock
                                        } else {
                                            Icon::Globe
                                        },
                                        pin_fg,
                                    );
                                }
                                if tab.private_mode {
                                    p.icon(
                                        vec2(pin_r.max.x - 6.0, pin_r.min.y + 6.0),
                                        8.5,
                                        Icon::Incognito,
                                        Color::rgb(0.62, 0.50, 0.98).ensure_contrast_on(dark),
                                    );
                                }
                            }
                            if resp.held
                                && !resp.released
                                && ui.ctx.input.down
                                && (ui.ctx.input.pointer.unwrap_or_default()
                                    - ui.ctx.input.press_origin)
                                    .length()
                                    > 5.0
                                && ui.ctx.dragged_id().is_none()
                            {
                                ui.ctx.start_drag(
                                    pin_uid,
                                    Box::new(TopTabDrag(*idx, tab.id.clone())),
                                    Vec2::splat(8.0),
                                    pin_r.size(),
                                );
                            }
                            if let Some(TopTabDrag(from_idx, _)) = ui.ctx.dragged::<TopTabDrag>()
                                && from_idx != *idx
                            {
                                if ui.ctx.drag_over::<TopTabDrag>(pin_r) {
                                    let x = if from_idx < *idx {
                                        pin_r.max.x
                                    } else {
                                        pin_r.min.x
                                    };
                                    ui.painter().fill(
                                        Rect::from_min_size(
                                            vec2(x - 1.0, pin_r.min.y + 3.0),
                                            vec2(2.0, pill_h - 6.0),
                                        ),
                                        Corner::Capsule,
                                        accent,
                                    );
                                }
                                if ui.ctx.take_drop::<TopTabDrag>(pin_r).is_some() {
                                    commands.push(AppCommand::ReorderTabs {
                                        from_idx,
                                        to_idx: *idx,
                                    });
                                }
                            }
                            let resp = resp.on_hover_text(ui, &tab.title);
                            if resp.clicked {
                                commands.push(AppCommand::SelectTab {
                                    tab_id: tab.id.clone(),
                                });
                            } else if resp.hovered && ui.ctx.input.middle_released {
                                commands.push(AppCommand::CloseTab {
                                    tab_id: tab.id.clone(),
                                });
                            }
                            let pmenu_id = pin_uid.with("ctx");
                            context_menu(ui.ctx, &resp, 232.0, |ui| {
                                if ui.add(MenuItem::new("Unpin Tab").icon(Icon::Pin)).clicked {
                                    ui.ctx.set_popup(pmenu_id, false);
                                    commands.push(AppCommand::TogglePinTab {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                                if ui
                                    .add(
                                        MenuItem::new("Update Pinned URL to Current")
                                            .icon(Icon::Link),
                                    )
                                    .clicked
                                {
                                    ui.ctx.set_popup(pmenu_id, false);
                                    commands.push(AppCommand::UpdatePinnedUrl {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                                if ui
                                    .add(
                                        MenuItem::new("Duplicate Tab (Ctrl+Shift+D)")
                                            .icon(Icon::Copy),
                                    )
                                    .clicked
                                {
                                    ui.ctx.set_popup(pmenu_id, false);
                                    commands.push(AppCommand::DuplicateTab {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                                ui.separator();
                                if ui
                                    .add(MenuItem::new("Close Tab").icon(Icon::Close).destructive())
                                    .clicked
                                {
                                    ui.ctx.set_popup(pmenu_id, false);
                                    commands.push(AppCommand::CloseTab {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                            });
                            if popup_shown(ui.ctx, pmenu_id) || ui.ctx.popup_open(pmenu_id) {
                                popup_open = true;
                            }
                        }

                        if !pinned_tabs.is_empty()
                            && (!ws_groups.is_empty() || !regular_tabs.is_empty())
                        {
                            let sep_r = ui.allocate(vec2(6.0, pill_h));
                            let sep_col = ui.surface.text_color().alpha(0.18);
                            ui.painter().fill(
                                Rect::from_center_size(sep_r.center(), vec2(1.5, pill_h - 10.0)),
                                Corner::Capsule,
                                sep_col,
                            );
                        }

                        // Helper drawing one top tab pill with rounded folder marking.
                        #[allow(clippy::too_many_arguments)]
                        fn render_top_tab_pill(
                            ui: &mut Ui,
                            idx: usize,
                            tab: &crate::browser::Tab,
                            state: &AppState,
                            active_ws: &str,
                            tab_favicons: &HashMap<String, ImageId>,
                            host_favicons: &HashMap<String, ImageId>,
                            pill_w: f32,
                            pill_h: f32,
                            commands: &mut Vec<AppCommand>,
                        ) -> bool {
                            let is_active = idx == state.active_tab_index;
                            let alloc_r = ui.allocate(vec2(pill_w, pill_h));
                            let mut slide_dx = 0.0f32;
                            let mut drop_scale = 1.0f32;
                            if let Some(TopTabDrag(from_idx, ref dragged_id)) =
                                ui.ctx.dragged::<TopTabDrag>()
                                && from_idx != idx
                            {
                                let over = ui.ctx.drag_over::<TopTabDrag>(alloc_r);
                                let dragged_is_pinned =
                                    state.tabs.iter().any(|t| &t.id == dragged_id && t.pinned);
                                let center_zone = Rect {
                                    min: vec2(
                                        alloc_r.min.x + alloc_r.width() * 0.25,
                                        alloc_r.min.y,
                                    ),
                                    max: vec2(
                                        alloc_r.max.x - alloc_r.width() * 0.25,
                                        alloc_r.max.y,
                                    ),
                                };
                                let in_center = !dragged_is_pinned
                                    && over
                                    && ui
                                        .ctx
                                        .input
                                        .pointer
                                        .is_some_and(|pt| center_zone.contains(pt));
                                let shift_target = if over && !in_center {
                                    if from_idx < idx { -6.0 } else { 6.0 }
                                } else {
                                    0.0
                                };
                                let scale_target = if in_center { 1.04 } else { 1.0 };
                                let slide_id = Id::new(("top-tab-drag-slide", tab.id.as_str()));
                                let mut slide_sp: rust_glass::animation::Spring =
                                    ui.ctx.get(slide_id);
                                if slide_sp.step_within(
                                    shift_target,
                                    ui.ctx.tuning(Tuning::SNAP),
                                    ui.ctx.dt,
                                    0.2,
                                ) {
                                    ui.ctx.request_repaint();
                                }
                                ui.ctx.set(slide_id, slide_sp);
                                slide_dx = slide_sp.value;

                                let sc_id = Id::new(("top-tab-drop-scale", tab.id.as_str()));
                                drop_scale = ui.ctx.animate(sc_id, scale_target, Tuning::SNAP);
                            }
                            let rest_id = Id::new(("top-tab-rest-x", tab.id.as_str()));
                            let mut rest_sp: rust_glass::animation::Spring = ui.ctx.get(rest_id);
                            if !rest_sp.value.is_finite() || rest_sp.value <= 0.0 {
                                rest_sp = rust_glass::animation::Spring::new(alloc_r.min.x);
                            }
                            if rest_sp.step_within(
                                alloc_r.min.x + slide_dx,
                                ui.ctx.tuning(Tuning::SNAP),
                                ui.ctx.dt,
                                0.3,
                            ) {
                                ui.ctx.request_repaint();
                            }
                            ui.ctx.set(rest_id, rest_sp);
                            let anim_dx = (rest_sp.value - alloc_r.min.x).clamp(-48.0, 48.0);
                            let grp_pop_t = tab
                                .group_id
                                .as_deref()
                                .and_then(|gid| {
                                    let grp_born: HashMap<String, f64> =
                                        ui.ctx.get(Id::new("aether-top-grp-born-map"));
                                    grp_born.get(gid).map(|t0| (ui.ctx.time - *t0) as f32)
                                })
                                .filter(|el| *el >= 0.0 && *el < 0.45)
                                .map(|el| {
                                    ui.ctx.request_repaint();
                                    ((el / 0.45) * std::f32::consts::PI).sin()
                                })
                                .unwrap_or(0.0);
                            let total_scale = drop_scale + 0.045 * grp_pop_t;
                            let pill_r = alloc_r
                                .translate(vec2(anim_dx, 0.0))
                                .scale_from_center(total_scale, total_scale);
                            let close_r = Rect::from_center_size(
                                vec2(pill_r.max.x - 12.0, pill_r.center().y),
                                Vec2::splat(16.0),
                            );
                            let priv_r_x = close_r.min.x - 9.0;
                            let body_r = Rect {
                                min: pill_r.min,
                                max: vec2(
                                    (close_r.min.x - 2.0).max(pill_r.min.x + 24.0),
                                    pill_r.max.y,
                                ),
                            };
                            let tab_uid = Id::new(("top-tab", tab.id.as_str()));
                            let body_resp = ui.interact(tab_uid, body_r, Sense::Drag);
                            let close_resp = ui.interact(
                                Id::new(("top-tab-x", tab.id.as_str())),
                                close_r,
                                Sense::Click,
                            );
                            let hovered = body_resp.hovered || close_resp.hovered;
                            if hovered {
                                ui.ctx.cursor = Cursor::Pointer;
                            }

                            let grp_color = tab.group_id.as_ref().and_then(|gid| {
                                state
                                    .tab_groups
                                    .iter()
                                    .find(|g| &g.id == gid)
                                    .and_then(|g| parse_hex_color(&g.color_hex))
                            });
                            let cont_color = (tab.container_id > 0)
                                .then(|| {
                                    state
                                        .config
                                        .containers
                                        .iter()
                                        .find(|c| c.id == tab.container_id)
                                        .and_then(|c| parse_hex_color(&c.color_hex))
                                })
                                .flatten();

                            let dark = ui.surface.darkness() > 0.5;
                            let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
                            let text_col = ui.surface.text_color();
                            let muted = ui.surface.secondary_color();
                            let fill = if is_active {
                                if dark && ui.surface.is_glass() {
                                    Color::rgba(0.04, 0.06, 0.10, 0.52).lerp(accent, 0.28)
                                } else {
                                    accent.alpha(if dark { 0.24 } else { 0.16 })
                                }
                            } else if dark && ui.surface.is_glass() {
                                if hovered {
                                    Color::rgba(0.07, 0.09, 0.14, 0.56)
                                } else if tab.suspended {
                                    Color::rgba(0.035, 0.045, 0.07, 0.26)
                                } else {
                                    Color::rgba(0.035, 0.045, 0.07, 0.38)
                                }
                            } else if hovered {
                                ui.surface.strong_fill_color()
                            } else if tab.suspended {
                                ui.surface.fill_color().alpha(0.55)
                            } else {
                                Color::TRANSPARENT
                            };
                            let border = if is_active {
                                if dark {
                                    Color::white(0.36)
                                } else {
                                    Color::gray(0.55)
                                }
                            } else if let Some(gc) = grp_color {
                                gc.alpha(0.68)
                            } else if hovered {
                                text_col.alpha(0.24)
                            } else {
                                text_col.alpha(0.10)
                            };

                            let right_reserve = if tab.private_mode { 16.0 } else { 0.0 }
                                + if cont_color.is_some() { 10.0 } else { 0.0 };
                            let tw = (body_r.width() - 28.0 - right_reserve).max(16.0);
                            let title_l = ui.layout_text(
                                &tab.title,
                                &TextStyle::new(12.0)
                                    .weight(if is_active {
                                        Weight::Semibold
                                    } else {
                                        Weight::Regular
                                    })
                                    .truncate(tw),
                            );
                            let fav = crate::ui::appearance::lookup_favicon_for_session_or_url(
                                Some(&tab.id),
                                &tab.url,
                                tab_favicons,
                                host_favicons,
                            );
                            let spin_angle = (ui.ctx.time as f32) * 5.2;
                            if tab.load_state == TabLoadState::Loading {
                                ui.ctx.request_repaint();
                            }
                            {
                                let mut p = ui.painter();
                                p.fill(pill_r, Corner::Radius(9.0), fill);
                                p.stroke(pill_r, Corner::Radius(9.0), 1.0, border);
                                if let Some(gc) = grp_color {
                                    // Smoothly rounded inset folder badge + soft tint inside tab pill corners.
                                    p.fill(pill_r.shrink(1.0), Corner::Radius(8.0), gc.alpha(0.10));
                                    p.fill(
                                        Rect::from_min_size(
                                            vec2(pill_r.min.x + 10.0, pill_r.max.y - 3.0),
                                            vec2((pill_r.width() - 20.0).max(8.0), 2.5),
                                        ),
                                        Corner::Capsule,
                                        gc,
                                    );
                                }
                                let icon_c = vec2(pill_r.min.x + 13.0, pill_r.center().y);
                                if tab.load_state == TabLoadState::Loading {
                                    p.arc(
                                        icon_c,
                                        5.5,
                                        1.8,
                                        spin_angle,
                                        4.2,
                                        accent,
                                        accent.alpha(0.25),
                                    );
                                } else if tab.load_state == TabLoadState::Error
                                    || tab.load_state == TabLoadState::Crashed
                                {
                                    p.icon(icon_c, 12.0, Icon::Warning, Color::RED);
                                } else if let Some(img) = fav {
                                    p.image(
                                        Rect::from_center_size(icon_c, Vec2::splat(13.0)),
                                        Corner::Radius(3.0),
                                        img,
                                        rect(0.0, 0.0, 1.0, 1.0),
                                        if tab.suspended {
                                            Color::WHITE.alpha(0.62)
                                        } else {
                                            Color::WHITE
                                        },
                                    );
                                } else if tab.suspended {
                                    p.icon(icon_c, 12.0, Icon::Moon, muted);
                                } else {
                                    p.icon(
                                        icon_c,
                                        12.0,
                                        if tab.pinned { Icon::Pin } else { Icon::Globe },
                                        if is_active { accent } else { muted },
                                    );
                                }
                                p.text(
                                    vec2(
                                        pill_r.min.x + 24.0,
                                        pill_r.center().y - title_l.size.y * 0.5,
                                    ),
                                    &title_l,
                                    if is_active {
                                        text_col
                                    } else if tab.suspended {
                                        muted.alpha(0.65)
                                    } else {
                                        muted
                                    },
                                );
                                if let Some(cc) = cont_color {
                                    let cx = if tab.private_mode {
                                        priv_r_x - 12.0
                                    } else {
                                        close_r.min.x - 6.0
                                    };
                                    p.fill(
                                        Rect::from_center_size(
                                            vec2(cx, pill_r.center().y),
                                            Vec2::splat(6.0),
                                        ),
                                        Corner::Capsule,
                                        cc,
                                    );
                                }
                                if tab.private_mode {
                                    p.icon(
                                        vec2(priv_r_x, pill_r.center().y),
                                        11.5,
                                        Icon::Incognito,
                                        Color::rgb(0.62, 0.50, 0.98).ensure_contrast_on(dark),
                                    );
                                }
                                if close_resp.hovered {
                                    p.fill(close_r, Corner::Radius(6.0), Color::RED.alpha(0.18));
                                }
                                p.icon(
                                    close_r.center(),
                                    9.5,
                                    Icon::Close,
                                    if close_resp.hovered {
                                        Color::RED
                                    } else {
                                        muted
                                    },
                                );
                            }

                            if body_resp.held
                                && !body_resp.released
                                && ui.ctx.input.down
                                && (ui.ctx.input.pointer.unwrap_or_default()
                                    - ui.ctx.input.press_origin)
                                    .length()
                                    > 6.0
                                && ui.ctx.dragged_id().is_none()
                            {
                                ui.ctx.start_drag(
                                    tab_uid,
                                    Box::new(TopTabDrag(idx, tab.id.clone())),
                                    Vec2::splat(8.0),
                                    pill_r.size(),
                                );
                            }
                            if let Some(TopTabDrag(from_idx, dragged_id)) =
                                ui.ctx.dragged::<TopTabDrag>()
                                && dragged_id != tab.id
                            {
                                let dragged_is_pinned =
                                    state.tabs.iter().any(|t| t.id == dragged_id && t.pinned);
                                let center_zone = Rect {
                                    min: vec2(pill_r.min.x + pill_r.width() * 0.25, pill_r.min.y),
                                    max: vec2(pill_r.max.x - pill_r.width() * 0.25, pill_r.max.y),
                                };
                                let in_center = !dragged_is_pinned
                                    && ui
                                        .ctx
                                        .input
                                        .pointer
                                        .is_some_and(|pt| center_zone.contains(pt));
                                if ui.ctx.drag_over::<TopTabDrag>(pill_r) {
                                    if in_center {
                                        ui.painter().stroke(
                                            pill_r,
                                            Corner::Radius(9.0),
                                            2.0,
                                            accent,
                                        );
                                    } else {
                                        let x = if from_idx < idx {
                                            pill_r.max.x
                                        } else {
                                            pill_r.min.x
                                        };
                                        ui.painter().fill(
                                            Rect::from_min_size(
                                                vec2(x - 1.0, pill_r.min.y + 3.0),
                                                vec2(2.0, pill_h - 6.0),
                                            ),
                                            Corner::Capsule,
                                            accent,
                                        );
                                    }
                                }
                                if ui.ctx.take_drop::<TopTabDrag>(pill_r).is_some() {
                                    if in_center {
                                        commands.push(AppCommand::GroupTabsViaDrop {
                                            dragged_id,
                                            target_id: tab.id.clone(),
                                        });
                                    } else {
                                        let insert_after = ui
                                            .ctx
                                            .input
                                            .pointer
                                            .is_some_and(|pt| pt.x >= pill_r.center().x);
                                        let raw_to = if insert_after { idx + 1 } else { idx };
                                        let to_idx = if from_idx < raw_to {
                                            raw_to.saturating_sub(1)
                                        } else {
                                            raw_to
                                        };
                                        commands.push(AppCommand::ReorderTabs { from_idx, to_idx });
                                    }
                                }
                            }

                            if close_resp.clicked || (hovered && ui.ctx.input.middle_released) {
                                commands.push(AppCommand::CloseTab {
                                    tab_id: tab.id.clone(),
                                });
                            } else if body_resp.clicked {
                                commands.push(AppCommand::SelectTab {
                                    tab_id: tab.id.clone(),
                                });
                            }

                            let menu_id = tab_uid.with("ctx");
                            context_menu(ui.ctx, &body_resp, 232.0, |ui| {
                                if ui
                                    .add(
                                        MenuItem::new(if tab.pinned {
                                            "Unpin Tab"
                                        } else {
                                            "Pin Tab"
                                        })
                                        .icon(Icon::Pin),
                                    )
                                    .clicked
                                {
                                    ui.ctx.set_popup(menu_id, false);
                                    commands.push(AppCommand::TogglePinTab {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                                if tab.pinned
                                    && ui
                                        .add(
                                            MenuItem::new("Update Pinned URL to Current")
                                                .icon(Icon::Link),
                                        )
                                        .clicked
                                {
                                    ui.ctx.set_popup(menu_id, false);
                                    commands.push(AppCommand::UpdatePinnedUrl {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                                if ui
                                    .add(
                                        MenuItem::new("Duplicate Tab (Ctrl+Shift+D)")
                                            .icon(Icon::Copy),
                                    )
                                    .clicked
                                {
                                    ui.ctx.set_popup(menu_id, false);
                                    commands.push(AppCommand::DuplicateTab {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                                if ui
                                    .add(
                                        MenuItem::new(if tab.suspended {
                                            "Wake Tab"
                                        } else {
                                            "Sleep Tab"
                                        })
                                        .icon(Icon::Moon),
                                    )
                                    .clicked
                                {
                                    ui.ctx.set_popup(menu_id, false);
                                    commands.push(AppCommand::ToggleSuspendTab {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                                ui.separator();
                                if tab.group_id.is_some() {
                                    if ui
                                        .add(MenuItem::new("Remove from Group").icon(Icon::Layers))
                                        .clicked
                                    {
                                        ui.ctx.set_popup(menu_id, false);
                                        commands.push(AppCommand::SetTabGroup {
                                            tab_id: tab.id.clone(),
                                            group_id: None,
                                        });
                                    }
                                } else if ui
                                    .add(MenuItem::new("Add to New Group").icon(Icon::Folder))
                                    .clicked
                                {
                                    ui.ctx.set_popup(menu_id, false);
                                    let grp_num = state.tab_groups.len() + 1;
                                    commands.push(AppCommand::CreateGroup {
                                        title: format!("Group {grp_num}"),
                                        color_hex: "#60A5FA".to_owned(),
                                        tab_id: Some(tab.id.clone()),
                                    });
                                }
                                for grp in &state.tab_groups {
                                    if grp.workspace_id == active_ws
                                        && tab.group_id.as_deref() != Some(grp.id.as_str())
                                        && ui
                                            .add(
                                                MenuItem::new(&format!(
                                                    "Move to \"{}\"",
                                                    grp.title
                                                ))
                                                .icon(Icon::Folder),
                                            )
                                            .clicked
                                    {
                                        ui.ctx.set_popup(menu_id, false);
                                        commands.push(AppCommand::SetTabGroup {
                                            tab_id: tab.id.clone(),
                                            group_id: Some(grp.id.clone()),
                                        });
                                    }
                                }
                                ui.separator();
                                for c in &state.config.containers {
                                    if !tab.private_mode
                                        && c.id != tab.container_id
                                        && ui
                                            .add(
                                                MenuItem::new(&format!("Reopen in {}", c.name))
                                                    .icon(Icon::User),
                                            )
                                            .clicked
                                    {
                                        ui.ctx.set_popup(menu_id, false);
                                        commands.push(AppCommand::SetTabContainer {
                                            tab_id: tab.id.clone(),
                                            container_id: c.id,
                                        });
                                    }
                                }
                                if ui
                                    .add(MenuItem::new("Close Tab").icon(Icon::Close).destructive())
                                    .clicked
                                {
                                    ui.ctx.set_popup(menu_id, false);
                                    commands.push(AppCommand::CloseTab {
                                        tab_id: tab.id.clone(),
                                    });
                                }
                            });
                            popup_shown(ui.ctx, menu_id) || ui.ctx.popup_open(menu_id)
                        }

                        // 2. Folder Groups below Top Bar: open/collapse, inline rename, color list & close.
                        for grp in &ws_groups {
                            let grp_tabs: Vec<(usize, &crate::browser::Tab)> = regular_tabs
                                .iter()
                                .copied()
                                .filter(|(_, t)| t.group_id.as_deref() == Some(grp.id.as_str()))
                                .collect();
                            let grp_col =
                                parse_hex_color(&grp.color_hex).unwrap_or(ui.ctx.theme.accent);
                            let mut rename_st: TopGroupRenameState = ui.ctx.get(rename_store_id);
                            let is_renaming =
                                rename_st.group_id.as_deref() == Some(grp.id.as_str());

                            if is_renaming {
                                let edit_r = ui.allocate(vec2(126.0, pill_h));
                                let dark = ui.surface.darkness() > 0.5;
                                let flat_bg = if dark {
                                    Color::rgb(0.11, 0.125, 0.16)
                                } else {
                                    Color::WHITE
                                };
                                {
                                    let mut p = ui.painter();
                                    p.fill(edit_r, Corner::Radius(9.0), flat_bg);
                                    p.stroke(edit_r, Corner::Radius(9.0), 1.5, grp_col);
                                }
                                let inner_e = edit_r.shrink2(vec2(6.0, 2.0));
                                let mut eid = None;
                                let mut efocus = false;
                                ui.row_in_rect(
                                    ("top-grp-rename", grp.id.as_str()),
                                    inner_e,
                                    |ui| {
                                        let er = ui.add(
                                            TextEdit::new(&mut rename_st.draft)
                                                .frameless()
                                                .hint("Folder…")
                                                .width(inner_e.width()),
                                        );
                                        eid = Some(er.id);
                                        efocus = er.focused;
                                    },
                                );
                                if rename_st.needs_focus
                                    && let Some(id_found) = eid
                                {
                                    focus_and_select_all(ui.ctx, id_found, rename_st.draft.len());
                                    rename_st.needs_focus = false;
                                    rename_st.saw_focus = false;
                                } else if efocus {
                                    rename_st.saw_focus = true;
                                }
                                if ui.ctx.input.take_key(Key::Escape) {
                                    ui.ctx.set(rename_store_id, TopGroupRenameState::default());
                                } else if ((efocus || rename_st.saw_focus)
                                    && ui.ctx.input.take_key(Key::Enter))
                                    || (rename_st.saw_focus && !efocus)
                                {
                                    let trimmed = rename_st.draft.trim();
                                    if !trimmed.is_empty() {
                                        commands.push(AppCommand::RenameTabGroup {
                                            group_id: grp.id.clone(),
                                            title: trimmed.to_owned(),
                                        });
                                    }
                                    ui.ctx.set(rename_store_id, TopGroupRenameState::default());
                                } else {
                                    ui.ctx.set(rename_store_id, rename_st);
                                }
                            } else {
                                let label_txt = format!("{} ({})", grp.title, grp_tabs.len());
                                let txt_l = ui.layout_text(
                                    &label_txt,
                                    &TextStyle::new(11.5).weight(Weight::Semibold).truncate(86.0),
                                );
                                let chip_w = (txt_l.size.x + 34.0).clamp(74.0, 126.0);
                                let alloc_chip_r = ui.allocate(vec2(chip_w, pill_h));
                                let born_t = grp_born.get(&grp.id).copied().unwrap_or(-10.0);
                                let pop_elapsed = (ui.ctx.time - born_t) as f32;
                                let pop_anim = if (0.0..0.50).contains(&pop_elapsed) {
                                    ui.ctx.request_repaint();
                                    let p = pop_elapsed / 0.50;
                                    Some((p, (p * std::f32::consts::PI).sin()))
                                } else {
                                    None
                                };
                                let chip_scale = pop_anim.map_or(1.0, |(_, s)| 1.0 + 0.09 * s);
                                let chip_r = alloc_chip_r.scale_from_center(chip_scale, chip_scale);
                                let chip_uid = Id::new(("top-grp-chip", grp.id.as_str()));
                                let resp = ui.interact(chip_uid, chip_r, Sense::Click);
                                if resp.hovered {
                                    ui.ctx.cursor = Cursor::Pointer;
                                }
                                let drop_hot = ui.ctx.drag_over::<TopTabDrag>(chip_r);
                                let chip_bg = if drop_hot {
                                    grp_col.alpha(0.32)
                                } else if resp.hovered {
                                    grp_col.alpha(0.24)
                                } else {
                                    grp_col.alpha(0.15)
                                };
                                let chip_stroke = if drop_hot {
                                    grp_col
                                } else {
                                    grp_col.alpha(0.58)
                                };
                                let chip_txt_col = ui.surface.text_color();
                                {
                                    let mut p = ui.painter();
                                    if let Some((prog, _)) = pop_anim {
                                        p.stroke(
                                            chip_r.expand(4.0 * prog),
                                            Corner::Radius(9.0 + 4.0 * prog),
                                            1.6,
                                            grp_col.alpha(0.70 * (1.0 - prog)),
                                        );
                                    }
                                    p.fill(chip_r, Corner::Radius(9.0), chip_bg);
                                    p.stroke(chip_r, Corner::Radius(9.0), 1.0, chip_stroke);
                                    p.icon(
                                        vec2(chip_r.min.x + 12.0, chip_r.center().y),
                                        11.0,
                                        if grp.collapsed {
                                            Icon::ChevronRight
                                        } else {
                                            Icon::ChevronDown
                                        },
                                        grp_col,
                                    );
                                    p.text(
                                        vec2(
                                            chip_r.min.x + 22.0,
                                            chip_r.center().y - txt_l.size.y * 0.5,
                                        ),
                                        &txt_l,
                                        chip_txt_col,
                                    );
                                }
                                if let Some(TopTabDrag(_, dragged_id)) =
                                    ui.ctx.take_drop::<TopTabDrag>(chip_r)
                                {
                                    commands.push(AppCommand::SetTabGroup {
                                        tab_id: dragged_id,
                                        group_id: Some(grp.id.clone()),
                                    });
                                }
                                if resp.double_clicked {
                                    ui.ctx.set(
                                        rename_store_id,
                                        TopGroupRenameState {
                                            group_id: Some(grp.id.clone()),
                                            draft: grp.title.clone(),
                                            needs_focus: true,
                                            saw_focus: false,
                                        },
                                    );
                                } else if resp.clicked {
                                    commands.push(AppCommand::ToggleGroupCollapsed {
                                        group_id: grp.id.clone(),
                                    });
                                }
                                let gmenu_id = chip_uid.with("ctx");
                                context_menu(ui.ctx, &resp, 210.0, |ui| {
                                    if ui
                                        .add(
                                            MenuItem::new(if grp.collapsed {
                                                "Open Folder"
                                            } else {
                                                "Collapse Folder"
                                            })
                                            .icon(Icon::Folder),
                                        )
                                        .clicked
                                    {
                                        ui.ctx.set_popup(gmenu_id, false);
                                        commands.push(AppCommand::ToggleGroupCollapsed {
                                            group_id: grp.id.clone(),
                                        });
                                    }
                                    if ui
                                        .add(MenuItem::new("Rename Folder").icon(Icon::Pencil))
                                        .clicked
                                    {
                                        ui.ctx.set_popup(gmenu_id, false);
                                        ui.ctx.set(
                                            rename_store_id,
                                            TopGroupRenameState {
                                                group_id: Some(grp.id.clone()),
                                                draft: grp.title.clone(),
                                                needs_focus: true,
                                                saw_focus: false,
                                            },
                                        );
                                    }
                                    MenuItem::new("Folder Color").icon(Icon::Palette).submenu(
                                        ui,
                                        |ui| {
                                            for (cname, hex) in [
                                                ("Sky Blue", "#60A5FA"),
                                                ("Violet", "#A78BFA"),
                                                ("Emerald", "#34D399"),
                                                ("Amber", "#FBBF24"),
                                                ("Rose", "#F472B6"),
                                                ("Coral", "#FB7185"),
                                            ] {
                                                if ui
                                                    .add(
                                                        MenuItem::new(cname)
                                                            .checked(grp.color_hex == hex),
                                                    )
                                                    .clicked
                                                {
                                                    ui.ctx.set_popup(gmenu_id, false);
                                                    commands.push(AppCommand::SetGroupColor {
                                                        group_id: grp.id.clone(),
                                                        color_hex: hex.to_owned(),
                                                    });
                                                }
                                            }
                                        },
                                    );
                                    if ui
                                        .add(MenuItem::new("Ungroup Tabs").icon(Icon::Layers))
                                        .clicked
                                    {
                                        ui.ctx.set_popup(gmenu_id, false);
                                        commands.push(AppCommand::UngroupTabGroup {
                                            group_id: grp.id.clone(),
                                        });
                                    }
                                    ui.separator();
                                    if ui
                                        .add(
                                            MenuItem::new("Close Folder & Tabs")
                                                .icon(Icon::Trash)
                                                .destructive(),
                                        )
                                        .clicked
                                    {
                                        ui.ctx.set_popup(gmenu_id, false);
                                        commands.push(AppCommand::DeleteGroupAndTabs {
                                            group_id: grp.id.clone(),
                                        });
                                    }
                                });
                                if popup_shown(ui.ctx, gmenu_id) || ui.ctx.popup_open(gmenu_id) {
                                    popup_open = true;
                                }
                            }

                            if !grp.collapsed {
                                for (idx, tab) in grp_tabs {
                                    popup_open |= render_top_tab_pill(
                                        ui,
                                        idx,
                                        tab,
                                        state,
                                        AsRef::<str>::as_ref(&active_ws),
                                        tab_favicons,
                                        host_favicons,
                                        pill_w,
                                        pill_h,
                                        &mut commands,
                                    );
                                }
                            }
                        }

                        // 3. Ungrouped Regular Tabs.
                        for (idx, tab) in &regular_tabs {
                            let is_ungrouped = tab
                                .group_id
                                .as_deref()
                                .is_none_or(|gid| !ws_groups.iter().any(|g| g.id == gid));
                            if is_ungrouped {
                                popup_open |= render_top_tab_pill(
                                    ui,
                                    *idx,
                                    tab,
                                    state,
                                    AsRef::<str>::as_ref(&active_ws),
                                    tab_favicons,
                                    host_favicons,
                                    pill_w,
                                    pill_h,
                                    &mut commands,
                                );
                            }
                        }
                    });
            });

            ui.in_rect("top-tabs-add-wrap", add_r, |ui| {
                ui.row_in_rect("top-tabs-add-row", ui.max_rect, |ui| {
                    if ui
                        .add(
                            Button::icon_only(Icon::Plus)
                                .corner(Corner::Radius(9.0))
                                .small()
                                .static_press(),
                        )
                        .on_hover_text(ui, "New Tab (Ctrl+T)")
                        .clicked
                    {
                        commands.push(AppCommand::NewTab {
                            url: None,
                            private_mode: false,
                        });
                    }
                });
            });
            let strip_active = true;
            let dragged_top_tab = ui.ctx.dragged::<TopTabDrag>();
            if strip_active
                && let Some(TopTabDrag(_, dragged_id)) = dragged_top_tab
                && let Some(drag_r) = ui.ctx.drag_rect()
                && let Some(dtab) = state.tabs.iter().find(|t| t.id == dragged_id)
            {
                let d_title = dtab.title.clone();
                let d_fav = crate::ui::appearance::lookup_favicon_for_session_or_url(
                    Some(&dtab.id),
                    &dtab.url,
                    tab_favicons,
                    host_favicons,
                );
                let ghost_w = drag_r.width().clamp(110.0, 210.0);
                let ghost_r = Rect::from_min_size(drag_r.min, vec2(ghost_w, pill_h));
                Panel::new("aether-top-tab-drag-ghost", ghost_r)
                    .corner(Corner::Radius(9.0))
                    .padding(4.0)
                    .order(Order::Tooltip)
                    .show(ui.ctx, |ui| {
                        let inner = ui.allocate(vec2(ui.available_width(), pill_h - 8.0));
                        let accent = ui.ctx.theme.accent;
                        let text_col = ui.surface.text_color();
                        let tl = ui.layout_text(
                            &d_title,
                            &TextStyle::new(12.0)
                                .weight(Weight::Semibold)
                                .truncate((inner.width() - 26.0).max(16.0)),
                        );
                        let mut p = ui.painter();
                        p.stroke(ghost_r, Corner::Radius(9.0), 1.5, accent.alpha(0.85));
                        let ic = vec2(inner.min.x + 10.0, inner.center().y);
                        if let Some(fimg) = d_fav {
                            p.image(
                                Rect::from_center_size(ic, Vec2::splat(13.0)),
                                Corner::Radius(3.0),
                                fimg,
                                rect(0.0, 0.0, 1.0, 1.0),
                                Color::WHITE,
                            );
                        } else {
                            p.icon(ic, 12.0, Icon::Globe, accent);
                        }
                        p.text(
                            vec2(inner.min.x + 22.0, inner.center().y - tl.size.y * 0.5),
                            &tl,
                            text_col,
                        );
                    });
            }
        });
    (commands, strip_rect, popup_open)
}
