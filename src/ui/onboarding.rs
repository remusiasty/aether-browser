use crate::config::{AppearanceMode, default_search_aliases, search_engine_presets};
use crate::core::{AppCommand, AppState};
use crate::platform::detect_system_dark_theme;
use crate::ui::appearance::resolved_mode;
use crate::ui::logos::{aether_brand_logo, search_engine_logo};
use rust_glass::context::Cursor;
use rust_glass::material::Corner;
use rust_glass::prelude::*;

const TOTAL_STEPS: usize = 7;

/// Multi-window First-Launch interactive onboarding wizard (6 separate focused windows).
/// Scrim uses `Order::Window` beneath `Order::Modal` panels so clicking outside never freezes the dialog.
pub fn render_onboarding_studio(
    ctx: &mut Context,
    state: &AppState,
) -> (Vec<AppCommand>, Option<Rect>) {
    let mut commands = Vec::new();
    if !state.onboarding_open {
        return (commands, None);
    }

    let step_mem = Id::new("aether-onboarding-step-idx");
    let mut step: usize = ctx.get(step_mem);
    step = step.min(TOTAL_STEPS - 1);

    let screen = ctx.screen;
    // Place scrim strictly below Order::Modal so clicking outside cannot raise scrim over the card!
    let backdrop_layer = ctx.layer(Id::new("aether-onboarding-scrim"), Order::Window);
    let scrim_col = if ctx.theme.dark {
        Color::rgba(0.02, 0.03, 0.05, 0.56)
    } else {
        Color::rgba(0.92, 0.94, 0.97, 0.56)
    };
    ctx.painter(backdrop_layer, screen)
        .fill(screen, 0.0, scrim_col);
    ctx.interact(
        Id::new("aether-onboarding-blocker"),
        screen,
        screen,
        backdrop_layer,
        Sense::Hover,
    );

    let card_w = (screen.width() - 64.0).clamp(540.0, 800.0);
    let card_h = (screen.height() - 64.0).clamp(470.0, 575.0);
    let card_rect = Rect::from_center_size(screen.center(), vec2(card_w, card_h));

    let (hdr_icon, hdr_title, hdr_sub) = match step {
        0 => (
            Icon::Palette,
            "Step 1 of 7 • Pick Your Look",
            "Choose a theme you enjoy — including experimental blurred-wallpaper [Exp] variants.",
        ),
        1 => (
            Icon::Sidebar,
            "Step 2 of 7 • Sidebar or Top Bar",
            "Choose where your address bar and open tabs appear — Aether updates live.",
        ),
        2 => (
            Icon::Search,
            "Step 3 of 7 • Choose Your Search Engine",
            "Compare privacy, coverage, Pros & Cons across built-in search providers.",
        ),
        3 => (
            Icon::Flash,
            "Step 4 of 7 • Omnisearch & Quick Prefixes",
            "Jump straight to websites, bookmarks, history, or specific site searches in one stroke.",
        ),
        4 => (
            Icon::Layers,
            "Step 5 of 7 • Workspaces & Tab Folders",
            "Keep work, school, and everyday tabs neatly separated and grouped into folders.",
        ),
        5 => (
            Icon::User,
            "Step 6 of 7 • Separate Profiles & Logins",
            "Stay logged into multiple accounts at the same time — like personal and work — effortlessly.",
        ),
        _ => (
            Icon::Shield,
            "Step 7 of 7 • Privacy, Add-ons & GPU",
            "Automatic ad and tracker protection, one-click Firefox add-ons, and hardware-accelerated speed.",
        ),
    };

    Panel::new("aether-onboarding-panel", card_rect)
        .corner(Corner::Radius(26.0))
        .padding(24.0)
        .order(Order::Modal)
        .show(ctx, |ui| {
            ui.spacing = 12.0;
            let brand_logo = aether_brand_logo(ui.ctx);
            ui.horizontal(|ui| {
                ui.spacing = 12.0;
                let badge = ui.allocate(Vec2::splat(44.0));
                if step == 0 {
                    ui.painter().image(
                        badge,
                        Corner::Radius(11.0),
                        brand_logo,
                        rust_glass::geometry::rect(0.0, 0.0, 1.0, 1.0),
                        Color::WHITE,
                    );
                } else {
                    let accent = ui.ctx.theme.accent;
                    let mut p = ui.painter();
                    p.fill(badge, Corner::Radius(12.0), accent.alpha(0.22));
                    p.stroke(badge, Corner::Radius(12.0), 1.0, Color::white(0.28));
                    p.icon(badge.center(), 21.0, hdr_icon, accent);
                }
                ui.scope(|ui| {
                    ui.spacing = 2.0;
                    ui.heading(hdr_title);
                    ui.caption(hdr_sub);
                });
            });

            ui.separator();

            match step {
                0 => render_step_theme(ui, state, &mut commands),
                1 => render_step_layout(ui, state, &mut commands),
                2 => render_step_search_engines(ui, state, &mut commands),
                3 => render_step_omnisearch(ui),
                4 => render_step_workspaces(ui),
                5 => render_step_containers(ui),
                _ => render_step_privacy(ui),
            }

            ui.spacer();
            ui.separator();

            ui.horizontal(|ui| {
                // Step indicator dots.
                ui.horizontal(|ui| {
                    ui.spacing = 6.0;
                    for i in 0..TOTAL_STEPS {
                        let dot_r = ui.allocate(Vec2::splat(10.0));
                        let active = i == step;
                        let col = if active {
                            ui.ctx.theme.accent
                        } else {
                            ui.surface.secondary_color().alpha(0.35)
                        };
                        ui.painter().fill(dot_r.shrink(1.0), Corner::Capsule, col);
                    }
                });
                ui.spacer();

                if step > 0
                    && ui
                        .add(Button::new("Back").icon(Icon::ArrowLeft).static_press())
                        .clicked
                {
                    step -= 1;
                }

                if step + 1 < TOTAL_STEPS {
                    if ui
                        .add(
                            Button::new("Next")
                                .icon(Icon::ArrowRight)
                                .prominent()
                                .static_press(),
                        )
                        .clicked
                    {
                        step += 1;
                    }
                } else if ui
                    .add(
                        Button::new("Start Browsing")
                            .icon(Icon::Check)
                            .prominent()
                            .static_press(),
                    )
                    .clicked
                {
                    commands.push(AppCommand::CompleteOnboarding {
                        mode: state.config.appearance_mode,
                    });
                }
            });
        });

    ctx.set(step_mem, step);
    (commands, Some(screen))
}

