use crate::browser::TabLoadState;
use crate::browser::navigation::build_omnibox_suggestions_with_aliases;
use crate::config::{SidebarConfig, SidebarSection};
use crate::core::{AppCommand, AppState, SettingsAnchor};
use crate::storage::DownloadStatus;
use crate::ui::appearance::{
    lookup_favicon_for_session_or_url, parse_hex_color, resolve_container_visual,
};
use crate::ui::downloads_pill::{download_progress_and_label, file_icon_for_name};
use crate::ui::navigation::{AdblockPopupInfo, render_adblock_popup, suggestion_icon};
use crate::ui::site_popup::render_site_privacy_popup;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::material::Corner;
use rust_glass::paint::ImageId;
use rust_glass::prelude::*;
use rust_glass::widgets::menu::{MenuItem, context_menu};
use rust_glass::widgets::popup::{popup_below, popup_shown};
use rust_glass::widgets::text_edit::{TextEdit, focus_and_select_all};
use std::collections::HashMap;

pub struct SidebarProps<'a> {
    pub rect: Rect,
    pub state: &'a AppState,
    pub tab_favicons: &'a HashMap<String, ImageId>,
    pub host_favicons: &'a HashMap<String, ImageId>,
    /// Closing tab visual entries: `(id, title, workspace_id, group_id, progress_0_to_1)`.
    pub closing_tabs: &'a [(String, String, String, Option<String>, f32)],
    pub show_top_chrome: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_loading: bool,
    pub adblock_rule_count: usize,
    pub focus_url_requested: bool,
    pub download_pulse_t: f32,
}

#[derive(Default)]
struct SidebarHeaderAnchors {
    main_menu: Option<Rect>,
    shield: Option<Rect>,
    site_privacy: Option<Rect>,
    url_rect: Option<Rect>,
    url_focused: bool,
}

#[derive(Clone, Default)]
struct GroupRenameState {
    group_id: Option<String>,
    draft: String,
    needs_focus: bool,
    saw_focus: bool,
}

#[derive(Clone, Default)]
struct WorkspaceRenameState {
    workspace_id: Option<String>,
    draft: String,
    needs_focus: bool,
    saw_focus: bool,
}

pub struct SidebarInputs<'a> {
    pub url_input: &'a mut String,
    pub panel_name_input: &'a mut String,
    pub panel_url_input: &'a mut String,
}

#[derive(Default)]
pub struct SidebarOutput {
    pub commands: Vec<AppCommand>,
    pub new_width: Option<f32>,
    pub resizing: bool,
    pub resize_finished: bool,
    pub popup_open: bool,
    pub url_field_id: Option<Id>,
    pub blocked_rects: Vec<Rect>,
    pub downloads_tab_rect: Option<Rect>,
}

fn glass_pill_bg(ui: &Ui, hovered: bool, suspended: bool) -> Color {
    let dark = ui.surface.darkness() > 0.5;
    if !ui.surface.is_glass() {
        return if hovered {
            ui.surface.strong_fill_color()
        } else if suspended {
            ui.surface.fill_color().alpha(0.55)
        } else {
            ui.surface.fill_color()
        };
    }
    if dark {
        if hovered {
            Color::rgba(0.07, 0.09, 0.14, 0.56)
        } else if suspended {
            Color::rgba(0.035, 0.045, 0.07, 0.28)
        } else {
            Color::rgba(0.035, 0.045, 0.07, 0.44)
        }
    } else if hovered {
        Color::rgba(0.97, 0.98, 1.0, 0.72)
    } else if suspended {
        Color::rgba(0.96, 0.97, 0.99, 0.36)
    } else {
        Color::rgba(0.96, 0.97, 0.99, 0.54)
    }
}

/// Renders the modular floating vertical Aether sidebar overlapping page content safely.
pub fn render_sidebar(
    ctx: &mut Context,
    props: SidebarProps<'_>,
    inputs: SidebarInputs<'_>,
) -> SidebarOutput {
    let mut output = SidebarOutput::default();
    if props.rect.width() < 60.0 || props.rect.height() < 120.0 {
        return output;
    }
    output.blocked_rects.push(props.rect);

    let state = props.state;
    let sidebar_corner = Corner::Radius(22.0);
    let mut anchors = SidebarHeaderAnchors::default();

    Panel::new("aether-sidebar", props.rect)
        .corner(sidebar_corner)
        .padding(12.0)
        .order(Order::Bar)
        .show(ctx, |ui| {
            ui.bottom(|ui| {
                render_bottom_utility_bar(ui, state, props.download_pulse_t, &mut output);
            });

            if !props.show_top_chrome {
                anchors = render_sidebar_header(ui, &props, inputs.url_input, &mut output);
                ui.space(4.0);
                ui.separator();
                ui.space(4.0);
            } else {
                anchors.main_menu = render_compact_top_strip(ui, state, &mut output);
                ui.space(4.0);
                ui.separator();
                ui.space(4.0);
            }

            if !state.config.pinned_extensions.is_empty() {
                render_pinned_extensions_strip(ui, state, &mut output);
                ui.space(4.0);
            }

            match state.sidebar.active_section.normalized() {
                SidebarSection::Tabs | SidebarSection::Unknown => {
                    render_tabs_section(ui, &props, &mut output);
                }
                SidebarSection::Bookmarks => {
                    render_bookmarks_section(ui, &props, &mut output);
                }
                SidebarSection::History => {
                    render_history_section(ui, &props, &mut output);
                }
                SidebarSection::Downloads => {
                    render_downloads_section(ui, state, &mut output);
                }
                SidebarSection::WebPanels => {
                    render_panels_section(
                        ui,
                        &props,
                        inputs.panel_name_input,
                        inputs.panel_url_input,
                        &mut output,
                    );
                }
            }

            // Right-edge resize handle inset 24px from rounded corners (strictly on the seam, no viewport bleed).
            let resize_rect = Rect {
                min: vec2(
                    (props.rect.max.x - 4.0).max(props.rect.min.x),
                    props.rect.min.y + 24.0,
                ),
                max: vec2(props.rect.max.x + 2.0, props.rect.max.y - 24.0),
            };
            let resize_id = Id::new("aether-sidebar-resize-handle");
            let grab_offset_id = Id::new("aether-sidebar-resize-grab-offset");
            let resize_resp =
                ui.ctx
                    .interact(resize_id, resize_rect, resize_rect, ui.layer, Sense::Drag);
            if resize_resp.pressed
                && let Some(ptr) = ui.ctx.input.pointer
            {
                ui.ctx.set(grab_offset_id, ptr.x - props.rect.max.x);
            }
            let is_dragging = resize_resp.held && !resize_resp.released && ui.ctx.input.down;
            if resize_resp.hovered || is_dragging {
                ui.ctx.cursor = Cursor::ResizeHorizontal;
                let accent = ui.ctx.theme.accent;
                let grip_color = accent.alpha(if is_dragging { 0.85 } else { 0.45 });
                let grip = Rect::from_center_size(resize_resp.rect.center(), vec2(2.5, 42.0));
                ui.ctx.painter(ui.layer, resize_rect.expand(4.0)).fill(
                    grip,
                    Corner::Capsule,
                    grip_color,
                );
            }
            if is_dragging && let Some(ptr) = ui.ctx.input.pointer {
                let grab_offset: f32 = ui.ctx.get(grab_offset_id);
                output.resizing = true;
                output.new_width = Some(
                    (ptr.x - grab_offset - props.rect.min.x)
                        .clamp(SidebarConfig::MIN_WIDTH, SidebarConfig::MAX_WIDTH),
                );
            } else if resize_resp.released {
                output.resize_finished = true;
            }
        });

    // Sidebar omnibox dropdown overlay when sidebar URL bar is focused or pointer hovers dropdown.
    let sb_drop_prev: Option<Rect> = ctx.get(Id::new("aether-sb-drop-rect"));
    let sb_drop_hot =
        sb_drop_prev.is_some_and(|r| ctx.input.pointer.is_some_and(|p| r.contains(p)));
    if !(anchors.url_focused || sb_drop_hot)
        || !state.config.browser.search_autocomplete_enabled
        || inputs.url_input.trim().is_empty()
    {
        ctx.set(Id::new("aether-sb-drop-rect"), None::<Rect>);
    } else if let Some(u_rect) = anchors.url_rect {
        let mut sb_sug_idx: usize = ctx.get(Id::new("aether-sidebar-sug-idx"));
        let suggestions = build_omnibox_suggestions_with_aliases(
            inputs.url_input,
            &state.config.browser,
            &state.config.search_aliases,
            &state.bookmarks,
            &state.history,
            state.search_index_active,
        );
        if !suggestions.is_empty() {
            sb_sug_idx = sb_sug_idx.min(suggestions.len() - 1);
        } else {
            sb_sug_idx = 0;
        }
        if let Some(first_comp) = suggestions
            .get(sb_sug_idx)
            .and_then(|s| s.inline_completion.as_ref())
            .or_else(|| {
                suggestions
                    .iter()
                    .find_map(|s| s.inline_completion.as_ref())
            })
            && ctx.input.take_key(Key::Tab)
        {
            *inputs.url_input = first_comp.clone();
            ctx.request_repaint();
        }
        if !suggestions.is_empty() {
            let drop_h = (suggestions.len() as f32 * 37.0 + 9.0).min(268.0);
            let drop_rect = Rect::from_min_size(
                vec2(u_rect.min.x, u_rect.max.y + 6.0),
                vec2(u_rect.width().max(260.0), drop_h),
            );
            ctx.set(Id::new("aether-sb-drop-rect"), Some(drop_rect));
            output.blocked_rects.push(drop_rect);
            let sb_prev_ptr_mem = Id::new("aether-sb-sug-prev-ptr");
            let sb_prev_ptr: Option<Vec2> = ctx.get(sb_prev_ptr_mem);
            let sb_cur_ptr = ctx.input.pointer;
            let ptr_moved = sb_cur_ptr.is_some() && sb_cur_ptr != sb_prev_ptr;
            if ptr_moved {
                ctx.set(sb_prev_ptr_mem, sb_cur_ptr);
            }
            Panel::new("aether-sidebar-omnibox-dropdown", drop_rect)
                .corner(Corner::Radius(14.0))
                .padding(6.0)
                .order(Order::Popup)
                .show(ctx, |ui| {
                    let dark = ui.surface.darkness() > 0.5;
                    let scrim = if dark {
                        Color::rgba(0.075, 0.085, 0.115, 0.88)
                    } else {
                        Color::rgba(0.95, 0.96, 0.98, 0.94)
                    };
                    ui.painter().fill(drop_rect, Corner::Radius(14.0), scrim);
                    ui.spacing = 4.0;
                    for (i, sug) in suggestions.iter().enumerate() {
                        let row_r = ui.allocate(vec2(ui.available_width(), 34.0));
                        let resp = ui.interact(Id::new(("sb-sug", i)), row_r, Sense::Click);
                        if resp.hovered {
                            ui.ctx.cursor = Cursor::Pointer;
                            if ptr_moved {
                                sb_sug_idx = i;
                                ui.ctx.set(Id::new("aether-sidebar-sug-idx"), i);
                            }
                        }
                        let (sug_icon, sug_col, title_str) = if let Some(cid) = sug.container_id {
                            let vis = resolve_container_visual(&state.config.containers, cid);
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
                        let tw = (row_r.width() - 30.0).max(40.0);
                        let t_l = ui.layout_text(
                            &title_str,
                            &TextStyle::new(11.5).weight(Weight::Medium).truncate(tw),
                        );
                        let s_l = ui.layout_text(&sug.subtitle, &TextStyle::new(9.5).truncate(tw));
                        let block_h = t_l.size.y + 1.0 + s_l.size.y;
                        let top_y = row_r.center().y - block_h * 0.5;
                        let fill = if i == sb_sug_idx {
                            ui.ctx.theme.accent.alpha(if dark { 0.22 } else { 0.14 })
                        } else if resp.hovered {
                            ui.surface.strong_fill_color()
                        } else {
                            Color::TRANSPARENT
                        };
                        let text_col = ui.surface.text_color();
                        let sec_col = ui.surface.secondary_color();
                        let sug_fav = lookup_favicon_for_session_or_url(
                            None,
                            &sug.target_input,
                            props.tab_favicons,
                            props.host_favicons,
                        );
                        {
                            let mut p = ui.painter();
                            p.fill(row_r, Corner::Radius(8.0), fill);
                            let ic = vec2(row_r.min.x + 12.0, row_r.center().y);
                            if let Some(fav_img) = sug_fav {
                                p.image(
                                    Rect::from_center_size(ic, Vec2::splat(13.0)),
                                    Corner::Radius(3.5),
                                    fav_img,
                                    rect(0.0, 0.0, 1.0, 1.0),
                                    Color::WHITE,
                                );
                            } else {
                                p.icon(ic, 12.0, sug_icon, sug_col);
                            }
                            p.text(vec2(row_r.min.x + 25.0, top_y), &t_l, text_col);
                            p.text(
                                vec2(row_r.min.x + 25.0, top_y + t_l.size.y + 1.0),
                                &s_l,
                                sec_col,
                            );
                        }
                        if resp.clicked {
                            *inputs.url_input = sug.target_input.clone();
                            if let Some(cid) = sug.container_id {
                                output.commands.push(AppCommand::OpenBookmark {
                                    url: sug.target_input.clone(),
                                    container_id: cid,
                                });
                            } else {
                                output.commands.push(AppCommand::NavigateActive {
                                    input: sug.target_input.clone(),
                                });
                            }
                            ui.ctx.set(Id::new("aether-sb-drop-rect"), None::<Rect>);
                            ui.ctx.set_focus(None);
                        }
                    }
                });
        }
    }

    if let Some(anchor) = anchors.main_menu {
        let open = render_sidebar_main_menu_popup(ctx, anchor, state, &mut output.commands);
        output.popup_open |= open;
    }

    if let Some(anchor) = anchors.site_privacy {
        let open = render_site_privacy_popup(
            ctx,
            "aether-sidebar-site-privacy",
            anchor,
            state,
            &mut output.commands,
        );
        output.popup_open |= open;
    }

    if let Some(anchor) = anchors.shield {
        let active_host = state.active_host();
        let open = render_adblock_popup(
            ctx,
            anchor,
            AdblockPopupInfo {
                id_source: "aether-sidebar-adblock-popup",
                adblock_enabled: state.config.privacy.adblock_enabled,
                spoof_enabled: state.config.privacy.adblock_spoof_enabled,
                active_host: active_host.as_deref(),
                site_paused: state.is_active_site_adblock_paused(),
                blocked_ads_count: state.blocked_ads_count,
                rule_count: props.adblock_rule_count,
                custom_rule_count: state.config.privacy.custom_adblock_rules.len(),
                telemetry_blocked: state.config.privacy.block_telemetry,
                recent_blocked_hosts: &state.recent_blocked_hosts,
            },
            &mut output.commands,
        );
        output.popup_open |= open;
    }

    // Floating Liquid Glass drag preview card while dragging any tab.
    if let Some((_from_idx, dragged_id)) = ctx.dragged::<(usize, String)>()
        && let Some(drag_r) = ctx.drag_rect()
        && let Some(tab) = state.tabs.iter().find(|t| t.id == dragged_id)
    {
        let ghost_w = drag_r.width().clamp(160.0, 260.0);
        let ghost_r = Rect::from_min_size(drag_r.min, vec2(ghost_w, 34.0));
        let fav = lookup_favicon_for_session_or_url(
            Some(&tab.id),
            &tab.url,
            props.tab_favicons,
            props.host_favicons,
        );
        let tab_title = tab.title.clone();
        Panel::new("aether-tab-drag-ghost", ghost_r)
            .corner(Corner::Radius(11.0))
            .padding(6.0)
            .order(Order::Tooltip)
            .show(ctx, |ui| {
                let inner = ui.allocate(vec2(ui.available_width(), 22.0));
                let accent = ui.ctx.theme.accent;
                let text_col = ui.surface.text_color();
                let tl = ui.layout_text(
                    &tab_title,
                    &TextStyle::new(12.0)
                        .weight(Weight::Semibold)
                        .truncate((inner.width() - 28.0).max(20.0)),
                );
                let mut p = ui.painter();
                p.stroke(ghost_r, Corner::Radius(11.0), 1.5, accent.alpha(0.85));
                let ic = vec2(inner.min.x + 10.0, inner.center().y);
                if let Some(fimg) = fav {
                    p.image(
                        Rect::from_center_size(ic, Vec2::splat(14.0)),
                        Corner::Radius(3.5),
                        fimg,
                        rect(0.0, 0.0, 1.0, 1.0),
                        Color::WHITE,
                    );
                } else {
                    p.icon(ic, 13.0, Icon::Globe, accent);
                }
                p.text(
                    vec2(inner.min.x + 24.0, inner.center().y - tl.size.y * 0.5),
                    &tl,
                    text_col,
                );
            });
    }

    output
}

fn render_compact_top_strip(
    ui: &mut Ui,
    state: &AppState,
    output: &mut SidebarOutput,
) -> Option<Rect> {
    let mut main_menu_rect = None;
    ui.horizontal(|ui| {
        ui.spacing = 4.0;
        let menu_open = popup_shown(ui.ctx, Id::new("aether-sidebar-main-menu"));
        let menu_resp = bordered_icon_button(
            ui,
            Id::new("sidebar-main-menu"),
            Icon::Ellipsis,
            26.0,
            menu_open,
            true,
            "Menu, Settings & Tools",
        );
        main_menu_rect = Some(menu_resp.rect);
        if menu_resp.clicked {
            ui.ctx.toggle_popup(Id::new("aether-sidebar-main-menu"));
        }

        let pin_resp = bordered_icon_button(
            ui,
            Id::new("sidebar-pin-toggle"),
            Icon::Sidebar,
            26.0,
            state.sidebar.visible,
            true,
            if state.sidebar.visible {
                "Switch to Compact Hover Mode (Ctrl+S)"
            } else {
                "Dock Sidebar Permanently (Ctrl+S)"
            },
        );
        if pin_resp.clicked {
            output.commands.push(AppCommand::ToggleSidebar);
        }

        ui.spacer();
        let ws_name = state
            .config
            .workspaces
            .iter()
            .find(|w| w.id == state.config.active_workspace_id)
            .map(|w| w.name.as_str())
            .unwrap_or("Aether");
        ui.caption(ws_name);
    });
    main_menu_rect
}

fn render_sidebar_main_menu_popup(
    ctx: &mut Context,
    anchor: Rect,
    state: &AppState,
    commands: &mut Vec<AppCommand>,
) -> bool {
    let id = Id::new("aether-sidebar-main-menu");
    let open = popup_shown(ctx, id);
    popup_below(ctx, id, anchor, Corner::Radius(8.0), 264.0, |ui| {
        ui.spacing = 4.0;
        if ui
            .add(MenuItem::new("New Tab (Ctrl+T)").icon(Icon::Plus))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::NewTab {
                url: None,
                private_mode: false,
            });
        }
        if ui
            .add(MenuItem::new("New Blank Tab (Ctrl+N)").icon(Icon::File))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::NewBlankTab);
        }
        if ui
            .add(MenuItem::new("New Private Tab (Ctrl+Shift+P)").icon(Icon::Incognito))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::NewTab {
                url: None,
                private_mode: true,
            });
        }
        ui.separator();
        if ui
            .add(MenuItem::new("Find in Page (Ctrl+F)").icon(Icon::Search))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::OpenFindBar);
        }
        if ui
            .add(MenuItem::new("Developer Tools (F12)").icon(Icon::Sliders))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::OpenDevTools {
                tool_id: "inspector".to_owned(),
                inspect_element: false,
            });
        }
        ui.separator();
        if ui.add(MenuItem::new("Settings").icon(Icon::Gear)).clicked {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::OpenSettingsPage { flags: false });
        }
        if ui
            .add(MenuItem::new("Gecko Engine Flags").icon(Icon::Sliders))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::OpenSettingsPage { flags: true });
        }
        ui.separator();
        if ui
            .add(MenuItem::new("Downloads").icon(Icon::Download))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::SelectSidebarSection(SidebarSection::Downloads));
        }
        if ui
            .add(MenuItem::new("Bookmarks").icon(Icon::Bookmark))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::SelectSidebarSection(SidebarSection::Bookmarks));
        }
        if ui.add(MenuItem::new("History").icon(Icon::Clock)).clicked {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::SelectSidebarSection(SidebarSection::History));
        }
        ui.separator();
        let compact_lbl = if state.sidebar.visible {
            "Compact Sidebar (Ctrl+S)"
        } else {
            "Dock Sidebar Open (Ctrl+S)"
        };
        if ui
            .add(MenuItem::new(compact_lbl).icon(Icon::Sidebar))
            .clicked
        {
            ui.ctx.set_popup(id, false);
            commands.push(AppCommand::ToggleSidebar);
        }
    });
    open
}

