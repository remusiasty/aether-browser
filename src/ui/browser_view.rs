use crate::browser::{
    ButtonAction, EngineCommand, EngineStatus, KeyAction, MouseButtonKind, TabLoadState,
};
use crate::core::{AppCommand, PageContextMenuState};
use crate::platform::RawFrame;
use rust_glass::input::{Key, Modifiers};
use rust_glass::material::Corner;
use rust_glass::paint::ImageId;
use rust_glass::prelude::*;
use rust_glass::widgets::menu::MenuItem;
use rust_glass::widgets::popup::{PopupFrom, popup_from, popup_shown};
use std::collections::HashMap;

/// Tracks persistent GPU texture handles per Gecko session with LRU VRAM bounding and zero-copy uploads.
#[derive(Default)]
pub struct SessionImageCache {
    textures: HashMap<String, (ImageId, u64, u64)>,
    use_tick: u64,
}

impl SessionImageCache {
    pub fn clear_all(&mut self, ctx: &mut Context) {
        for (_, (id, _, _)) in self.textures.drain() {
            ctx.remove_image(id);
        }
    }

    pub fn remove_session(&mut self, ctx: &mut Context, session_id: &str) {
        if let Some((id, _, _)) = self.textures.remove(session_id) {
            ctx.remove_image(id);
        }
    }

    pub fn sync_frame(
        &mut self,
        ctx: &mut Context,
        session_id: &str,
        frame: &mut RawFrame,
    ) -> ImageId {
        self.use_tick = self.use_tick.wrapping_add(1);
        let tick = self.use_tick;
        let entry = self
            .textures
            .entry(session_id.to_owned())
            .or_insert_with(|| {
                let id = ctx.alloc_image();
                (id, 0, tick)
            });
        entry.2 = tick;
        if entry.1 != frame.seq && !frame.bgra.is_empty() {
            entry.1 = frame.seq;
            // Move pixels zero-copy into GPU upload buffer so idle CPU RAM stays near zero.
            let pixels = std::mem::take(&mut frame.bgra);
            ctx.update_image_bgra(entry.0, frame.width, frame.height, pixels);
        }
        entry.0
    }

    /// Evict least-recently-used inactive session textures beyond `max_keep` to cap GPU VRAM.
    pub fn prune_inactive(
        &mut self,
        ctx: &mut Context,
        keep_ids: &[&str],
        max_keep: usize,
    ) -> Vec<String> {
        let mut evicted = Vec::new();
        while self.textures.len() > max_keep {
            let victim = self
                .textures
                .iter()
                .filter(|(k, _)| !keep_ids.contains(&k.as_str()))
                .min_by_key(|(_, (_, _, tick))| *tick)
                .map(|(k, _)| k.clone());
            let Some(sid) = victim else {
                break;
            };
            if let Some((id, _, _)) = self.textures.remove(&sid) {
                ctx.remove_image(id);
            }
            evicted.push(sid);
        }
        evicted
    }
}

pub struct BrowserViewportProps<'a> {
    pub rect: Rect,
    pub engine_status: &'a EngineStatus,
    pub current_frame: Option<&'a mut RawFrame>,
    pub load_state: TabLoadState,
    pub last_error: Option<&'a str>,
    pub page_url: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub is_loading: bool,
    pub hover_cursor: &'a str,
    pub glass_active: bool,
    pub overlays_open: bool,
    pub blocked_rects: &'a [Rect],
}

fn map_gecko_cursor(css: &str, is_loading: bool) -> rust_glass::context::Cursor {
    use rust_glass::context::Cursor;
    match css.trim().to_ascii_lowercase().as_str() {
        "pointer" => Cursor::Pointer,
        "text" | "vertical-text" => Cursor::Text,
        "grab" => Cursor::Grab,
        "grabbing" => Cursor::Grabbing,
        "ew-resize" | "e-resize" | "w-resize" | "col-resize" => Cursor::ResizeHorizontal,
        "ns-resize" | "n-resize" | "s-resize" | "row-resize" => Cursor::ResizeVertical,
        "nwse-resize" | "nw-resize" | "se-resize" => Cursor::ResizeNwSe,
        "nesw-resize" | "ne-resize" | "sw-resize" => Cursor::ResizeNeSw,
        "move" | "all-scroll" => Cursor::Move,
        "crosshair" => Cursor::Crosshair,
        "wait" => Cursor::Wait,
        "progress" => Cursor::Progress,
        "not-allowed" | "no-drop" => Cursor::NotAllowed,
        _ => {
            if is_loading {
                Cursor::Progress
            } else {
                Cursor::Default
            }
        }
    }
}

