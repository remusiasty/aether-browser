use crate::browser::Tab;
use crate::browser::navigation::{
    build_omnibox_suggestions_with_aliases, prepare_navigation_url_with_aliases,
};
use crate::config::{AppearanceMode, BrowserSettings, ContainerProfile, CustomSearchAlias};
use crate::core::{AppCommand, SettingsAnchor};
use crate::sidebar::CustomWebPanel;
use crate::storage::{BookmarkRecord, HistoryEntry};
use crate::ui::appearance::{resolve_container_visual, resolved_mode};
use crate::ui::logos::{aether_brand_logo, search_engine_logo};
use crate::ui::navigation::suggestion_icon;
use rust_glass::context::Cursor;
use rust_glass::input::Key;
use rust_glass::material::Corner;
use rust_glass::paint::ImageId;
use rust_glass::prelude::*;
use rust_glass::widgets::menu::MenuItem;
use rust_glass::widgets::popup::{PopupFrom, popup_from, popup_shown};
use rust_glass::widgets::text_edit::TextEdit;
use std::collections::{HashMap, HashSet};

pub struct HomePageProps<'a> {
    pub rect: Rect,
    pub appearance_mode: AppearanceMode,
    pub glass_active: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub browser_settings: &'a BrowserSettings,
    pub custom_aliases: &'a [CustomSearchAlias],
    pub tabs: &'a [Tab],
    pub tab_favicons: &'a HashMap<String, ImageId>,
    pub host_favicons: &'a HashMap<String, ImageId>,
    pub bookmarks: &'a [BookmarkRecord],
    pub web_panels: &'a [CustomWebPanel],
    pub containers: &'a [ContainerProfile],
    pub top_visited: &'a [HistoryEntry],
    pub history: &'a [HistoryEntry],
    pub search_index_active: bool,
    pub overlays_open: bool,
}

#[derive(Clone)]
struct PinnedAppItem {
    title: String,
    url: String,
    tab_id: Option<String>,
    container_id: Option<u32>,
    favicon: Option<ImageId>,
}

fn short_host(url: &str) -> String {
    let trimmed = url.trim();
    let without = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without.split(['/', '?', '#']).next().unwrap_or(without);
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

fn host_initial(title: &str, url: &str) -> String {
    let src = if !title.trim().is_empty() {
        title.trim()
    } else {
        url.trim()
    };
    let ch = src
        .chars()
        .find(|c| c.is_ascii_alphanumeric())
        .unwrap_or('A');
    ch.to_ascii_uppercase().to_string()
}

fn host_accent(host: &str) -> Color {
    let hash = host.bytes().fold(0u32, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(u32::from(b))
    });
    let palette = [
        Color::rgb(0.28, 0.56, 0.96),
        Color::rgb(0.92, 0.42, 0.28),
        Color::rgb(0.20, 0.74, 0.48),
        Color::rgb(0.62, 0.44, 0.94),
        Color::rgb(0.16, 0.68, 0.84),
        Color::rgb(0.92, 0.62, 0.18),
    ];
    palette[(hash as usize) % palette.len()]
}

fn lookup_site_favicon(
    url: &str,
    tab_favicons: &HashMap<String, ImageId>,
    tabs: &[Tab],
    host_favicons: &HashMap<String, ImageId>,
) -> Option<ImageId> {
    let key = short_host(url).to_ascii_lowercase();
    if let Some(&img) = host_favicons.get(&key) {
        return Some(img);
    }
    for tab in tabs {
        if short_host(&tab.url).eq_ignore_ascii_case(&key)
            && let Some(&img) = tab_favicons.get(&tab.id)
        {
            return Some(img);
        }
    }
    None
}