fn render_sidebar_header(
    ui: &mut Ui,
    props: &SidebarProps<'_>,
    url_input: &mut String,
    output: &mut SidebarOutput,
) -> SidebarHeaderAnchors {
    let state = props.state;
    let mut anchors = SidebarHeaderAnchors::default();

    ui.spacing = 6.0;
    let top_row_rect = ui.allocate(vec2(ui.available_width(), 27.0));
    let btn_sz = ((top_row_rect.width() - 24.0) / 7.0).clamp(22.0, 27.0);
    ui.row_in_rect("sb-top-actions", top_row_rect, |ui| {
        ui.spacing = 4.0;
        let menu_open = popup_shown(ui.ctx, Id::new("aether-sidebar-main-menu"));
        let menu_resp = bordered_icon_button(
            ui,
            Id::new("sidebar-main-menu"),
            Icon::Ellipsis,
            btn_sz,
            menu_open,
            true,
            "Menu, Settings & Extensions",
        );
        anchors.main_menu = Some(menu_resp.rect);
        if menu_resp.clicked {
            ui.ctx.toggle_popup(Id::new("aether-sidebar-main-menu"));
        }

        let pin_resp = bordered_icon_button(
            ui,
            Id::new("sidebar-pin-toggle"),
            Icon::Sidebar,
            btn_sz,
            state.sidebar.visible,
            true,
            if state.sidebar.visible {
                "Switch to Compact Hover Mode (Ctrl+S)"
            } else {
                "Dock Sidebar Permanently (Ctrl+S)"
            },
        );
        if pin_resp.clicked {
            output.commands.push(AppCommand::ToggleSidebar);
        }

        ui.spacer();

        if bordered_icon_button(
            ui,
            Id::new("sidebar-back"),
            Icon::ArrowLeft,
            btn_sz,
            false,
            props.can_go_back,
            "Back (Alt+Left)",
        )
        .clicked
            && props.can_go_back
        {
            output.commands.push(AppCommand::GoBack);
        }

        if bordered_icon_button(
            ui,
            Id::new("sidebar-fwd"),
            Icon::ArrowRight,
            btn_sz,
            false,
            props.can_go_forward,
            "Forward (Alt+Right)",
        )
        .clicked
            && props.can_go_forward
        {
            output.commands.push(AppCommand::GoForward);
        }

        if bordered_icon_button(
            ui,
            Id::new("sidebar-reload"),
            if props.is_loading {
                Icon::Close
            } else {
                Icon::RotateCw
            },
            btn_sz,
            false,
            true,
            if props.is_loading {
                "Stop Loading"
            } else {
                "Reload Page (Ctrl+R)"
            },
        )
        .clicked
        {
            output.commands.push(if props.is_loading {
                AppCommand::StopLoading
            } else {
                AppCommand::Reload {
                    bypass_cache: false,
                }
            });
        }

        let shield_resp = bordered_icon_button(
            ui,
            Id::new("sidebar-shield"),
            Icon::Shield,
            btn_sz,
            state.config.privacy.adblock_enabled,
            true,
            "Adblock & Tracker Shield",
        );
        anchors.shield = Some(shield_resp.rect);
        if shield_resp.clicked {
            ui.ctx.toggle_popup(Id::new("aether-sidebar-adblock-popup"));
        }
    });

    let active_container = state.active_tab().and_then(|t| {
        state
            .config
            .containers
            .iter()
            .find(|c| c.id == t.container_id)
    });

    let focus_mem = Id::new("aether-sidebar-url-focused");
    let sug_idx_mem = Id::new("aether-sidebar-sug-idx");
    let sug_prev_q_mem = Id::new("aether-sidebar-sug-prev-q");
    let was_focused = ui.ctx.get::<bool>(focus_mem);
    let mut sug_idx: usize = ui.ctx.get(sug_idx_mem);
    let prev_q: String = ui.ctx.get(sug_prev_q_mem);
    if prev_q != *url_input {
        sug_idx = 0;
        ui.ctx.set(sug_prev_q_mem, url_input.clone());
    }
    let prev_q_mem = Id::new("aether-sb-sug-prev-q");
    let prev_q: String = ui.ctx.get(prev_q_mem);
    if *url_input != prev_q {
        sug_idx = 0;
        ui.ctx.set(prev_q_mem, url_input.clone());
    }
    let pre_suggestions = if (was_focused
        || ui
            .ctx
            .get::<Option<Rect>>(Id::new("aether-sb-drop-rect"))
            .is_some_and(|r| ui.ctx.input.pointer.is_some_and(|p| r.contains(p))))
        && state.config.browser.search_autocomplete_enabled
        && !url_input.trim().is_empty()
    {
        build_omnibox_suggestions_with_aliases(
            url_input,
            &state.config.browser,
            &state.config.search_aliases,
            &state.bookmarks,
            &state.history,
            state.search_index_active,
        )
    } else {
        Vec::new()
    };
    if !pre_suggestions.is_empty() {
        let max_i = pre_suggestions.len() - 1;
        if ui.ctx.input.take_key(Key::Down) {
            sug_idx = (sug_idx + 1).min(max_i);
        }
        if ui.ctx.input.take_key(Key::Up) {
            sug_idx = sug_idx.saturating_sub(1);
        }
        sug_idx = sug_idx.min(max_i);
    } else {
        sug_idx = 0;
    }
    ui.ctx.set(sug_idx_mem, sug_idx);

    let active_url = state.active_url().unwrap_or("");
    let active_sec = state.active_tab().and_then(|t| t.security.as_ref());
    let active_secure = state
        .active_tab()
        .map(|t| t.is_secure)
        .or_else(|| state.active_web_panel().map(|p| p.is_secure))
        .unwrap_or(false);
    let url_unverified = !active_url.starts_with("aether://")
        && !active_url.starts_with("about:")
        && (active_sec.is_some_and(|s| s.is_broken || (s.is_insecure && !s.is_https))
            || (!active_secure && active_url.starts_with("http://")));
    let url_icon = if active_url.starts_with("aether://") {
        Icon::Gear
    } else if url_unverified {
        Icon::Warning
    } else if let Some(c) = active_container
        && c.id > 0
    {
        resolve_container_visual(&state.config.containers, c.id).icon
    } else if active_secure {
        Icon::Lock
    } else {
        Icon::Globe
    };
    let url_row_rect = ui.allocate(vec2(ui.available_width(), 30.0));
    let mut url_resp_id = None;
    let mut url_focused_now = false;
    let site_btn_w = 24.0;
    let text_w = (url_row_rect.width() - site_btn_w - 16.0).max(60.0);
    let has_pending_prompt = !state.pending_prompts.is_empty();
    let site_open = popup_shown(ui.ctx, Id::new("aether-sidebar-site-privacy"));
    let site_r = Rect::from_center_size(
        vec2(url_row_rect.max.x - 16.0, url_row_rect.center().y),
        Vec2::splat(site_btn_w),
    );
    let site_resp = ui.interact(Id::new("sidebar-site-privacy"), site_r, Sense::Click);
    if site_resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    anchors.site_privacy = Some(site_r);

    let dark = ui.surface.darkness() > 0.5;
    let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
    let warn_col = Color::rgb(0.92, 0.34, 0.24).ensure_contrast_on(dark);
    let muted = ui.surface.secondary_color();
    let strong_fill = ui.surface.strong_fill_color();
    let text_col = ui.surface.text_color();
    let pill_fill = if dark {
        Color::white(0.08)
    } else {
        Color::black(0.05)
    };
    let pill_border = if was_focused {
        accent.alpha(0.75)
    } else if url_unverified {
        warn_col.alpha(0.78)
    } else if dark {
        Color::white(0.16)
    } else {
        Color::gray(0.68)
    };
    {
        let mut p = ui.painter();
        p.fill(url_row_rect, Corner::Radius(11.0), pill_fill);
        p.stroke(url_row_rect, Corner::Radius(11.0), 1.0, pill_border);
        if url_unverified {
            p.fill(site_r, Corner::Radius(7.5), warn_col.alpha(0.22));
        } else if site_open || has_pending_prompt {
            p.fill(site_r, Corner::Radius(7.5), accent.alpha(0.24));
        } else if site_resp.hovered {
            p.fill(site_r, Corner::Radius(7.5), strong_fill);
        }
        p.icon(
            site_r.center(),
            13.0,
            if url_unverified {
                Icon::Warning
            } else {
                Icon::Sliders
            },
            if url_unverified {
                warn_col
            } else if site_open || has_pending_prompt {
                accent
            } else if site_resp.hovered {
                text_col
            } else {
                muted
            },
        );
        if has_pending_prompt {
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
            if url_unverified {
                "Not Secure — Click to inspect certificate & permissions"
            } else {
                "Website Security, Signer, Extensions & Permissions"
            },
        )
        .clicked
    {
        ui.ctx.toggle_popup(Id::new("aether-sidebar-site-privacy"));
    }

    let url_text_rect = Rect::from_min_size(
        vec2(url_row_rect.min.x + 10.0, url_row_rect.min.y),
        vec2(text_w, url_row_rect.height()),
    );
    ui.in_rect("sb-url-row", url_text_rect, |ui| {
        let url_resp = ui.add(
            TextEdit::new(url_input)
                .frameless()
                .hint("Search web, or w/ y/ r/…")
                .icon(url_icon)
                .select_on_click()
                .width(text_w),
        );
        url_resp_id = Some(url_resp.id);
        url_focused_now = url_resp.focused;
    });

    output.url_field_id = url_resp_id;
    if props.focus_url_requested
        && let Some(uid) = url_resp_id
    {
        focus_and_select_all(ui.ctx, uid, url_input.len());
    }
    if (url_focused_now || was_focused) && ui.ctx.input.take_key(Key::Enter) {
        if let Some(chosen) = pre_suggestions.get(sug_idx) {
            *url_input = chosen.target_input.clone();
            if let Some(cid) = chosen.container_id {
                output.commands.push(AppCommand::OpenBookmark {
                    url: chosen.target_input.clone(),
                    container_id: cid,
                });
            } else {
                output.commands.push(AppCommand::NavigateActive {
                    input: chosen.target_input.clone(),
                });
            }
        } else {
            output.commands.push(AppCommand::NavigateActive {
                input: url_input.clone(),
            });
        }
        ui.ctx.set(focus_mem, false);
        ui.ctx.set(Id::new("aether-sb-drop-rect"), None::<Rect>);
        ui.ctx.set_focus(None);
    }
    ui.ctx.set(focus_mem, url_focused_now);
    anchors.url_rect = Some(url_row_rect);
    anchors.url_focused = url_focused_now || was_focused;
    anchors
}

fn render_pinned_extensions_strip(ui: &mut Ui, state: &AppState, output: &mut SidebarOutput) {
    ui.horizontal(|ui| {
        ui.spacing = 4.0;
        for ext_id in &state.config.pinned_extensions {
            if let Some(ext) = state.extensions.iter().find(|e| &e.id == ext_id) {
                let btn = ui.add(
                    Button::new(&ext.name.chars().take(6).collect::<String>())
                        .id(Id::new(("pin-ext", ext.id.as_str())))
                        .icon(Icon::Grid)
                        .small()
                        .selected(ext.enabled)
                        .static_press(),
                );
                if btn.clicked {
                    output
                        .commands
                        .push(AppCommand::TriggerExtensionAction { id: ext.id.clone() });
                }
                let menu_id = btn.id.with("ctx");
                context_menu(ui.ctx, &btn, 190.0, |ui| {
                    if ui.add(MenuItem::new("Open").icon(Icon::Flash)).clicked {
                        ui.ctx.set_popup(menu_id, false);
                        output
                            .commands
                            .push(AppCommand::TriggerExtensionAction { id: ext.id.clone() });
                    }
                    if ui
                        .add(MenuItem::new("Unpin from Sidebar").icon(Icon::Pin))
                        .clicked
                    {
                        ui.ctx.set_popup(menu_id, false);
                        output
                            .commands
                            .push(AppCommand::ToggleExtensionPinned { id: ext.id.clone() });
                    }
                });
                if popup_shown(ui.ctx, menu_id) || ui.ctx.popup_open(menu_id) {
                    output.popup_open = true;
                }
            }
        }
    });
}

fn render_bottom_utility_bar(
    ui: &mut Ui,
    state: &AppState,
    download_pulse_t: f32,
    output: &mut SidebarOutput,
) {
    ui.separator();
    ui.space(4.0);
    let active = state.sidebar.active_section.normalized();
    let sections = [
        SidebarSection::Tabs,
        SidebarSection::Bookmarks,
        SidebarSection::History,
        SidebarSection::Downloads,
        SidebarSection::WebPanels,
    ];
    let labels = ["Tabs", "Bookmarks", "History", "Downloads", "Panels"];
    let icons = [
        Icon::Tabs,
        Icon::Bookmark,
        Icon::Clock,
        Icon::Download,
        Icon::Layers,
    ];
    let tips = [
        "Vertical Tabs & Workspaces",
        "Bookmarks",
        "History",
        "Downloads",
        "Side Panels",
    ];

    let mut active_idx = sections.iter().position(|s| *s == active).unwrap_or(0);
    let seg_w = ui.available_width();
    let mut cells: Vec<Rect> = Vec::new();
    let seg_resp = ui.add(
        Segmented::new(&mut active_idx, &labels)
            .id(Id::new("aether-sb-nav-segmented"))
            .icons(&icons)
            .icon_only()
            .accent_selected(false)
            .accent_icon_only(true)
            .width(seg_w)
            .out_cells(&mut cells),
    );
    if seg_resp.changed {
        let chosen = sections[active_idx];
        if chosen == SidebarSection::Downloads {
            output.commands.push(AppCommand::MarkDownloadsSeen);
        }
        output
            .commands
            .push(AppCommand::SelectSidebarSection(chosen));
    }

    let dark = ui.surface.darkness() > 0.5;
    let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
    let mut dl_btn_rect: Option<Rect> = None;
    let mut dl_btn_hovered = false;
    let mut other_sec_interacted = false;
    let ptr = ui.ctx.input.pointer;
    for (idx, cell) in cells.iter().enumerate() {
        let sec = sections[idx];
        let hovered = ptr.is_some_and(|p| cell.contains(p));
        if sec == SidebarSection::Downloads {
            output.downloads_tab_rect = Some(*cell);
            dl_btn_rect = Some(*cell);
            dl_btn_hovered = hovered;
            let active_dl_count = state
                .downloads
                .iter()
                .filter(|d| d.status == DownloadStatus::InProgress)
                .count();
            let badge_count = active_dl_count.max(state.unseen_downloads);
            if badge_count > 0 || download_pulse_t > 0.05 {
                let badge_c = vec2(cell.max.x - 7.0, cell.min.y + 6.0);
                let badge_r = Rect::from_center_size(badge_c, Vec2::splat(13.0));
                let cnt_layout = (badge_count > 0).then(|| {
                    let cnt = if badge_count > 9 {
                        "9+".to_owned()
                    } else {
                        format!("{badge_count}")
                    };
                    ui.layout_text(&cnt, &TextStyle::new(8.5).weight(Weight::Bold))
                });
                let mut p = ui.painter();
                p.fill(badge_r, Corner::Capsule, accent);
                if let Some(l) = &cnt_layout {
                    p.text(badge_c - l.size * 0.5, l, accent.contrast_ink());
                }
                if download_pulse_t > 0.05 {
                    p.stroke(
                        cell.shrink(2.0).expand(3.0 * download_pulse_t),
                        Corner::Capsule,
                        2.0,
                        accent.alpha(0.90 * download_pulse_t),
                    );
                }
            }
        } else if hovered {
            other_sec_interacted = true;
            if !ui.ctx.input.down {
                rust_glass::widgets::popup::tooltip(
                    ui.ctx,
                    Id::new(("nav-sec-tip", tips[idx])),
                    *cell,
                    tips[idx],
                );
            }
        }
    }

    // Hover card strictly anchored on hovering Downloads AND only when at least 1 download happened this session.
    if let Some(btn_r) = dl_btn_rect.filter(|_| state.session_downloads_count > 0) {
        let dl_hover_mem = Id::new("aether-dl-hover-open");
        let dl_rect_mem = Id::new("aether-dl-hover-rect");
        let was_open = ui.ctx.get::<bool>(dl_hover_mem);
        let prev_card: Option<Rect> = ui.ctx.get(dl_rect_mem);
        let ptr_inside = !other_sec_interacted
            && ui.ctx.input.pointer.is_some_and(|p| {
                let in_btn = btn_r.contains(p);
                let in_card = prev_card.is_some_and(|r| r.contains(p));
                let in_corridor = prev_card.is_some_and(|r| {
                    p.x >= btn_r.min.x
                        && p.x <= btn_r.max.x
                        && p.y >= r.max.y - 1.0
                        && p.y <= btn_r.min.y + 1.0
                });
                in_btn || in_card || in_corridor
            });
        let hover_open = !other_sec_interacted && (dl_btn_hovered || (was_open && ptr_inside));
        ui.ctx.set(dl_hover_mem, hover_open);
        if !hover_open {
            ui.ctx.set(dl_rect_mem, None::<Rect>);
        } else {
            let card_w = 276.0;
            let card_h = if state.downloads.is_empty() {
                82.0
            } else {
                96.0
            };
            let card_x = (btn_r.center().x - card_w * 0.5)
                .clamp(10.0, (ui.ctx.screen.max.x - card_w - 10.0).max(10.0));
            let card_y = (btn_r.min.y - card_h - 10.0).max(10.0);
            let card_rect = Rect::from_min_size(vec2(card_x, card_y), vec2(card_w, card_h));
            ui.ctx.set(dl_rect_mem, Some(card_rect));
            output.blocked_rects.push(card_rect);
            output.popup_open = true;

            Panel::new("aether-dl-hover-card", card_rect)
                .corner(Corner::Radius(14.0))
                .padding(10.0)
                .order(Order::Popup)
                .show(ui.ctx, |ui| {
                    ui.spacing = 6.0;
                    ui.horizontal(|ui| {
                        ui.strong("Latest Download");
                        ui.spacer();
                        if ui.add(Button::new("All").small().static_press()).clicked {
                            ui.ctx.set(dl_hover_mem, false);
                            output
                                .commands
                                .push(AppCommand::SelectSidebarSection(SidebarSection::Downloads));
                        }
                    });
                    if let Some(latest) = state.downloads.first() {
                        let (icon, ext) = file_icon_for_name(&latest.filename);
                        let (_prog, label) = download_progress_and_label(latest, 0);
                        let row_r = ui.allocate(vec2(ui.available_width(), 44.0));
                        let folder_r = Rect::from_center_size(
                            vec2(row_r.max.x - 16.0, row_r.center().y),
                            Vec2::splat(28.0),
                        );
                        let launch_r = Rect {
                            min: row_r.min,
                            max: vec2((folder_r.min.x - 4.0).max(row_r.min.x + 36.0), row_r.max.y),
                        };
                        let launch_resp =
                            ui.interact(Id::new("aether-dl-hover-launch"), launch_r, Sense::Click);
                        let folder_resp =
                            ui.interact(Id::new("aether-dl-hover-folder"), folder_r, Sense::Click);
                        if launch_resp.hovered || folder_resp.hovered {
                            ui.ctx.cursor = Cursor::Pointer;
                        }
                        let dark = ui.surface.darkness() > 0.5;
                        let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
                        let text_col = ui.surface.text_color();
                        let muted_col = ui.surface.secondary_color();
                        let base_fill = ui.surface.fill_color();
                        let hover_fill = ui.surface.strong_fill_color();
                        let tw = (launch_r.width() - 34.0).max(20.0);
                        let tl = ui.layout_text(
                            &latest.filename,
                            &TextStyle::new(12.0).weight(Weight::Semibold).truncate(tw),
                        );
                        let sl = ui.layout_text(
                            &format!("{ext} • {label}"),
                            &TextStyle::new(10.0).truncate(tw),
                        );
                        {
                            let mut p = ui.painter();
                            p.fill(
                                launch_r,
                                Corner::Radius(10.0),
                                if launch_resp.hovered {
                                    hover_fill
                                } else {
                                    base_fill
                                },
                            );
                            p.stroke(
                                launch_r,
                                Corner::Radius(10.0),
                                1.0,
                                text_col.alpha(if launch_resp.hovered { 0.30 } else { 0.12 }),
                            );
                            p.icon(
                                vec2(launch_r.min.x + 14.0, launch_r.center().y),
                                14.0,
                                icon,
                                accent,
                            );
                            p.text(
                                vec2(launch_r.min.x + 28.0, launch_r.min.y + 6.0),
                                &tl,
                                text_col,
                            );
                            p.text(
                                vec2(launch_r.min.x + 28.0, launch_r.min.y + 23.0),
                                &sl,
                                muted_col,
                            );
                            p.fill(
                                folder_r,
                                Corner::Radius(8.0),
                                if folder_resp.hovered {
                                    accent.alpha(0.24)
                                } else {
                                    base_fill
                                },
                            );
                            p.stroke(
                                folder_r,
                                Corner::Radius(8.0),
                                1.0,
                                text_col.alpha(if folder_resp.hovered { 0.34 } else { 0.14 }),
                            );
                            p.icon(
                                folder_r.center(),
                                13.0,
                                Icon::Folder,
                                if folder_resp.hovered {
                                    accent
                                } else {
                                    text_col
                                },
                            );
                        }
                        let _ = launch_resp.on_hover_text(ui, "Click to open file");
                        let _ = folder_resp.on_hover_text(ui, "Show in File Explorer");
                        if launch_resp.clicked {
                            ui.ctx.set(dl_hover_mem, false);
                            output.commands.push(AppCommand::OpenDownloadedFile {
                                path: latest.target_path.clone(),
                            });
                        } else if folder_resp.clicked {
                            ui.ctx.set(dl_hover_mem, false);
                            output.commands.push(AppCommand::RevealDownloadedFile {
                                path: latest.target_path.clone(),
                            });
                        }
                    } else {
                        ui.caption("No downloads recorded yet.");
                    }
                });
        }
    }
}

fn render_workspace_strip(ui: &mut Ui, state: &AppState, output: &mut SidebarOutput) {
    let active_ws = state.config.active_workspace_id.as_str();
    let ws_rename_id = Id::new("aether-sb-ws-rename");
    ui.horizontal(|ui| {
        ui.spacing = 6.0;
        for ws in &state.config.workspaces {
            let selected = ws.id == active_ws;
            let ws_col = parse_hex_color(&ws.color_hex).unwrap_or(ui.ctx.theme.accent);
            let mut rename_st: WorkspaceRenameState = ui.ctx.get(ws_rename_id);
            if rename_st.workspace_id.as_deref() == Some(ws.id.as_str()) {
                let edit_w = 104.0f32.min(ui.available_width().max(64.0));
                let edit_r = ui.allocate(vec2(edit_w, 26.0));
                let dark = ui.surface.darkness() > 0.5;
                let bg = if dark {
                    Color::rgb(0.11, 0.125, 0.16)
                } else {
                    Color::WHITE
                };
                {
                    let mut p = ui.painter();
                    p.fill(edit_r, Corner::Radius(8.0), bg);
                    p.stroke(edit_r, Corner::Radius(8.0), 1.5, ws_col);
                }
                let inner_e = edit_r.shrink2(vec2(6.0, 2.0));
                let mut eid = None;
                let mut efocus = false;
                ui.row_in_rect(("ws-rename-box", ws.id.as_str()), inner_e, |ui| {
                    let er = ui.add(
                        TextEdit::new(&mut rename_st.draft)
                            .frameless()
                            .hint("Workspace…")
                            .width(inner_e.width()),
                    );
                    eid = Some(er.id);
                    efocus = er.focused;
                });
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
                    ui.ctx.set(ws_rename_id, WorkspaceRenameState::default());
                } else if ((efocus || rename_st.saw_focus) && ui.ctx.input.take_key(Key::Enter))
                    || (rename_st.saw_focus && !efocus)
                {
                    let trimmed = rename_st.draft.trim().to_owned();
                    if !trimmed.is_empty() && trimmed != ws.name {
                        output.commands.push(AppCommand::RenameWorkspace {
                            workspace_id: ws.id.clone(),
                            name: trimmed,
                        });
                    }
                    ui.ctx.set(ws_rename_id, WorkspaceRenameState::default());
                } else {
                    ui.ctx.set(ws_rename_id, rename_st);
                }
                continue;
            }
            let btn = ui.add(
                Button::new(&ws.name)
                    .id(Id::new(("ws-pill", ws.id.as_str())))
                    .small()
                    .tinted(if selected { ws_col } else { Color::gray(0.35) })
                    .selected(selected)
                    .static_press(),
            );
            if btn.clicked {
                output.commands.push(AppCommand::SelectWorkspace {
                    workspace_id: ws.id.clone(),
                });
            }

            let menu_id = btn.id.with("ctx");
            context_menu(ui.ctx, &btn, 252.0, |ui| {
                ui.spacing = 4.0;
                ui.caption(&format!("Workspace: {}", ws.name));
                if ui
                    .add(MenuItem::new("Rename Workspace").icon(Icon::Pencil))
                    .clicked
                {
                    ui.ctx.set_popup(menu_id, false);
                    ui.ctx.set(
                        ws_rename_id,
                        WorkspaceRenameState {
                            workspace_id: Some(ws.id.clone()),
                            draft: ws.name.clone(),
                            needs_focus: true,
                            saw_focus: false,
                        },
                    );
                }
                if ui
                    .add(MenuItem::new("New Tab in Workspace").icon(Icon::Plus))
                    .clicked
                {
                    ui.ctx.set_popup(menu_id, false);
                    output.commands.push(AppCommand::SelectWorkspace {
                        workspace_id: ws.id.clone(),
                    });
                    output.commands.push(AppCommand::NewTab {
                        url: None,
                        private_mode: false,
                    });
                }
                ui.separator();
                ui.caption("Assigned Container:");
                for cont in &state.config.containers {
                    let prefix = if ws.container_id == cont.id {
                        "✓ "
                    } else {
                        ""
                    };
                    if ui
                        .add(MenuItem::new(&format!("{prefix}{}", cont.name)).icon(Icon::User))
                        .clicked
                    {
                        ui.ctx.set_popup(menu_id, false);
                        output.commands.push(AppCommand::SetWorkspaceContainer {
                            workspace_id: ws.id.clone(),
                            container_id: cont.id,
                        });
                    }
                }
                ui.separator();
                ui.caption("Switch Browser Profile:");
                for prof in &state.config.profiles {
                    let prefix = if state.profile.name == prof.id {
                        "✓ "
                    } else {
                        ""
                    };
                    if ui
                        .add(MenuItem::new(&format!("{prefix}{}", prof.name)).icon(Icon::User))
                        .clicked
                    {
                        ui.ctx.set_popup(menu_id, false);
                        output.commands.push(AppCommand::SwitchProfile {
                            profile_id: prof.id.clone(),
                        });
                    }
                }
                if state.config.workspaces.len() > 1 {
                    ui.separator();
                    if ui
                        .add(
                            MenuItem::new("Delete Workspace")
                                .icon(Icon::Trash)
                                .destructive(),
                        )
                        .clicked
                    {
                        ui.ctx.set_popup(menu_id, false);
                        output.commands.push(AppCommand::DeleteWorkspace {
                            workspace_id: ws.id.clone(),
                        });
                    }
                }
            });
            if popup_shown(ui.ctx, menu_id) || ui.ctx.popup_open(menu_id) {
                output.popup_open = true;
            }
        }
        ui.spacer();
        if bordered_icon_button(
            ui,
            Id::new("ws-add-btn"),
            Icon::Plus,
            24.0,
            false,
            true,
            "Create Workspace",
        )
        .clicked
        {
            let next_idx = state.config.workspaces.len() + 1;
            let palette = ["#3B82F6", "#8B5CF6", "#10B981", "#F59E0B", "#EC4899"];
            let color = palette[(next_idx - 1) % palette.len()].to_owned();
            output.commands.push(AppCommand::CreateWorkspace {
                name: format!("Space {next_idx}"),
                color_hex: color,
                container_id: 0,
                profile_name: "default".to_owned(),
            });
        }
    });
}