fn render_step_theme(ui: &mut Ui, state: &AppState, commands: &mut Vec<AppCommand>) {
    let cur = state.config.appearance_mode;
    let use_exp = cur.is_experimental();
    let sys_dark = detect_system_dark_theme();
    let dark_outer = Color::rgb(0.03, 0.035, 0.048);
    let dark_card = Color::rgb(0.12, 0.135, 0.17);
    let light_outer = Color::rgb(0.91, 0.93, 0.96);
    let light_card = Color::WHITE;

    ui.grid(4, 12.0, |ui, col| {
        let (mode, title, desc, bg_preview, card_preview, has_wall_blur, is_glass) = match col {
            0 => (
                if use_exp {
                    AppearanceMode::DefaultExp
                } else {
                    AppearanceMode::Default
                },
                "Match System",
                "Follows OS Dark/Light",
                // Identical palette to Obsidian Dark / Daylight Crisp so thumbnails never mismatch.
                if sys_dark { dark_outer } else { light_outer },
                if sys_dark { dark_card } else { light_card },
                use_exp,
                false,
            ),
            1 => (
                if use_exp {
                    AppearanceMode::DarkExp
                } else {
                    AppearanceMode::Dark
                },
                "Obsidian Dark",
                "High-contrast midnight",
                dark_outer,
                dark_card,
                use_exp,
                false,
            ),
            2 => (
                if use_exp {
                    AppearanceMode::LightExp
                } else {
                    AppearanceMode::Light
                },
                "Daylight Crisp",
                "Clean bright surfaces",
                light_outer,
                light_card,
                use_exp,
                false,
            ),
            _ => (
                AppearanceMode::Glass,
                "Liquid Glass",
                "Refractive optical edges",
                Color::rgb(0.14, 0.18, 0.42),
                Color::rgba(0.24, 0.30, 0.48, 0.56),
                true,
                true,
            ),
        };
        let selected = match col {
            0 => matches!(cur, AppearanceMode::Default | AppearanceMode::DefaultExp),
            1 => matches!(cur, AppearanceMode::Dark | AppearanceMode::DarkExp),
            2 => matches!(cur, AppearanceMode::Light | AppearanceMode::LightExp),
            _ => cur == AppearanceMode::Glass,
        };
        render_style_preview_card(
            ui,
            mode,
            title,
            desc,
            bg_preview,
            card_preview,
            has_wall_blur,
            is_glass,
            selected,
            commands,
        );
    });

    ui.space(4.0);
    if cur == AppearanceMode::Glass {
        let mut g = state.config.glass.clone();
        ui.horizontal(|ui| {
            ui.strong("Glass Style:");
            ui.spacer();
            let mut glass_kind = if g.blur_strength < 0.35 { 0 } else { 1 };
            if ui
                .add(
                    Segmented::new(
                        &mut glass_kind,
                        &["Crystal Liquid (Edge Refraction)", "Frosted Glass (Blur)"],
                    )
                    .width(420.0),
                )
                .changed()
            {
                g.blur_strength = if glass_kind == 0 { 0.14 } else { 0.72 };
                commands.push(AppCommand::UpdateGlassSettings(g));
            }
        });
    } else {
        // [exp] Experimental blurred-wallpaper option alongside standard opaque themes.
        ui.horizontal(|ui| {
            ui.strong("[Exp] Wallpaper Blur:");
            ui.caption(match cur {
                AppearanceMode::Default | AppearanceMode::DefaultExp => {
                    if sys_dark {
                        "Windows Dark Mode detected."
                    } else {
                        "Windows Light Mode detected."
                    }
                }
                _ => "Transparent Gaussian blur over your wallpaper.",
            });
            ui.spacer();
            let mut exp_idx = if use_exp { 1 } else { 0 };
            if ui
                .add(
                    Segmented::new(&mut exp_idx, &["Standard Solid", "Blurred Wallpaper [Exp]"])
                        .width(340.0),
                )
                .changed()
            {
                let next_mode = match (cur, exp_idx == 1) {
                    (AppearanceMode::Default | AppearanceMode::DefaultExp, true) => {
                        AppearanceMode::DefaultExp
                    }
                    (AppearanceMode::Default | AppearanceMode::DefaultExp, false) => {
                        AppearanceMode::Default
                    }
                    (AppearanceMode::Dark | AppearanceMode::DarkExp, true) => {
                        AppearanceMode::DarkExp
                    }
                    (AppearanceMode::Dark | AppearanceMode::DarkExp, false) => AppearanceMode::Dark,
                    (AppearanceMode::Light | AppearanceMode::LightExp, true) => {
                        AppearanceMode::LightExp
                    }
                    (AppearanceMode::Light | AppearanceMode::LightExp, false) => {
                        AppearanceMode::Light
                    }
                    (other, _) => other,
                };
                commands.push(AppCommand::SetAppearanceMode(next_mode));
            }
        });
    }
}