fn gather_pinned_apps(props: &HomePageProps<'_>) -> Vec<PinnedAppItem> {
    let mut items = Vec::new();
    let mut seen_urls = HashSet::new();

    for tab in props.tabs {
        if tab.pinned && !tab.url.starts_with("aether://") {
            let nav_url = tab.pinned_url.as_deref().unwrap_or(&tab.url).to_owned();
            seen_urls.insert(nav_url.clone());
            let fav = props.tab_favicons.get(&tab.id).copied().or_else(|| {
                lookup_site_favicon(
                    &nav_url,
                    props.tab_favicons,
                    props.tabs,
                    props.host_favicons,
                )
            });
            items.push(PinnedAppItem {
                title: if tab.title.trim().is_empty() {
                    short_host(&nav_url)
                } else {
                    tab.title.clone()
                },
                url: nav_url,
                tab_id: Some(tab.id.clone()),
                container_id: None,
                favicon: fav,
            });
        }
    }

    for panel in props.web_panels {
        if items.len() >= 8 {
            break;
        }
        if seen_urls.insert(panel.record.url.clone()) {
            let fav = lookup_site_favicon(
                &panel.record.url,
                props.tab_favicons,
                props.tabs,
                props.host_favicons,
            );
            items.push(PinnedAppItem {
                title: panel.record.name.clone(),
                url: panel.record.url.clone(),
                tab_id: None,
                container_id: Some(panel.record.container_id),
                favicon: fav,
            });
        }
    }

    for bm in props.bookmarks {
        if items.len() >= 8 {
            break;
        }
        if !bm.url.starts_with("aether://") && seen_urls.insert(bm.url.clone()) {
            let fav =
                lookup_site_favicon(&bm.url, props.tab_favicons, props.tabs, props.host_favicons);
            items.push(PinnedAppItem {
                title: if bm.title.trim().is_empty() {
                    short_host(&bm.url)
                } else {
                    bm.title.clone()
                },
                url: bm.url.clone(),
                tab_id: None,
                container_id: Some(bm.container_id),
                favicon: fav,
            });
        }
    }

    items
}