fn render_tabs_section(ui: &mut Ui, props: &SidebarProps<'_>, output: &mut SidebarOutput) {
    let state = props.state;
    let active_ws = state.config.active_workspace_id.as_str();

    render_workspace_strip(ui, state, output);
    ui.space(2.0);

    let ws_tabs: Vec<(usize, &crate::browser::Tab)> = state
        .tabs
        .iter()
        .enumerate()
        .filter(|(_, tab)| tab.workspace_id == active_ws)
        .collect();

    let pinned_tabs: Vec<(usize, &crate::browser::Tab)> =
        ws_tabs.iter().copied().filter(|(_, t)| t.pinned).collect();
    let regular_tabs: Vec<(usize, &crate::browser::Tab)> =
        ws_tabs.iter().copied().filter(|(_, t)| !t.pinned).collect();

    if pinned_tabs.is_empty() {
        if let Some((_drag_idx, dragged_id)) = ui.ctx.dragged::<(usize, String)>() {
            let drop_r = ui.allocate(vec2(ui.available_width(), 42.0));
            let hovered = ui.ctx.drag_over::<(usize, String)>(drop_r);
            let dark = ui.surface.darkness() > 0.5;
            let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
            let text_col = ui.surface.text_color();
            let fill = if hovered {
                accent.alpha(if dark { 0.24 } else { 0.16 })
            } else {
                accent.alpha(if dark { 0.10 } else { 0.08 })
            };
            let stroke = if hovered {
                accent.alpha(0.95)
            } else {
                accent.alpha(0.45)
            };
            let lbl = ui.layout_text(
                "Drop here to pin as Favorite",
                &TextStyle::new(11.5).weight(Weight::Medium),
            );
            {
                let mut p = ui.painter();
                p.fill(drop_r, Corner::Radius(11.0), fill);
                p.stroke(drop_r, Corner::Radius(11.0), 1.4, stroke);
                p.icon(
                    vec2(
                        drop_r.center().x - lbl.size.x * 0.5 - 10.0,
                        drop_r.center().y,
                    ),
                    13.0,
                    Icon::Pin,
                    accent,
                );
                p.text(
                    vec2(
                        drop_r.center().x - lbl.size.x * 0.5 + 8.0,
                        drop_r.center().y - lbl.size.y * 0.5,
                    ),
                    &lbl,
                    text_col,
                );
            }
            if ui.ctx.take_drop::<(usize, String)>(drop_r).is_some() {
                output
                    .commands
                    .push(AppCommand::TogglePinTab { tab_id: dragged_id });
            }
            ui.space(4.0);
        }
    } else {
        let shown_pins: Vec<(usize, &crate::browser::Tab)> =
            pinned_tabs.iter().copied().take(12).collect();
        let (row_counts, tile_h) = compute_pin_grid_rows(shown_pins.len(), ui.available_width());
        let icon_sz = (tile_h * 0.48).clamp(15.0, 22.0);
        let mut offset = 0usize;
        ui.spacing = 6.0;
        for row_cols in row_counts {
            let chunk = &shown_pins[offset..(offset + row_cols).min(shown_pins.len())];
            offset += chunk.len();
            ui.grid(chunk.len().max(1), 6.0, |ui, col| {
                let Some((idx, tab)) = chunk.get(col).copied() else {
                    let _ = ui.allocate(vec2(ui.available_width(), tile_h));
                    return;
                };
                let is_active =
                    idx == state.active_tab_index && state.sidebar.active_web_panel_id.is_none();
                let tile_r = ui.allocate(vec2(ui.available_width(), tile_h));
                let tile_id = Id::new(("pin-tab", tab.id.as_str()));
                let resp = ui.interact(tile_id, tile_r, Sense::Drag);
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
                } else {
                    glass_pill_bg(ui, resp.hovered, false)
                };
                let border = if is_active {
                    accent.alpha(0.75)
                } else if resp.hovered {
                    ui.surface.text_color().alpha(0.30)
                } else {
                    ui.surface.text_color().alpha(0.14)
                };
                let text_col = ui.surface.text_color();
                let fav = lookup_favicon_for_session_or_url(
                    Some(&tab.id),
                    &tab.url,
                    props.tab_favicons,
                    props.host_favicons,
                );
                {
                    let mut p = ui.painter();
                    p.fill(tile_r, Corner::Radius(11.0), fill);
                    p.stroke(tile_r, Corner::Radius(11.0), 1.0, border);
                    if let Some(fav_img) = fav {
                        p.image(
                            Rect::from_center_size(tile_r.center(), Vec2::splat(icon_sz)),
                            Corner::Radius(4.0),
                            fav_img,
                            rect(0.0, 0.0, 1.0, 1.0),
                            Color::WHITE,
                        );
                    } else {
                        let fallback_icon = if tab.is_secure {
                            Icon::Lock
                        } else {
                            Icon::Globe
                        };
                        let fg = if is_active { accent } else { text_col };
                        p.icon(
                            tile_r.center(),
                            (icon_sz - 1.5).max(13.0),
                            fallback_icon,
                            fg,
                        );
                    }
                    if tab.private_mode {
                        p.icon(
                            vec2(tile_r.max.x - 7.5, tile_r.min.y + 7.5),
                            9.5,
                            Icon::Incognito,
                            Color::rgb(0.62, 0.50, 0.98).ensure_contrast_on(dark),
                        );
                    }
                }
                // Drag-and-drop pinned tile reordering in sidebar grid.
                if resp.held
                    && !resp.released
                    && ui.ctx.input.down
                    && (ui.ctx.input.pointer.unwrap_or_default() - ui.ctx.input.press_origin)
                        .length()
                        > 5.0
                    && ui.ctx.dragged_id().is_none()
                {
                    ui.ctx.start_drag(
                        tile_id,
                        Box::new((idx, tab.id.clone())),
                        Vec2::splat(8.0),
                        tile_r.size(),
                    );
                }
                if let Some((_, dragged_id)) = ui.ctx.dragged::<(usize, String)>()
                    && dragged_id != tab.id
                {
                    let from_idx = state.tabs.iter().position(|t| t.id == dragged_id);
                    let dragged_is_pinned = from_idx
                        .and_then(|fi| state.tabs.get(fi))
                        .is_some_and(|t| t.pinned);
                    let pull_after = ui
                        .ctx
                        .input
                        .pointer
                        .is_some_and(|pt| pt.x >= tile_r.center().x);

                    if ui.ctx.drag_over::<(usize, String)>(tile_r) {
                        // React immediately from which side a pinned tab is pulled by adjusting position live.
                        let swap_mem = Id::new("aether-pin-live-swap-frame");
                        let last_swap: u64 = ui.ctx.get(swap_mem);
                        if dragged_is_pinned
                            && ui.ctx.frame > last_swap + 2
                            && let Some(fi) = from_idx
                            && ((fi < idx && pull_after) || (fi > idx && !pull_after))
                        {
                            ui.ctx.set(swap_mem, ui.ctx.frame);
                            output.commands.push(AppCommand::MovePinnedTab {
                                dragged_id: dragged_id.clone(),
                                target_id: tab.id.clone(),
                                after: pull_after,
                            });
                        }

                        let x = if pull_after {
                            tile_r.max.x
                        } else {
                            tile_r.min.x
                        };
                        ui.painter().fill(
                            Rect::from_min_size(
                                vec2(x - 1.5, tile_r.min.y + 4.0),
                                vec2(3.0, tile_r.height() - 8.0),
                            ),
                            Corner::Capsule,
                            accent,
                        );
                    }
                    if ui.ctx.take_drop::<(usize, String)>(tile_r).is_some() {
                        output.commands.push(AppCommand::MovePinnedTab {
                            dragged_id,
                            target_id: tab.id.clone(),
                            after: pull_after,
                        });
                    }
                }
                let resp = resp.on_hover_text(ui, &tab.title);
                if resp.clicked {
                    output.commands.push(AppCommand::SelectTab {
                        tab_id: tab.id.clone(),
                    });
                } else if resp.hovered && ui.ctx.input.middle_released {
                    output.commands.push(AppCommand::CloseTab {
                        tab_id: tab.id.clone(),
                    });
                }
                render_tab_context_menu(ui.ctx, &resp, tab, state, idx, false, false, output);
            });
        }
        if let Some((_, dragged_id)) = ui.ctx.dragged::<(usize, String)>()
            && !state
                .tabs
                .iter()
                .find(|t| t.id == dragged_id)
                .is_some_and(|t| t.pinned)
            && shown_pins.len() < 12
        {
            let tail_r = ui.allocate(vec2(ui.available_width(), 28.0));
            let hovering = ui.ctx.drag_over::<(usize, String)>(tail_r);
            let accent = ui.ctx.theme.accent;
            let tail_sec_col = ui.surface.secondary_color();
            let lbl = ui.layout_text("+ Drop here to add Favorite", &TextStyle::new(10.5));
            {
                let mut p = ui.painter();
                p.fill(
                    tail_r,
                    Corner::Radius(9.0),
                    accent.alpha(if hovering { 0.22 } else { 0.10 }),
                );
                p.stroke(
                    tail_r,
                    Corner::Radius(9.0),
                    1.0,
                    accent.alpha(if hovering { 0.90 } else { 0.40 }),
                );
                p.text(tail_r.center() - lbl.size * 0.5, &lbl, tail_sec_col);
            }
            if ui.ctx.take_drop::<(usize, String)>(tail_r).is_some()
                && let Some((_, last_pin)) = shown_pins.last()
            {
                output.commands.push(AppCommand::MovePinnedTab {
                    dragged_id,
                    target_id: last_pin.id.clone(),
                    after: true,
                });
            }
        }
        ui.separator();
    }

    ui.grid(2, 6.0, |ui, col| {
        if col == 0 {
            if ui
                .add(
                    Button::new("New Tab")
                        .icon(Icon::Plus)
                        .small()
                        .static_press()
                        .width(ui.available_width()),
                )
                .clicked
            {
                output.commands.push(AppCommand::NewTab {
                    url: None,
                    private_mode: false,
                });
            }
        } else if ui
            .add(
                Button::new("Private")
                    .icon(Icon::Incognito)
                    .small()
                    .static_press()
                    .width(ui.available_width()),
            )
            .clicked
        {
            output.commands.push(AppCommand::NewTab {
                url: None,
                private_mode: true,
            });
        }
    });

    let active_cid = state.active_container_id();
    let closed_for_container: Vec<(usize, &crate::browser::ClosedTabSnapshot)> = {
        let len = state.closed_tabs.len();
        state
            .closed_tabs
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, snap)| snap.container_id == active_cid)
            .map(|(orig_idx, snap)| (len - 1 - orig_idx, snap))
            .collect()
    };

    let mut restore_btn_rect: Option<Rect> = None;
    let mut restore_btn_hovered = false;
    ui.bottom(|ui| {
        let restore_lbl = if closed_for_container.is_empty() {
            "Restore".to_owned()
        } else {
            format!("Restore ({})", closed_for_container.len())
        };
        let btn = ui.add(
            Button::new(&restore_lbl)
                .icon(Icon::RotateCcw)
                .small()
                .static_press()
                .width(ui.available_width()),
        );
        restore_btn_rect = Some(btn.rect);
        restore_btn_hovered = btn.hovered;
        if btn.clicked {
            output.commands.push(AppCommand::RestoreLastClosedTab);
        }
    });

    // Hover popover over Restore button: shows 5 latest closed tabs in active container.
    if let Some(btn_r) = restore_btn_rect {
        let hover_open_mem = Id::new("aether-restore-hover-open");
        let show_more_mem = Id::new("aether-restore-show-more");
        let hover_rect_mem = Id::new("aether-restore-hover-rect");
        let was_open = ui.ctx.get::<bool>(hover_open_mem);
        let prev_card: Option<Rect> = ui.ctx.get(hover_rect_mem);
        let ptr_in_card = ui.ctx.input.pointer.is_some_and(|p| {
            let zone = match prev_card {
                Some(r) => btn_r.union(r).expand(6.0),
                None => btn_r.expand(8.0),
            };
            zone.contains(p)
        });
        let is_open =
            !closed_for_container.is_empty() && (restore_btn_hovered || (was_open && ptr_in_card));
        ui.ctx.set(hover_open_mem, is_open);
        if !is_open {
            ui.ctx.set(show_more_mem, false);
            ui.ctx.set(hover_rect_mem, None::<Rect>);
        } else {
            let mut show_more = ui.ctx.get::<bool>(show_more_mem);
            let total = closed_for_container.len();
            let visible_count = if show_more {
                total.min(8)
            } else {
                total.min(5)
            };
            let list_h = if show_more {
                (visible_count as f32 * 46.0 + 12.0).clamp(96.0, 290.0)
            } else {
                visible_count as f32 * 46.0
            };
            let extra_more_h = if total > 5 { 34.0 } else { 0.0 };
            let card_h = (64.0 + list_h + extra_more_h).min(424.0);
            let card_w = (btn_r.width() + 56.0).clamp(248.0, 320.0);
            let card_x = (btn_r.min.x).clamp(8.0, (ui.ctx.screen.max.x - card_w - 8.0).max(8.0));
            let card_y = (btn_r.min.y - card_h - 8.0).max(8.0);
            let card_rect = Rect::from_min_size(vec2(card_x, card_y), vec2(card_w, card_h));
            ui.ctx.set(hover_rect_mem, Some(card_rect));
            output.blocked_rects.push(card_rect);
            output.popup_open = true;

            Panel::new("aether-restore-hover-panel", card_rect)
                .corner(Corner::Radius(14.0))
                .padding(10.0)
                .order(Order::Popup)
                .show(ui.ctx, |ui| {
                    ui.spacing = 4.0;
                    ui.space(2.0);
                    ui.horizontal(|ui| {
                        ui.strong("Recently Closed");
                        ui.spacer();
                        ui.caption(&format!("{total}"));
                    });
                    ui.space(4.0);
                    ui.separator();
                    ui.space(4.0);
                    if show_more {
                        ScrollArea::new()
                            .id("aether-restore-scroll")
                            .fade(4.0, 4.0)
                            .show(ui, |ui| {
                                ui.spacing = 4.0;
                                for &(rev_idx, snap) in &closed_for_container {
                                    let fav = lookup_favicon_for_session_or_url(
                                        None,
                                        &snap.url,
                                        props.tab_favicons,
                                        props.host_favicons,
                                    );
                                    let row = list_item_card(
                                        ui,
                                        Id::new(("restore-item", rev_idx)),
                                        Icon::RotateCcw,
                                        fav,
                                        &snap.title,
                                        &snap.url,
                                        None,
                                        None,
                                    );
                                    if row.clicked {
                                        output.commands.push(AppCommand::RestoreClosedTabAt {
                                            rev_index: rev_idx,
                                        });
                                        ui.ctx.set(hover_open_mem, false);
                                    }
                                }
                            });
                    } else {
                        for &(rev_idx, snap) in closed_for_container.iter().take(5) {
                            let fav = lookup_favicon_for_session_or_url(
                                None,
                                &snap.url,
                                props.tab_favicons,
                                props.host_favicons,
                            );
                            let row = list_item_card(
                                ui,
                                Id::new(("restore-item", rev_idx)),
                                Icon::RotateCcw,
                                fav,
                                &snap.title,
                                &snap.url,
                                None,
                                None,
                            );
                            if row.clicked {
                                output
                                    .commands
                                    .push(AppCommand::RestoreClosedTabAt { rev_index: rev_idx });
                                ui.ctx.set(hover_open_mem, false);
                            }
                        }
                        if total > 5 {
                            let more_lbl = format!("Show More ({})", total - 5);
                            if ui
                                .add(
                                    Button::new(&more_lbl)
                                        .icon(Icon::ChevronDown)
                                        .small()
                                        .static_press()
                                        .width(ui.available_width()),
                                )
                                .clicked
                            {
                                show_more = true;
                                ui.ctx.set(show_more_mem, true);
                            }
                        }
                    }
                });
        }
    }

    let ws_groups: Vec<&crate::browser::TabGroup> = state
        .tab_groups
        .iter()
        .filter(|g| g.workspace_id == active_ws)
        .collect();

    let first_regular_idx = regular_tabs.first().map(|(i, _)| *i);
    let last_regular_idx = regular_tabs.last().map(|(i, _)| *i);

    ScrollArea::new()
        .id("aether-vertical-tabs")
        .fade(6.0, 6.0)
        .show(ui, |ui| {
            ui.spacing = 4.0;

            for grp in &ws_groups {
                let grp_tabs: Vec<(usize, &crate::browser::Tab)> = regular_tabs
                    .iter()
                    .copied()
                    .filter(|(_, t)| t.group_id.as_deref() == Some(grp.id.as_str()))
                    .collect();

                render_group_folder_header(ui, grp, grp_tabs.len(), output);
                if !grp.collapsed {
                    for (idx, tab) in grp_tabs {
                        let can_up = first_regular_idx.is_some_and(|first| idx > first);
                        let can_down = last_regular_idx.is_some_and(|last| idx < last);
                        render_tab_row(
                            ui,
                            idx,
                            tab,
                            state,
                            lookup_favicon_for_session_or_url(
                                Some(&tab.id),
                                &tab.url,
                                props.tab_favicons,
                                props.host_favicons,
                            ),
                            true,
                            can_up,
                            can_down,
                            output,
                        );
                    }
                    for (_, title, ws_id, g_id, progress) in props.closing_tabs {
                        if ws_id == active_ws && g_id.as_deref() == Some(grp.id.as_str()) {
                            render_closing_tab_row(ui, title, true, *progress);
                        }
                    }
                }
            }

            if !ws_groups.is_empty() && ui.ctx.dragged::<(usize, String)>().is_some() {
                let drop_rect = ui.allocate(vec2(ui.available_width(), 24.0));
                let hovering = ui.ctx.drag_over::<(usize, String)>(drop_rect);
                {
                    let accent = ui.ctx.theme.accent;
                    let text_col = ui.surface.text_color();
                    let sec_col = ui.surface.secondary_color();
                    let bg = if hovering {
                        accent.alpha(0.22)
                    } else {
                        text_col.alpha(0.06)
                    };
                    let stroke_col = if hovering {
                        accent.alpha(0.85)
                    } else {
                        text_col.alpha(0.18)
                    };
                    let st = TextStyle::new(11.0);
                    let l = ui.layout_text("Drop here to ungroup tab", &st);
                    let mut p = ui.painter();
                    p.fill(drop_rect, Corner::Radius(8.0), bg);
                    p.stroke(drop_rect, Corner::Radius(8.0), 1.0, stroke_col);
                    p.text(drop_rect.center() - l.size * 0.5, &l, sec_col);
                }
                if let Some((_idx, dragged_id)) = ui.ctx.take_drop::<(usize, String)>(drop_rect) {
                    output.commands.push(AppCommand::SetTabGroup {
                        tab_id: dragged_id,
                        group_id: None,
                    });
                }
            }

            let ungrouped: Vec<(usize, &crate::browser::Tab)> = regular_tabs
                .iter()
                .copied()
                .filter(|(_, t)| {
                    t.group_id
                        .as_deref()
                        .is_none_or(|gid| !ws_groups.iter().any(|g| g.id == gid))
                })
                .collect();

            for (idx, tab) in ungrouped {
                let can_up = first_regular_idx.is_some_and(|first| idx > first);
                let can_down = last_regular_idx.is_some_and(|last| idx < last);
                render_tab_row(
                    ui,
                    idx,
                    tab,
                    state,
                    lookup_favicon_for_session_or_url(
                        Some(&tab.id),
                        &tab.url,
                        props.tab_favicons,
                        props.host_favicons,
                    ),
                    false,
                    can_up,
                    can_down,
                    output,
                );
            }
            for (_, title, ws_id, g_id, progress) in props.closing_tabs {
                let is_ungrouped = g_id
                    .as_deref()
                    .is_none_or(|gid| !ws_groups.iter().any(|g| g.id == gid));
                if ws_id == active_ws && is_ungrouped {
                    render_closing_tab_row(ui, title, false, *progress);
                }
            }
        });
}