fn render_step_layout(ui: &mut Ui, state: &AppState, commands: &mut Vec<AppCommand>) {
    let layout_choice = if !state.sidebar.sidebar_enabled {
        1
    } else if state.sidebar.show_top_bar {
        2
    } else {
        0
    };

    ui.grid(3, 12.0, |ui, col| {
        let (idx, title, subtitle, draw_sidebar, draw_topbar, draw_top_tabs) = match col {
            0 => (
                0usize,
                "Vertical Sidebar Focus",
                "Address bar + vertical tabs in left Sidebar",
                true,
                false,
                false,
            ),
            1 => (
                1usize,
                "Top Bar & Top Tabs",
                "Centered Address Bar + Tab Strip below it",
                false,
                true,
                true,
            ),
            _ => (
                2usize,
                "Top Address + Side Tabs",
                "Centered Top Address Bar + left Sidebar tabs",
                true,
                true,
                false,
            ),
        };
        render_layout_preview_card(
            ui,
            state.config.appearance_mode,
            idx,
            title,
            subtitle,
            draw_sidebar,
            draw_topbar,
            draw_top_tabs,
            layout_choice == idx,
            commands,
        );
    });

    ui.space(4.0);
    if state.sidebar.sidebar_enabled {
        ui.horizontal(|ui| {
            ui.strong("Sidebar Behavior:");
            ui.spacer();
            let mut docked_idx = if state.sidebar.visible { 0 } else { 1 };
            if ui
                .add(
                    Segmented::new(
                        &mut docked_idx,
                        &["Locked (Compacts Web)", "Compact Hover Overlay"],
                    )
                    .width(420.0),
                )
                .changed()
            {
                let locked = docked_idx == 0;
                if locked != state.sidebar.visible {
                    commands.push(AppCommand::ToggleSidebar);
                }
            }
        });
    } else {
        ui.caption("Top Address Bar with horizontal tabs underneath gives maximum familiarity without a vertical sidebar.");
    }
}