fn pointer_blocked(ptr: Vec2, props: &BrowserViewportProps<'_>) -> bool {
    if props.overlays_open {
        return true;
    }
    props.blocked_rects.iter().any(|r| r.contains(ptr))
}

/// Renders the opaque Gecko web surface inside `props.rect` and emits Gecko input commands.
pub fn render_browser_viewport(
    ctx: &mut Context,
    props: BrowserViewportProps<'_>,
    image_cache: &mut SessionImageCache,
) -> (Vec<EngineCommand>, Vec<AppCommand>, Id) {
    let mut cmds = Vec::new();
    let mut app_cmds = Vec::new();
    let layer = ctx.layer(Id::new("gecko-viewport-layer"), Order::Content);
    let viewport_id = Id::new("gecko-viewport-surface");
    let corner = Corner::Radius(20.0);

    let is_crashed = props.load_state == TabLoadState::Crashed;
    let is_load_err = props.load_state == TabLoadState::Error && props.last_error.is_some();
    let show_error_card =
        is_crashed || is_load_err || !matches!(props.engine_status, EngineStatus::Running { .. });

    // Paint opaque backdrop + rendered Gecko frame directly (independent of Glass distortion).
    let is_loading = props.is_loading;
    let hover_cursor = props.hover_cursor;
    let vp_rect = props.rect;
    let vp_sid = props.session_id;
    let vp_overlays = props.overlays_open;
    let pointer_unoccluded = ctx
        .input
        .pointer
        .is_none_or(|p| !pointer_blocked(p, &props));
    let image_id = match (props.session_id, props.current_frame) {
        (Some(sid), Some(frame)) => Some(image_cache.sync_frame(ctx, sid, frame)),
        _ => None,
    };
    if !vp_overlays
        && pointer_unoccluded
        && let Some(ptr) = ctx.input.pointer
        && vp_rect.contains(ptr)
    {
        ctx.cursor = map_gecko_cursor(hover_cursor, is_loading);
    }

    let bg = if ctx.theme.dark {
        Color::rgb(0.05, 0.055, 0.07)
    } else {
        Color::WHITE
    };
    let border_col = if props.glass_active {
        Color::white(0.20)
    } else if ctx.theme.dark {
        Color::white(0.12)
    } else {
        Color::gray(0.76)
    };
    let load_phase = (ctx.time as f32 * 0.85).fract();
    let load_col = ctx.theme.accent.alpha(0.92);
    if is_loading && vp_rect.width() > 60.0 {
        ctx.request_repaint();
    }

    {
        let mut p = ctx.painter(layer, vp_rect);
        p.fill(vp_rect, corner, bg);
        if let Some(img) = image_id {
            p.image(vp_rect, corner, img, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        }
        if is_loading && vp_rect.width() > 60.0 {
            let bar_w = (vp_rect.width() * 0.34).clamp(64.0, 280.0);
            let travel = vp_rect.width() + bar_w;
            let bar_x = (vp_rect.min.x - bar_w) + travel * load_phase;
            let bar_r = Rect::from_min_size(
                vec2(bar_x.max(vp_rect.min.x + 8.0), vp_rect.min.y + 1.5),
                vec2(
                    (bar_x + bar_w).min(vp_rect.max.x - 8.0) - bar_x.max(vp_rect.min.x + 8.0),
                    2.5,
                ),
            );
            if bar_r.width() > 2.0 {
                p.fill(bar_r, Corner::Capsule, load_col);
            }
        }
        p.stroke(vp_rect, corner, 1.0, border_col);
    }

    if image_id.is_none() || show_error_card {
        let mut ui = Ui::new(
            ctx,
            layer,
            Id::new("gecko-status-ui"),
            props.rect.shrink(32.0),
        );
        ui.clip = props.rect;
        ui.spacer();
        let (headline, detail, actionable) = if is_crashed {
            (
                "Tab Content Process Crashed",
                props
                    .last_error
                    .unwrap_or("Mozilla Gecko content process stopped unexpectedly.")
                    .to_owned(),
                true,
            )
        } else if is_load_err {
            (
                "Unable to Load Webpage",
                props
                    .last_error
                    .unwrap_or("Gecko reported an unexpected page load error.")
                    .to_owned(),
                true,
            )
        } else {
            match props.engine_status {
                EngineStatus::Starting => (
                    "Starting Aether Browser...",
                    "Initializing Mozilla Gecko rendering engine.".to_owned(),
                    false,
                ),
                EngineStatus::Running { .. } => (
                    "Loading page...",
                    "Preparing web content via Mozilla Gecko.".to_owned(),
                    false,
                ),
                EngineStatus::Unavailable(reason) => (
                    "Browser engine unavailable",
                    props.last_error.unwrap_or(reason.as_str()).to_owned(),
                    false,
                ),
                EngineStatus::Stopped => (
                    "Browser tab stopped",
                    props
                        .last_error
                        .unwrap_or("Page engine process exited unexpectedly.")
                        .to_owned(),
                    true,
                ),
            }
        };
        if is_crashed || is_load_err {
            let dark = ui.ctx.theme.dark;
            let card_bg = if dark {
                Color::rgba(0.08, 0.095, 0.14, 0.94)
            } else {
                Color::rgba(0.97, 0.98, 0.995, 0.96)
            };
            let card_w = props.rect.width().clamp(280.0, 520.0);
            let card_r = Rect::from_center_size(props.rect.center(), vec2(card_w, 210.0));
            ui.painter().fill(card_r, Corner::Radius(16.0), card_bg);
            ui.painter()
                .stroke(card_r, Corner::Radius(16.0), 1.0, Color::RED.alpha(0.45));
        }
        ui.heading(headline);
        ui.space(6.0);
        if let Some(u) = props.page_url
            && !u.is_empty()
            && actionable
        {
            ui.caption(u);
            ui.space(4.0);
        }
        ui.secondary(&detail);
        if actionable {
            ui.space(12.0);
            ui.horizontal(|ui| {
                ui.spacing = 8.0;
                if let Some(sid) = props.session_id
                    && ui
                        .add(
                            Button::new("Reload Page")
                                .icon(Icon::RotateCw)
                                .prominent()
                                .static_press(),
                        )
                        .clicked
                {
                    app_cmds.push(AppCommand::ReloadTabById {
                        tab_id: sid.to_owned(),
                    });
                }
                if ui
                    .add(
                        Button::new("Go to Start Page")
                            .icon(Icon::Window)
                            .static_press(),
                    )
                    .clicked
                {
                    app_cmds.push(AppCommand::NavigateActive {
                        input: "aether://home".to_owned(),
                    });
                }
            });
        }
        ui.spacer();
    }

    // Input forwarding (only when interactive and NEVER through overlapping sidebar / popups / pills).
    let scroll_id = Id::new("gecko-scroll-capture");
    forward_gecko_surface_input(
        ctx,
        layer,
        viewport_id,
        scroll_id,
        vp_rect,
        vp_sid,
        vp_overlays,
        pointer_unoccluded,
        &mut cmds,
    );

    (cmds, app_cmds, viewport_id)
}

/// Renders Aether's native webpage context menu anchored at the right-click pointer position.
pub fn render_webpage_context_menu(
    ctx: &mut Context,
    menu: &PageContextMenuState,
    can_go_back: bool,
    can_go_forward: bool,
) -> (Vec<AppCommand>, bool) {
    let mut cmds = Vec::new();
    let menu_id = Id::new("aether-web-context-menu");
    let pt = vec2(menu.anchor_pos.0, menu.anchor_pos.1);

    popup_from(ctx, menu_id, PopupFrom::Point(pt), 248.0, |ui| {
        if !menu.link_url.is_empty() {
            if ui
                .add(MenuItem::new("Open Link in New Tab").icon(Icon::Plus))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::NewTab {
                    url: Some(menu.link_url.clone()),
                    private_mode: false,
                });
            }
            if ui
                .add(MenuItem::new("Open Link in Private Tab").icon(Icon::Incognito))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::NewTab {
                    url: Some(menu.link_url.clone()),
                    private_mode: true,
                });
            }
            if ui
                .add(MenuItem::new("Copy Link Address").icon(Icon::Link))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::CopyTextToClipboard {
                    text: menu.link_url.clone(),
                    notice: "Copied link address".to_owned(),
                });
            }
            ui.separator();
        }

        if !menu.media_url.is_empty() {
            let open_lbl = if menu.media_type == "image" {
                "Open Image in New Tab"
            } else {
                "Open Media in New Tab"
            };
            let copy_lbl = if menu.media_type == "image" {
                "Copy Image URL"
            } else {
                "Copy Media URL"
            };
            if ui.add(MenuItem::new(open_lbl).icon(Icon::Photo)).clicked {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::NewTab {
                    url: Some(menu.media_url.clone()),
                    private_mode: false,
                });
            }
            if ui.add(MenuItem::new(copy_lbl).icon(Icon::Copy)).clicked {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::CopyTextToClipboard {
                    text: menu.media_url.clone(),
                    notice: "Copied media URL".to_owned(),
                });
            }
            ui.separator();
        }

        if menu.is_editable {
            if ui
                .add(MenuItem::new("Cut (Ctrl+X)").icon(Icon::Pencil))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::GeckoClipboardAction {
                    session_id: menu.session_id.clone(),
                    action: "cut".to_owned(),
                });
            }
            if ui
                .add(MenuItem::new("Copy (Ctrl+C)").icon(Icon::Copy))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::GeckoClipboardAction {
                    session_id: menu.session_id.clone(),
                    action: "copy".to_owned(),
                });
            }
            if ui
                .add(MenuItem::new("Paste (Ctrl+V)").icon(Icon::File))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::GeckoClipboardAction {
                    session_id: menu.session_id.clone(),
                    action: "paste".to_owned(),
                });
            }
            if ui
                .add(MenuItem::new("Select All (Ctrl+A)").icon(Icon::Check))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::GeckoClipboardAction {
                    session_id: menu.session_id.clone(),
                    action: "select_all".to_owned(),
                });
            }
            ui.separator();
        } else if !menu.selection_text.is_empty() {
            if ui
                .add(MenuItem::new("Copy Selection (Ctrl+C)").icon(Icon::Copy))
                .clicked
            {
                ui.ctx.set_popup(menu_id, false);
                cmds.push(AppCommand::CopyTextToClipboard {
                    text: menu.selection_text.clone(),
                    notice: "Copied selected text".to_owned(),
                });
            }
            ui.separator();
        }

        if can_go_back && ui.add(MenuItem::new("Back").icon(Icon::ArrowLeft)).clicked {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::GoBack);
        }
        if can_go_forward
            && ui
                .add(MenuItem::new("Forward").icon(Icon::ArrowRight))
                .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::GoForward);
        }
        if ui
            .add(MenuItem::new("Reload Page (Ctrl+R)").icon(Icon::RotateCw))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::Reload {
                bypass_cache: false,
            });
        }
        ui.separator();
        if ui
            .add(MenuItem::new("Bookmark Page (Ctrl+D)").icon(Icon::Bookmark))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::ToggleBookmarkActive);
        }
        if ui
            .add(MenuItem::new("Save Page As...").icon(Icon::Download))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::SavePageAs);
        }
        if !menu.page_url.is_empty()
            && ui
                .add(MenuItem::new("Copy Page Address").icon(Icon::Link))
                .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::CopyTextToClipboard {
                text: menu.page_url.clone(),
                notice: "Copied page URL".to_owned(),
            });
        }
    });

    let open = popup_shown(ctx, menu_id) || ctx.popup_open(menu_id);
    (cmds, open)
}