fn render_closing_tab_row(ui: &mut Ui, title: &str, indented: bool, progress: f32) {
    let p = progress.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - p).powi(3);
    let h = (34.0 * (1.0 - ease)).max(1.0);
    let alloc = ui.allocate(vec2(ui.available_width(), h));
    if h < 8.0 {
        return;
    }
    let base = if indented {
        Rect {
            min: vec2(alloc.min.x + 12.0, alloc.min.y),
            max: alloc.max,
        }
    } else {
        alloc
    };
    let row_r = base.shrink2(vec2(6.0 * ease, 0.0));
    let alpha = (1.0 - p).powi(2).clamp(0.0, 1.0);
    let dark = ui.ctx.theme.dark;
    let fill = if dark {
        Color::rgba(0.11, 0.13, 0.18, 0.86 * alpha)
    } else {
        Color::rgba(0.86, 0.89, 0.94, 0.88 * alpha)
    };
    let text_col = if dark {
        Color::gray(0.86).alpha(alpha)
    } else {
        Color::gray(0.18).alpha(alpha)
    };
    let border_col = if dark {
        Color::white(0.14 * alpha)
    } else {
        Color::gray(0.55).alpha(alpha)
    };
    let tl = ui.layout_text(
        title,
        &TextStyle::new(12.0).truncate((row_r.width() - 30.0).max(20.0)),
    );
    let mut paint = ui.painter();
    paint.clip = alloc;
    paint.fill(row_r, Corner::Radius(10.0), fill);
    paint.stroke(row_r, Corner::Radius(10.0), 1.0, border_col);
    if h >= 20.0 {
        paint.text(
            vec2(row_r.min.x + 24.0, row_r.center().y - tl.size.y * 0.5),
            &tl,
            text_col,
        );
    }
}