struct SearchEngineCardMeta {
    name: &'static str,
    template: &'static str,
    tint: Color,
    pro: &'static str,
    con: &'static str,
}

fn search_engine_card_metas() -> [SearchEngineCardMeta; 6] {
    let presets = search_engine_presets();
    [
        SearchEngineCardMeta {
            name: presets[0].0,
            template: presets[0].1,
            tint: Color::rgb(0.91, 0.42, 0.24),
            pro: "Pros: Zero search history tracking • 13,500+ !bang shortcuts (!w, !gh, !yt) • Instant cheat-sheets & clean layout",
            con: "Cons: Relies heavily on Bing web index • Fewer hyper-local map listings & shopping comparisons",
        },
        SearchEngineCardMeta {
            name: presets[1].0,
            template: presets[1].1,
            tint: Color::rgb(0.96, 0.34, 0.20),
            pro: "Pros: Independent privacy-first search index • Strong coding/tech answers & AI summaries • Zero third-party profiling",
            con: "Cons: Newer web index can miss obscure regional sites • Fewer rich local business photos",
        },
        SearchEngineCardMeta {
            name: presets[2].0,
            template: presets[2].1,
            tint: Color::rgb(0.38, 0.46, 0.94),
            pro: "Pros: Proxies Google result quality with zero tracking cookies • EU privacy protections & Anonymous View mode",
            con: "Cons: Slower live interactive widgets (weather/flights) • Fewer customizable account preferences",
        },
        SearchEngineCardMeta {
            name: presets[3].0,
            template: presets[3].1,
            tint: Color::rgb(0.24, 0.56, 0.96),
            pro: "Pros: Deepest global web coverage, live sports/maps & Scholar results • Best niche troubleshooting matches",
            con: "Cons: Heavy sponsored links above results • Aggressive query logging and cross-site ad profiling",
        },
        SearchEngineCardMeta {
            name: presets[4].0,
            template: presets[4].1,
            tint: Color::rgb(0.18, 0.72, 0.44),
            pro: "Pros: Dedicates ad profits directly to reforestation globally • Transparent financial reports & minimal footprint",
            con: "Cons: Narrower operator filtering compared to Google • Powered primarily by external Microsoft/Google feeds",
        },
        SearchEngineCardMeta {
            name: presets[5].0,
            template: presets[5].1,
            tint: Color::rgb(0.05, 0.58, 0.80),
            pro: "Pros: Crisp visual/image search, strong Windows/Microsoft ecosystem ties & fast Copilot summaries",
            con: "Cons: Telemetry & Microsoft account promotions • Busier top-of-page news & shopping modules",
        },
    ]
}