pub struct ExtensionPopupOverlayProps<'a> {
    pub title: &'a str,
    pub rect: Rect,
    pub session_id: &'a str,
    pub frame: Option<&'a mut RawFrame>,
}

/// Renders an interactive floating WebExtension popup window backed by an independent Gecko session.
pub fn render_extension_popup_overlay(
    ctx: &mut Context,
    props: ExtensionPopupOverlayProps<'_>,
    image_cache: &mut SessionImageCache,
) -> (Vec<EngineCommand>, bool, Rect) {
    let mut cmds = Vec::new();
    let mut close_requested = false;
    let layer = ctx.layer(Id::new("aether-ext-popup-layer"), Order::Popup);
    let corner = Corner::Radius(16.0);
    let header_h = 34.0;
    let content_rect = Rect {
        min: vec2(props.rect.min.x + 1.0, props.rect.min.y + header_h),
        max: vec2(props.rect.max.x - 1.0, props.rect.max.y - 1.0),
    };

    // Click anywhere outside the popup card dismisses it cleanly.
    if ctx.input.pressed
        && let Some(ptr) = ctx.input.pointer
        && !props.rect.contains(ptr)
    {
        close_requested = true;
    }

    let dark = ctx.theme.dark;
    let panel_bg = if dark {
        Color::rgba(0.11, 0.12, 0.16, 0.94)
    } else {
        Color::rgba(0.97, 0.98, 0.99, 0.95)
    };
    let border_col = if dark {
        Color::white(0.22)
    } else {
        Color::gray(0.68)
    };

    {
        let mut ui = Ui::new(ctx, layer, Id::new("aether-ext-popup-ui"), props.rect);
        let title_l = ui.layout_text(
            props.title,
            &TextStyle::new(12.5)
                .weight(Weight::Semibold)
                .truncate((props.rect.width() - 52.0).max(40.0)),
        );
        let text_col = ui.surface.text_color();
        let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
        let mut p = ui.painter();
        p.fill(props.rect, corner, panel_bg);
        p.stroke(props.rect, corner, 1.0, border_col);
        p.icon(
            vec2(props.rect.min.x + 16.0, props.rect.min.y + header_h * 0.5),
            14.0,
            Icon::Grid,
            accent,
        );
        p.text(
            vec2(
                props.rect.min.x + 30.0,
                props.rect.min.y + (header_h - title_l.size.y) * 0.5,
            ),
            &title_l,
            text_col,
        );
        p.fill(
            Rect::from_min_size(
                vec2(props.rect.min.x + 1.0, props.rect.min.y + header_h - 1.0),
                vec2((props.rect.width() - 2.0).max(0.0), 1.0),
            ),
            0.0,
            border_col,
        );

        let close_r = Rect::from_center_size(
            vec2(props.rect.max.x - 18.0, props.rect.min.y + header_h * 0.5),
            Vec2::splat(22.0),
        );
        let close_resp = ui.interact(Id::new("aether-ext-popup-close"), close_r, Sense::Click);
        if close_resp.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            ui.painter()
                .fill(close_r, Corner::Radius(6.0), Color::RED.alpha(0.18));
        }
        let sec_col = ui.surface.secondary_color();
        ui.painter().icon(
            close_r.center(),
            11.0,
            Icon::Close,
            if close_resp.hovered {
                Color::RED
            } else {
                sec_col
            },
        );
        if close_resp.clicked {
            close_requested = true;
        }
    }

    let img_id = props
        .frame
        .map(|f| image_cache.sync_frame(ctx, props.session_id, f));
    {
        let mut p = ctx.painter(layer, content_rect);
        let c_bg = if dark {
            Color::rgb(0.09, 0.10, 0.13)
        } else {
            Color::WHITE
        };
        p.fill(content_rect, Corner::Radius(14.0), c_bg);
        if let Some(img) = img_id {
            p.image(
                content_rect,
                Corner::Radius(14.0),
                img,
                rect(0.0, 0.0, 1.0, 1.0),
                Color::WHITE,
            );
        }
    }

    let surface_id = Id::new("aether-ext-popup-surface");
    let scroll_id = Id::new("aether-ext-popup-scroll");
    forward_gecko_input_common(
        ctx,
        layer,
        surface_id,
        scroll_id,
        content_rect,
        Some(props.session_id),
        false,
        true,
        &mut cmds,
    );

    (cmds, close_requested, props.rect)
}