fn render_group_folder_header(
    ui: &mut Ui,
    grp: &crate::browser::TabGroup,
    member_count: usize,
    output: &mut SidebarOutput,
) {
    let w = ui.available_width();
    let row_rect = ui.allocate(vec2(w, 30.0));
    let id = Id::new(("grp-hdr", grp.id.as_str()));
    let rename_store_id = Id::new("aether-grp-rename-state");
    let mut rename_st: GroupRenameState = ui.ctx.get(rename_store_id);
    let is_renaming = rename_st.group_id.as_deref() == Some(grp.id.as_str());

    let grp_col = parse_hex_color(&grp.color_hex).unwrap_or(ui.ctx.theme.accent);
    if is_renaming {
        let dark = ui.surface.darkness() > 0.5;
        let flat_bg = if dark {
            Color::rgb(0.11, 0.125, 0.16)
        } else {
            Color::WHITE
        };
        let flat_border = grp_col.alpha(0.90);
        {
            let mut p = ui.painter();
            p.fill(row_rect, Corner::Radius(8.0), flat_bg);
            p.stroke(row_rect, Corner::Radius(8.0), 1.5, flat_border);
            let pill = Rect::from_min_size(
                vec2(row_rect.min.x + 5.0, row_rect.min.y + 6.0),
                vec2(3.5, row_rect.height() - 12.0),
            );
            p.fill(pill, Corner::Capsule, grp_col);
        }
        let edit_r = Rect::from_min_size(
            vec2(row_rect.min.x + 14.0, row_rect.min.y + 2.0),
            vec2((w - 20.0).max(40.0), 26.0),
        );
        let mut edit_id = None;
        let mut edit_focused = false;
        ui.row_in_rect(("grp-rename-row", grp.id.as_str()), edit_r, |ui| {
            ui.spacing = 2.0;
            let er = ui.add(
                TextEdit::new(&mut rename_st.draft)
                    .frameless()
                    .hint("Group name…")
                    .width((edit_r.width() - 4.0).max(32.0)),
            );
            edit_id = Some(er.id);
            edit_focused = er.focused;
        });
        if rename_st.needs_focus
            && let Some(eid) = edit_id
        {
            focus_and_select_all(ui.ctx, eid, rename_st.draft.len());
            rename_st.needs_focus = false;
            rename_st.saw_focus = false;
        } else if edit_focused {
            rename_st.saw_focus = true;
        }
        let enter_hit = (edit_focused || rename_st.saw_focus) && ui.ctx.input.take_key(Key::Enter);
        let esc_hit = ui.ctx.input.take_key(Key::Escape);
        if esc_hit {
            ui.ctx.set(rename_store_id, GroupRenameState::default());
        } else if enter_hit || (rename_st.saw_focus && !edit_focused) {
            let trimmed = rename_st.draft.trim();
            if !trimmed.is_empty() {
                output.commands.push(AppCommand::RenameTabGroup {
                    group_id: grp.id.clone(),
                    title: trimmed.to_owned(),
                });
            }
            ui.ctx.set(rename_store_id, GroupRenameState::default());
        } else {
            ui.ctx.set(rename_store_id, rename_st);
        }
        return;
    }

    let pencil_rect = Rect::from_center_size(
        vec2(row_rect.max.x - 15.0, row_rect.center().y),
        Vec2::splat(20.0),
    );
    let body_rect = Rect {
        min: row_rect.min,
        max: vec2(
            (pencil_rect.min.x - 2.0).max(row_rect.min.x + 24.0),
            row_rect.max.y,
        ),
    };
    let resp = ui.interact(id, body_rect, Sense::Click);
    let edit_btn_resp = ui.interact(id.with("rename-btn"), pencil_rect, Sense::Click);
    if resp.hovered || edit_btn_resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let drop_hover = ui.ctx.drag_over::<(usize, String)>(row_rect);
    let fill = if drop_hover {
        grp_col.alpha(0.28)
    } else if resp.hovered || edit_btn_resp.hovered {
        ui.surface.strong_fill_color()
    } else {
        grp_col.alpha(0.11)
    };
    let border = if drop_hover {
        grp_col
    } else {
        grp_col.alpha(0.42)
    };

    let chev = if grp.collapsed {
        Icon::ChevronRight
    } else {
        Icon::ChevronDown
    };
    let label_l = ui.layout_text(
        &format!("{} ({member_count})", grp.title),
        &TextStyle::new(11.5)
            .weight(Weight::Semibold)
            .truncate((w - 58.0).max(20.0)),
    );
    let text_col = ui.surface.text_color();
    let muted_col = ui.surface.secondary_color();
    let hover_pill = ui.surface.strong_fill_color();
    {
        let mut p = ui.painter();
        p.fill(row_rect, Corner::Radius(9.0), fill);
        p.stroke(row_rect, Corner::Radius(9.0), 1.0, border);
        let pill = Rect::from_min_size(
            vec2(row_rect.min.x + 5.0, row_rect.min.y + 6.0),
            vec2(3.5, row_rect.height() - 12.0),
        );
        p.fill(pill, Corner::Capsule, grp_col);
        p.icon(
            vec2(row_rect.min.x + 17.0, row_rect.center().y),
            12.0,
            chev,
            grp_col,
        );
        p.text(
            vec2(
                row_rect.min.x + 28.0,
                row_rect.center().y - label_l.size.y * 0.5,
            ),
            &label_l,
            text_col,
        );
        if resp.hovered || edit_btn_resp.hovered {
            if edit_btn_resp.hovered {
                p.fill(pencil_rect, Corner::Radius(5.0), hover_pill);
            }
            p.icon(
                pencil_rect.center(),
                10.5,
                Icon::Pencil,
                if edit_btn_resp.hovered {
                    text_col
                } else {
                    muted_col
                },
            );
        }
    }

    if let Some((_from_idx, from_id)) = ui.ctx.take_drop::<(usize, String)>(row_rect) {
        output.commands.push(AppCommand::SetTabGroup {
            tab_id: from_id,
            group_id: Some(grp.id.clone()),
        });
    }

    if edit_btn_resp.clicked {
        ui.ctx.set(
            rename_store_id,
            GroupRenameState {
                group_id: Some(grp.id.clone()),
                draft: grp.title.clone(),
                needs_focus: true,
                saw_focus: false,
            },
        );
    } else if resp.clicked {
        output.commands.push(AppCommand::ToggleGroupCollapsed {
            group_id: grp.id.clone(),
        });
    }

    let menu_id = resp.id.with("ctx");
    context_menu(ui.ctx, &resp, 214.0, |ui| {
        if ui
            .add(MenuItem::new("New Tab in Group").icon(Icon::Plus))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::NewTab {
                url: None,
                private_mode: false,
            });
        }
        MenuItem::new("Folder Color")
            .icon(Icon::Palette)
            .submenu(ui, |ui| {
                for (cname, hex) in [
                    ("Sky Blue", "#60A5FA"),
                    ("Violet", "#A78BFA"),
                    ("Emerald", "#34D399"),
                    ("Amber", "#FBBF24"),
                    ("Rose", "#F472B6"),
                    ("Coral", "#FB7185"),
                ] {
                    if ui
                        .add(MenuItem::new(cname).checked(grp.color_hex == hex))
                        .clicked
                    {
                        ui.ctx.set_popup(menu_id, false);
                        output.commands.push(AppCommand::SetGroupColor {
                            group_id: grp.id.clone(),
                            color_hex: hex.to_owned(),
                        });
                    }
                }
            });
        if ui
            .add(MenuItem::new("Rename Group").icon(Icon::Pencil))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            ui.ctx.set(
                rename_store_id,
                GroupRenameState {
                    group_id: Some(grp.id.clone()),
                    draft: grp.title.clone(),
                    needs_focus: true,
                    saw_focus: false,
                },
            );
        }
        if ui
            .add(MenuItem::new("Ungroup Tabs").icon(Icon::Layers))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::UngroupTabGroup {
                group_id: grp.id.clone(),
            });
        }
        ui.separator();
        if ui
            .add(
                MenuItem::new("Close Group & Tabs")
                    .icon(Icon::Trash)
                    .destructive(),
            )
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::DeleteGroupAndTabs {
                group_id: grp.id.clone(),
            });
        }
    });
    if popup_shown(ui.ctx, menu_id) || ui.ctx.popup_open(menu_id) {
        output.popup_open = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn render_tab_row(
    ui: &mut Ui,
    idx: usize,
    tab: &crate::browser::Tab,
    state: &AppState,
    favicon: Option<ImageId>,
    indented: bool,
    can_move_up: bool,
    can_move_down: bool,
    output: &mut SidebarOutput,
) {
    let is_active = state
        .active_tab()
        .is_some_and(|active| active.id == tab.id && state.sidebar.active_web_panel_id.is_none());

    let w = ui.available_width();
    let h = if state.sidebar.compact_tabs {
        30.0
    } else {
        36.0
    };
    let alloc = ui.allocate(vec2(w, h));
    let row_rect = if indented {
        Rect {
            min: vec2(alloc.min.x + 12.0, alloc.min.y),
            max: alloc.max,
        }
    } else {
        alloc
    };
    let close_rect = Rect::from_center_size(
        vec2(row_rect.max.x - 14.0, row_rect.center().y),
        Vec2::splat(20.0),
    );
    let body_rect = Rect {
        min: row_rect.min,
        max: vec2(
            (close_rect.min.x - 4.0).max(row_rect.min.x + 24.0),
            row_rect.max.y,
        ),
    };

    let row_id = Id::new(("tab-row", tab.id.as_str()));
    let row_resp = ui.interact(row_id, body_rect, Sense::Drag);
    let close_id = Id::new(("tab-close", tab.id.as_str()));
    let close_resp = ui.interact(close_id, close_rect, Sense::Click);

    if row_resp.hovered || close_resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let accent = ui.ctx.theme.accent;
    let text_color = ui.surface.text_color();
    let muted_color = ui.surface.secondary_color();
    let hovered = row_resp.hovered || close_resp.hovered;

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
    let bg = if is_active {
        if dark && ui.surface.is_glass() {
            Color::rgba(0.04, 0.06, 0.10, 0.52).lerp(accent, 0.28)
        } else {
            accent.alpha(if dark { 0.24 } else { 0.16 })
        }
    } else {
        glass_pill_bg(ui, hovered, tab.suspended)
    };
    let border = if is_active {
        if dark {
            Color::white(0.34)
        } else {
            Color::gray(0.62)
        }
    } else if hovered {
        text_color.alpha(0.28)
    } else {
        text_color.alpha(0.12)
    };

    let status_icon = match tab.load_state {
        TabLoadState::Loading => Icon::RotateCw,
        TabLoadState::Error | TabLoadState::Crashed => Icon::Warning,
        TabLoadState::Suspended => Icon::Moon,
        TabLoadState::Idle if tab.url.starts_with("aether://home") => Icon::Home,
        TabLoadState::Idle => Icon::Globe,
    };
    let status_color = match tab.load_state {
        TabLoadState::Loading => accent,
        TabLoadState::Error | TabLoadState::Crashed => Color::RED,
        TabLoadState::Suspended => muted_color,
        TabLoadState::Idle if is_active => accent,
        TabLoadState::Idle => muted_color,
    };

    let priv_reserve = if tab.private_mode { 18.0 } else { 0.0 };
    let text_avail =
        (body_rect.width() - if cont_color.is_some() { 44.0 } else { 32.0 } - priv_reserve)
            .max(20.0);
    let title_style = TextStyle::new(12.5)
        .weight(if is_active {
            Weight::Semibold
        } else {
            Weight::Regular
        })
        .truncate(text_avail);
    let title_layout = ui.layout_text(&tab.title, &title_style);

    let spin_angle = (ui.ctx.time as f32) * 5.2;
    if tab.load_state == TabLoadState::Loading {
        ui.ctx.request_repaint();
    }

    {
        let mut p = ui.painter();
        p.fill(row_rect, Corner::Radius(10.0), bg);
        p.stroke(row_rect, Corner::Radius(10.0), 1.0, border);

        let icon_center = vec2(row_rect.min.x + 15.0, row_rect.center().y);
        if tab.load_state == TabLoadState::Loading {
            p.arc(
                icon_center,
                6.2,
                1.9,
                spin_angle,
                4.3,
                accent,
                accent.alpha(0.25),
            );
        } else if let Some(fav_img) = favicon
            && !matches!(tab.load_state, TabLoadState::Error | TabLoadState::Crashed)
        {
            p.image(
                Rect::from_center_size(icon_center, Vec2::splat(15.0)),
                Corner::Radius(4.0),
                fav_img,
                rect(0.0, 0.0, 1.0, 1.0),
                if tab.load_state == TabLoadState::Suspended {
                    Color::WHITE.alpha(0.60)
                } else {
                    Color::WHITE
                },
            );
        } else {
            p.icon(icon_center, 13.5, status_icon, status_color);
        }

        if tab.private_mode {
            p.icon(
                vec2(close_rect.min.x - 10.0, row_rect.center().y),
                12.5,
                Icon::Incognito,
                Color::rgb(0.62, 0.50, 0.98).ensure_contrast_on(dark),
            );
        }

        if let Some(cc) = cont_color {
            let dot_x = if tab.private_mode {
                close_rect.min.x - 23.0
            } else {
                close_rect.min.x - 8.0
            };
            let dot = Rect::from_center_size(vec2(dot_x, row_rect.center().y), Vec2::splat(6.5));
            p.fill(dot, Corner::Capsule, cc);
        }

        p.text(
            vec2(
                row_rect.min.x + 28.0,
                row_rect.center().y - title_layout.size.y * 0.5,
            ),
            &title_layout,
            if tab.suspended {
                text_color.alpha(0.60)
            } else {
                text_color
            },
        );

        if close_resp.hovered {
            p.fill(close_rect, Corner::Radius(6.0), Color::RED.alpha(0.18));
            p.stroke(close_rect, Corner::Radius(6.0), 1.0, Color::RED.alpha(0.45));
        }
        p.icon(
            close_rect.center(),
            10.5,
            Icon::Close,
            if close_resp.hovered {
                Color::RED
            } else {
                muted_color
            },
        );
    }

    // Drag-and-drop: edges = reorder, center 44% = group into folder!
    if row_resp.held
        && !row_resp.released
        && ui.ctx.input.down
        && (ui.ctx.input.pointer.unwrap_or_default() - ui.ctx.input.press_origin).length() > 6.0
        && ui.ctx.dragged_id().is_none()
    {
        ui.ctx.start_drag(
            row_id,
            Box::new((idx, tab.id.clone())),
            Vec2::splat(8.0),
            row_rect.size(),
        );
    }
    if let Some((from_idx, dragged_id)) = ui.ctx.dragged::<(usize, String)>()
        && dragged_id != tab.id
    {
        let dragged_is_pinned = state.tabs.iter().any(|t| t.id == dragged_id && t.pinned);
        let center_zone = Rect {
            min: vec2(row_rect.min.x, row_rect.min.y + row_rect.height() * 0.22),
            max: vec2(row_rect.max.x, row_rect.max.y - row_rect.height() * 0.22),
        };
        let ptr_in_center = !dragged_is_pinned
            && ui
                .ctx
                .input
                .pointer
                .is_some_and(|pt| center_zone.contains(pt));
        if ui.ctx.drag_over::<(usize, String)>(row_rect) {
            if ptr_in_center {
                ui.painter()
                    .stroke(row_rect, Corner::Radius(10.0), 2.0, accent);
            } else {
                let y = if from_idx < idx {
                    row_rect.max.y
                } else {
                    row_rect.min.y
                };
                ui.painter().fill(
                    Rect::from_min_size(vec2(row_rect.min.x + 4.0, y - 1.0), vec2(w - 8.0, 2.0)),
                    Corner::Capsule,
                    accent,
                );
            }
        }
        if ui.ctx.take_drop::<(usize, String)>(row_rect).is_some() {
            if ptr_in_center {
                output.commands.push(AppCommand::GroupTabsViaDrop {
                    dragged_id,
                    target_id: tab.id.clone(),
                });
            } else {
                output.commands.push(AppCommand::ReorderTabs {
                    from_idx,
                    to_idx: idx,
                });
            }
        }
    }

    if close_resp.clicked || (hovered && ui.ctx.input.middle_released) {
        output.commands.push(AppCommand::CloseTab {
            tab_id: tab.id.clone(),
        });
    } else if row_resp.clicked {
        output.commands.push(AppCommand::SelectTab {
            tab_id: tab.id.clone(),
        });
    }

    render_tab_context_menu(
        ui.ctx,
        &row_resp,
        tab,
        state,
        idx,
        can_move_up,
        can_move_down,
        output,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_tab_context_menu(
    ctx: &mut Context,
    target: &Response,
    tab: &crate::browser::Tab,
    state: &AppState,
    idx: usize,
    can_move_up: bool,
    can_move_down: bool,
    output: &mut SidebarOutput,
) {
    let menu_id = target.id.with("ctx");
    context_menu(ctx, target, 242.0, |ui| {
        if ui
            .add(MenuItem::new(if tab.pinned { "Unpin Tab" } else { "Pin Tab" }).icon(Icon::Pin))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::TogglePinTab {
                tab_id: tab.id.clone(),
            });
        }
        if tab.pinned
            && ui
                .add(MenuItem::new("Update Pinned URL to Current").icon(Icon::Link))
                .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::UpdatePinnedUrl {
                tab_id: tab.id.clone(),
            });
        }
        if ui
            .add(MenuItem::new("Duplicate Tab (Ctrl+Shift+D)").icon(Icon::Copy))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::DuplicateTab {
                tab_id: tab.id.clone(),
            });
        }
        if ui
            .add(
                MenuItem::new(if tab.suspended {
                    "Wake Tab"
                } else {
                    "Put Tab to Sleep"
                })
                .icon(Icon::Moon),
            )
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::ToggleSuspendTab {
                tab_id: tab.id.clone(),
            });
        }
        if tab.group_id.is_some() {
            if ui
                .add(MenuItem::new("Remove from Group").icon(Icon::Layers))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                output.commands.push(AppCommand::SetTabGroup {
                    tab_id: tab.id.clone(),
                    group_id: None,
                });
            }
        } else if ui
            .add(MenuItem::new("Add to New Folder Group").icon(Icon::Folder))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::CreateGroup {
                title: "Tab Folder".to_owned(),
                color_hex: "#60A5FA".to_owned(),
                tab_id: Some(tab.id.clone()),
            });
        }

        if !state.config.containers.is_empty() {
            ui.separator();
            ui.caption("Reopen in Container:");
            for cont in &state.config.containers {
                let prefix = if tab.container_id == cont.id {
                    "✓ "
                } else {
                    ""
                };
                if ui
                    .add(
                        MenuItem::new(&format!("{prefix}{}", cont.name))
                            .icon(resolve_container_visual(&state.config.containers, cont.id).icon),
                    )
                    .clicked
                {
                    ui.ctx.set_popup(menu_id, false);
                    output.commands.push(AppCommand::SetTabContainer {
                        tab_id: tab.id.clone(),
                        container_id: cont.id,
                    });
                }
            }
        }

        if state.config.workspaces.len() > 1 {
            ui.separator();
            ui.caption("Move to Workspace:");
            for ws in state
                .config
                .workspaces
                .iter()
                .filter(|w| w.id != tab.workspace_id)
            {
                if ui.add(MenuItem::new(&ws.name).icon(Icon::Layers)).clicked {
                    ui.ctx.set_popup(menu_id, false);
                    output.commands.push(AppCommand::MoveTabToWorkspace {
                        tab_id: tab.id.clone(),
                        workspace_id: ws.id.clone(),
                    });
                }
            }
        }

        if can_move_up
            && ui
                .add(MenuItem::new("Move Tab Up").icon(Icon::ArrowUp))
                .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::ReorderTabs {
                from_idx: idx,
                to_idx: idx - 1,
            });
        }
        if can_move_down
            && ui
                .add(MenuItem::new("Move Tab Down").icon(Icon::ChevronDown))
                .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::ReorderTabs {
                from_idx: idx,
                to_idx: idx + 1,
            });
        }
        ui.separator();
        let close_lbl = if tab.pinned {
            "Sleep Pinned Tab (Ctrl+W)"
        } else {
            "Close Tab"
        };
        if ui
            .add(MenuItem::new(close_lbl).icon(Icon::Close).destructive())
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            output.commands.push(AppCommand::CloseTab {
                tab_id: tab.id.clone(),
            });
        }
    });

    if popup_shown(ctx, menu_id) || ctx.popup_open(menu_id) {
        output.popup_open = true;
    }
}

