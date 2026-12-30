use crate::browser::{
    ButtonAction, EngineCommand, EngineStatus, KeyAction, MouseButtonKind, TabLoadState,
};
use crate::core::{AppCommand, DevToolsPaneState, FindBarState, PageContextMenuState};
use crate::platform::PendingFrame;
#[cfg(target_os = "windows")]
use crate::platform::dxgi::DxgiFrameImporter;
use rust_glass::input::{Key, Modifiers};
use rust_glass::material::Corner;
use rust_glass::paint::ImageId;
use rust_glass::prelude::*;
use rust_glass::widgets::menu::MenuItem;
use rust_glass::widgets::popup::{PopupFrom, popup_from, popup_shown};
use rust_glass::widgets::text_edit::{TextEdit, focus_and_select_all};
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

    pub fn sync_pending_frame(
        &mut self,
        ctx: &mut Context,
        session_id: &str,
        frame: &mut PendingFrame,
        #[cfg(target_os = "windows")] dxgi: &mut DxgiFrameImporter,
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
        let id = entry.0;
        match frame {
            PendingFrame::Full(raw) => {
                if entry.1 != raw.seq && !raw.bgra.is_empty() {
                    entry.1 = raw.seq;
                    let pixels = std::mem::take(&mut raw.bgra);
                    ctx.update_image_bgra(id, raw.width, raw.height, pixels);
                }
            }
            PendingFrame::Dirty {
                seq,
                full_w,
                full_h,
                dirty,
                bgra,
            } => {
                if entry.1 != *seq && !bgra.is_empty() {
                    entry.1 = *seq;
                    let pixels = std::mem::take(bgra);
                    ctx.update_image_bgra_rect(
                        id, *full_w, *full_h, dirty.x, dirty.y, dirty.w, dirty.h, pixels,
                    );
                }
            }
            PendingFrame::Dxgi(meta) => {
                #[cfg(target_os = "windows")]
                {
                    if entry.1 != meta.seq && dxgi.import_and_schedule(ctx, session_id, id, meta) {
                        entry.1 = meta.seq;
                    }
                }
                #[cfg(not(target_os = "windows"))]
                let _ = meta;
            }
        }
        id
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
    pub current_frame: Option<&'a mut PendingFrame>,
    pub load_state: TabLoadState,
    pub last_error: Option<&'a str>,
    pub page_url: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub is_loading: bool,
    pub hover_cursor: &'a str,
    pub hover_url: &'a str,
    pub glass_active: bool,
    pub overlays_open: bool,
    pub edge_to_edge: bool,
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
    #[cfg(target_os = "windows")] dxgi: &mut DxgiFrameImporter,
) -> (Vec<EngineCommand>, Vec<AppCommand>, Id) {
    let mut cmds = Vec::new();
    let mut app_cmds = Vec::new();
    let layer = ctx.layer(Id::new("gecko-viewport-layer"), Order::Content);
    let viewport_id = Id::new("gecko-viewport-surface");
    let corner = if props.edge_to_edge {
        Corner::Radius(0.0)
    } else {
        Corner::Radius(20.0)
    };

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
        (Some(sid), Some(frame)) => Some(image_cache.sync_pending_frame(
            ctx,
            sid,
            frame,
            #[cfg(target_os = "windows")]
            dxgi,
        )),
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
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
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
        if !props.edge_to_edge {
            p.stroke(vp_rect, corner, 1.0, border_col);
        }
    }

    if !props.hover_url.is_empty() && vp_rect.width() > 140.0 && vp_rect.height() > 60.0 {
        let hover_layer = ctx.layer(Id::new("gecko-hover-link-layer"), Order::Popup);
        let dark = ctx.theme.dark;
        let max_pill_w = (vp_rect.width() * 0.56).clamp(140.0, 620.0);
        let text_l = ctx.text.layout(
            props.hover_url,
            &TextStyle::new(11.5)
                .weight(Weight::Medium)
                .truncate((max_pill_w - 20.0).max(40.0)),
        );
        let pill_w = (text_l.size.x + 20.0).clamp(64.0, max_pill_w);
        let pill_r = Rect::from_min_size(
            vec2(vp_rect.min.x + 8.0, vp_rect.max.y - 28.0),
            vec2(pill_w, 22.0),
        );
        let (pill_bg, pill_border, pill_fg) = if dark {
            (
                Color::rgba(0.08, 0.10, 0.14, 0.92),
                Color::white(0.18),
                Color::gray(0.92),
            )
        } else {
            (
                Color::rgba(0.97, 0.98, 0.99, 0.95),
                Color::gray(0.75),
                Color::gray(0.12),
            )
        };
        let mut hp = ctx.painter(hover_layer, pill_r.expand(2.0));
        hp.fill(pill_r, Corner::Radius(7.0), pill_bg);
        hp.stroke(pill_r, Corner::Radius(7.0), 1.0, pill_border);
        hp.text(
            vec2(
                pill_r.min.x + 10.0,
                pill_r.min.y + ((pill_r.height() - text_l.size.y) * 0.5).max(1.0),
            ),
            &text_l,
            pill_fg,
        );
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
        let card_w = (props.rect.width() - 32.0).clamp(280.0, 540.0);
        let card_h = 248.0f32.min((props.rect.height() - 24.0).max(160.0));
        let card_r = Rect::from_center_size(props.rect.center(), vec2(card_w, card_h));
        if is_crashed || is_load_err {
            let dark = ui.ctx.theme.dark;
            let card_bg = if dark {
                Color::rgba(0.08, 0.095, 0.14, 0.94)
            } else {
                Color::rgba(0.97, 0.98, 0.995, 0.96)
            };
            ui.painter().fill(card_r, Corner::Radius(16.0), card_bg);
            ui.painter()
                .stroke(card_r, Corner::Radius(16.0), 1.0, Color::RED.alpha(0.45));
        }
        ui.in_rect("gecko-status-card-inner", card_r.shrink(24.0), |ui| {
            ui.clip = card_r;
            ui.spacer();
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
                ui.space(14.0);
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
                        app_cmds.push(AppCommand::GoHome);
                    }
                });
            }
            ui.spacer();
        });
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
        ui.separator();
        if !menu.page_url.is_empty()
            && !menu.page_url.starts_with("view-source:")
            && ui
                .add(MenuItem::new("View Page Source (Ctrl+U)").icon(Icon::File))
                .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::ViewPageSource);
        }
        if ui
            .add(MenuItem::new("Inspect Element").icon(Icon::Sliders))
            .clicked
        {
            ui.ctx.set_popup(menu_id, false);
            cmds.push(AppCommand::OpenDevTools {
                tool_id: "inspector".to_owned(),
                inspect_element: true,
            });
        }
    });

    let open = popup_shown(ctx, menu_id) || ctx.popup_open(menu_id);
    (cmds, open)
}