#[allow(clippy::too_many_arguments)]
fn forward_gecko_surface_input(
    ctx: &mut Context,
    layer: usize,
    surface_id: Id,
    scroll_id: Id,
    rect_area: Rect,
    session_id: Option<&str>,
    overlays_open: bool,
    pointer_unoccluded: bool,
    cmds: &mut Vec<EngineCommand>,
) {
    forward_gecko_input_common(
        ctx,
        layer,
        surface_id,
        scroll_id,
        rect_area,
        session_id,
        overlays_open,
        pointer_unoccluded,
        cmds,
    );
}

#[allow(clippy::too_many_arguments)]
fn forward_gecko_input_common(
    ctx: &mut Context,
    layer: usize,
    surface_id: Id,
    scroll_id: Id,
    rect_area: Rect,
    session_id: Option<&str>,
    overlays_open: bool,
    pointer_unoccluded: bool,
    cmds: &mut Vec<EngineCommand>,
) {
    let resp = ctx.interact(surface_id, rect_area, rect_area, layer, Sense::Drag);
    ctx.focusable(surface_id);
    if resp.pressed && pointer_unoccluded && !overlays_open {
        ctx.set_focus(Some(surface_id));
    }

    let Some(sid) = session_id else {
        return;
    };
    let scale = ctx.pixels_per_point;
    let to_local = |pos: Vec2| -> (f32, f32) {
        (
            ((pos.x - rect_area.min.x).max(0.0)) * scale,
            ((pos.y - rect_area.min.y).max(0.0)) * scale,
        )
    };
    let mods = encode_modifiers(&ctx.input.modifiers);

    if resp.hovered
        && let Some(ptr) = ctx.input.pointer
        && pointer_unoccluded
        && !overlays_open
        && ctx.input.delta.length() > 0.01
    {
        let (x, y) = to_local(ptr);
        cmds.push(EngineCommand::MouseMove {
            session_id: sid.to_owned(),
            x,
            y,
            modifiers: mods,
        });
    }

    if let Some(ptr) = ctx.input.pointer
        && rect_area.contains(ptr)
        && pointer_unoccluded
        && !overlays_open
    {
        let (x, y) = to_local(ptr);
        if resp.pressed {
            cmds.push(EngineCommand::MouseButton {
                session_id: sid.to_owned(),
                button: MouseButtonKind::Left,
                action: ButtonAction::Down,
                x,
                y,
                modifiers: mods,
            });
        }
        if resp.released {
            cmds.push(EngineCommand::MouseButton {
                session_id: sid.to_owned(),
                button: MouseButtonKind::Left,
                action: ButtonAction::Up,
                x,
                y,
                modifiers: mods,
            });
        }
        if resp.hovered && ctx.input.secondary_clicked {
            cmds.push(EngineCommand::MouseButton {
                session_id: sid.to_owned(),
                button: MouseButtonKind::Right,
                action: ButtonAction::Down,
                x,
                y,
                modifiers: mods,
            });
        }
        if resp.hovered && ctx.input.secondary_released {
            cmds.push(EngineCommand::MouseButton {
                session_id: sid.to_owned(),
                button: MouseButtonKind::Right,
                action: ButtonAction::Up,
                x,
                y,
                modifiers: mods,
            });
        }
        if resp.hovered && ctx.input.middle_pressed {
            cmds.push(EngineCommand::MouseButton {
                session_id: sid.to_owned(),
                button: MouseButtonKind::Middle,
                action: ButtonAction::Down,
                x,
                y,
                modifiers: mods,
            });
        }
        if resp.hovered && ctx.input.middle_released {
            cmds.push(EngineCommand::MouseButton {
                session_id: sid.to_owned(),
                button: MouseButtonKind::Middle,
                action: ButtonAction::Up,
                x,
                y,
                modifiers: mods,
            });
        }
    }

    let scroll = ctx.scroll_area(scroll_id, rect_area, layer);
    if scroll.length() > 0.01
        && let Some(ptr) = ctx.input.pointer
        && pointer_unoccluded
        && !overlays_open
    {
        let (x, y) = to_local(ptr);
        cmds.push(EngineCommand::MouseWheel {
            session_id: sid.to_owned(),
            x,
            y,
            delta_x: f64::from(scroll.x),
            delta_y: f64::from(scroll.y),
            modifiers: mods,
        });
    }

    if (resp.focused || ctx.is_focused(surface_id)) && !overlays_open {
        if !ctx.input.pasted.is_empty() {
            cmds.push(EngineCommand::PasteText {
                session_id: sid.to_owned(),
                text: ctx.input.pasted.clone(),
            });
        }
        let keys = ctx.input.keys.clone();
        let typed = ctx.input.text.clone();
        for (k, m) in keys {
            if m.command && matches!(k, Key::Char('c' | 'x' | 'a')) {
                let action = match k {
                    Key::Char('c') => "copy",
                    Key::Char('x') => "cut",
                    _ => "select_all",
                };
                cmds.push(EngineCommand::ClipboardAction {
                    session_id: sid.to_owned(),
                    action: action.to_owned(),
                });
            }
            let is_plain_char =
                matches!(k, Key::Char(_)) && !m.command && !m.ctrl && !m.alt && !typed.is_empty();
            if is_plain_char {
                continue;
            }
            let (key_str, code_str) = map_key_name(k);
            cmds.push(EngineCommand::KeyEvent {
                session_id: sid.to_owned(),
                action: KeyAction::Down,
                key: key_str.clone(),
                code: code_str.clone(),
                key_code: 0,
                modifiers: encode_modifiers(&m),
            });
            cmds.push(EngineCommand::KeyEvent {
                session_id: sid.to_owned(),
                action: KeyAction::Up,
                key: key_str,
                code: code_str,
                key_code: 0,
                modifiers: encode_modifiers(&m),
            });
        }
        if !typed.is_empty() && !ctx.input.modifiers.command && !ctx.input.modifiers.alt {
            for ch in typed.chars().filter(|c| !c.is_control()) {
                let s = ch.to_string();
                cmds.push(EngineCommand::KeyEvent {
                    session_id: sid.to_owned(),
                    action: KeyAction::Down,
                    key: s.clone(),
                    code: s.clone(),
                    key_code: 0,
                    modifiers: mods,
                });
                cmds.push(EngineCommand::KeyEvent {
                    session_id: sid.to_owned(),
                    action: KeyAction::Up,
                    key: s.clone(),
                    code: s,
                    key_code: 0,
                    modifiers: mods,
                });
            }
        }
    }
}