fn render_section_header(ui: &mut Ui, title: &str, right_buttons: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    let row_rect = ui.allocate(vec2(w, 30.0));
    ui.row_in_rect(("sb-sec-hdr", title), row_rect, |ui| {
        ui.spacing = 6.0;
        let t_col = ui.surface.secondary_color();
        let l = ui.layout_text(title, &TextStyle::new(11.0).weight(Weight::Semibold));
        let box_r = ui.allocate(vec2(l.size.x + 2.0, 26.0));
        ui.painter().text(
            vec2(box_r.min.x, box_r.center().y - l.size.y * 0.5),
            &l,
            t_col,
        );
        ui.spacer();
        right_buttons(ui);
    });
    ui.space(2.0);
    ui.separator();
    ui.space(4.0);
}

fn render_bookmarks_section(ui: &mut Ui, props: &SidebarProps<'_>, output: &mut SidebarOutput) {
    let state = props.state;
    render_section_header(ui, "BOOKMARKS", |ui| {
        if state.active_url().is_some()
            && ui
                .add(
                    Button::new("Add Current")
                        .icon(Icon::Bookmark)
                        .small()
                        .static_press(),
                )
                .clicked
        {
            output.commands.push(AppCommand::ToggleBookmarkActive);
        }
    });
    ScrollArea::new()
        .id("aether-bookmarks-list")
        .fade(6.0, 6.0)
        .show(ui, |ui| {
            ui.spacing = 4.0;
            if state.bookmarks.is_empty() {
                ui.caption("No bookmarks yet. Click the bookmark button or Ctrl+D.");
                return;
            }
            for bm in &state.bookmarks {
                let fav = lookup_favicon_for_session_or_url(
                    None,
                    &bm.url,
                    props.tab_favicons,
                    props.host_favicons,
                );
                let cvis = resolve_container_visual(&state.config.containers, bm.container_id);
                let badge_label = if cvis.emoji.trim().is_empty() {
                    cvis.name.clone()
                } else {
                    format!("{} {}", cvis.emoji.trim(), cvis.name)
                };
                if list_item_card(
                    ui,
                    Id::new(("bm", bm.id)),
                    Icon::Bookmark,
                    fav,
                    &bm.title,
                    &bm.url,
                    None,
                    Some((&badge_label, cvis.icon, cvis.color)),
                )
                .clicked
                {
                    output.commands.push(AppCommand::OpenBookmark {
                        url: bm.url.clone(),
                        container_id: bm.container_id,
                    });
                }
            }
        });
}