fn render_search_engine_list_row(
    ui: &mut Ui,
    meta: &SearchEngineCardMeta,
    selected: bool,
    state: &AppState,
    commands: &mut Vec<AppCommand>,
) {
    let w = ui.available_width();
    let rect = ui.allocate(vec2(w, 72.0));
    let resp = ui.interact(Id::new(("onb-engine-card", meta.name)), rect, Sense::Click);
    if resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if resp.clicked {
        let mut next = state.config.browser.clone();
        next.search_engine_name = meta.name.to_owned();
        next.search_url_template = meta.template.to_owned();
        commands.push(AppCommand::UpdateBrowserSettings(next));
    }

    let dark = ui.surface.darkness() > 0.5;
    let accent = meta.tint.ensure_contrast_on(dark);
    let bg = if selected {
        accent.alpha(if dark { 0.22 } else { 0.14 })
    } else if resp.hovered {
        ui.surface.strong_fill_color()
    } else {
        ui.surface.fill_color()
    };
    let border = if selected {
        accent.alpha(0.85)
    } else if resp.hovered {
        ui.surface.text_color().alpha(0.32)
    } else {
        ui.surface.text_color().alpha(0.14)
    };
    let text_col = ui.surface.text_color();
    let muted = ui.surface.secondary_color();
    let pro_col = Color::rgb(0.20, 0.78, 0.48).ensure_contrast_on(dark);
    let con_col = Color::rgb(0.95, 0.58, 0.30).ensure_contrast_on(dark);
    let text_w = (w - 84.0).max(120.0);
    let title_l = ui.layout_text(
        meta.name,
        &TextStyle::new(14.0)
            .weight(Weight::Semibold)
            .truncate(text_w),
    );
    let pro_l = ui.layout_text(meta.pro, &TextStyle::new(11.5).truncate(text_w));
    let con_l = ui.layout_text(meta.con, &TextStyle::new(11.5).truncate(text_w));
    let logo_id = search_engine_logo(ui.ctx, meta.name);

    let mut p = ui.painter();
    p.fill(rect, Corner::Radius(12.0), bg);
    p.stroke(
        rect,
        Corner::Radius(12.0),
        if selected { 1.5 } else { 1.0 },
        border,
    );
    let badge = Rect::from_center_size(vec2(rect.min.x + 24.0, rect.center().y), Vec2::splat(30.0));
    p.image(
        badge,
        Corner::Radius(7.0),
        logo_id,
        rust_glass::geometry::rect(0.0, 0.0, 1.0, 1.0),
        Color::WHITE,
    );
    p.text(
        vec2(badge.max.x + 12.0, rect.min.y + 8.0),
        &title_l,
        text_col,
    );
    p.text(vec2(badge.max.x + 12.0, rect.min.y + 28.0), &pro_l, pro_col);
    p.text(
        vec2(badge.max.x + 12.0, rect.min.y + 46.0),
        &con_l,
        if dark { con_col } else { muted },
    );
    let chk = Rect::from_center_size(vec2(rect.max.x - 22.0, rect.center().y), Vec2::splat(20.0));
    if selected {
        p.fill(chk, Corner::Capsule, accent);
        p.icon(chk.center(), 11.5, Icon::Check, accent.contrast_ink());
    } else {
        p.stroke(chk, Corner::Capsule, 1.2, text_col.alpha(0.24));
    }
}

fn render_step_search_engines(ui: &mut Ui, state: &AppState, commands: &mut Vec<AppCommand>) {
    let metas = search_engine_card_metas();
    ScrollArea::new()
        .id("aether-onb-engines-list")
        .height(290.0)
        .fade(4.0, 6.0)
        .show(ui, |ui| {
            ui.spacing = 6.0;
            for meta in &metas {
                let selected = state.config.browser.search_engine_name == meta.name;
                render_search_engine_list_row(ui, meta, selected, state, commands);
            }
        });
}

fn render_step_omnisearch(ui: &mut Ui) {
    ui.card(|ui| {
        ui.spacing = 6.0;
        ui.strong("How Omnisearch Works (Ctrl+T & Every Address Bar)");
        ui.caption("Type anything once — Omnisearch blends your bookmarks, browsing history, popular site autocompletion (e.g. \"you\" -> youtube.com), and direct prefix shortcuts.");
        ui.caption("Press Down Arrow to pick any suggestion, Tab to complete an address, or Ctrl+T anywhere for the floating center search launcher.");
    });

    ui.card(|ui| {
        ui.spacing = 6.0;
        ui.strong("Try Built-In Prefix Examples");
        let catalog = default_search_aliases();
        ui.grid(2, 10.0, |ui, col| {
            let mid = catalog.len().div_ceil(2);
            let slice = if col == 0 {
                &catalog[..mid]
            } else {
                &catalog[mid..]
            };
            for item in slice {
                ui.horizontal(|ui| {
                    ui.strong(&item.example);
                    ui.caption(&format!("-> {}", item.name));
                });
            }
        });
        ui.caption("Add or edit custom Omnisearch prefixes anytime inside Settings -> Search, Omnisearch & Reset.");
    });
}

fn render_step_workspaces(ui: &mut Ui) {
    ui.grid(2, 12.0, |ui, col| {
        ui.card(|ui| {
            ui.spacing = 6.0;
            if col == 0 {
                ui.strong("Spaces for Everything");
                ui.caption("Click '+' beside the workspace pills in the sidebar to make dedicated spaces for Work, Study, or Shopping.");
                ui.caption("Right-click any workspace to rename it, delete it, or link a dedicated account space.");
            } else {
                ui.strong("Simple Tab Folders");
                ui.caption("Drag any tab right onto the middle of another tab to group them into a neat folder.");
                ui.caption("Drop extra tabs onto the folder header or click 'New Group' at the bottom.");
            }
        });
    });
}