fn map_key_name(key: Key) -> (String, String) {
    match key {
        Key::Enter => ("enter".into(), "Enter".into()),
        Key::Escape => ("escape".into(), "Escape".into()),
        Key::Tab => ("tab".into(), "Tab".into()),
        Key::Space => ("space".into(), "Space".into()),
        Key::Backspace => ("backspace".into(), "Backspace".into()),
        Key::Delete => ("delete".into(), "Delete".into()),
        Key::Left => ("left".into(), "ArrowLeft".into()),
        Key::Right => ("right".into(), "ArrowRight".into()),
        Key::Up => ("up".into(), "ArrowUp".into()),
        Key::Down => ("down".into(), "ArrowDown".into()),
        Key::Home => ("home".into(), "Home".into()),
        Key::End => ("end".into(), "End".into()),
        Key::PageUp => ("pageup".into(), "PageUp".into()),
        Key::PageDown => ("pagedown".into(), "PageDown".into()),
        Key::F5 => ("f5".into(), "F5".into()),
        Key::Char(c) => (c.to_string(), format!("Key{}", c.to_ascii_uppercase())),
    }
}

fn encode_modifiers(mods: &Modifiers) -> u32 {
    let mut out = 0u32;
    if mods.shift {
        out |= 1 << 0;
    }
    if mods.ctrl {
        out |= 1 << 1;
    }
    if mods.alt {
        out |= 1 << 2;
    }
    if mods.command {
        out |= 1 << 3;
    }
    out
}