fn render_history_section(ui: &mut Ui, props: &SidebarProps<'_>, output: &mut SidebarOutput) {
    let state = props.state;
    let active_vis =
        resolve_container_visual(&state.config.containers, state.active_container_id());
    render_section_header(ui, "HISTORY", |ui| {
        if ui
            .add(
                Button::new("Clear Data…")
                    .icon(Icon::Trash)
                    .small()
                    .static_press(),
            )
            .clicked
        {
            output.commands.push(AppCommand::OpenSettingsAnchored {
                anchor: SettingsAnchor::ClearData,
            });
        }
    });
    ui.caption(&format!(
        "Isolated to: {} {}",
        if active_vis.emoji.trim().is_empty() {
            ""
        } else {
            active_vis.emoji.trim()
        },
        active_vis.name
    ));
    ui.space(2.0);
    ScrollArea::new()
        .id("aether-history-list")
        .fade(6.0, 6.0)
        .show(ui, |ui| {
            ui.spacing = 4.0;
            if state.history.is_empty() {
                ui.caption("No browsing history in this container yet.");
                return;
            }
            for entry in &state.history {
                let title = if entry.title.is_empty() {
                    &entry.url
                } else {
                    &entry.title
                };
                let visit_date = format!(
                    "{} ({} visits)",
                    format_unix_date(entry.visited_at),
                    entry.visit_count
                );
                let fav = lookup_favicon_for_session_or_url(
                    None,
                    &entry.url,
                    props.tab_favicons,
                    props.host_favicons,
                );
                if list_item_card(
                    ui,
                    Id::new(("hist", entry.id)),
                    Icon::Clock,
                    fav,
                    title,
                    &entry.url,
                    Some(&visit_date),
                    None,
                )
                .clicked
                {
                    output.commands.push(AppCommand::NavigateActive {
                        input: entry.url.clone(),
                    });
                }
            }
        });
}

fn render_downloads_section(ui: &mut Ui, state: &AppState, output: &mut SidebarOutput) {
    render_section_header(ui, "DOWNLOADS", |ui| {
        if ui
            .add(
                Button::new("Folder")
                    .icon(Icon::Folder)
                    .small()
                    .static_press(),
            )
            .clicked
        {
            output.commands.push(AppCommand::OpenDownloadsFolder);
        }
        if !state.downloads.is_empty()
            && ui
                .add(Button::icon_only(Icon::Trash).small().static_press())
                .clicked
        {
            output.commands.push(AppCommand::ClearDownloads);
        }
    });
    ScrollArea::new()
        .id("aether-downloads-list")
        .fade(6.0, 6.0)
        .show(ui, |ui| {
            ui.spacing = 6.0;
            if state.downloads.is_empty() {
                ui.caption("No downloads recorded.");
                return;
            }
            for dl in &state.downloads {
                let (icon, ext) = file_icon_for_name(&dl.filename);
                let (_prog, label) = download_progress_and_label(dl, 0);
                let resp = list_item_card(
                    ui,
                    Id::new(("dl", dl.id)),
                    icon,
                    None,
                    &dl.filename,
                    &format!("{ext} • {label}"),
                    Some(dl.target_path.as_str()),
                    None,
                );
                if resp.clicked && dl.status == DownloadStatus::Completed {
                    output.commands.push(AppCommand::OpenDownloadedFile {
                        path: dl.target_path.clone(),
                    });
                }
                let menu_id = resp.id.with("ctx");
                context_menu(ui.ctx, &resp, 200.0, |ui| {
                    if dl.status == DownloadStatus::Completed
                        && ui.add(MenuItem::new("Open File").icon(Icon::File)).clicked
                    {
                        ui.ctx.set_popup(menu_id, false);
                        output.commands.push(AppCommand::OpenDownloadedFile {
                            path: dl.target_path.clone(),
                        });
                    }
                    if ui
                        .add(MenuItem::new("Show in File Explorer").icon(Icon::Folder))
                        .clicked
                    {
                        ui.ctx.set_popup(menu_id, false);
                        output.commands.push(AppCommand::RevealDownloadedFile {
                            path: dl.target_path.clone(),
                        });
                    }
                });
                if popup_shown(ui.ctx, menu_id) || ui.ctx.popup_open(menu_id) {
                    output.popup_open = true;
                }
            }
        });
}