fn render_step_containers(ui: &mut Ui) {
    ui.card(|ui| {
        ui.spacing = 8.0;
        ui.strong("Keep Accounts Completely Separate");
        ui.caption("Each Container keeps its own logins and cookies separate — without signing out anywhere.");
        ui.caption("• Use Personal and Work accounts side by side in the same browser window.");
        ui.caption("• Right-click any tab and pick 'Reopen in Container' whenever you want a fresh session.");
        ui.caption("• Set sites like github.com to open automatically in your Work profile inside Settings.");
    });
}

fn render_step_privacy(ui: &mut Ui) {
    ui.card(|ui| {
        ui.spacing = 8.0;
        ui.strong("Clean, Fast & Private Out of the Box");
        ui.caption("• Built-in Ad & Tracker Blocker removes popups, banners, and hidden trackers automatically.");
        ui.caption("• Telemetry and background tracking pings stay turned off by default.");
        ui.caption("• Install familiar Firefox extensions from the Add-ons Store and pin your favorites to the sidebar.");
        ui.caption("• Tabs you haven't used in a while go to sleep quietly to keep your computer fast.");
    });
}

#[allow(clippy::too_many_arguments)]
fn render_layout_preview_card(
    ui: &mut Ui,
    appearance_mode: AppearanceMode,
    idx: usize,
    title: &str,
    subtitle: &str,
    draw_sidebar: bool,
    draw_topbar: bool,
    draw_top_tabs: bool,
    selected: bool,
    commands: &mut Vec<AppCommand>,
) {
    let w = ui.available_width();
    let rect = ui.allocate(vec2(w, 168.0));
    let resp = ui.interact(Id::new(("onboard-layout", idx)), rect, Sense::Click);
    if resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if resp.clicked {
        match idx {
            0 => commands.push(AppCommand::ApplyOnboardingLayout {
                sidebar_enabled: true,
                sidebar_locked: true,
                show_top_bar: false,
                show_top_tabs: false,
            }),
            1 => commands.push(AppCommand::ApplyOnboardingLayout {
                sidebar_enabled: false,
                sidebar_locked: false,
                show_top_bar: true,
                show_top_tabs: true,
            }),
            _ => commands.push(AppCommand::ApplyOnboardingLayout {
                sidebar_enabled: true,
                sidebar_locked: true,
                show_top_bar: true,
                show_top_tabs: false,
            }),
        }
    }

    let accent = ui.ctx.theme.accent;
    let border = if selected {
        if ui.surface.darkness() > 0.5 {
            Color::white(0.55)
        } else {
            Color::gray(0.45)
        }
    } else if resp.hovered {
        ui.surface.text_color().alpha(0.35)
    } else {
        ui.surface.text_color().alpha(0.14)
    };
    let bg_fill = if selected {
        accent.alpha(0.14)
    } else {
        ui.surface.fill_color()
    };

    let title_l = ui.layout_text(
        title,
        &TextStyle::new(13.0)
            .weight(Weight::Semibold)
            .truncate(w - 20.0),
    );
    let sub_l = ui.layout_text(subtitle, &TextStyle::new(10.5).truncate(w - 20.0));
    let text_col = ui.surface.text_color();
    let sec_col = ui.surface.secondary_color();

    let thumb_eff = resolved_mode(appearance_mode);
    let thumb_light = matches!(thumb_eff, AppearanceMode::Light | AppearanceMode::LightExp);
    let thumb_glass = thumb_eff.uses_blurred_wallpaper();
    let thumb_bg = if thumb_glass {
        if thumb_light {
            Color::rgb(0.84, 0.89, 0.96)
        } else {
            Color::rgb(0.10, 0.14, 0.28)
        }
    } else if thumb_light {
        Color::rgb(0.92, 0.94, 0.97)
    } else {
        Color::rgb(0.03, 0.035, 0.048)
    };
    let chrome_col = if thumb_light {
        Color::rgb(0.84, 0.87, 0.92)
    } else if thumb_glass {
        Color::white(0.24)
    } else {
        Color::white(0.18)
    };
    let vp_col = if thumb_light {
        Color::WHITE
    } else if thumb_glass {
        Color::white(0.15)
    } else {
        Color::white(0.10)
    };

    let mut p = ui.painter();
    p.fill(rect, Corner::Radius(16.0), bg_fill);
    p.stroke(
        rect,
        Corner::Radius(16.0),
        if selected { 1.5 } else { 1.0 },
        border,
    );

    let thumb = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(w - 20.0, 96.0));
    p.fill(thumb, Corner::Radius(10.0), thumb_bg);
    if thumb_light {
        p.stroke(thumb, Corner::Radius(10.0), 1.0, Color::gray(0.74));
    }

    let mut body_top = thumb.min.y + 6.0;
    if draw_topbar {
        let tb = Rect::from_min_size(
            vec2(thumb.min.x + 6.0, body_top),
            vec2(thumb.width() - 12.0, 14.0),
        );
        p.fill(tb, Corner::Radius(4.0), chrome_col);
        let url_pill = Rect::from_center_size(tb.center(), vec2(tb.width() * 0.48, 8.0));
        p.fill(url_pill, Corner::Capsule, accent.alpha(0.78));
        body_top = tb.max.y + 4.0;
    }
    if draw_top_tabs {
        let tt = Rect::from_min_size(
            vec2(thumb.min.x + 6.0, body_top),
            vec2(thumb.width() - 12.0, 11.0),
        );
        for k in 0..3 {
            let tp =
                Rect::from_min_size(vec2(tt.min.x + k as f32 * 42.0, tt.min.y), vec2(38.0, 10.0));
            p.fill(
                tp,
                Corner::Radius(3.0),
                if k == 0 {
                    accent.alpha(0.78)
                } else {
                    chrome_col
                },
            );
        }
        body_top = tt.max.y + 4.0;
    }
    let body_h = (thumb.max.y - 6.0 - body_top).max(16.0);
    let mut vp_left = thumb.min.x + 6.0;
    if draw_sidebar {
        let sb = Rect::from_min_size(vec2(vp_left, body_top), vec2(44.0, body_h));
        p.fill(sb, Corner::Radius(6.0), chrome_col);
        if !draw_topbar {
            let s_url = Rect::from_min_size(vec2(sb.min.x + 4.0, sb.min.y + 5.0), vec2(36.0, 7.0));
            p.fill(s_url, Corner::Capsule, accent.alpha(0.8));
        }
        vp_left = sb.max.x + 5.0;
    }
    let vp = Rect::from_min_size(
        vec2(vp_left, body_top),
        vec2((thumb.max.x - 6.0 - vp_left).max(20.0), body_h),
    );
    p.fill(vp, Corner::Radius(6.0), vp_col);

    if selected {
        let check = Rect::from_center_size(
            vec2(rect.max.x - 18.0, thumb.max.y + 18.0),
            Vec2::splat(16.0),
        );
        p.icon(check.center(), 14.0, Icon::Check, accent);
    }

    p.text(
        vec2(rect.min.x + 12.0, thumb.max.y + 10.0),
        &title_l,
        text_col,
    );
    p.text(vec2(rect.min.x + 12.0, thumb.max.y + 30.0), &sub_l, sec_col);
}