#[derive(Clone, Copy, Debug)]
pub struct DevToolsLayout {
    pub page_rect: Rect,
    pub bar_rect: Rect,
    pub dev_rect: Rect,
    pub target_page_rect: Rect,
    #[cfg_attr(not(test), allow(dead_code))]
    pub target_bar_rect: Rect,
    pub target_dev_rect: Rect,
    pub splitter_rect: Rect,
    pub clip_rect: Rect,
    pub reveal_t: f32,
}

fn clamp_rect_to(r: Rect, bounds: Rect) -> Rect {
    let min = r.min.max(bounds.min);
    let max = r.max.min(bounds.max).max(min);
    Rect { min, max }
}

/// Computes animated page and DevTools rectangles inside `total` using sidebar-style reveal `reveal_t`.
pub fn compute_devtools_split(
    total: Rect,
    dock_right: bool,
    ratio: f32,
    reveal_t: f32,
) -> DevToolsLayout {
    let frac = ratio.clamp(0.18, 0.78);
    let gap = 6.0;
    let bar_h = 42.0;
    let t = reveal_t.clamp(0.0, 1.0);
    if dock_right {
        let min_dev_w = 260.0f32.min((total.width() - 200.0).max(200.0));
        let full_dev_w =
            (total.width() * frac).clamp(min_dev_w, (total.width() - 180.0).max(200.0));
        let target_page_w = (total.width() - full_dev_w - gap).max(160.0);
        let target_page_rect = Rect::from_min_size(total.min, vec2(target_page_w, total.height()));
        let target_right_x = total.min.x + target_page_w + gap;
        let target_bar_rect =
            Rect::from_min_size(vec2(target_right_x, total.min.y), vec2(full_dev_w, bar_h));
        let target_dev_rect = Rect::from_min_size(
            vec2(target_right_x, total.min.y + bar_h + gap),
            vec2(full_dev_w, (total.height() - bar_h - gap).max(120.0)),
        );

        let cur_span = (full_dev_w + gap) * t;
        let cur_page_w = (total.width() - cur_span).max(160.0);
        let page_rect = Rect::from_min_size(total.min, vec2(cur_page_w, total.height()));
        let right_x = total.min.x + cur_page_w + gap;
        let bar_rect = Rect::from_min_size(vec2(right_x, total.min.y), vec2(full_dev_w, bar_h));
        let dev_rect = Rect::from_min_size(
            vec2(right_x, total.min.y + bar_h + gap),
            vec2(full_dev_w, (total.height() - bar_h - gap).max(120.0)),
        );
        let splitter_rect = Rect::from_min_size(
            vec2(total.min.x + cur_page_w, total.min.y + 8.0),
            vec2(gap, (total.height() - 16.0).max(40.0)),
        );
        let clip_rect = Rect {
            min: vec2((total.min.x + cur_page_w).max(total.min.x), total.min.y),
            max: total.max,
        };
        DevToolsLayout {
            page_rect,
            bar_rect,
            dev_rect,
            target_page_rect,
            target_bar_rect,
            target_dev_rect,
            splitter_rect,
            clip_rect: clamp_rect_to(clip_rect, total),
            reveal_t: t,
        }
    } else {
        let full_dev_h = (total.height() * frac).clamp(210.0, (total.height() - 140.0).max(210.0));
        let target_page_h = (total.height() - full_dev_h - gap).max(140.0);
        let target_page_rect = Rect::from_min_size(total.min, vec2(total.width(), target_page_h));
        let target_dev_top = total.min.y + target_page_h + gap;
        let target_bar_rect = Rect::from_min_size(
            vec2(total.min.x, target_dev_top),
            vec2(total.width(), bar_h),
        );
        let target_dev_rect = Rect::from_min_size(
            vec2(total.min.x, target_dev_top + bar_h + gap),
            vec2(total.width(), (full_dev_h - bar_h - gap).max(120.0)),
        );

        let cur_span = (full_dev_h + gap) * t;
        let cur_page_h = (total.height() - cur_span).max(140.0);
        let page_rect = Rect::from_min_size(total.min, vec2(total.width(), cur_page_h));
        let dev_top = total.min.y + cur_page_h + gap;
        let bar_rect = Rect::from_min_size(vec2(total.min.x, dev_top), vec2(total.width(), bar_h));
        let dev_rect = Rect::from_min_size(
            vec2(total.min.x, dev_top + bar_h + gap),
            vec2(total.width(), (full_dev_h - bar_h - gap).max(120.0)),
        );
        let splitter_rect = Rect::from_min_size(
            vec2(total.min.x + 8.0, total.min.y + cur_page_h),
            vec2((total.width() - 16.0).max(40.0), gap),
        );
        let clip_rect = Rect {
            min: vec2(total.min.x, (total.min.y + cur_page_h).max(total.min.y)),
            max: total.max,
        };
        DevToolsLayout {
            page_rect,
            bar_rect,
            dev_rect,
            target_page_rect,
            target_bar_rect,
            target_dev_rect,
            splitter_rect,
            clip_rect: clamp_rect_to(clip_rect, total),
            reveal_t: t,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct FindBarAnimState {
    shape: rust_glass::animation::Liquid,
    t: Spring,
    live: bool,
}

/// Renders the floating top-right Ctrl+F Find-in-Page Liquid Glass bar inside `vp_rect`
/// with a hamburger-menu-style liquid pop-in and pop-out animation.
pub fn render_find_bar(
    ctx: &mut Context,
    vp_rect: Rect,
    state: &mut FindBarState,
    commands: &mut Vec<AppCommand>,
) -> Option<Rect> {
    if vp_rect.width() < 260.0 {
        return None;
    }
    let full_w = 436.0f32.min((vp_rect.width() - 28.0).max(260.0));
    let full_h = 52.0;
    let full_rect = Rect::from_min_size(
        vec2(vp_rect.max.x - full_w - 14.0, vp_rect.min.y + 12.0),
        vec2(full_w, full_h),
    )
    .snap(ctx.pixels_per_point);
    // Anchor small drop at top-right so open/close flows like Aether's hamburger menus.
    let anchor_drop = Rect::from_min_size(
        vec2(full_rect.max.x - 36.0, full_rect.min.y + 8.0),
        vec2(36.0, 36.0),
    )
    .snap(ctx.pixels_per_point);

    let key = Id::new("aether-find-bar-anim");
    let mut anim: FindBarAnimState = ctx.get(key);
    if !anim.live && state.open {
        anim.live = true;
        anim.shape = rust_glass::animation::Liquid::new(anchor_drop);
        anim.t = Spring::new(0.0);
    }
    if !anim.live {
        return None;
    }

    let target = if state.open { full_rect } else { anchor_drop };
    let flow_grow = ctx.flow(rust_glass::animation::Flow::GROW);
    let flow_shrink = ctx.flow(rust_glass::animation::Flow::SHRINK);
    let mut moving = anim
        .shape
        .step_within(target, flow_grow, flow_shrink, ctx.dt, 0.05);
    let t_tuning = ctx.tuning(Tuning::new(if state.open { 0.28 } else { 0.22 }, 1.0));
    moving |= anim
        .t
        .step(if state.open { 1.0 } else { 0.0 }, t_tuning, ctx.dt);

    let t = anim.t.value.clamp(0.0, 1.0);
    if !state.open && (!moving || t < 0.015) {
        anim.live = false;
        ctx.set(key, anim);
        ctx.request_repaint();
        return None;
    }
    if moving {
        ctx.request_repaint();
    }
    ctx.set(key, anim);

    let shape = anim.shape.rect().snap(ctx.pixels_per_point);
    let corner = Corner::Capsule.blend(
        Corner::Radius(20.0),
        rust_glass::geometry::smoothstep(0.15, 0.85, t),
        shape.size(),
    );
    let presence = rust_glass::geometry::smoothstep(0.0, 0.30, t);
    let mut mat = ctx.theme.regular.lerp(
        &ctx.theme.thick,
        rust_glass::geometry::smoothstep(0.0, 1.0, t),
    );
    mat.saturation = mat.saturation.min(0.48);
    mat.light_spill = 0.0;
    mat.dispersion = 0.0;
    mat.shadow_tint = 0.0;

    let layer = ctx.layer(key, Order::Popup);
    if state.open {
        ctx.interact(
            key.with("block"),
            shape,
            Rect::EVERYTHING,
            layer,
            Sense::Hover,
        );
    }

    let mut glass = Glass::new(shape, corner, mat).presence(presence);
    let backdrop = ctx.prepare_glass(key, &mut glass, false);
    if ctx.theme.reduce_transparency {
        let (fill, stroke) = if backdrop.darkness > 0.5 {
            (
                Color::rgba(0.085, 0.095, 0.125, 0.96 * presence),
                Color::white(0.14 * presence),
            )
        } else {
            (
                Color::rgba(0.985, 0.99, 0.998, 0.96 * presence),
                Color::gray(0.80).alpha(presence),
            )
        };
        let mut p = ctx.painter(layer, Rect::EVERYTHING);
        p.fill(shape, corner, fill);
        p.stroke(shape, corner, 1.0, stroke);
    } else {
        ctx.painter(layer, Rect::EVERYTHING).glass(&glass);
    }

    let show = rust_glass::geometry::smoothstep(0.22, 0.80, t);
    if state.open || show > 0.01 {
        let (ri, pi) = corner.resolve(shape.size());
        let inside = Corner::Exact {
            radius: (ri - Vec2::splat(1.0)).max(Vec2::ZERO),
            power: pi,
        };
        let clip = shape.shrink(1.0);
        let mask = ctx.painter(layer, Rect::EVERYTHING).add_mask(
            clip,
            inside,
            false,
            rust_glass::paint::Feather::default(),
        );
        let drift = (shape.center() - full_rect.center()) * 0.16;
        let content_rect = full_rect.translate(drift).shrink(8.0);
        let mut ui = Ui::new(ctx, layer, key.with("ui"), content_rect);
        ui.clip = clip;
        ui.mask = mask;
        ui.opacity = show;
        ui.surface = backdrop.surface();
        ui.spacing = 6.0;
        ui.enabled = state.open;
        ui.container_shape(shape, corner);

        ui.horizontal(|ui| {
            ui.spacing = 6.0;
            let count_txt = if state.query.is_empty() {
                String::new()
            } else if state.total > 0 {
                format!("{}/{}", state.current.max(1), state.total)
            } else if state.found {
                "1+".to_owned()
            } else {
                "0/0".to_owned()
            };
            let count_w = if count_txt.is_empty() { 0.0 } else { 46.0 };
            let reserved_w = 156.0
                + if count_txt.is_empty() {
                    0.0
                } else {
                    count_w + 6.0
                };
            let field_w = (ui.available_width() - reserved_w).max(96.0);
            let prev_q = state.query.clone();
            let r = ui.add(
                TextEdit::new(&mut state.query)
                    .hint("Find in page...")
                    .width(field_w),
            );
            if state.open && state.focus_requested {
                focus_and_select_all(ui.ctx, r.id, state.query.len());
                state.focus_requested = false;
            }
            if state.open && state.query != prev_q {
                commands.push(AppCommand::UpdateFindQuery(state.query.clone()));
            }
            if state.open
                && (r.focused || ui.ctx.is_focused(r.id))
                && ui.ctx.input.take_key(Key::Enter)
            {
                let back = ui.ctx.input.modifiers.shift;
                commands.push(AppCommand::FindNext { backwards: back });
            }
            if !count_txt.is_empty() {
                let col = if state.found || state.total > 0 {
                    ui.surface.secondary_color()
                } else {
                    Color::rgb(0.92, 0.34, 0.36)
                };
                let l = ui.layout_text(&count_txt, &TextStyle::new(11.5).weight(Weight::Medium));
                let slot = ui.allocate(vec2(count_w, 28.0));
                ui.painter().text(
                    vec2(
                        slot.min.x + ((count_w - l.size.x) * 0.5).max(0.0),
                        slot.min.y + ((slot.height() - l.size.y) * 0.5).max(0.0),
                    ),
                    &l,
                    col,
                );
            }
            if ui
                .add(
                    Button::new("Aa")
                        .small()
                        .selected(state.case_sensitive)
                        .static_press(),
                )
                .clicked
                && state.open
            {
                commands.push(AppCommand::ToggleFindCaseSensitive);
            }
            if ui
                .add(Button::icon_only(Icon::ChevronUp).small().static_press())
                .clicked
                && state.open
            {
                commands.push(AppCommand::FindNext { backwards: true });
            }
            if ui
                .add(Button::icon_only(Icon::ChevronDown).small().static_press())
                .clicked
                && state.open
            {
                commands.push(AppCommand::FindNext { backwards: false });
            }
            if ui
                .add(Button::icon_only(Icon::Close).small().static_press())
                .clicked
                && state.open
            {
                commands.push(AppCommand::CloseFindBar);
            }
        });
    }

    state.open.then_some(shape)
}

/// Renders the docked Gecko DevTools header bar and GPU surface with sidebar-style slide animation.
#[allow(clippy::too_many_arguments)]
pub fn render_devtools_pane(
    ctx: &mut Context,
    total_rect: Rect,
    dev: &DevToolsPaneState,
    layout: &DevToolsLayout,
    dev_frame: Option<&mut PendingFrame>,
    overlays_open: bool,
    blocked_rects: &[Rect],
    image_cache: &mut SessionImageCache,
    #[cfg(target_os = "windows")] dxgi: &mut DxgiFrameImporter,
) -> (Vec<EngineCommand>, Vec<AppCommand>) {
    let mut cmds = Vec::new();
    let mut app_cmds = Vec::new();
    let clip_bounds = layout.clip_rect;
    let t = layout.reveal_t.clamp(0.0, 1.0);
    if t <= 0.002 || clip_bounds.width() < 4.0 || clip_bounds.height() < 4.0 {
        return (cmds, app_cmds);
    }

    // Interactive DevTools splitter handle along the gap seam between viewport and DevTools.
    if dev.open
        && !overlays_open
        && layout.splitter_rect.width() > 2.0
        && layout.splitter_rect.height() > 2.0
    {
        let split_id = Id::new("aether-devtools-splitter");
        let split_layer = ctx.layer(split_id, Order::Bar);
        let split_resp = ctx.interact(
            split_id,
            layout.splitter_rect,
            layout.splitter_rect.expand(2.0),
            split_layer,
            Sense::Drag,
        );
        let dragging = split_resp.held && !split_resp.released && ctx.input.down;
        if split_resp.double_clicked || split_resp.secondary_clicked {
            app_cmds.push(AppCommand::ToggleDevToolsDock);
        }
        if split_resp.hovered || dragging {
            ctx.cursor = if dev.dock_right {
                rust_glass::context::Cursor::ResizeHorizontal
            } else {
                rust_glass::context::Cursor::ResizeVertical
            };
            if split_resp.hovered && !dragging && !ctx.input.down {
                rust_glass::widgets::popup::tooltip(
                    ctx,
                    split_id.with("tip"),
                    split_resp.rect,
                    "Drag to resize • Double-click to dock Bottom / Right",
                );
            }
            let pill_size = if dev.dock_right {
                vec2(3.0, 48.0)
            } else {
                vec2(48.0, 3.0)
            };
            let grip = Rect::from_center_size(layout.splitter_rect.center(), pill_size);
            let pill_col = ctx.theme.accent.alpha(if dragging { 0.88 } else { 0.48 });
            ctx.painter(split_layer, layout.splitter_rect.expand(4.0))
                .fill(grip, Corner::Capsule, pill_col);
        }
        if dragging && let Some(ptr) = ctx.input.pointer {
            let new_ratio = if dev.dock_right {
                ((total_rect.max.x - ptr.x) / total_rect.width().max(1.0)).clamp(0.18, 0.78)
            } else {
                ((total_rect.max.y - ptr.y) / total_rect.height().max(1.0)).clamp(0.18, 0.78)
            };
            app_cmds.push(AppCommand::ResizeDevTools {
                split_ratio: new_ratio,
            });
        }
    }

    let content_alpha = rust_glass::geometry::smoothstep(0.05, 0.30, t);
    let visible_bar = clamp_rect_to(layout.bar_rect, clip_bounds);
    if visible_bar.width() > 60.0 && visible_bar.height() > 24.0 {
        const DEVTOOLS_TOOLS: [(&str, &str, Icon); 10] = [
            ("inspector", "Elements", Icon::Layers),
            ("webconsole", "Console", Icon::Command),
            ("jsdebugger", "Debugger", Icon::Play),
            ("netmonitor", "Network", Icon::Globe),
            ("styleeditor", "Style Editor", Icon::Palette),
            ("memory", "Memory", Icon::Flash),
            ("storage", "Storage", Icon::Folder),
            ("accessibility", "Accessibility", Icon::Eye),
            ("application", "Application", Icon::Grid),
            ("dom", "DOM", Icon::Sliders),
        ];
        let labels: [&str; 10] = [
            DEVTOOLS_TOOLS[0].1,
            DEVTOOLS_TOOLS[1].1,
            DEVTOOLS_TOOLS[2].1,
            DEVTOOLS_TOOLS[3].1,
            DEVTOOLS_TOOLS[4].1,
            DEVTOOLS_TOOLS[5].1,
            DEVTOOLS_TOOLS[6].1,
            DEVTOOLS_TOOLS[7].1,
            DEVTOOLS_TOOLS[8].1,
            DEVTOOLS_TOOLS[9].1,
        ];
        let icons: [Icon; 10] = [
            DEVTOOLS_TOOLS[0].2,
            DEVTOOLS_TOOLS[1].2,
            DEVTOOLS_TOOLS[2].2,
            DEVTOOLS_TOOLS[3].2,
            DEVTOOLS_TOOLS[4].2,
            DEVTOOLS_TOOLS[5].2,
            DEVTOOLS_TOOLS[6].2,
            DEVTOOLS_TOOLS[7].2,
            DEVTOOLS_TOOLS[8].2,
            DEVTOOLS_TOOLS[9].2,
        ];
        let mut tool_idx = DEVTOOLS_TOOLS
            .iter()
            .position(|(id, _, _)| *id == dev.tool_id)
            .unwrap_or(0);
        Panel::new(
            "aether-devtools-glass-bar",
            layout.bar_rect.snap(ctx.pixels_per_point),
        )
        .corner(Corner::Radius(14.0))
        .padding(6.0)
        .presence(content_alpha)
        .order(Order::Bar)
        .show(ctx, |ui| {
            ui.clip = clip_bounds;
            ui.opacity = content_alpha;
            ui.enabled = dev.open;
            let ctrl_h = (ui.max_rect.height()).clamp(24.0, 32.0);
            ui.row_in_rect("devtools-bar-row", ui.max_rect, |ui| {
                ui.spacing = 6.0;
                let right_btns_w = ctrl_h * 2.0 + 12.0;
                let tools_avail_w = (ui.available_width() - right_btns_w).max(80.0);
                let min_tabs_w = 880.0f32;
                let seg_w = tools_avail_w.max(min_tabs_w);
                let tools_rect = Rect::from_min_size(
                    vec2(ui.cursor.x, ui.max_rect.min.y),
                    vec2(tools_avail_w, ui.max_rect.height()),
                );
                let _ = ui.allocate(vec2(tools_avail_w, ctrl_h));
                let changed = if tools_avail_w < min_tabs_w {
                    let mut changed = false;
                    ui.in_rect("devtools-bar-scroll-wrap", tools_rect, |ui| {
                        rust_glass::widgets::scroll::ScrollArea::horizontal()
                            .id("aether-devtools-bar-scroll")
                            .width(tools_avail_w)
                            .height(ui.max_rect.height())
                            .show(ui, |ui| {
                                changed = ui
                                    .add(
                                        Segmented::new(&mut tool_idx, &labels)
                                            .id(Id::new("aether-devtools-tool-seg"))
                                            .icons(&icons)
                                            .accent_selected(true)
                                            .scale(0.86)
                                            .width(seg_w),
                                    )
                                    .changed();
                            });
                    });
                    changed
                } else {
                    let mut changed = false;
                    ui.in_rect("devtools-bar-seg-wrap", tools_rect, |ui| {
                        ui.row_in_rect("devtools-bar-seg-row", ui.max_rect, |ui| {
                            changed = ui
                                .add(
                                    Segmented::new(&mut tool_idx, &labels)
                                        .id(Id::new("aether-devtools-tool-seg"))
                                        .icons(&icons)
                                        .accent_selected(true)
                                        .scale(0.86)
                                        .width(seg_w),
                                )
                                .changed();
                        });
                    });
                    changed
                };
                if changed {
                    app_cmds.push(AppCommand::OpenDevTools {
                        tool_id: DEVTOOLS_TOOLS[tool_idx].0.to_owned(),
                        inspect_element: false,
                    });
                }

                ui.spacer();
                if ui
                    .add(
                        Button::icon_only(Icon::Sidebar)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .selected(dev.dock_right)
                            .static_press(),
                    )
                    .on_hover_text(
                        ui,
                        if dev.dock_right {
                            "Dock Bottom"
                        } else {
                            "Dock Right"
                        },
                    )
                    .clicked
                {
                    app_cmds.push(AppCommand::ToggleDevToolsDock);
                }
                if ui
                    .add(
                        Button::icon_only(Icon::Close)
                            .corner(Corner::Radius(9.0))
                            .small()
                            .static_press(),
                    )
                    .on_hover_text(ui, "Close DevTools (F12)")
                    .clicked
                {
                    app_cmds.push(AppCommand::CloseDevTools);
                }
            });
        });
    }

    let dev_rect = layout.dev_rect.snap(ctx.pixels_per_point);
    let visible_dev = clamp_rect_to(dev_rect, clip_bounds);

    let img = dev_frame.map(|f| {
        image_cache.sync_pending_frame(
            ctx,
            &dev.devtools_session_id,
            f,
            #[cfg(target_os = "windows")]
            dxgi,
        )
    });
    if visible_dev.width() > 2.0 && visible_dev.height() > 2.0 {
        let layer = ctx.layer(Id::new("aether-devtools-surface"), Order::Content);
        let corner = Corner::Radius(16.0);
        let bg = if ctx.theme.dark {
            Color::rgb(0.09, 0.10, 0.13).alpha(content_alpha)
        } else {
            Color::WHITE.alpha(content_alpha)
        };
        {
            let mut p = ctx.painter(layer, visible_dev);
            p.fill(dev_rect, corner, bg);
            if let Some(id) = img {
                p.image(
                    dev_rect,
                    corner,
                    id,
                    rect(0.0, 0.0, 1.0, 1.0),
                    Color::WHITE.alpha(content_alpha),
                );
            }
            p.stroke(dev_rect, corner, 1.0, Color::white(0.16 * content_alpha));
        }

        let pointer_unoccluded = ctx
            .input
            .pointer
            .is_none_or(|p| !blocked_rects.iter().any(|r| r.contains(p)));
        forward_gecko_input_common(
            ctx,
            layer,
            Id::new("gecko-devtools-surface"),
            Id::new("gecko-devtools-scroll"),
            visible_dev,
            Some(&dev.devtools_session_id),
            overlays_open || !dev.open,
            pointer_unoccluded,
            &mut cmds,
        );
    }

    (cmds, app_cmds)
}

pub struct ExtensionPopupOverlayProps<'a> {
    pub title: &'a str,
    pub rect: Rect,
    pub session_id: &'a str,
    pub frame: Option<&'a mut PendingFrame>,
    pub just_opened: bool,
}

/// Renders an interactive floating WebExtension popup window backed by an independent Gecko session.
pub fn render_extension_popup_overlay(
    ctx: &mut Context,
    props: ExtensionPopupOverlayProps<'_>,
    image_cache: &mut SessionImageCache,
    #[cfg(target_os = "windows")] dxgi: &mut DxgiFrameImporter,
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

    // Click anywhere outside the popup card dismisses it cleanly (ignoring the opening frame).
    if !props.just_opened
        && ctx.input.pressed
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

    let img_id = props.frame.map(|f| {
        image_cache.sync_pending_frame(
            ctx,
            props.session_id,
            f,
            #[cfg(target_os = "windows")]
            dxgi,
        )
    });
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

    let scroll = ctx.scroll_area(scroll_id, rect_area, layer);
    let hover_mem = surface_id.with("prev-hover-active");
    let was_hovered_active: bool = ctx.get(hover_mem);
    let hover_active_now =
        resp.hovered && pointer_unoccluded && !overlays_open && ctx.input.pointer.is_some();
    ctx.set(hover_mem, hover_active_now);

    if hover_active_now
        && let Some(ptr) = ctx.input.pointer
        && (ctx.input.delta.length() > 0.01 || !was_hovered_active || scroll.length() > 0.01)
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

    if scroll.length() > 0.01
        && let Some(ptr) = ctx.input.pointer
        && pointer_unoccluded
        && !overlays_open
    {
        let (x, y) = to_local(ptr);
        // Scale scroll deltas into Gecko device pixels (~100 CSS px per wheel tick) so scroll-snap feeds
        // like YouTube Shorts and TikTok advance crisply at any monitor DPI.
        let wheel_mult = f64::from(scale) * 1.8;
        cmds.push(EngineCommand::MouseWheel {
            session_id: sid.to_owned(),
            x,
            y,
            delta_x: f64::from(scroll.x) * wheel_mult,
            delta_y: f64::from(scroll.y) * wheel_mult,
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
        let space_from_keys = keys
            .iter()
            .any(|(k, m)| *k == Key::Space && !m.command && !m.ctrl && !m.alt);
        for (k, m) in keys {
            if (m.command || m.ctrl)
                && !m.alt
                && matches!(k, Key::Char('c' | 'C' | 'x' | 'X' | 'a' | 'A'))
            {
                let action = match k {
                    Key::Char('c' | 'C') => "copy",
                    Key::Char('x' | 'X') => "cut",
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
            let mut skipped_space = false;
            for ch in typed.chars().filter(|c| !c.is_control()) {
                if ch == ' ' && space_from_keys && !skipped_space {
                    skipped_space = true;
                    continue;
                }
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
        Key::F1 => ("F1".into(), "F1".into()),
        Key::F2 => ("F2".into(), "F2".into()),
        Key::F3 => ("F3".into(), "F3".into()),
        Key::F4 => ("F4".into(), "F4".into()),
        Key::F5 => ("f5".into(), "F5".into()),
        Key::F6 => ("F6".into(), "F6".into()),
        Key::F7 => ("F7".into(), "F7".into()),
        Key::F8 => ("F8".into(), "F8".into()),
        Key::F9 => ("F9".into(), "F9".into()),
        Key::F10 => ("F10".into(), "F10".into()),
        Key::F11 => ("F11".into(), "F11".into()),
        Key::F12 => ("F12".into(), "F12".into()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devtools_split_spacing_and_slide_reveal_bounds() {
        let total = rect(20.0, 60.0, 1200.0, 760.0);

        // At t = 0.0 (hidden), page fills total and clip_rect has zero height.
        let hidden = compute_devtools_split(total, false, 0.36, 0.0);
        assert_eq!(hidden.page_rect, total);
        assert!(hidden.clip_rect.height() <= 0.1);
        assert!(hidden.bar_rect.min.y > total.max.y);

        // At t = 0.5 (sliding), Liquid Glass bar sits 6px below page and dev body 6px below bar.
        let mid = compute_devtools_split(total, false, 0.36, 0.5);
        assert!(mid.page_rect.height() < total.height());
        assert!(mid.page_rect.height() > mid.target_page_rect.height());
        assert!((mid.bar_rect.min.y - mid.page_rect.max.y - 6.0).abs() < 0.01);
        assert!((mid.dev_rect.min.y - mid.bar_rect.max.y - 6.0).abs() < 0.01);

        // At t = 1.0 (fully docked bottom & right), animated rects settle on target rects.
        let full_bottom = compute_devtools_split(total, false, 0.36, 1.0);
        assert_eq!(full_bottom.page_rect, full_bottom.target_page_rect);
        assert_eq!(full_bottom.bar_rect, full_bottom.target_bar_rect);
        assert_eq!(full_bottom.dev_rect, full_bottom.target_dev_rect);

        let full_right = compute_devtools_split(total, true, 0.36, 1.0);
        assert_eq!(full_right.page_rect, full_right.target_page_rect);
        assert_eq!(full_right.bar_rect, full_right.target_bar_rect);
        assert_eq!(full_right.dev_rect, full_right.target_dev_rect);
        assert!((full_right.bar_rect.min.x - full_right.page_rect.max.x - 6.0).abs() < 0.01);
        assert!((full_right.dev_rect.min.y - full_right.bar_rect.max.y - 6.0).abs() < 0.01);
    }

    #[test]
    fn devtools_glass_bar_clicks_switch_tools_docked_bottom_and_right() -> anyhow::Result<()> {
        use rust_glass::accessibility::Role;
        use rust_glass::input::Event;

        for dock_right in [false, true] {
            let mut ctx = Context::new();
            ctx.set_accessibility(true);
            let total = rect(20.0, 60.0, 1200.0, 760.0);
            let mut dev = DevToolsPaneState {
                open: true,
                target_session_id: "tab-1".to_owned(),
                devtools_session_id: "devtools-tab-1".to_owned(),
                tool_id: "inspector".to_owned(),
                dock_right,
                split_ratio: 0.40,
            };
            let layout = compute_devtools_split(total, dock_right, dev.split_ratio, 1.0);
            let mut cache = SessionImageCache::default();
            #[cfg(target_os = "windows")]
            let mut dxgi = DxgiFrameImporter::default();
            let mut t = 0.1;

            let step = |c: &mut Context,
                        d: &mut DevToolsPaneState,
                        img_cache: &mut SessionImageCache,
                        #[cfg(target_os = "windows")] dx: &mut DxgiFrameImporter,
                        tm: f64,
                        evs: &[Event]|
             -> Vec<AppCommand> {
                c.begin_frame(vec2(1280.0, 860.0), 1.0, tm, evs);
                let (_, app_cmds) = render_devtools_pane(
                    c,
                    total,
                    d,
                    &layout,
                    None,
                    false,
                    &[],
                    img_cache,
                    #[cfg(target_os = "windows")]
                    dx,
                );
                c.end_frame();
                app_cmds
            };

            for _ in 0..4 {
                t += 0.016;
                let _ = step(
                    &mut ctx,
                    &mut dev,
                    &mut cache,
                    #[cfg(target_os = "windows")]
                    &mut dxgi,
                    t,
                    &[],
                );
            }

            let Some(console_r) = ctx
                .access_nodes()
                .iter()
                .find(|n| matches!(n.role, Role::Tab) && n.label == "Console")
                .map(|n| n.rect)
            else {
                anyhow::bail!("Console segment missing (dock_right={dock_right})");
            };

            for evs in [
                vec![Event::PointerMoved(console_r.center()), Event::PointerDown],
                vec![Event::PointerUp],
            ] {
                t += 0.016;
                let cmds = step(
                    &mut ctx,
                    &mut dev,
                    &mut cache,
                    #[cfg(target_os = "windows")]
                    &mut dxgi,
                    t,
                    &evs,
                );
                if let Some(AppCommand::OpenDevTools { tool_id, .. }) = cmds.first() {
                    dev.tool_id = tool_id.clone();
                }
            }
            assert_eq!(
                dev.tool_id, "webconsole",
                "Clicking Console on DevTools bar must switch tool_id (dock_right={dock_right})"
            );
        }
        Ok(())
    }

    #[test]
    fn viewport_space_deduplicates_typed_space_and_ctrl_a_emits_select_all() {
        use rust_glass::input::{Event, Modifiers};

        let mut ctx = Context::new();
        let vp_rect = rect(0.0, 0.0, 900.0, 640.0);
        let mut cache = SessionImageCache::default();
        #[cfg(target_os = "windows")]
        let mut dxgi = DxgiFrameImporter::default();
        let surface_id = Id::new("gecko-viewport-surface");

        // Frame 1: focus viewport
        ctx.begin_frame(vec2(900.0, 640.0), 1.0, 0.1, &[]);
        ctx.set_focus(Some(surface_id));
        ctx.end_frame();

        // Frame 2: single Spacebar press emits Key::Space + Text(" ") in winit; forward only one KeyEvent pair.
        let space_events = [Event::Key(Key::Space), Event::Text(" ".to_owned())];
        ctx.begin_frame(vec2(900.0, 640.0), 1.0, 0.12, &space_events);
        let (cmds, _, _) = render_browser_viewport(
            &mut ctx,
            BrowserViewportProps {
                rect: vp_rect,
                engine_status: &EngineStatus::Running {
                    gecko_version: "153.0".to_owned(),
                },
                current_frame: None,
                load_state: TabLoadState::Idle,
                last_error: None,
                page_url: Some("https://example.org"),
                session_id: Some("tab-1"),
                is_loading: false,
                hover_cursor: "default",
                hover_url: "",
                glass_active: true,
                overlays_open: false,
                edge_to_edge: true,
                blocked_rects: &[],
            },
            &mut cache,
            #[cfg(target_os = "windows")]
            &mut dxgi,
        );
        ctx.end_frame();
        let key_cmds: Vec<_> = cmds
            .iter()
            .filter(|c| matches!(c, EngineCommand::KeyEvent { .. }))
            .collect();
        assert_eq!(
            key_cmds.len(),
            2,
            "Single Spacebar press must emit exactly one Down+Up KeyEvent pair (got {key_cmds:?})"
        );

        // Frame 3: Ctrl+A emits ClipboardAction { action: "select_all" }.
        let ctrl_mods = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::default()
        };
        let ctrl_a_events = [Event::Modifiers(ctrl_mods), Event::Key(Key::Char('a'))];
        ctx.begin_frame(vec2(900.0, 640.0), 1.0, 0.14, &ctrl_a_events);
        let (cmds_a, _, _) = render_browser_viewport(
            &mut ctx,
            BrowserViewportProps {
                rect: vp_rect,
                engine_status: &EngineStatus::Running {
                    gecko_version: "153.0".to_owned(),
                },
                current_frame: None,
                load_state: TabLoadState::Idle,
                last_error: None,
                page_url: Some("https://example.org"),
                session_id: Some("tab-1"),
                is_loading: false,
                hover_cursor: "text",
                hover_url: "",
                glass_active: false,
                overlays_open: false,
                edge_to_edge: false,
                blocked_rects: &[],
            },
            &mut cache,
            #[cfg(target_os = "windows")]
            &mut dxgi,
        );
        ctx.end_frame();
        assert!(cmds_a.iter().any(|c| matches!(
            c,
            EngineCommand::ClipboardAction { session_id, action }
                if session_id == "tab-1" && action == "select_all"
        )));
    }
}