fn render_panels_section(
    ui: &mut Ui,
    props: &SidebarProps<'_>,
    panel_name_input: &mut String,
    panel_url_input: &mut String,
    output: &mut SidebarOutput,
) {
    let state = props.state;
    render_section_header(ui, "CONTAINER PANELS", |ui| {
        if state.sidebar.active_web_panel_id.is_some()
            && ui
                .add(Button::new("Back to Tabs").small().static_press())
                .clicked
        {
            output
                .commands
                .push(AppCommand::ActivateWebPanel { panel_id: None });
        }
    });
    ui.caption("Side panels run persistent pages inside their assigned Container (isolated cookies & storage).");
    ui.space(2.0);

    ui.add(
        TextEdit::new(panel_name_input)
            .hint("Panel name (e.g. Docs)")
            .width(ui.available_width()),
    );
    let url_focus_mem = Id::new("aether-panel-url-focused");
    let was_url_focused = ui.ctx.get::<bool>(url_focus_mem);
    let url_resp = ui.add(
        TextEdit::new(panel_url_input)
            .hint("https://...")
            .icon(Icon::Globe)
            .width(ui.available_width()),
    );
    let submitted = (url_resp.focused || was_url_focused) && ui.ctx.input.take_key(Key::Enter);
    ui.ctx.set(url_focus_mem, url_resp.focused);

    let panel_cont_mem = Id::new("aether-new-panel-container-id");
    let mut chosen_cid: u32 = ui.ctx.get(panel_cont_mem);
    if !state.config.containers.iter().any(|c| c.id == chosen_cid) {
        chosen_cid = state.active_container_id();
    }
    let chosen_vis = resolve_container_visual(&state.config.containers, chosen_cid);
    let picker_lbl = if chosen_vis.emoji.trim().is_empty() {
        format!("Container: {}", chosen_vis.name)
    } else {
        format!("{} {}", chosen_vis.emoji.trim(), chosen_vis.name)
    };

    let cont_pop_id = Id::new("aether-new-panel-container-pop");
    let cont_pop_open = popup_shown(ui.ctx, cont_pop_id);
    let picker_btn = ui.add(
        Button::new(&picker_lbl)
            .icon(chosen_vis.icon)
            .small()
            .tinted(chosen_vis.color)
            .selected(cont_pop_open)
            .static_press()
            .width(ui.available_width()),
    );
    if picker_btn.clicked {
        ui.ctx.toggle_popup(cont_pop_id);
    }
    popup_below(
        ui.ctx,
        cont_pop_id,
        picker_btn.rect,
        Corner::Radius(9.0),
        215.0,
        |ui| {
            ui.spacing = 2.0;
            for cont in &state.config.containers {
                let cv = resolve_container_visual(&state.config.containers, cont.id);
                let row_lbl = if cv.emoji.trim().is_empty() {
                    cv.name
                } else {
                    format!("{} {}", cv.emoji.trim(), cv.name)
                };
                if ui
                    .add(
                        MenuItem::new(&row_lbl)
                            .icon(cv.icon)
                            .checked(cont.id == chosen_cid),
                    )
                    .clicked
                {
                    chosen_cid = cont.id;
                    ui.ctx.set(panel_cont_mem, cont.id);
                    ui.ctx.set_popup(cont_pop_id, false);
                }
            }
        },
    );
    if cont_pop_open || ui.ctx.popup_open(cont_pop_id) {
        output.popup_open = true;
    }

    let add_clicked = ui
        .add(
            Button::new("Pin Container Panel")
                .icon(Icon::Plus)
                .small()
                .static_press()
                .width(ui.available_width()),
        )
        .clicked;

    if (submitted || add_clicked) && !panel_url_input.trim().is_empty() {
        output.commands.push(AppCommand::AddWebPanel {
            name: panel_name_input.clone(),
            url: panel_url_input.clone(),
            container_id: chosen_cid,
        });
        panel_name_input.clear();
        panel_url_input.clear();
    }

    ui.space(4.0);
    ScrollArea::new()
        .id("aether-panels-list")
        .fade(6.0, 6.0)
        .show(ui, |ui| {
            ui.spacing = 4.0;
            if state.web_panels.is_empty() {
                ui.caption("Add a website above and assign it to any Container above.");
                return;
            }
            for panel in &state.web_panels {
                let active = state.sidebar.active_web_panel_id.as_deref() == Some(&panel.record.id);
                let w = ui.available_width();
                let rect = ui.allocate(vec2(w, 46.0));
                let rm_rect = Rect::from_center_size(
                    vec2(rect.max.x - 14.0, rect.center().y),
                    Vec2::splat(20.0),
                );
                let body_rect = Rect {
                    min: rect.min,
                    max: vec2((rm_rect.min.x - 4.0).max(rect.min.x + 24.0), rect.max.y),
                };
                let body_resp = ui.interact(
                    Id::new(("panel-item", panel.record.id.as_str())),
                    body_rect,
                    Sense::Click,
                );
                let rm_resp = ui.interact(
                    Id::new(("panel-rm", panel.record.id.as_str())),
                    rm_rect,
                    Sense::Click,
                );
                if body_resp.hovered || rm_resp.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }

                let dark = ui.surface.darkness() > 0.5;
                let accent = ui.ctx.theme.accent;
                let text_color = ui.surface.text_color();
                let muted_color = ui.surface.secondary_color();
                let fill = if active {
                    if dark && ui.surface.is_glass() {
                        Color::rgba(0.04, 0.06, 0.10, 0.52).lerp(accent, 0.28)
                    } else {
                        accent.alpha(0.22)
                    }
                } else {
                    glass_pill_bg(ui, body_resp.hovered || rm_resp.hovered, false)
                };
                let border = if active {
                    accent.alpha(0.65)
                } else if body_resp.hovered {
                    text_color.alpha(0.28)
                } else {
                    text_color.alpha(0.11)
                };

                let cvis =
                    resolve_container_visual(&state.config.containers, panel.record.container_id);
                let c_tag = if cvis.emoji.trim().is_empty() {
                    cvis.name.clone()
                } else {
                    format!("{} {}", cvis.emoji.trim(), cvis.name)
                };
                let c_col = cvis.color.ensure_contrast_on(dark);
                let badge_l = ui.layout_text(&c_tag, &TextStyle::new(9.5).weight(Weight::Medium));
                let pill_w = (badge_l.size.x + 22.0).clamp(44.0, 96.0);
                let pill_r = Rect::from_min_size(
                    vec2(rm_rect.min.x - pill_w - 4.0, rect.min.y + 5.0),
                    vec2(pill_w, 17.0),
                );
                let tw = (pill_r.min.x - rect.min.x - 32.0).max(20.0);
                let title_l = ui.layout_text(
                    &panel.record.name,
                    &TextStyle::new(12.5).weight(Weight::Semibold).truncate(tw),
                );
                let url_w = (body_rect.width() - 32.0).max(20.0);
                let url_l =
                    ui.layout_text(&panel.current_url, &TextStyle::new(10.5).truncate(url_w));
                let fav = lookup_favicon_for_session_or_url(
                    Some(&panel.gecko_session_id),
                    &panel.current_url,
                    props.tab_favicons,
                    props.host_favicons,
                );
                {
                    let mut p = ui.painter();
                    p.fill(rect, Corner::Radius(10.0), fill);
                    p.stroke(rect, Corner::Radius(10.0), 1.0, border);
                    let ic = vec2(rect.min.x + 14.0, rect.center().y);
                    if let Some(fav_img) = fav {
                        p.image(
                            Rect::from_center_size(ic, Vec2::splat(14.0)),
                            Corner::Radius(3.5),
                            fav_img,
                            rust_glass::geometry::rect(0.0, 0.0, 1.0, 1.0),
                            Color::WHITE,
                        );
                    } else {
                        p.icon(ic, 13.0, cvis.icon, if active { accent } else { c_col });
                    }
                    p.text(
                        vec2(rect.min.x + 28.0, rect.min.y + 6.0),
                        &title_l,
                        text_color,
                    );
                    p.fill(pill_r, Corner::Radius(6.0), c_col.alpha(0.18));
                    p.stroke(pill_r, Corner::Radius(6.0), 0.8, c_col.alpha(0.55));
                    p.icon(
                        vec2(pill_r.min.x + 8.0, pill_r.center().y),
                        9.0,
                        cvis.icon,
                        c_col,
                    );
                    p.text(
                        vec2(
                            pill_r.min.x + 15.0,
                            pill_r.center().y - badge_l.size.y * 0.5,
                        ),
                        &badge_l,
                        c_col,
                    );
                    p.text(
                        vec2(rect.min.x + 28.0, rect.min.y + 24.0),
                        &url_l,
                        muted_color,
                    );
                    p.icon(
                        rm_rect.center(),
                        10.5,
                        Icon::Close,
                        if rm_resp.hovered {
                            Color::RED
                        } else {
                            muted_color
                        },
                    );
                }

                let p_menu_id = body_resp.id.with("ctx");
                context_menu(ui.ctx, &body_resp, 200.0, |ui| {
                    MenuItem::new("Assign Container")
                        .icon(cvis.icon)
                        .submenu(ui, |ui| {
                            for cont in &state.config.containers {
                                let cv =
                                    resolve_container_visual(&state.config.containers, cont.id);
                                let lbl = if cv.emoji.trim().is_empty() {
                                    cv.name
                                } else {
                                    format!("{} {}", cv.emoji.trim(), cv.name)
                                };
                                if ui
                                    .add(
                                        MenuItem::new(&lbl)
                                            .icon(cv.icon)
                                            .checked(cont.id == panel.record.container_id),
                                    )
                                    .clicked
                                {
                                    ui.ctx.set_popup(p_menu_id, false);
                                    output.commands.push(AppCommand::SetWebPanelContainer {
                                        panel_id: panel.record.id.clone(),
                                        container_id: cont.id,
                                    });
                                }
                            }
                        });
                    if ui
                        .add(
                            MenuItem::new("Remove Panel")
                                .icon(Icon::Trash)
                                .destructive(),
                        )
                        .clicked
                    {
                        ui.ctx.set_popup(p_menu_id, false);
                        output.commands.push(AppCommand::RemoveWebPanel {
                            panel_id: panel.record.id.clone(),
                        });
                    }
                });
                if popup_shown(ui.ctx, p_menu_id) || ui.ctx.popup_open(p_menu_id) {
                    output.popup_open = true;
                }

                if rm_resp.clicked {
                    output.commands.push(AppCommand::RemoveWebPanel {
                        panel_id: panel.record.id.clone(),
                    });
                } else if body_resp.clicked {
                    output.commands.push(AppCommand::ActivateWebPanel {
                        panel_id: Some(panel.record.id.clone()),
                    });
                }
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn list_item_card(
    ui: &mut Ui,
    id: Id,
    fallback_icon: Icon,
    favicon: Option<ImageId>,
    title: &str,
    subtitle: &str,
    hover_subtitle: Option<&str>,
    badge: Option<(&str, Icon, Color)>,
) -> Response {
    let w = ui.available_width();
    let rect = ui.allocate(vec2(w, 44.0));
    let resp = ui.interact(id, rect, Sense::Click);
    if resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let shown_sub = match hover_subtitle {
        Some(hover) if resp.hovered => hover,
        _ => subtitle,
    };

    let dark = ui.surface.darkness() > 0.5;
    let text_color = ui.surface.text_color();
    let muted_color = ui.surface.secondary_color();
    let fill = glass_pill_bg(ui, resp.hovered, false);
    let border = if resp.hovered {
        text_color.alpha(0.28)
    } else {
        text_color.alpha(0.11)
    };
    let badge_layout = badge.map(|(txt, ic, col)| {
        let cc = col.ensure_contrast_on(dark);
        let l = ui.layout_text(txt, &TextStyle::new(9.5).weight(Weight::Medium));
        let pw = (l.size.x + 22.0).clamp(44.0, 92.0);
        (l, ic, cc, pw)
    });
    let title_right_reserve = badge_layout.as_ref().map_or(8.0, |(_, _, _, pw)| pw + 12.0);
    let tw = (w - 30.0 - title_right_reserve).max(20.0);
    let sub_w = (w - 36.0).max(20.0);
    let title_l = ui.layout_text(
        title,
        &TextStyle::new(12.5).weight(Weight::Medium).truncate(tw),
    );
    let sub_l = ui.layout_text(shown_sub, &TextStyle::new(10.5).truncate(sub_w));
    let sub_col = if resp.hovered && hover_subtitle.is_some() {
        ui.ctx.theme.accent
    } else {
        muted_color
    };

    let mut p = ui.painter();
    p.fill(rect, Corner::Radius(10.0), fill);
    p.stroke(rect, Corner::Radius(10.0), 1.0, border);
    let ic = vec2(rect.min.x + 14.0, rect.center().y);
    if let Some(fav_img) = favicon {
        p.image(
            Rect::from_center_size(ic, Vec2::splat(14.5)),
            Corner::Radius(3.5),
            fav_img,
            rust_glass::geometry::rect(0.0, 0.0, 1.0, 1.0),
            Color::WHITE,
        );
    } else {
        p.icon(ic, 13.0, fallback_icon, sub_col);
    }
    p.text(
        vec2(rect.min.x + 28.0, rect.min.y + 6.0),
        &title_l,
        text_color,
    );
    if let Some((b_l, b_ic, b_col, pw)) = badge_layout {
        let pill_r = Rect::from_min_size(
            vec2(rect.max.x - pw - 6.0, rect.min.y + 5.0),
            vec2(pw, 16.5),
        );
        p.fill(pill_r, Corner::Radius(6.0), b_col.alpha(0.18));
        p.stroke(pill_r, Corner::Radius(6.0), 0.8, b_col.alpha(0.55));
        p.icon(
            vec2(pill_r.min.x + 8.0, pill_r.center().y),
            9.0,
            b_ic,
            b_col,
        );
        p.text(
            vec2(pill_r.min.x + 15.0, pill_r.center().y - b_l.size.y * 0.5),
            &b_l,
            b_col,
        );
    }
    p.text(vec2(rect.min.x + 28.0, rect.min.y + 24.0), &sub_l, sub_col);
    resp
}

/// Computes balanced row column counts and auto-aligned tile height for the Favorite Pins grid.
pub(crate) fn compute_pin_grid_rows(count: usize, avail_w: f32) -> (Vec<usize>, f32) {
    if count == 0 {
        return (Vec::new(), 42.0);
    }
    let max_cols = if avail_w >= 260.0 { 4 } else { 3 }.max(1);
    let num_rows = count.div_ceil(max_cols);
    let base = count / num_rows;
    let rem = count % num_rows;
    let mut rows = Vec::with_capacity(num_rows);
    for r in 0..num_rows {
        rows.push(base + usize::from(r < rem));
    }
    let widest_cols = rows.iter().copied().max().unwrap_or(1).max(1) as f32;
    let approx_tile_w = ((avail_w - (widest_cols - 1.0) * 5.0) / widest_cols).max(32.0);
    let raw_h = match num_rows {
        1 => approx_tile_w * 0.56,
        2 => approx_tile_w * 0.50,
        _ => approx_tile_w * 0.44,
    };
    let (min_h, max_h) = match num_rows {
        1 => (34.0, 46.0),
        2 => (30.0, 38.0),
        _ => (27.0, 34.0),
    };
    (rows, raw_h.clamp(min_h, max_h))
}

/// Convert UNIX epoch seconds cleanly into UTC human timestamp string (zero external chrono dep).
pub fn format_unix_date(secs: i64) -> String {
    if secs <= 0 {
        return "Unknown date".to_owned();
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    // Howard Hinnant civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02} UTC")
}

fn bordered_icon_button(
    ui: &mut Ui,
    id: Id,
    icon: Icon,
    size: f32,
    selected: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let rect = ui.allocate(Vec2::splat(size));
    let resp = ui.interact(id, rect, if enabled { Sense::Click } else { Sense::Hover });
    if resp.hovered && enabled {
        ui.ctx.cursor = Cursor::Pointer;
    }

    let accent = ui
        .ctx
        .theme
        .accent
        .ensure_contrast_on(ui.surface.darkness() > 0.5);
    let text = ui.surface.text_color();
    let muted = ui.surface.secondary_color();
    let bg = if selected {
        accent.alpha(if ui.surface.darkness() > 0.5 {
            0.28
        } else {
            0.20
        })
    } else if resp.hovered && enabled {
        ui.surface.strong_fill_color()
    } else {
        ui.surface.fill_color()
    };
    let dark = ui.surface.darkness() > 0.5;
    let border = if selected {
        if dark {
            Color::white(0.36)
        } else {
            Color::gray(0.60)
        }
    } else if resp.hovered && enabled {
        text.alpha(0.35)
    } else {
        text.alpha(0.14)
    };
    let fg = if !enabled {
        muted.alpha(0.45)
    } else if selected {
        accent
    } else if resp.hovered {
        text
    } else {
        muted
    };

    {
        let mut p = ui.painter();
        p.fill(rect, Corner::Radius(8.0), bg);
        p.stroke(rect, Corner::Radius(8.0), 1.0, border);
        p.icon(rect.center(), size * 0.52, icon, fg);
    }

    if enabled && !tooltip.is_empty() {
        resp.on_hover_text(ui, tooltip)
    } else {
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorite_pin_grid_balances_rows_and_scales_tile_height() {
        assert_eq!(compute_pin_grid_rows(0, 280.0), (Vec::new(), 42.0));
        let (rows1, h1) = compute_pin_grid_rows(1, 280.0);
        assert_eq!(rows1, vec![1]);
        let (rows5, h5) = compute_pin_grid_rows(5, 280.0);
        assert_eq!(rows5, vec![3, 2]);
        let (rows9, h9) = compute_pin_grid_rows(9, 280.0);
        assert_eq!(rows9, vec![3, 3, 3]);
        assert!(h1 >= h5 && h5 >= h9);
    }

    #[test]
    fn sidebar_bottom_nav_segments_all_respond_to_clicks() -> anyhow::Result<()> {
        use rust_glass::input::Event;
        let mut ctx = Context::new();
        let db = crate::storage::Database::open_in_memory()?;
        let tmp = std::env::temp_dir().join(format!("aether-sb-ut-{}", uuid::Uuid::new_v4()));
        let profile = crate::browser::BrowserProfile::from_root("test", &tmp);
        let mut state = crate::core::lifecycle::bootstrap_state(&db, profile)?;
        state.sidebar.visible = true;
        state.sidebar.sidebar_enabled = true;

        let tab_favs = HashMap::new();
        let host_favs = HashMap::new();
        let mut url_in = String::new();
        let mut pn_in = String::new();
        let mut pu_in = String::new();
        let sb_rect = rect(10.0, 40.0, 290.0, 760.0);

        // Warmup frames so layout & `ui.bottom` settle.
        for f in 0..4 {
            ctx.begin_frame(vec2(1280.0, 800.0), 1.0, (f as f64) * 0.016, &[]);
            let _ = render_sidebar(
                &mut ctx,
                SidebarProps {
                    rect: sb_rect,
                    state: &state,
                    tab_favicons: &tab_favs,
                    host_favicons: &host_favs,
                    closing_tabs: &[],
                    show_top_chrome: true,
                    can_go_back: false,
                    can_go_forward: false,
                    is_loading: false,
                    adblock_rule_count: 0,
                    focus_url_requested: false,
                    download_pulse_t: 0.0,
                },
                SidebarInputs {
                    url_input: &mut url_in,
                    panel_name_input: &mut pn_in,
                    panel_url_input: &mut pu_in,
                },
            );
            ctx.end_frame();
        }

        let seg_w = sb_rect.width() - 24.0;
        let cell_w = seg_w / 5.0;
        let click_y = sb_rect.max.y - 29.0;
        let expected = [
            SidebarSection::Bookmarks,
            SidebarSection::History,
            SidebarSection::Downloads,
            SidebarSection::WebPanels,
            SidebarSection::Tabs,
        ];
        let cell_indices = [1usize, 2, 3, 4, 0];
        let mut t = 0.2;
        for (i, want_sec) in expected.iter().enumerate() {
            let cx = sb_rect.min.x + 12.0 + cell_w * (cell_indices[i] as f32 + 0.5);
            for events in [
                vec![Event::PointerMoved(vec2(cx, click_y))],
                vec![Event::PointerDown],
                vec![Event::PointerUp],
            ] {
                t += 0.016;
                ctx.begin_frame(vec2(1280.0, 800.0), 1.0, t, &events);
                let out = render_sidebar(
                    &mut ctx,
                    SidebarProps {
                        rect: sb_rect,
                        state: &state,
                        tab_favicons: &tab_favs,
                        host_favicons: &host_favs,
                        closing_tabs: &[],
                        show_top_chrome: true,
                        can_go_back: false,
                        can_go_forward: false,
                        is_loading: false,
                        adblock_rule_count: 0,
                        focus_url_requested: false,
                        download_pulse_t: 0.0,
                    },
                    SidebarInputs {
                        url_input: &mut url_in,
                        panel_name_input: &mut pn_in,
                        panel_url_input: &mut pu_in,
                    },
                );
                ctx.end_frame();
                for cmd in out.commands {
                    if let AppCommand::SelectSidebarSection(s) = cmd {
                        state.sidebar.select_section(s);
                    }
                }
            }
            assert_eq!(
                state.sidebar.active_section, *want_sec,
                "Clicking sidebar bottom cell {} failed to switch section to {want_sec:?} (active={:?})",
                cell_indices[i], state.sidebar.active_section
            );
        }
        Ok(())
    }
}