/// Renders Aether's theme-matched Start Page (`aether://home`) cleanly over the browser's single
/// root wallpaper without duplicate wallpaper layers, with Liquid Glass / wallpaper-blur UI cards,
/// site favicons, deduplicated Most Visited sites, and native right-click context actions.
pub fn render_home_start_page(
    ctx: &mut Context,
    props: HomePageProps<'_>,
    query_input: &mut String,
) -> (Vec<AppCommand>, bool) {
    let mut commands = Vec::new();
    let layer = ctx.layer(Id::new("aether-home-start-layer"), Order::Content);
    let corner = Corner::Radius(20.0);
    let effective = resolved_mode(props.appearance_mode);
    let dark = effective != AppearanceMode::Light && effective != AppearanceMode::LightExp;
    let exp_blur = effective.is_experimental();
    let use_glass_surfaces = props.glass_active && (effective == AppearanceMode::Glass || exp_blur);

    // Let the single browser-wide wallpaper shine through cleanly in Glass / wallpaper-blur modes;
    // never draw a second overlapping wallpaper layer on top of it.
    let bg = if effective == AppearanceMode::Glass && props.glass_active {
        Color::rgba(0.04, 0.05, 0.08, 0.14)
    } else if exp_blur && props.glass_active {
        if dark {
            Color::rgba(0.025, 0.030, 0.045, 0.24)
        } else {
            Color::rgba(0.94, 0.955, 0.98, 0.28)
        }
    } else if dark {
        Color::rgb(0.025, 0.028, 0.036)
    } else {
        Color::rgb(0.945, 0.955, 0.978)
    };
    let border_col = if use_glass_surfaces {
        if dark {
            Color::white(0.20)
        } else {
            Color::gray(0.68).alpha(0.60)
        }
    } else if dark {
        Color::white(0.12)
    } else {
        Color::gray(0.76)
    };

    {
        let mut p = ctx.painter(layer, props.rect);
        p.fill(props.rect, corner, bg);
        p.stroke(props.rect, corner, 1.0, border_col);
    }

    let interactive = !props.overlays_open;
    let body_w = (props.rect.width() - 64.0).clamp(280.0, 820.0);
    let body_rect = Rect::from_min_size(
        vec2(
            props.rect.center().x - body_w * 0.5,
            props.rect.min.y + 24.0,
        ),
        vec2(body_w, (props.rect.height() - 40.0).max(120.0)),
    );

    let sel_mem = Id::new("aether-home-sel-idx");
    let prev_mem = Id::new("aether-home-prev-q");
    let mut selected_idx: usize = ctx.get(sel_mem);
    let mut prev_q: String = ctx.get(prev_mem);

    let mut ui = Ui::new(ctx, layer, Id::new("aether-home-start-ui"), body_rect);
    ui.clip = props.rect;
    // Keep visual opacity intact (`enabled = true`) even when hovering Restore / popups so
    // the Start Page never flashes or turns washed-out/transparent when overlays open.
    ui.enabled = true;
    ui.spacing = 16.0;

    ScrollArea::new()
        .id("aether-home-scroll")
        .fade(6.0, 6.0)
        .show(&mut ui, |ui| {
            ui.spacing = 18.0;
            ui.space(22.0);

            // Header brand & mode status featuring provided Aether Liquid Glass icon.
            let brand_logo = aether_brand_logo(ui.ctx);
            ui.horizontal(|ui| {
                ui.spacing = 12.0;
                let logo_rect = ui.allocate(Vec2::splat(36.0));
                {
                    let mut p = ui.painter();
                    p.image(
                        logo_rect,
                        Corner::Radius(9.0),
                        brand_logo,
                        rect(0.0, 0.0, 1.0, 1.0),
                        Color::WHITE,
                    );
                }

                ui.scope(|ui| {
                    ui.spacing = 2.0;
                    ui.heading("Aether Start");
                    ui.caption(&format!(
                        "Searching with {}  •  Mozilla Gecko",
                        props.browser_settings.search_engine_name
                    ));
                });
                ui.spacer();
                if ui
                    .add(
                        Button::new("Customize")
                            .icon(Icon::Sliders)
                            .small()
                            .static_press(),
                    )
                    .clicked
                    && interactive
                {
                    commands.push(AppCommand::OpenSettingsAnchored {
                        anchor: SettingsAnchor::Appearance,
                    });
                }
            });

            // Centered Search Bar with active engine logo & instant suggestions
            let search_placeholder = format!(
                "Search {} or type URL / alias (w/, y/, r/, b/)...",
                props.browser_settings.search_engine_name
            );
            let engine_img = search_engine_logo(ui.ctx, &props.browser_settings.search_engine_name);
            let card_bg = if use_glass_surfaces {
                Color::rgba(0.10, 0.12, 0.18, if dark { 0.34 } else { 0.38 })
            } else if dark {
                Color::rgb(0.10, 0.115, 0.15)
            } else {
                Color::WHITE
            };
            let card_border = if dark {
                Color::white(0.22)
            } else {
                Color::gray(0.74)
            };
            let glass_mat = ui.ctx.theme.regular;

            let bar_w = ui.available_width();
            let bar_rect = ui.allocate(vec2(bar_w, 46.0));
            if use_glass_surfaces {
                ui.glass(
                    Id::new("aether-home-search-glass"),
                    bar_rect,
                    Corner::Radius(14.0),
                    glass_mat,
                    false,
                );
            }
            {
                let mut p = ui.painter();
                if !use_glass_surfaces {
                    p.fill(bar_rect, Corner::Radius(14.0), card_bg);
                    p.stroke(bar_rect, Corner::Radius(14.0), 1.2, card_border);
                } else {
                    p.stroke(bar_rect, Corner::Radius(14.0), 1.0, card_border.alpha(0.65));
                }
                let logo_r = Rect::from_center_size(
                    vec2(bar_rect.min.x + 23.0, bar_rect.center().y),
                    Vec2::splat(22.0),
                );
                p.image(
                    logo_r,
                    Corner::Radius(6.0),
                    engine_img,
                    rect(0.0, 0.0, 1.0, 1.0),
                    Color::WHITE,
                );
            }

            let edit_rect = Rect::from_min_size(
                vec2(bar_rect.min.x + 42.0, bar_rect.min.y + 4.0),
                vec2((bar_rect.width() - 94.0).max(80.0), 38.0),
            );
            let focus_mem = Id::new("aether-home-search-focused");
            let was_focused: bool = ui.ctx.get(focus_mem);
            let mut edit_focused_now = false;
            ui.in_rect("aether-home-search-wrap", edit_rect, |ui| {
                let edit_res = ui.add(
                    TextEdit::new(query_input)
                        .frameless()
                        .hint(&search_placeholder)
                        .width(edit_rect.width()),
                );
                edit_focused_now = edit_res.focused || ui.ctx.is_focused(edit_res.id);
            });
            ui.ctx.set(focus_mem, edit_focused_now);
            let edit_focused = edit_focused_now || was_focused;
            let go_r = Rect::from_center_size(
                vec2(bar_rect.max.x - 24.0, bar_rect.center().y),
                Vec2::splat(30.0),
            );
            let go_res = ui.interact(Id::new("aether-home-search-go"), go_r, Sense::Click);
            if go_res.hovered {
                ui.ctx.cursor = Cursor::Pointer;
            }
            let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);
            {
                let mut p = ui.painter();
                p.fill(
                    go_r,
                    Corner::Radius(9.0),
                    if go_res.hovered {
                        accent
                    } else {
                        accent.alpha(0.22)
                    },
                );
                p.icon(
                    go_r.center(),
                    13.5,
                    Icon::ArrowRight,
                    if go_res.hovered {
                        accent.contrast_ink()
                    } else {
                        accent
                    },
                );
            }

            let suggestions = if props.browser_settings.search_autocomplete_enabled
                && !query_input.trim().is_empty()
            {
                build_omnibox_suggestions_with_aliases(
                    query_input,
                    props.browser_settings,
                    props.custom_aliases,
                    props.bookmarks,
                    props.history,
                    props.search_index_active,
                )
            } else {
                Vec::new()
            };

            if *query_input != prev_q {
                prev_q = query_input.clone();
                selected_idx = 0;
            }
            let max_sugs = suggestions.len().min(5);
            if interactive && max_sugs > 0 && edit_focused {
                if ui.ctx.input.take_key(Key::Down) {
                    selected_idx = (selected_idx + 1).min(max_sugs - 1);
                }
                if ui.ctx.input.take_key(Key::Up) {
                    selected_idx = selected_idx.saturating_sub(1);
                }
                selected_idx = selected_idx.min(max_sugs - 1);
            } else {
                selected_idx = 0;
            }

            let submitted = go_res.clicked || (edit_focused && ui.ctx.input.take_key(Key::Enter));
            if submitted && interactive {
                if let Some(chosen) = suggestions.get(selected_idx)
                    && !query_input.trim().is_empty()
                {
                    let target = prepare_navigation_url_with_aliases(
                        &chosen.target_input,
                        props.browser_settings,
                        props.custom_aliases,
                    );
                    query_input.clear();
                    commands.push(AppCommand::NavigateActive { input: target });
                } else if !query_input.trim().is_empty() {
                    let target = prepare_navigation_url_with_aliases(
                        query_input,
                        props.browser_settings,
                        props.custom_aliases,
                    );
                    query_input.clear();
                    commands.push(AppCommand::NavigateActive { input: target });
                }
            }

            if !suggestions.is_empty() {
                let ptr_prev_mem = Id::new("aether-home-sug-prev-ptr");
                let prev_ptr: Option<Vec2> = ui.ctx.get(ptr_prev_mem);
                let cur_ptr = ui.ctx.input.pointer;
                let ptr_moved = cur_ptr.is_some() && cur_ptr != prev_ptr;
                if ptr_moved {
                    ui.ctx.set(ptr_prev_mem, cur_ptr);
                }
                ui.scope(|ui| {
                    ui.spacing = 4.0;
                    for (i, sug) in suggestions.iter().take(5).enumerate() {
                        let row_w = ui.available_width();
                        let row_r = ui.allocate(vec2(row_w, 32.0));
                        let resp = ui.interact(Id::new(("home-sug", i)), row_r, Sense::Click);
                        if resp.hovered {
                            ui.ctx.cursor = Cursor::Pointer;
                            if ptr_moved {
                                selected_idx = i;
                            }
                        }
                        let hot = resp.hovered || i == selected_idx;
                        let fill = if i == selected_idx {
                            accent.alpha(if dark { 0.24 } else { 0.14 })
                        } else if hot {
                            ui.surface.strong_fill_color()
                        } else {
                            card_bg
                        };
                        let icon = suggestion_icon(sug.kind);
                        let txt = if sug.subtitle.is_empty() || sug.subtitle == sug.title {
                            sug.title.clone()
                        } else {
                            format!("{} — {}", sug.title, sug.subtitle)
                        };
                        let lbl = ui.layout_text(
                            &txt,
                            &TextStyle::new(12.0).truncate((row_w - 40.0).max(40.0)),
                        );
                        let txt_col = ui.surface.text_color();
                        {
                            let mut p = ui.painter();
                            p.fill(row_r, Corner::Radius(9.0), fill);
                            p.stroke(row_r, Corner::Radius(9.0), 1.0, card_border.alpha(0.65));
                            p.icon(
                                vec2(row_r.min.x + 15.0, row_r.center().y),
                                13.0,
                                icon,
                                accent,
                            );
                            p.text(
                                vec2(row_r.min.x + 30.0, row_r.center().y - lbl.size.y * 0.5),
                                &lbl,
                                txt_col,
                            );
                        }
                        if resp.clicked && interactive {
                            query_input.clear();
                            if let Some(cid) = sug.container_id {
                                commands.push(AppCommand::OpenBookmark {
                                    url: sug.target_input.clone(),
                                    container_id: cid,
                                });
                            } else {
                                let target = prepare_navigation_url_with_aliases(
                                    &sug.target_input,
                                    props.browser_settings,
                                    props.custom_aliases,
                                );
                                commands.push(AppCommand::NavigateActive { input: target });
                            }
                        }
                    }
                });
            }

            // Pinned Apps & Tabs
            let pinned = gather_pinned_apps(&props);
            ui.horizontal(|ui| {
                ui.strong("Pinned Apps & Sites");
                ui.spacer();
                if pinned.is_empty() {
                    ui.caption("Pin any tab or bookmark a site to keep it one click away");
                }
            });
            if !pinned.is_empty() {
                let cols = 4usize;
                for chunk_start in (0..pinned.len()).step_by(cols) {
                    ui.grid(cols, 10.0, |ui, col| {
                        let idx = chunk_start + col;
                        let Some(item) = pinned.get(idx) else {
                            return;
                        };
                        let badge = item.container_id.map(|cid| {
                            let vis = resolve_container_visual(props.containers, cid);
                            if vis.emoji.trim().is_empty() {
                                vis.name
                            } else {
                                format!("{} {}", vis.emoji.trim(), vis.name)
                            }
                        });
                        render_site_tile(
                            ui,
                            Id::new(("home-pin", idx)),
                            &item.title,
                            &short_host(&item.url),
                            item.favicon,
                            badge.as_deref(),
                            card_bg,
                            card_border,
                            dark,
                            use_glass_surfaces,
                            interactive,
                            || {
                                if let Some(tab_id) = &item.tab_id {
                                    commands.push(AppCommand::SelectTab {
                                        tab_id: tab_id.clone(),
                                    });
                                } else if let Some(cid) = item.container_id {
                                    commands.push(AppCommand::OpenBookmark {
                                        url: item.url.clone(),
                                        container_id: cid,
                                    });
                                } else {
                                    commands.push(AppCommand::NavigateActive {
                                        input: item.url.clone(),
                                    });
                                }
                            },
                        );
                    });
                }
            }

            // Most Visited Websites
            ui.horizontal(|ui| {
                ui.strong("Most Visited");
                ui.spacer();
                if ui
                    .add(
                        Button::new("Browse Add-ons")
                            .icon(Icon::Grid)
                            .small()
                            .static_press(),
                    )
                    .clicked
                    && interactive
                {
                    commands.push(AppCommand::OpenExtensionsMarketplace);
                }
            });

            let starters: [(&str, &str); 4] = [
                ("Wikipedia", "https://en.wikipedia.org/"),
                ("GitHub", "https://github.com/"),
                (
                    "Mozilla Add-ons",
                    "https://addons.mozilla.org/en-US/firefox/",
                ),
                ("MDN Web Docs", "https://developer.mozilla.org/"),
            ];

            if !props.top_visited.is_empty() {
                let count = props.top_visited.len().min(8);
                let cols = 4usize;
                for chunk_start in (0..count).step_by(cols) {
                    ui.grid(cols, 10.0, |ui, col| {
                        let idx = chunk_start + col;
                        let Some(entry) = props.top_visited.get(idx) else {
                            return;
                        };
                        let title = if entry.title.trim().is_empty() {
                            short_host(&entry.url)
                        } else {
                            entry.title.clone()
                        };
                        let badge = if entry.visit_count > 1 {
                            Some(format!("{} visits", entry.visit_count))
                        } else {
                            None
                        };
                        let fav = lookup_site_favicon(
                            &entry.url,
                            props.tab_favicons,
                            props.tabs,
                            props.host_favicons,
                        );
                        render_site_tile(
                            ui,
                            Id::new(("home-visit", idx)),
                            &title,
                            &short_host(&entry.url),
                            fav,
                            badge.as_deref(),
                            card_bg,
                            card_border,
                            dark,
                            use_glass_surfaces,
                            interactive,
                            || {
                                commands.push(AppCommand::NavigateActive {
                                    input: entry.url.clone(),
                                })
                            },
                        );
                    });
                }
            } else {
                ui.grid(4, 10.0, |ui, col| {
                    let (title, url) = starters[col];
                    let fav = lookup_site_favicon(
                        url,
                        props.tab_favicons,
                        props.tabs,
                        props.host_favicons,
                    );
                    render_site_tile(
                        ui,
                        Id::new(("home-starter", col)),
                        title,
                        &short_host(url),
                        fav,
                        Some("Quick launch"),
                        card_bg,
                        card_border,
                        dark,
                        use_glass_surfaces,
                        interactive,
                        || {
                            commands.push(AppCommand::NavigateActive {
                                input: url.to_owned(),
                            })
                        },
                    );
                });
            }

            ui.space(18.0);
        });

    ui.ctx.set(sel_mem, selected_idx);
    ui.ctx.set(prev_mem, prev_q);

    // Native right-click context menu on Start Page (`aether://home`)
    let home_menu_id = Id::new("aether-home-ctx-menu");
    let home_menu_pos_mem = home_menu_id.with("pos");
    if interactive
        && ctx.input.secondary_released
        && let Some(ptr) = ctx.input.pointer
        && props.rect.contains(ptr)
    {
        ctx.set(home_menu_pos_mem, ptr);
        ctx.set_popup(home_menu_id, true);
    }
    let at: Vec2 = ctx.get(home_menu_pos_mem);
    popup_from(ctx, home_menu_id, PopupFrom::Point(at), 232.0, |ui| {
        if props.can_go_back && ui.add(MenuItem::new("Back").icon(Icon::ArrowLeft)).clicked {
            ui.ctx.set_popup(home_menu_id, false);
            commands.push(AppCommand::GoBack);
        }
        if props.can_go_forward
            && ui
                .add(MenuItem::new("Forward").icon(Icon::ArrowRight))
                .clicked
        {
            ui.ctx.set_popup(home_menu_id, false);
            commands.push(AppCommand::GoForward);
        }
        if ui
            .add(MenuItem::new("New Tab (Ctrl+T)").icon(Icon::Plus))
            .clicked
        {
            ui.ctx.set_popup(home_menu_id, false);
            commands.push(AppCommand::NewTab {
                url: None,
                private_mode: false,
            });
        }
        if ui
            .add(MenuItem::new("New Private Tab (Ctrl+Shift+P)").icon(Icon::Incognito))
            .clicked
        {
            ui.ctx.set_popup(home_menu_id, false);
            commands.push(AppCommand::NewTab {
                url: None,
                private_mode: true,
            });
        }
        ui.separator();
        if ui
            .add(MenuItem::new("Customize Appearance & Theme").icon(Icon::Sliders))
            .clicked
        {
            ui.ctx.set_popup(home_menu_id, false);
            commands.push(AppCommand::OpenSettingsAnchored {
                anchor: SettingsAnchor::Appearance,
            });
        }
        if ui
            .add(MenuItem::new("Browse Mozilla Add-ons").icon(Icon::Grid))
            .clicked
        {
            ui.ctx.set_popup(home_menu_id, false);
            commands.push(AppCommand::OpenExtensionsMarketplace);
        }
        if ui
            .add(MenuItem::new("Settings (Ctrl+,)").icon(Icon::Gear))
            .clicked
        {
            ui.ctx.set_popup(home_menu_id, false);
            commands.push(AppCommand::OpenSettingsPage { flags: false });
        }
    });
    let home_popup_open = popup_shown(ctx, home_menu_id) || ctx.popup_open(home_menu_id);

    (commands, home_popup_open)
}