#[allow(clippy::too_many_arguments)]
fn render_style_preview_card(
    ui: &mut Ui,
    mode: AppearanceMode,
    title: &str,
    subtitle: &str,
    bg: Color,
    panel: Color,
    has_wall_blur: bool,
    is_glass: bool,
    selected: bool,
    commands: &mut Vec<AppCommand>,
) {
    let w = ui.available_width();
    let rect = ui.allocate(vec2(w, 168.0));
    let resp = ui.interact(Id::new(("onboard-card", title)), rect, Sense::Click);
    if resp.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if resp.clicked {
        commands.push(AppCommand::SetAppearanceMode(mode));
    }

    let accent = ui.ctx.theme.accent;
    let border = if selected {
        if ui.surface.darkness() > 0.5 {
            Color::white(0.55)
        } else {
            Color::gray(0.45)
        }
    } else if resp.hovered {
        ui.surface.text_color().alpha(0.40)
    } else {
        ui.surface.text_color().alpha(0.16)
    };
    let bg_fill = if selected {
        accent.alpha(0.14)
    } else {
        ui.surface.fill_color()
    };

    let title_l = ui.layout_text(
        title,
        &TextStyle::new(13.0)
            .weight(Weight::Semibold)
            .truncate(w - 20.0),
    );
    let sub_l = ui.layout_text(subtitle, &TextStyle::new(10.5).truncate(w - 20.0));
    let text_col = ui.surface.text_color();
    let sec_col = ui.surface.secondary_color();

    let mut p = ui.painter();
    p.fill(rect, Corner::Radius(16.0), bg_fill);
    p.stroke(
        rect,
        Corner::Radius(16.0),
        if selected { 1.5 } else { 1.0 },
        border,
    );

    // Mini browser preview thumbnail inside top portion of card
    let thumb = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(w - 20.0, 96.0));
    p.fill(thumb, Corner::Radius(10.0), bg);
    if is_glass || has_wall_blur {
        let glow1 = Rect::from_center_size(thumb.center() - vec2(26.0, 8.0), vec2(66.0, 56.0));
        let glow2 = Rect::from_center_size(thumb.center() + vec2(26.0, 10.0), vec2(60.0, 52.0));
        let g_alpha = if is_glass { 0.65 } else { 0.38 };
        p.fill(
            glow1,
            Corner::Capsule,
            Color::rgb(0.88, 0.25, 0.45).alpha(g_alpha),
        );
        p.fill(
            glow2,
            Corner::Capsule,
            Color::rgb(0.16, 0.62, 0.94).alpha(g_alpha),
        );
    }
    let mini_sb = Rect::from_min_size(
        thumb.min + vec2(6.0, 6.0),
        vec2(36.0, thumb.height() - 12.0),
    );
    let mini_vp = Rect::from_min_size(
        vec2(mini_sb.max.x + 5.0, thumb.min.y + 6.0),
        vec2(thumb.width() - 52.0, thumb.height() - 12.0),
    );
    let card_is_light = matches!(mode, AppearanceMode::Light | AppearanceMode::LightExp)
        || (matches!(mode, AppearanceMode::Default | AppearanceMode::DefaultExp)
            && !detect_system_dark_theme());
    let stroke_col = if is_glass {
        Color::white(0.55)
    } else if has_wall_blur {
        if card_is_light {
            Color::gray(0.62)
        } else {
            Color::white(0.28)
        }
    } else if card_is_light {
        Color::gray(0.68)
    } else {
        Color::white(0.16)
    };
    let line_col = if card_is_light {
        Color::rgb(0.20, 0.24, 0.30).alpha(0.35)
    } else {
        Color::white(0.28)
    };
    if card_is_light {
        p.stroke(thumb, Corner::Radius(10.0), 1.0, Color::gray(0.75));
    }
    let panel_alpha = if is_glass {
        0.72
    } else if has_wall_blur {
        0.78
    } else {
        0.98
    };
    p.fill(mini_sb, Corner::Radius(6.0), panel.alpha(panel_alpha));
    p.stroke(mini_sb, Corner::Radius(6.0), 1.0, stroke_col);
    p.fill(
        mini_vp,
        Corner::Radius(6.0),
        panel.alpha(if is_glass {
            0.72
        } else if has_wall_blur {
            0.84
        } else {
            0.98
        }),
    );
    p.stroke(mini_vp, Corner::Radius(6.0), 1.0, stroke_col);
    p.fill(
        Rect::from_min_size(mini_sb.min + vec2(5.0, 8.0), vec2(26.0, 6.0)),
        Corner::Capsule,
        accent.alpha(0.85),
    );
    p.fill(
        Rect::from_min_size(mini_sb.min + vec2(5.0, 20.0), vec2(24.0, 4.0)),
        Corner::Capsule,
        line_col,
    );
    p.fill(
        Rect::from_min_size(
            mini_vp.min + vec2(8.0, 10.0),
            vec2((mini_vp.width() * 0.55).max(16.0), 6.0),
        ),
        Corner::Capsule,
        line_col,
    );

    if selected {
        let check = Rect::from_center_size(
            vec2(rect.max.x - 18.0, thumb.max.y + 18.0),
            Vec2::splat(16.0),
        );
        p.icon(check.center(), 14.0, Icon::Check, accent);
    }

    p.text(
        vec2(rect.min.x + 12.0, thumb.max.y + 10.0),
        &title_l,
        text_col,
    );
    p.text(vec2(rect.min.x + 12.0, thumb.max.y + 30.0), &sub_l, sec_col);
}