#[allow(clippy::too_many_arguments)]
fn render_site_tile(
    ui: &mut Ui,
    id: Id,
    title: &str,
    host: &str,
    favicon: Option<ImageId>,
    subtitle_extra: Option<&str>,
    card_bg: Color,
    card_border: Color,
    dark: bool,
    glass_surfaces: bool,
    interactive: bool,
    on_click: impl FnOnce(),
) {
    let w = ui.available_width();
    let r = ui.allocate(vec2(w, 64.0));
    let resp = ui.interact(id, r, Sense::Click);
    if interactive && resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if interactive && resp.clicked {
        on_click();
    }

    if glass_surfaces {
        let mut mat = ui.ctx.theme.regular;
        if interactive && resp.hovered {
            let accent_hover = ui.ctx.theme.accent.alpha(if dark { 0.22 } else { 0.14 });
            mat = mat.tinted(accent_hover);
        }
        ui.glass(id.with("glass"), r, Corner::Radius(12.0), mat, false);
    }

    let badge_accent = host_accent(host).ensure_contrast_on(dark);
    let fill = if glass_surfaces {
        if interactive && resp.hovered {
            ui.surface.fill_color()
        } else {
            Color::TRANSPARENT
        }
    } else if interactive && resp.hovered {
        ui.surface.strong_fill_color()
    } else {
        card_bg
    };
    let stroke_col = if interactive && resp.hovered {
        ui.ctx.theme.accent.alpha(0.75)
    } else if glass_surfaces {
        card_border.alpha(0.55)
    } else {
        card_border
    };
    let txt_col = ui.surface.text_color();
    let muted_col = ui.surface.secondary_color();
    let title_l = ui.layout_text(
        title,
        &TextStyle::new(13.5)
            .weight(Weight::Semibold)
            .truncate((w - 54.0).max(36.0)),
    );
    let sub_str = subtitle_extra
        .map(|s| format!("{host} · {s}"))
        .unwrap_or_else(|| host.to_owned());
    let sub_l = ui.layout_text(
        &sub_str,
        &TextStyle::new(11.5).truncate((w - 54.0).max(36.0)),
    );
    let init_str = host_initial(title, host);
    let init_l = ui.layout_text(&init_str, &TextStyle::new(12.5).weight(Weight::Bold));

    let mut p = ui.painter();
    if fill != Color::TRANSPARENT {
        p.fill(r, Corner::Radius(12.0), fill);
    }
    p.stroke(r, Corner::Radius(12.0), 1.0, stroke_col);
    let badge_r = Rect::from_center_size(vec2(r.min.x + 22.0, r.center().y), Vec2::splat(28.0));
    if let Some(fav) = favicon {
        p.fill(badge_r, Corner::Radius(8.0), Color::white(0.08));
        p.image(
            badge_r.shrink(3.0),
            Corner::Radius(5.0),
            fav,
            rect(0.0, 0.0, 1.0, 1.0),
            Color::WHITE,
        );
    } else {
        p.fill(badge_r, Corner::Radius(8.0), badge_accent.alpha(0.22));
        p.stroke(badge_r, Corner::Radius(8.0), 1.0, badge_accent.alpha(0.45));
        p.text(badge_r.center() - init_l.size * 0.5, &init_l, badge_accent);
    }
    p.text(
        vec2(badge_r.max.x + 10.0, r.min.y + 15.0),
        &title_l,
        txt_col,
    );
    p.text(
        vec2(badge_r.max.x + 10.0, r.min.y + 34.0),
        &sub_l,
        muted_col,
    );
}
