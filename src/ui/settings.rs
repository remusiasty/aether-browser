use crate::config::{
    AppearanceMode, BackdropKind, CookiePolicy, CustomSearchAlias, DownloadBehavior, FlagOverride,
    GlassPreset, GpuQualityMode, InternalPage, SidebarConfig, SidebarSection, StartupBehavior,
    UpdateChannel, feature_flag_catalog, search_engine_presets,
};
use crate::core::{AppCommand, AppState, SettingsAnchor};
use crate::platform::{pick_directory, pick_image_file, pick_open_file};
use crate::storage::models::PermissionDecision;
use crate::ui::appearance::{
    color_to_hex, extract_dominant_accent_from_image, parse_hex_color, resolved_mode,
};
use crate::ui::logos::aether_brand_logo;
use rust_glass::input::Key;
use rust_glass::material::Corner;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::set_scroll_offset;
use rust_glass::widgets::text_edit::TextEdit;

pub struct SettingsPageProps<'a> {
    pub rect: Rect,
    pub page: InternalPage,
    pub state: &'a AppState,
    pub adblock_rule_count: usize,
    pub glass_active: bool,
}

pub struct SettingsInputs<'a> {
    pub filter_query: &'a mut String,
    pub adblock_rule_input: &'a mut String,
    pub homepage_input: &'a mut String,
    pub gecko_pref_filter_input: &'a mut String,
    pub container_name_input: &'a mut String,
    pub container_rule_pattern_input: &'a mut String,
    pub new_profile_input: &'a mut String,
    pub alias_prefix_input: &'a mut String,
    pub alias_name_input: &'a mut String,
    pub alias_url_input: &'a mut String,
}

#[derive(Default)]
pub struct SettingsPageOutput {
    pub commands: Vec<AppCommand>,
}

const CAT_ALL: usize = 0;
const CAT_APPEARANCE: usize = 1;
const CAT_SIDEBAR: usize = 2;
const CAT_CONTAINERS: usize = 3;
const CAT_PRIVACY: usize = 4;
const CAT_SEARCH_DOWNLOADS: usize = 5;
const CAT_EXTENSIONS: usize = 6;
const CAT_FLAGS: usize = 7;
const CAT_ABOUT: usize = 8;

const CATEGORY_ITEMS: &[(Icon, &str)] = &[
    (Icon::Layers, "All Settings"),
    (Icon::Palette, "Appearance & Glass"),
    (Icon::Sidebar, "Sidebar & Tab Sleep"),
    (Icon::User, "Profiles & Containers"),
    (Icon::Shield, "Adblock & Clear Data"),
    (Icon::Download, "Search, Omnisearch & Reset"),
    (Icon::Grid, "Mozilla Extensions"),
    (Icon::Sliders, "Flags & about:config"),
    (Icon::Info, "About & Updates"),
];

fn category_meta(idx: usize) -> (&'static str, &'static str, Icon, Color) {
    match idx {
        CAT_APPEARANCE => (
            "Appearance, Wallpapers & Liquid Glass",
            "OS theme match, accent color, wallpaper image & Liquid Glass presets",
            Icon::Palette,
            Color::rgb(0.28, 0.58, 0.98),
        ),
        CAT_SIDEBAR => (
            "Sidebar, Top Toolbar & Tab Sleep",
            "Independent overlay sidebar, optional floating toolbar & automatic tab memory sleep",
            Icon::Sidebar,
            Color::rgb(0.44, 0.40, 0.94),
        ),
        CAT_CONTAINERS => (
            "Profiles, Containers & Auto-Routing",
            "Isolated userContextId spaces for cookies/logins and automatic URL container rules",
            Icon::User,
            Color::rgb(0.22, 0.66, 0.88),
        ),
        CAT_PRIVACY => (
            "Adblock, Telemetry & Clear Browsing Data",
            "EasyList/EasyPrivacy filtering, zero telemetry, cookies & selective data erasure",
            Icon::Shield,
            Color::rgb(0.88, 0.24, 0.36),
        ),
        CAT_SEARCH_DOWNLOADS => (
            "Search, Omnisearch, Downloads & Reset",
            "Search engine presets, Omnisearch shortcuts, downloads folder & first-launch reset",
            Icon::Download,
            Color::rgb(0.18, 0.68, 0.48),
        ),
        CAT_EXTENSIONS => (
            "Mozilla Gecko WebExtensions",
            "aether://extensions • AMO Store, sidebar pinning, unpacked folders & .xpi installs",
            Icon::Grid,
            Color::rgb(0.92, 0.52, 0.18),
        ),
        CAT_FLAGS => (
            "Feature Flags & Live about:config",
            "aether://flags • Aether toggles and live Mozilla Gecko Services.prefs runtime flags",
            Icon::Sliders,
            Color::rgb(0.56, 0.38, 0.92),
        ),
        CAT_ABOUT => (
            "About Aether & Updates",
            "Version details, GitHub Releases, main branch monitor & Changelog",
            Icon::Info,
            Color::rgb(0.24, 0.56, 0.96),
        ),
        _ => (
            "Aether Control Center",
            "aether://settings • Configure Appearance, Containers, Extensions & Gecko Preferences",
            Icon::Gear,
            Color::rgb(0.28, 0.58, 0.98),
        ),
    }
}

/// Renders Aether Settings, Feature Flags (`about:config`), and Extensions Control Center.
pub fn render_internal_settings_page(
    ctx: &mut Context,
    props: SettingsPageProps<'_>,
    inputs: SettingsInputs<'_>,
) -> SettingsPageOutput {
    let mut output = SettingsPageOutput::default();
    if props.rect.width() < 240.0 || props.rect.height() < 160.0 {
        return output;
    }

    let page_code: u8 = match props.page {
        InternalPage::Settings | InternalPage::Home => 0,
        InternalPage::Flags => 1,
        InternalPage::Extensions => 2,
    };
    let cat_mem = Id::new("aether-settings-category");
    let prev_page_mem = Id::new("aether-settings-prev-page");
    let prev_code: u8 = ctx.get(prev_page_mem);
    let mut cat_idx: usize = ctx.get(cat_mem);
    if page_code != prev_code {
        cat_idx = match props.page {
            InternalPage::Flags => CAT_FLAGS,
            InternalPage::Extensions => CAT_EXTENSIONS,
            InternalPage::Settings | InternalPage::Home => {
                if cat_idx == CAT_EXTENSIONS || cat_idx == CAT_FLAGS {
                    CAT_ALL
                } else {
                    cat_idx
                }
            }
        };
        ctx.set(prev_page_mem, page_code);
    }

    let anchor_seq_mem = Id::new("aether-settings-last-anchor-seq");
    let pending_anchor_mem = Id::new("aether-settings-pending-anchor");
    let last_anchor_seq: u64 = ctx.get(anchor_seq_mem);
    let mut pending_anchor: Option<SettingsAnchor> = ctx.get(pending_anchor_mem);
    if props.state.settings_anchor_seq != last_anchor_seq {
        ctx.set(anchor_seq_mem, props.state.settings_anchor_seq);
        if let Some(anc) = props.state.settings_anchor {
            cat_idx = match anc {
                SettingsAnchor::Appearance => CAT_APPEARANCE,
                SettingsAnchor::Adblock
                | SettingsAnchor::ClearData
                | SettingsAnchor::SiteSettings => CAT_PRIVACY,
                SettingsAnchor::Extensions => CAT_EXTENSIONS,
                SettingsAnchor::About => CAT_ABOUT,
            };
            pending_anchor = Some(anc);
            ctx.set(pending_anchor_mem, pending_anchor);
            ctx.set(cat_mem, cat_idx);
        }
    }

    // Auto-query live Gecko preferences when opening Flags if empty.
    let gecko_init_mem = Id::new("aether-gecko-prefs-requested");
    if cat_idx == CAT_FLAGS && !ctx.get::<bool>(gecko_init_mem) {
        ctx.set(gecko_init_mem, true);
        if props.state.gecko_prefs.is_empty() {
            output.commands.push(AppCommand::QueryGeckoPrefs {
                filter: inputs.gecko_pref_filter_input.trim().to_owned(),
            });
        }
    }

    let outer_corner = Corner::Radius(20.0);
    let rail_w = (props.rect.width() * 0.25).clamp(215.0, 254.0);
    let inner = props.rect.shrink(12.0);
    let rail_rect = Rect::from_min_size(inner.min, vec2(rail_w, inner.height()));
    let detail_rect = Rect {
        min: vec2(rail_rect.max.x + 12.0, inner.min.y),
        max: inner.max,
    };

    region(ctx, "aether-settings-backdrop-layer", props.rect, |ui| {
        if !props.glass_active {
            let bg = match resolved_mode(props.state.config.appearance_mode) {
                AppearanceMode::Light | AppearanceMode::LightExp => {
                    Color::rgba(0.92, 0.94, 0.96, 1.0)
                }
                _ => Color::rgba(0.055, 0.060, 0.075, 1.0),
            };
            let border = if ui.ctx.theme.dark {
                Color::white(0.12)
            } else {
                Color::gray(0.76)
            };
            let mut p = ui.painter();
            p.fill(props.rect, outer_corner, bg);
            p.stroke(props.rect, outer_corner, 1.0, border);
        } else {
            ui.painter()
                .stroke(props.rect, outer_corner, 1.0, Color::white(0.16));
        }

        // Left Category Rail.
        ui.in_rect("aether-settings-rail-box", rail_rect, |ui| {
            let m = ui.ctx.theme.regular;
            if props.glass_active {
                let surface = ui.glass(
                    Id::new("aether-settings-rail-glass"),
                    rail_rect,
                    Corner::Radius(20.0),
                    m,
                    false,
                );
                ui.surface = surface;
            } else {
                let fill = if ui.surface.darkness() > 0.5 {
                    Color::gray(0.12).alpha(0.96)
                } else {
                    Color::white(0.93)
                };
                let border = ui.surface.text_color().alpha(0.12);
                let mut p = ui.painter();
                p.fill(rail_rect, Corner::Radius(20.0), fill);
                p.stroke(rail_rect, Corner::Radius(20.0), 1.0, border);
            }

            ui.padded(vec2(12.0, 14.0), |ui| {
                ui.spacing = 10.0;
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    let badge = ui.allocate(Vec2::splat(30.0));
                    let logo_img = aether_brand_logo(ui.ctx);
                    {
                        let mut p = ui.painter();
                        p.image(
                            badge,
                            Corner::Radius(8.0),
                            logo_img,
                            rust_glass::geometry::rect(0.0, 0.0, 1.0, 1.0),
                            Color::WHITE,
                        );
                    }
                    ui.strong("Settings");
                });

                ui.add(
                    TextEdit::new(inputs.filter_query)
                        .search()
                        .hint("Search settings…")
                        .width(ui.available_width()),
                );

                ui.separator();

                ScrollArea::new()
                    .id("aether-settings-rail-scroll")
                    .fade(4.0, 6.0)
                    .show(ui, |ui| {
                        if nav_list(ui, &mut cat_idx, CATEGORY_ITEMS) {
                            match cat_idx {
                                CAT_FLAGS => {
                                    output
                                        .commands
                                        .push(AppCommand::OpenSettingsPage { flags: true });
                                }
                                CAT_EXTENSIONS => {
                                    output.commands.push(AppCommand::OpenExtensionsPage);
                                }
                                _ if props.page != InternalPage::Settings => {
                                    output
                                        .commands
                                        .push(AppCommand::OpenSettingsPage { flags: false });
                                }
                                _ => {}
                            }
                        }
                    });
            });
        });

        ui.ctx.set(cat_mem, cat_idx);

        // Fixed-height top category banner prevents ANY vertical jump during fast category switching.
        let header_h = 74.0;
        let header_rect = Rect::from_min_size(detail_rect.min, vec2(detail_rect.width(), header_h));
        let scroll_rect = Rect {
            min: vec2(detail_rect.min.x, header_rect.max.y + 10.0),
            max: detail_rect.max,
        };

        let active_cat = if !inputs.filter_query.trim().is_empty() {
            CAT_ALL
        } else {
            cat_idx
        };
        let (title, subtitle, icon, badge_color) = category_meta(active_cat);

        ui.in_rect("aether-settings-header-fixed", header_rect, |ui| {
            let corner = Corner::Radius(16.0);
            if props.glass_active {
                let surface = ui.glass(
                    Id::new("aether-settings-hdr-glass"),
                    header_rect,
                    corner,
                    ui.ctx.theme.regular,
                    false,
                );
                ui.surface = surface;
            } else {
                let fill = if ui.surface.darkness() > 0.5 {
                    Color::gray(0.13).alpha(0.95)
                } else {
                    Color::white(0.94)
                };
                let border = ui.surface.text_color().alpha(0.12);
                let mut p = ui.painter();
                p.fill(header_rect, corner, fill);
                p.stroke(header_rect, corner, 1.0, border);
            }

            let inner_hdr = header_rect.shrink(14.0);
            let badge_rect = Rect::from_min_size(
                vec2(inner_hdr.min.x, inner_hdr.center().y - 19.0),
                Vec2::splat(38.0),
            );
            let btn_reserved = if matches!(active_cat, CAT_FLAGS | CAT_EXTENSIONS | CAT_CONTAINERS)
            {
                122.0
            } else {
                10.0
            };
            let text_max_w = (inner_hdr.width() - 52.0 - btn_reserved).max(80.0);

            {
                let title_l = ui.layout_text(
                    title,
                    &TextStyle::new(16.5)
                        .weight(Weight::Semibold)
                        .truncate(text_max_w),
                );
                let sub_l = ui.layout_text(subtitle, &TextStyle::new(11.5).truncate(text_max_w));
                let text_x = badge_rect.max.x + 12.0;
                let text_col = ui.surface.text_color();
                let sec_col = ui.surface.secondary_color();
                let mut p = ui.painter();
                p.fill(badge_rect, Corner::Radius(11.0), badge_color.alpha(0.20));
                p.stroke(badge_rect, Corner::Radius(11.0), 1.0, Color::white(0.24));
                p.icon(badge_rect.center(), 19.0, icon, badge_color);
                p.text(vec2(text_x, inner_hdr.min.y + 4.0), &title_l, text_col);
                p.text(vec2(text_x, inner_hdr.min.y + 27.0), &sub_l, sec_col);
            }

            let action_rect = Rect {
                min: vec2(inner_hdr.max.x - 118.0, inner_hdr.center().y - 15.0),
                max: vec2(inner_hdr.max.x, inner_hdr.center().y + 15.0),
            };
            ui.in_rect("aether-settings-hdr-actions", action_rect, |ui| {
                ui.horizontal(|ui| {
                    ui.spacer();
                    if active_cat == CAT_FLAGS {
                        if ui
                            .add(Button::new("Reset Flags").small().static_press())
                            .clicked
                        {
                            output.commands.push(AppCommand::ResetFeatureFlags);
                        }
                    } else if active_cat == CAT_EXTENSIONS
                        && ui
                            .add(
                                Button::new("Refresh")
                                    .icon(Icon::RotateCw)
                                    .small()
                                    .static_press(),
                            )
                            .clicked
                    {
                        output.commands.push(AppCommand::RefreshExtensions);
                    }
                });
            });
        });

        ui.in_rect("aether-settings-detail-box", scroll_rect, |ui| {
            ScrollArea::new()
                .id("aether-settings-detail-scroll")
                .content_width(scroll_rect.width().min(860.0))
                .fade(6.0, 12.0)
                .show(ui, |ui| {
                    ui.spacing = 14.0;
                    let scroll_origin_y = ui.cursor.y;
                    let q = inputs.filter_query.trim().to_ascii_lowercase();
                    let searching = !q.is_empty();
                    let mut target_scroll_y: Option<f32> = None;

                    if (active_cat == CAT_APPEARANCE || active_cat == CAT_ALL)
                        && (!searching
                            || "appearance theme glass liquid blur transparency reflection backdrop dark light wallpaper gradient spectrum accent grain low-end gpu quality battery saver credits masterkpg rust-glass"
                                .contains(&q)
                            || q.contains("glass")
                            || q.contains("blur")
                            || q.contains("wall")
                            || q.contains("grad")
                            || q.contains("accent")
                            || q.contains("dark")
                            || q.contains("light")
                            || q.contains("gpu")
                            || q.contains("credit"))
                    {
                        if pending_anchor == Some(SettingsAnchor::Appearance) {
                            target_scroll_y = Some((ui.cursor.y - scroll_origin_y).max(0.0));
                        }
                        render_appearance_section(ui, &props, &mut output);
                    }

                    if (active_cat == CAT_SIDEBAR || active_cat == CAT_ALL)
                        && (!searching
                            || "sidebar compact vertical tabs width hover dock topbar toolbar sleep suspend memory"
                                .contains(&q)
                            || q.contains("sidebar")
                            || q.contains("sleep")
                            || q.contains("toolbar"))
                    {
                        render_sidebar_section(ui, &props, &mut output);
                    }

                    if (active_cat == CAT_CONTAINERS || active_cat == CAT_ALL)
                        && (!searching
                            || "container profile cookie workspace routing github work domain rule"
                                .contains(&q)
                            || q.contains("container")
                            || q.contains("profile")
                            || q.contains("rule"))
                    {
                        render_containers_profiles_section(
                            ui,
                            &props,
                            inputs.container_name_input,
                            inputs.container_rule_pattern_input,
                            inputs.new_profile_input,
                            &mut output,
                        );
                    }

                    if (active_cat == CAT_PRIVACY || active_cat == CAT_ALL)
                        && (!searching
                            || "adblock privacy security telemetry cookie https track private history cache password index clear filter permissions camera mic location"
                                .contains(&q)
                            || q.contains("ad")
                            || q.contains("privacy")
                            || q.contains("clear")
                            || q.contains("cookie")
                            || q.contains("site")
                            || q.contains("perm"))
                    {
                        let anchor_y = render_privacy_section(
                            ui,
                            &props,
                            inputs.adblock_rule_input,
                            scroll_origin_y,
                            pending_anchor,
                            &mut output,
                        );
                        if let Some(y) = anchor_y {
                            target_scroll_y = Some(y);
                        }
                    }

                    if (active_cat == CAT_SEARCH_DOWNLOADS || active_cat == CAT_ALL)
                        && (!searching
                            || "search engine homepage startup session restore downloads folder alias autocomplete reset launch bing"
                                .contains(&q)
                            || q.contains("search")
                            || q.contains("alias")
                            || q.contains("home")
                            || q.contains("download")
                            || q.contains("reset")
                            || q.contains("bing"))
                    {
                        render_search_downloads_section(
                            ui,
                            &props,
                            inputs.homepage_input,
                            inputs.alias_prefix_input,
                            inputs.alias_name_input,
                            inputs.alias_url_input,
                            &mut output,
                        );
                    }

                    if active_cat == CAT_EXTENSIONS
                        || (searching
                            && ("mozilla gecko extension xpi addon unpacked amo pin"
                                .contains(&q)
                                || props.state.extensions.iter().any(|e| {
                                    e.name.to_ascii_lowercase().contains(&q)
                                        || e.id.to_ascii_lowercase().contains(&q)
                                })))
                    {
                        if pending_anchor == Some(SettingsAnchor::Extensions) {
                            target_scroll_y = Some((ui.cursor.y - scroll_origin_y).max(0.0));
                        }
                        render_extensions_section(ui, &props, &mut output);
                    }

                    if active_cat == CAT_FLAGS || searching {
                        render_flags_section(
                            ui,
                            props.state,
                            &q,
                            inputs.gecko_pref_filter_input,
                            props.glass_active,
                            &mut output,
                        );
                    }

                    if (active_cat == CAT_ABOUT || active_cat == CAT_ALL)
                        && (!searching
                            || "about version 0.1.1-fix 0.1.1 0.1.0 remusiasty github masterkpg rust-glass update release branch channel dev beta stable main changelog"
                                .contains(&q)
                            || q.contains("about")
                            || q.contains("ver")
                            || q.contains("upd")
                            || q.contains("git")
                            || q.contains("change")
                            || q.contains("remus"))
                    {
                        if pending_anchor == Some(SettingsAnchor::About) {
                            target_scroll_y = Some((ui.cursor.y - scroll_origin_y).max(0.0));
                        }
                        render_about_section(ui, &props, &mut output);
                    }

                    if let Some(y) = target_scroll_y {
                        set_scroll_offset(ui, "aether-settings-detail-scroll", vec2(0.0, y));
                        ui.ctx.set(pending_anchor_mem, None::<SettingsAnchor>);
                    }

                    ui.space(12.0);
                });
        });
    });

    output
}

fn render_appearance_section(
    ui: &mut Ui,
    props: &SettingsPageProps<'_>,
    output: &mut SettingsPageOutput,
) {
    let state = props.state;
    let glass = state.config.glass.clone();

    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 10.0;
        ui.horizontal(|ui| {
            ui.strong("Appearance & Optical Materials");
            ui.spacer();
            ui.caption(&format!(
                "Matches OS theme by default • {}",
                state.capabilities.blur_mechanism
            ));
        });

        ui.grid(4, 8.0, |ui, col| {
            let (lbl, mode) = match col {
                0 => ("System", AppearanceMode::DefaultExp),
                1 => ("Dark", AppearanceMode::DarkExp),
                2 => ("Light", AppearanceMode::LightExp),
                _ => ("Liquid Glass", AppearanceMode::Glass),
            };
            let mut btn = Button::new(lbl).width(ui.available_width()).static_press();
            if state.config.appearance_mode == mode {
                btn = btn.prominent();
            }
            if ui.add(btn).clicked {
                output.commands.push(AppCommand::SetAppearanceMode(mode));
            }
        });

        ui.space(2.0);
        ui.horizontal(|ui| {
            ui.spacing = 8.0;
            ui.strong("Classic Solid");
            ui.caption("Opaque panels without wallpaper blur");
            ui.spacer();
            for (lbl, solid_mode) in [
                ("Dark Solid", AppearanceMode::Dark),
                ("Light Solid", AppearanceMode::Light),
            ] {
                let mut btn = Button::new(lbl).small().static_press();
                if state.config.appearance_mode == solid_mode {
                    btn = btn.prominent();
                }
                if ui.add(btn).clicked {
                    output
                        .commands
                        .push(AppCommand::SetAppearanceMode(solid_mode));
                }
            }
        });

        let mut g = glass.clone();
        let mut glass_changed = false;

        ui.separator();
        ui.strong("Glass Backdrop Wallpaper");
        ui.caption("Use your desktop wallpaper behind Liquid Glass or choose a custom image (automatically matches Accent).");

        ui.horizontal(|ui| {
            ui.spacing = 8.0;
            let use_sys = g.backdrop_kind != BackdropKind::CustomImage;
            if ui
                .add(
                    Button::new("System Wallpaper")
                        .icon(Icon::Window)
                        .small()
                        .selected(use_sys)
                        .static_press(),
                )
                .clicked
            {
                g.backdrop_kind = BackdropKind::SystemWallpaper;
                glass_changed = true;
            }
            if ui
                .add(
                    Button::new(if g.backdrop_kind == BackdropKind::CustomImage {
                        "Custom Image (Active)…"
                    } else {
                        "Choose Custom Image…"
                    })
                    .icon(Icon::Photo)
                    .small()
                    .selected(g.backdrop_kind == BackdropKind::CustomImage)
                    .static_press(),
                )
                .clicked
                && let Some(path) = pick_image_file(None)
            {
                g.custom_wallpaper_path = Some(path.to_string_lossy().into_owned());
                g.backdrop_kind = BackdropKind::CustomImage;
                if let Some(accent) = extract_dominant_accent_from_image(&path) {
                    g.accent_hex = Some(accent);
                }
                glass_changed = true;
            }
            ui.spacer();
            if let Some(path) = &g.custom_wallpaper_path
                && g.backdrop_kind == BackdropKind::CustomImage
            {
                let file_only = std::path::Path::new(path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Custom image");
                ui.caption(file_only);
            }
        });

        // Browser Accent Color (fixed single-row non-wrapping layout so Reset Auto never jumps or wraps).
        ui.separator();
        let acc_row_r = ui.allocate(vec2(ui.available_width(), 34.0));
        ui.row_in_rect("aether-accent-header-row", acc_row_r, |ui| {
            ui.spacing = 8.0;
            let mut acc_col = g
                .accent_hex
                .as_deref()
                .and_then(parse_hex_color)
                .unwrap_or(ui.ctx.theme.accent);
            ui.strong("Browser Accent Color");
            ui.caption(g.accent_hex.as_deref().unwrap_or("Theme Auto"));
            ui.spacer();
            if ui.add(ColorPicker::new(&mut acc_col)).changed() {
                g.accent_hex = Some(color_to_hex(acc_col));
                glass_changed = true;
            }
            ui.add_enabled(g.accent_hex.is_some(), |ui| {
                if ui
                    .add(Button::new("Reset Auto").small().static_press())
                    .clicked
                {
                    g.accent_hex = None;
                    glass_changed = true;
                }
            });
        });
        let spec_rect = ui.allocate_response_min(
            vec2(ui.available_width(), 18.0),
            vec2(140.0, 18.0),
            rust_glass::context::Sense::Drag,
        );
        {
            let bins = 36usize;
            let bw = spec_rect.rect.width() / bins as f32;
            let mut p = ui.painter();
            for b in 0..bins {
                let hue = b as f32 / bins as f32;
                let col = Color::from_hsv(hue, 0.84, 0.96);
                p.fill(
                    Rect::from_min_size(
                        vec2(spec_rect.rect.min.x + b as f32 * bw, spec_rect.rect.min.y),
                        vec2(bw + 0.5, spec_rect.rect.height()),
                    ),
                    Corner::Radius(2.0),
                    col,
                );
            }
            p.stroke(spec_rect.rect, Corner::Radius(6.0), 1.0, Color::white(0.24));
        }
        if (spec_rect.clicked || spec_rect.held)
            && let Some(ptr) = spec_rect.pointer
        {
            let hue = ((ptr.x - spec_rect.rect.min.x) / spec_rect.rect.width()).clamp(0.0, 1.0);
            let picked = Color::from_hsv(hue, 0.82, 0.95);
            g.accent_hex = Some(color_to_hex(picked));
            glass_changed = true;
        }

        // Glass Presets + collapsible Advanced manual sliders + Reset Defaults.
        ui.separator();
        let adv_mem = Id::new("aether-glass-advanced-open");
        let mut adv_open: bool = ui.ctx.get(adv_mem);
        ui.horizontal(|ui| {
            ui.strong("Liquid Glass Style Presets");
            ui.spacer();
            if ui
                .add(
                    Button::new(if adv_open {
                        "Hide Advanced"
                    } else {
                        "Advanced"
                    })
                    .icon(Icon::Sliders)
                    .small()
                    .selected(adv_open)
                    .static_press(),
                )
                .clicked
            {
                adv_open = !adv_open;
                ui.ctx.set(adv_mem, adv_open);
            }
            if ui
                .add(
                    Button::new("Reset Defaults")
                        .icon(Icon::RotateCcw)
                        .small()
                        .static_press(),
                )
                .clicked
            {
                GlassPreset::AppleLiquid.apply_to(&mut g);
                g.reduced_transparency = false;
                g.animations_enabled = true;
                glass_changed = true;
            }
        });

        ui.horizontal(|ui| {
            ui.spacing = 6.0;
            for preset in GlassPreset::ALL {
                let active = preset.matches(&g);
                if ui
                    .add(
                        Button::new(preset.label())
                            .small()
                            .selected(active)
                            .static_press(),
                    )
                    .clicked
                {
                    preset.apply_to(&mut g);
                    glass_changed = true;
                }
            }
        });

        if adv_open {
            ui.space(4.0);
            glass_changed |= droplet_slider(
                ui,
                "Frosted Glass (% Frosted vs Crystal Liquid Edges)",
                &format!("{}%", (g.blur_strength * 100.0).round() as i32),
                &mut g.blur_strength,
                0.0..=1.0,
            );
            let mut opacity_val = g.opacity_percent();
            if droplet_slider(
                ui,
                "Glass Opacity (%)",
                &format!("{}%", (opacity_val * 100.0).round() as i32),
                &mut opacity_val,
                0.0..=1.0,
            ) {
                g.set_opacity_percent(opacity_val);
                glass_changed = true;
            }
            glass_changed |= droplet_slider(
                ui,
                "Glass Tint (%)",
                &format!("{}%", (g.intensity * 100.0).round() as i32),
                &mut g.intensity,
                0.0..=1.0,
            );
            glass_changed |= droplet_slider(
                ui,
                "Edge Refraction & Specular Rim (%)",
                &format!("{}%", (g.reflection_intensity * 100.0).round() as i32),
                &mut g.reflection_intensity,
                0.0..=1.0,
            );
        }

        SettingsRow::new("Low-End / Battery Saver Mode (Disable heavy GPU glass shaders)")
            .icon(Icon::Flash, Color::rgb(0.92, 0.52, 0.18))
            .show(ui, |ui| {
                glass_changed |= ui.add(Toggle::new(&mut g.low_end_mode)).changed();
            });
        SettingsRow::new("GPU Optical Shader Quality Tier")
            .icon(Icon::Sliders, Color::rgb(0.28, 0.56, 0.96))
            .show(ui, |ui| {
                let mut q_idx = GpuQualityMode::ALL
                    .iter()
                    .position(|q| *q == g.effective_gpu_quality())
                    .unwrap_or(0);
                let labels = [
                    GpuQualityMode::Auto.label(),
                    GpuQualityMode::Full.label(),
                    GpuQualityMode::Reduced.label(),
                    GpuQualityMode::Low.label(),
                ];
                if ui
                    .add(Segmented::new(&mut q_idx, &labels).width(340.0))
                    .changed()
                {
                    let chosen = GpuQualityMode::ALL[q_idx];
                    g.gpu_quality = chosen;
                    g.low_end_mode = chosen == GpuQualityMode::Low;
                    glass_changed = true;
                }
            });
        SettingsRow::new("Reduced transparency (accessibility)")
            .icon(Icon::Eye, Color::rgb(0.32, 0.54, 0.94))
            .show(ui, |ui| {
                glass_changed |= ui.add(Toggle::new(&mut g.reduced_transparency)).changed();
            });

        if glass_changed {
            output.commands.push(AppCommand::UpdateGlassSettings(g));
        }
    });
}

fn render_sidebar_section(
    ui: &mut Ui,
    props: &SettingsPageProps<'_>,
    output: &mut SettingsPageOutput,
) {
    let state = props.state;
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.strong("Sidebar Layout, Top Bar & Tab Sleep");
        ui.caption("Locking the Sidebar open compacts websites cleanly beside it. Compact Hover floats over full-width sites and resets to Tabs each time you close it.");

        SettingsRow::new("Enable Vertical Sidebar")
            .icon(Icon::Sidebar, Color::rgb(0.26, 0.56, 0.96))
            .show(ui, |ui| {
                let mut en = state.sidebar.sidebar_enabled;
                if ui.add(Toggle::new(&mut en)).changed() {
                    output.commands.push(AppCommand::SetSidebarEnabled(en));
                }
            });

        SettingsRow::new("Lock Sidebar Open (Compacts Websites vs Hover Overlay)")
            .icon(Icon::Sidebar, Color::rgb(0.26, 0.56, 0.96))
            .show(ui, |ui| {
                let mut docked = state.sidebar.visible;
                if ui.add(Toggle::new(&mut docked)).changed() {
                    output.commands.push(AppCommand::ToggleSidebar);
                }
            });

        SettingsRow::new("Show Top Navigation & Centered Address Bar (Independent)")
            .icon(Icon::Window, Color::rgb(0.46, 0.40, 0.92))
            .show(ui, |ui| {
                let mut show_top = state.sidebar.show_top_bar;
                if ui.add(Toggle::new(&mut show_top)).changed() {
                    output.commands.push(AppCommand::SetShowTopBar(show_top));
                }
            });

        SettingsRow::new("Show Horizontal Tabs Under Top Address Bar")
            .icon(Icon::Tabs, Color::rgb(0.32, 0.56, 0.96))
            .show(ui, |ui| {
                let mut show_tabs = state.sidebar.show_top_tabs;
                if ui.add(Toggle::new(&mut show_tabs)).changed() {
                    output.commands.push(AppCommand::SetShowTopTabs(show_tabs));
                }
            });

        SettingsRow::new("Compact vertical tab rows")
            .icon(Icon::Tabs, Color::rgb(0.18, 0.66, 0.62))
            .show(ui, |ui| {
                let mut compact_rows = state.sidebar.compact_tabs;
                if ui.add(Toggle::new(&mut compact_rows)).changed() {
                    output
                        .commands
                        .push(AppCommand::SetSidebarCompactTabs(compact_rows));
                }
            });

        SettingsRow::new("Default sidebar section")
            .icon(Icon::Layers, Color::rgb(0.86, 0.52, 0.22))
            .show(ui, |ui| {
                let mut sec_idx = match state.config.sidebar.default_section.normalized() {
                    SidebarSection::Tabs | SidebarSection::Unknown => 0,
                    SidebarSection::Bookmarks => 1,
                    SidebarSection::History => 2,
                    SidebarSection::Downloads => 3,
                    SidebarSection::WebPanels => 4,
                };
                if ui
                    .add(
                        Segmented::new(
                            &mut sec_idx,
                            &["Tabs", "Bookmarks", "History", "Downloads", "Panels"],
                        )
                        .width(420.0),
                    )
                    .changed()
                {
                    let sec = match sec_idx {
                        1 => SidebarSection::Bookmarks,
                        2 => SidebarSection::History,
                        3 => SidebarSection::Downloads,
                        4 => SidebarSection::WebPanels,
                        _ => SidebarSection::Tabs,
                    };
                    output.commands.push(AppCommand::SelectSidebarSection(sec));
                }
            });

        let mut width = state.sidebar.width;
        if droplet_slider(
            ui,
            "Sidebar width",
            &format!("{}px", width.round() as i32),
            &mut width,
            SidebarConfig::MIN_WIDTH..=SidebarConfig::MAX_WIDTH,
        ) {
            output.commands.push(AppCommand::SetSidebarWidth(width));
        }

        ui.separator();
        let mut sleep_mins = state.config.browser.tab_sleep_minutes as f32;
        let sleep_label = if sleep_mins < 1.0 {
            "Disabled".to_owned()
        } else {
            format!("{} min", sleep_mins.round() as u32)
        };
        if droplet_slider(
            ui,
            "Put inactive unpinned tabs to Sleep automatically",
            &sleep_label,
            &mut sleep_mins,
            0.0..=120.0,
        ) {
            let mut next = state.config.browser.clone();
            next.tab_sleep_minutes = sleep_mins.round() as u32;
            output
                .commands
                .push(AppCommand::UpdateBrowserSettings(next));
        }
        ui.horizontal(|ui| {
            ui.caption(
                "Sleeping tabs destroy idle Gecko processes & RAM until you click them again.",
            );
            ui.spacer();
            if ui
                .add(
                    Button::new("Sleep Inactive Tabs Now")
                        .icon(Icon::Moon)
                        .small()
                        .static_press(),
                )
                .clicked
            {
                output.commands.push(AppCommand::SleepInactiveTabsNow);
            }
        });
    });
}

fn render_containers_profiles_section(
    ui: &mut Ui,
    props: &SettingsPageProps<'_>,
    container_name_input: &mut String,
    container_rule_pattern_input: &mut String,
    new_profile_input: &mut String,
    output: &mut SettingsPageOutput,
) {
    let state = props.state;
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 10.0;
        ui.strong("Browser Profiles & Gecko Containers (userContextId)");
        ui.caption("Each Container isolates cookies, storage, IndexedDB, and passwords. Assign URLs to switch automatically.");

        // Profiles list + quick switch/create.
        ui.horizontal(|ui| {
            ui.spacing = 6.0;
            for prof in &state.config.profiles {
                let active = state.profile.name == prof.id;
                if ui
                    .add(
                        Button::new(&prof.name)
                            .icon(Icon::User)
                            .small()
                            .selected(active)
                            .static_press(),
                    )
                    .clicked
                {
                    output.commands.push(AppCommand::SwitchProfile {
                        profile_id: prof.id.clone(),
                    });
                }
            }
            ui.spacer();
        });

        ui.horizontal(|ui| {
            let focus_mem = Id::new("aether-new-profile-focused");
            let was_focused = ui.ctx.get::<bool>(focus_mem);
            let w = (ui.available_width() - 150.0).max(160.0);
            let r = ui.add(
                TextEdit::new(new_profile_input)
                    .hint("New profile name (e.g. Research)")
                    .width(w),
            );
            let enter = (r.focused || was_focused) && ui.ctx.input.take_key(Key::Enter);
            ui.ctx.set(focus_mem, r.focused);
            if (enter
                || ui
                    .add(Button::new("+ Create Profile").small().static_press())
                    .clicked)
                && !new_profile_input.trim().is_empty()
            {
                output.commands.push(AppCommand::AddProfile {
                    name: new_profile_input.trim().to_owned(),
                });
                new_profile_input.clear();
            }
        });

        ui.separator();
        ui.strong("Isolated Containers");
        for c in &state.config.containers {
            let dot = parse_hex_color(&c.color_hex).unwrap_or(ui.ctx.theme.accent);
            ui.horizontal(|ui| {
                let d_rect = ui.allocate(Vec2::splat(16.0));
                ui.painter().fill(d_rect.shrink(3.0), Corner::Capsule, dot);
                ui.strong(&c.name);
                ui.caption(&format!(
                    "userContextId={} • Profile: {}",
                    c.id, c.assigned_profile
                ));
                ui.spacer();
                if ui
                    .add(Button::new("Open Tab Here").small().static_press())
                    .clicked
                {
                    output.commands.push(AppCommand::NewTab {
                        url: None,
                        private_mode: false,
                    });
                    if let Some(tab) = state.active_tab() {
                        output.commands.push(AppCommand::SetTabContainer {
                            tab_id: tab.id.clone(),
                            container_id: c.id,
                        });
                    }
                }
                if c.id >= 5
                    && ui
                        .add(Button::icon_only(Icon::Trash).small().static_press())
                        .clicked
                {
                    output
                        .commands
                        .push(AppCommand::RemoveContainer { id: c.id });
                }
            });
        }

        // Create container row.
        let prof_idx_mem = Id::new("aether-new-container-prof-idx");
        let col_idx_mem = Id::new("aether-new-container-col-idx");
        let mut prof_idx: usize = ui.ctx.get(prof_idx_mem);
        let mut col_idx: usize = ui.ctx.get(col_idx_mem);
        let palette = ["#3B82F6", "#8B5CF6", "#EC4899", "#F59E0B", "#10B981"];
        let chosen_color = palette[col_idx % palette.len()];
        let chosen_profile = state
            .config
            .profiles
            .get(prof_idx % state.config.profiles.len().max(1))
            .map(|p| p.id.as_str())
            .unwrap_or("default")
            .to_owned();

        ui.horizontal(|ui| {
            let w = (ui.available_width() - 330.0).max(120.0);
            ui.add(
                TextEdit::new(container_name_input)
                    .hint("New container name (e.g. Dev / School)")
                    .width(w),
            );
            if ui
                .add(
                    Button::new(&format!("Profile: {chosen_profile}"))
                        .small()
                        .static_press(),
                )
                .clicked
            {
                prof_idx = prof_idx.wrapping_add(1);
                ui.ctx.set(prof_idx_mem, prof_idx);
            }
            if ui.add(Button::new("Color").small().static_press()).clicked {
                col_idx = col_idx.wrapping_add(1);
                ui.ctx.set(col_idx_mem, col_idx);
            }
            if ui
                .add(Button::new("+ Add Container").small().static_press())
                .clicked
                && !container_name_input.trim().is_empty()
            {
                output.commands.push(AppCommand::AddContainer {
                    name: container_name_input.trim().to_owned(),
                    color_hex: chosen_color.to_owned(),
                    assigned_profile: chosen_profile,
                });
                container_name_input.clear();
            }
        });

        ui.separator();
        ui.strong("Automatic Domain -> Container Rules");
        ui.caption("When navigating to a matching domain (e.g. github.com), the tab switches automatically into that container.");

        for (idx, rule) in state.config.container_rules.iter().enumerate() {
            let cname = state
                .config
                .containers
                .iter()
                .find(|c| c.id == rule.container_id)
                .map(|c| c.name.as_str())
                .unwrap_or("Container");
            ui.horizontal(|ui| {
                ui.strong(&rule.pattern);
                ui.caption(&format!("-> {cname} (id={})", rule.container_id));
                ui.spacer();
                if ui
                    .add(Button::icon_only(Icon::Trash).small().static_press())
                    .clicked
                {
                    output
                        .commands
                        .push(AppCommand::RemoveContainerRule { index: idx });
                }
            });
        }

        let target_c_mem = Id::new("aether-new-rule-container-idx");
        let target_c_idx: usize = ui.ctx.get(target_c_mem);
        let target_container = state
            .config
            .containers
            .get(target_c_idx % state.config.containers.len().max(1));
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 280.0).max(140.0);
            ui.add(
                TextEdit::new(container_rule_pattern_input)
                    .hint("Domain pattern (e.g. github.com)")
                    .width(w),
            );
            if let Some(tc) = target_container {
                let target_pop_id = Id::new("aether-rule-target-dropdown");
                let target_open = rust_glass::widgets::popup::popup_shown(ui.ctx, target_pop_id);
                let target_btn = ui.add(
                    Button::new(&format!("Target: {} ▾", tc.name))
                        .small()
                        .selected(target_open)
                        .static_press(),
                );
                if target_btn.clicked {
                    ui.ctx.toggle_popup(target_pop_id);
                }
                rust_glass::widgets::popup::popup_below(
                    ui.ctx,
                    target_pop_id,
                    target_btn.rect,
                    Corner::Radius(9.0),
                    220.0,
                    |ui| {
                        ui.spacing = 2.0;
                        for (c_pos, cont) in state.config.containers.iter().enumerate() {
                            let chosen = cont.id == tc.id;
                            let dot_col =
                                parse_hex_color(&cont.color_hex).unwrap_or(ui.ctx.theme.accent);
                            if ui
                                .add(
                                    rust_glass::widgets::menu::MenuItem::new(&cont.name)
                                        .icon(Icon::User)
                                        .checked(chosen),
                                )
                                .clicked
                            {
                                ui.ctx.set(target_c_mem, c_pos);
                                ui.ctx.set_popup(target_pop_id, false);
                            }
                            let _ = dot_col;
                        }
                    },
                );
                if ui
                    .add(Button::new("+ Add Auto-Rule").small().static_press())
                    .clicked
                    && !container_rule_pattern_input.trim().is_empty()
                {
                    output.commands.push(AppCommand::AddContainerRule {
                        pattern: container_rule_pattern_input.trim().to_owned(),
                        container_id: tc.id,
                    });
                    container_rule_pattern_input.clear();
                }
            }
        });
    });
}

fn render_privacy_section(
    ui: &mut Ui,
    props: &SettingsPageProps<'_>,
    adblock_rule_input: &mut String,
    scroll_origin_y: f32,
    pending_anchor: Option<SettingsAnchor>,
    output: &mut SettingsPageOutput,
) -> Option<f32> {
    let state = props.state;
    let privacy = state.config.privacy.clone();
    let mut matched_anchor_y = None;

    if pending_anchor == Some(SettingsAnchor::Adblock) {
        matched_anchor_y = Some((ui.cursor.y - scroll_origin_y).max(0.0));
    }
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.horizontal(|ui| {
            ui.strong("Adblock & Privacy");
            ui.spacer();
            ui.caption(&format!(
                "EasyList/EasyPrivacy: {} rules • {} blocked this session",
                props.adblock_rule_count, state.blocked_ads_count
            ));
        });

        SettingsRow::new("Integrated Adblock Shield (EasyList / EasyPrivacy)")
            .icon(Icon::Shield, Color::rgb(0.88, 0.24, 0.36))
            .show(ui, |ui| {
                let mut adblock = privacy.adblock_enabled;
                if ui.add(Toggle::new(&mut adblock)).changed() {
                    output.commands.push(AppCommand::SetAdblockEnabled(adblock));
                }
            });

        let mut next_priv = privacy.clone();
        let mut priv_changed = false;

        SettingsRow::new("Zero Telemetry (block Mozilla healthreport & pings)")
            .icon(Icon::Lock, Color::rgb(0.22, 0.72, 0.45))
            .show(ui, |ui| {
                priv_changed |= ui
                    .add(Toggle::new(&mut next_priv.block_telemetry))
                    .changed();
            });

        SettingsRow::new("HTTPS-Only mode")
            .icon(Icon::Globe, Color::rgb(0.22, 0.58, 0.96))
            .show(ui, |ui| {
                priv_changed |= ui.add(Toggle::new(&mut next_priv.https_only)).changed();
            });

        SettingsRow::new("Global Privacy Control (GPC) & Do Not Track")
            .icon(Icon::Shield, Color::rgb(0.54, 0.40, 0.92))
            .show(ui, |ui| {
                priv_changed |= ui.add(Toggle::new(&mut next_priv.do_not_track)).changed();
            });

        SettingsRow::new("Open new tabs in Private Browsing by default")
            .icon(Icon::Incognito, Color::rgb(0.42, 0.36, 0.85))
            .show(ui, |ui| {
                priv_changed |= ui
                    .add(Toggle::new(&mut next_priv.private_browsing_default))
                    .changed();
            });

        SettingsRow::new("Cookie policy")
            .icon(Icon::Info, Color::rgb(0.90, 0.55, 0.20))
            .show(ui, |ui| {
                let mut cookie_idx = match next_priv.cookie_policy {
                    CookiePolicy::AllowAll => 0,
                    CookiePolicy::BlockThirdParty => 1,
                    CookiePolicy::BlockAll => 2,
                };
                if ui
                    .add(
                        Segmented::new(
                            &mut cookie_idx,
                            &["Allow All", "Block 3rd-Party", "Block All"],
                        )
                        .width(340.0),
                    )
                    .changed()
                {
                    next_priv.cookie_policy = match cookie_idx {
                        0 => CookiePolicy::AllowAll,
                        2 => CookiePolicy::BlockAll,
                        _ => CookiePolicy::BlockThirdParty,
                    };
                    priv_changed = true;
                }
            });

        if priv_changed {
            output
                .commands
                .push(AppCommand::UpdatePrivacySettings(next_priv));
        }

        ui.separator();

        ui.horizontal(|ui| {
            let focus_mem = Id::new("aether-adb-rule-focused");
            let was_focused = ui.ctx.get::<bool>(focus_mem);
            let field_w = (ui.available_width() - 150.0).max(180.0);
            let r = ui.add(
                TextEdit::new(adblock_rule_input)
                    .hint("Custom EasyList filter (e.g. ||ads.example.com^)")
                    .width(field_w),
            );
            let enter_hit = (r.focused || was_focused) && ui.ctx.input.take_key(Key::Enter);
            ui.ctx.set(focus_mem, r.focused);
            let add_hit = ui
                .add(Button::new("+ Add Filter").small().static_press())
                .clicked;
            if (enter_hit || add_hit) && !adblock_rule_input.trim().is_empty() {
                output
                    .commands
                    .push(AppCommand::AddCustomAdblockRule(adblock_rule_input.clone()));
                adblock_rule_input.clear();
            }
        });

        if !state.config.privacy.custom_adblock_rules.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing = 6.0;
                for (idx, rule) in state.config.privacy.custom_adblock_rules.iter().enumerate() {
                    if ui
                        .add(Button::new(rule).icon(Icon::Close).small().static_press())
                        .clicked
                    {
                        output
                            .commands
                            .push(AppCommand::RemoveCustomAdblockRule(idx));
                    }
                }
            });
        }
    });

    // Granular Clear Browsing Data Card.
    if pending_anchor == Some(SettingsAnchor::ClearData) {
        matched_anchor_y = Some((ui.cursor.y - scroll_origin_y).max(0.0));
    }
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.strong("Clear Browsing Data");
        ui.caption("Selectively erase history, cookies, saved logins/passwords, Gecko cache, and search autocomplete index.");

        let init_mem = Id::new("aether-cbd-init");
        let h_mem = Id::new("aether-cbd-history");
        let c_mem = Id::new("aether-cbd-cookies");
        let p_mem = Id::new("aether-cbd-passwords");
        let k_mem = Id::new("aether-cbd-cache");
        let s_mem = Id::new("aether-cbd-search");
        if !ui.ctx.get::<bool>(init_mem) {
            ui.ctx.set(init_mem, true);
            ui.ctx.set(h_mem, true);
            ui.ctx.set(c_mem, true);
            ui.ctx.set(p_mem, false);
            ui.ctx.set(k_mem, true);
            ui.ctx.set(s_mem, true);
        }
        let mut h: bool = ui.ctx.get(h_mem);
        let mut c: bool = ui.ctx.get(c_mem);
        let mut p: bool = ui.ctx.get(p_mem);
        let mut k: bool = ui.ctx.get(k_mem);
        let mut s: bool = ui.ctx.get(s_mem);

        ui.grid(2, 6.0, |ui, col| match col {
            0 => {
                ui.add(Checkbox::new(&mut h, "Browsing History"));
                ui.add(Checkbox::new(&mut c, "Cookies & Site Storage"));
                ui.add(Checkbox::new(&mut p, "Saved Passwords & Logins"));
            }
            _ => {
                ui.add(Checkbox::new(&mut k, "Gecko Disk Cache"));
                ui.add(Checkbox::new(&mut s, "Search Bar Autocomplete Index"));
            }
        });

        ui.ctx.set(h_mem, h);
        ui.ctx.set(c_mem, c);
        ui.ctx.set(p_mem, p);
        ui.ctx.set(k_mem, k);
        ui.ctx.set(s_mem, s);

        let cleared_mem = Id::new("aether-cbd-done");
        let did_clear: bool = ui.ctx.get(cleared_mem);
        // Fixed-height footer row prevents downward relayout jump when clearing finishes.
        let foot_r = ui.allocate(vec2(ui.available_width(), 30.0));
        ui.row_in_rect("aether-cbd-footer-fixed", foot_r, |ui| {
            if let Some((_, msg)) = &state.site_data_feedback {
                ui.caption(msg);
            } else if did_clear {
                ui.caption("Selected browsing data cleared.");
            }
            ui.spacer();
            if ui
                .add(
                    Button::new("Clear Selected Data")
                        .icon(Icon::Trash)
                        .small()
                        .static_press(),
                )
                .clicked
                && (h || c || p || k || s)
            {
                output.commands.push(AppCommand::ClearBrowsingData {
                    history: h,
                    cookies: c,
                    passwords: p,
                    cache: k,
                    search_index: s,
                });
                ui.ctx.set(cleared_mem, true);
            }
        });
    });

    if pending_anchor == Some(SettingsAnchor::SiteSettings) {
        matched_anchor_y = Some((ui.cursor.y - scroll_origin_y).max(0.0));
    }
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.horizontal(|ui| {
            ui.strong("All Site Settings & Stored Permissions");
            ui.spacer();
            ui.caption(&format!("{} saved site rules", state.permissions.len()));
        });
        if state.permissions.is_empty() {
            ui.caption("No per-site Camera, Microphone, Location, or Notification overrides stored yet. Use the Settings button on any URL bar to configure an origin.");
        } else {
            for perm in &state.permissions {
                let dec_label = match perm.decision {
                    PermissionDecision::Allow => "Allow",
                    PermissionDecision::Deny => "Block",
                    PermissionDecision::Prompt => "Ask",
                };
                ui.horizontal(|ui| {
                    ui.label(&format!("{} — {}", perm.origin, perm.permission));
                    ui.spacer();
                    if ui
                        .add(
                            Button::new(dec_label)
                                .small()
                                .selected(perm.decision == PermissionDecision::Allow)
                                .static_press(),
                        )
                        .clicked
                    {
                        let next = match perm.decision {
                            PermissionDecision::Allow => PermissionDecision::Deny,
                            PermissionDecision::Deny => PermissionDecision::Prompt,
                            PermissionDecision::Prompt => PermissionDecision::Allow,
                        };
                        output.commands.push(AppCommand::SetSitePermission {
                            origin: perm.origin.clone(),
                            permission: perm.permission.clone(),
                            decision: next,
                        });
                    }
                });
            }
        }
    });

    matched_anchor_y
}

fn render_search_downloads_section(
    ui: &mut Ui,
    props: &SettingsPageProps<'_>,
    homepage_input: &mut String,
    alias_prefix_input: &mut String,
    alias_name_input: &mut String,
    alias_url_input: &mut String,
    output: &mut SettingsPageOutput,
) {
    let state = props.state;
    let browser = state.config.browser.clone();
    let downloads = state.config.downloads.clone();

    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 10.0;
        ui.strong("Search, Homepage & Downloads");

        let presets = search_engine_presets();
        let labels: [&str; 6] = [
            presets[0].0,
            presets[1].0,
            presets[2].0,
            presets[3].0,
            presets[4].0,
            presets[5].0,
        ];
        let mut search_idx = presets
            .iter()
            .position(|(name, _)| *name == browser.search_engine_name)
            .unwrap_or(0);
        if ui
            .add(Segmented::new(&mut search_idx, &labels).width(ui.available_width().min(620.0)))
            .changed()
        {
            let mut next = browser.clone();
            next.search_engine_name = presets[search_idx].0.to_owned();
            next.search_url_template = presets[search_idx].1.to_owned();
            output
                .commands
                .push(AppCommand::UpdateBrowserSettings(next));
        }

        SettingsRow::new("Smart Search Autocomplete (domains, history & aliases)")
            .icon(Icon::Search, Color::rgb(0.28, 0.56, 0.96))
            .show(ui, |ui| {
                let mut ac = browser.search_autocomplete_enabled;
                if ui.add(Toggle::new(&mut ac)).changed() {
                    let mut next = browser.clone();
                    next.search_autocomplete_enabled = ac;
                    output
                        .commands
                        .push(AppCommand::UpdateBrowserSettings(next));
                }
            });

        ui.horizontal(|ui| {
            let focus_mem = Id::new("aether-homepage-focused");
            let was_focused = ui.ctx.get::<bool>(focus_mem);
            let field_w = (ui.available_width() - 320.0).max(180.0);
            let r = ui.add(
                TextEdit::new(homepage_input)
                    .hint("Homepage URL…")
                    .icon(Icon::Home)
                    .width(field_w),
            );
            let enter_hit = (r.focused || was_focused) && ui.ctx.input.take_key(Key::Enter);
            ui.ctx.set(focus_mem, r.focused);
            if (enter_hit
                || ui
                    .add(Button::new("Save Home").small().static_press())
                    .clicked)
                && !homepage_input.trim().is_empty()
            {
                let mut next = browser.clone();
                next.homepage = homepage_input.trim().to_owned();
                output
                    .commands
                    .push(AppCommand::UpdateBrowserSettings(next));
            }
            for (hp, label) in [
                ("aether://home", "Aether Home"),
                ("https://duckduckgo.com/", "DuckDuckGo"),
                ("https://www.bing.com/", "Bing"),
                ("about:blank", "Blank"),
            ] {
                if ui
                    .add(
                        Button::new(label)
                            .small()
                            .selected(browser.homepage == hp)
                            .static_press(),
                    )
                    .clicked
                {
                    let mut next = browser.clone();
                    next.homepage = hp.to_owned();
                    *homepage_input = hp.to_owned();
                    output
                        .commands
                        .push(AppCommand::UpdateBrowserSettings(next));
                }
            }
        });

        SettingsRow::new("Startup behavior")
            .icon(Icon::Window, Color::rgb(0.32, 0.56, 0.96))
            .show(ui, |ui| {
                let mut startup_idx = match browser.startup_behavior {
                    StartupBehavior::RestoreLastSession => 0,
                    StartupBehavior::OpenHomepage => 1,
                    StartupBehavior::OpenBlank => 2,
                };
                if ui
                    .add(
                        Segmented::new(
                            &mut startup_idx,
                            &["Restore Session", "Homepage", "Blank Page"],
                        )
                        .width(340.0),
                    )
                    .changed()
                {
                    let mut next = browser.clone();
                    next.startup_behavior = match startup_idx {
                        1 => StartupBehavior::OpenHomepage,
                        2 => StartupBehavior::OpenBlank,
                        _ => StartupBehavior::RestoreLastSession,
                    };
                    output
                        .commands
                        .push(AppCommand::UpdateBrowserSettings(next));
                }
            });

        SettingsRow::new("Hardware Acceleration (GPU WebRender & Compositor)")
            .icon(Icon::Flash, Color::rgb(0.28, 0.56, 0.96))
            .show(ui, |ui| {
                let mut hw = browser.hardware_acceleration;
                if ui.add(Toggle::new(&mut hw)).changed() {
                    let mut next = browser.clone();
                    next.hardware_acceleration = hw;
                    output
                        .commands
                        .push(AppCommand::UpdateBrowserSettings(next));
                }
            });

        SettingsRow::new("Always ask before saving downloads")
            .icon(Icon::Download, Color::rgb(0.20, 0.68, 0.48))
            .show(ui, |ui| {
                let mut ask = downloads.behavior == DownloadBehavior::AlwaysAsk;
                if ui.add(Toggle::new(&mut ask)).changed() {
                    let mut next = downloads.clone();
                    next.behavior = if ask {
                        DownloadBehavior::AlwaysAsk
                    } else {
                        DownloadBehavior::SaveToDefault
                    };
                    output
                        .commands
                        .push(AppCommand::UpdateDownloadsSettings(next));
                }
            });

        ui.horizontal(|ui| {
            ui.caption(&format!("Folder: {}", downloads.default_dir.display()));
            ui.spacer();
            if ui
                .add(
                    Button::new("Choose Folder…")
                        .icon(Icon::Folder)
                        .small()
                        .static_press(),
                )
                .clicked
                && let Some(dir) = pick_directory(Some(&downloads.default_dir))
            {
                let mut next = downloads.clone();
                next.default_dir = dir;
                output
                    .commands
                    .push(AppCommand::UpdateDownloadsSettings(next));
            }
            if ui
                .add(Button::new("Open Folder").small().static_press())
                .clicked
            {
                output.commands.push(AppCommand::OpenDownloadsFolder);
            }
        });
    });

    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.strong("Omnisearch & Quick Shortcuts");
        ui.caption("Search the web, or type a prefix like w/, y/, or r/ directly in any Address Bar or Ctrl+T Search Bar (use {query} in URLs):");
        for (idx, spec) in state.config.search_aliases.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.strong(&spec.prefix);
                ui.label(&spec.name);
                ui.caption(&spec.url_template);
                ui.spacer();
                if state.config.search_aliases.len() > 1
                    && ui
                        .add(Button::icon_only(Icon::Trash).small().static_press())
                        .clicked
                {
                    output.commands.push(AppCommand::RemoveSearchAlias(idx));
                }
            });
        }
        ui.separator();
        ui.strong("Add Custom Shortcut");
        ui.horizontal(|ui| {
            ui.spacing = 6.0;
            ui.add(
                TextEdit::new(alias_prefix_input)
                    .hint("Prefix (e.g. docs/)")
                    .width(120.0),
            );
            ui.add(
                TextEdit::new(alias_name_input)
                    .hint("Name (e.g. Rust Docs)")
                    .width(130.0),
            );
            let url_w = (ui.available_width() - 120.0).max(160.0);
            ui.add(
                TextEdit::new(alias_url_input)
                    .hint("https://docs.rs/releases/search?query={query}")
                    .width(url_w),
            );
            if ui
                .add(Button::new("+ Add Shortcut").small().static_press())
                .clicked
                && !alias_prefix_input.trim().is_empty()
                && !alias_url_input.trim().is_empty()
            {
                let p = alias_prefix_input.trim().to_owned();
                let n = if alias_name_input.trim().is_empty() {
                    p.clone()
                } else {
                    alias_name_input.trim().to_owned()
                };
                let t = alias_url_input.trim().to_owned();
                output
                    .commands
                    .push(AppCommand::AddSearchAlias(CustomSearchAlias {
                        prefix: p.clone(),
                        name: n,
                        url_template: t,
                        example: format!("{p} example"),
                    }));
                alias_prefix_input.clear();
                alias_name_input.clear();
                alias_url_input.clear();
            }
        });
    });

    // Reset Browser First Launch Card.
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        let confirm_mem = Id::new("aether-reset-confirm");
        let confirming: bool = ui.ctx.get(confirm_mem);
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                ui.spacing = 2.0;
                ui.strong("Reset Browser & First Launch Experience");
                ui.caption("Resets saved settings, history, containers & tabs, and re-opens the Styling Studio.");
            });
            ui.spacer();
            if !confirming {
                if ui
                    .add(
                        Button::new("Reset Browser…")
                            .icon(Icon::RotateCcw)
                            .small()
                            .static_press(),
                    )
                    .clicked
                {
                    ui.ctx.set(confirm_mem, true);
                }
            } else {
                if ui
                    .add(Button::new("Cancel").small().static_press())
                    .clicked
                {
                    ui.ctx.set(confirm_mem, false);
                }
                if ui
                    .add(Button::new("Confirm Reset").small().static_press())
                    .clicked
                {
                    ui.ctx.set(confirm_mem, false);
                    output.commands.push(AppCommand::ResetBrowserFirstLaunch);
                }
            }
        });
    });
}

fn render_extensions_section(
    ui: &mut Ui,
    props: &SettingsPageProps<'_>,
    output: &mut SettingsPageOutput,
) {
    let state = props.state;
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 10.0;
        ui.horizontal(|ui| {
            ui.strong("Mozilla Gecko WebExtensions");
            ui.spacer();
            if ui
                .add(
                    Button::new("Mozilla Add-ons Store")
                        .icon(Icon::Globe)
                        .small()
                        .static_press(),
                )
                .clicked
            {
                output.commands.push(AppCommand::OpenExtensionsMarketplace);
            }
            if ui
                .add(
                    Button::new("Load Unpacked…")
                        .icon(Icon::Folder)
                        .small()
                        .static_press(),
                )
                .clicked
                && let Some(dir) = pick_directory(None)
            {
                output.commands.push(AppCommand::InstallExtension {
                    path: dir.to_string_lossy().into_owned(),
                });
            }
            if ui
                .add(
                    Button::new("Install .xpi…")
                        .icon(Icon::Plus)
                        .small()
                        .static_press(),
                )
                .clicked
                && let Some(file) = pick_open_file(None)
            {
                output.commands.push(AppCommand::InstallExtension {
                    path: file.to_string_lossy().into_owned(),
                });
            }
        });

        ui.caption("Click 'Mozilla Add-ons Store' to browse addons.mozilla.org — downloaded .xpi packages install directly into Gecko, and extensions can be pinned to the sidebar.");

        if let Some(err) = &state.extension_error {
            ui.styled_text(err, rust_glass::text::TextStyle::new(12.0), Color::RED);
        }

        if state.extensions.is_empty() {
            ui.separator();
            ui.secondary("No user extensions installed yet. Browse Mozilla Add-ons Store, load an unpacked folder, or pick a .xpi file above.");
        }
    });

    for ext in &state.extensions {
        let is_pinned = state.config.pinned_extensions.iter().any(|p| p == &ext.id);
        glass_card(ui, props.glass_active, |ui| {
            ui.spacing = 6.0;
            ui.horizontal(|ui| {
                let mut en = ext.enabled;
                let badge = ui.allocate(Vec2::splat(30.0));
                let dark = ui.surface.darkness() > 0.5;
                let col = if en {
                    ui.ctx.theme.accent.ensure_contrast_on(dark)
                } else {
                    ui.surface.secondary_color()
                };
                {
                    let mut p = ui.painter();
                    p.fill(badge, Corner::Radius(8.0), col.alpha(0.20));
                    p.stroke(badge, Corner::Radius(8.0), 1.0, col.alpha(0.55));
                    p.icon(badge.center(), 15.0, Icon::Grid, col);
                }
                ui.scope(|ui| {
                    ui.spacing = 1.0;
                    ui.strong(&format!("{}  v{}", ext.name, ext.version));
                    ui.caption(&format!(
                        "{} • {}",
                        ext.id,
                        if ext.temporarily_installed {
                            "Unpacked (Session)"
                        } else {
                            "XPI (Profile Installed)"
                        }
                    ));
                });
                ui.spacer();
                if ui
                    .add(
                        Button::new(if is_pinned { "Pinned" } else { "Pin" })
                            .icon(Icon::Pin)
                            .small()
                            .selected(is_pinned)
                            .static_press(),
                    )
                    .clicked
                {
                    output
                        .commands
                        .push(AppCommand::ToggleExtensionPinned { id: ext.id.clone() });
                }
                if en && ui.add(Button::new("Open").small().static_press()).clicked {
                    output
                        .commands
                        .push(AppCommand::TriggerExtensionAction { id: ext.id.clone() });
                }
                if !ext.options_url.is_empty()
                    && ui
                        .add(Button::new("Options").small().static_press())
                        .clicked
                {
                    output.commands.push(AppCommand::NewTab {
                        url: Some(ext.options_url.clone()),
                        private_mode: false,
                    });
                }
                if ui
                    .add(Button::icon_only(Icon::Trash).small().static_press())
                    .on_hover_text(ui, "Remove extension")
                    .clicked
                {
                    output
                        .commands
                        .push(AppCommand::UninstallExtension { id: ext.id.clone() });
                }
                if ui.add(Toggle::new(&mut en)).changed() {
                    output.commands.push(AppCommand::SetExtensionEnabled {
                        id: ext.id.clone(),
                        enabled: en,
                    });
                }
            });
            if !ext.description.is_empty() {
                ui.secondary(&ext.description);
            }
            if !ext.permissions.is_empty() {
                ui.caption(&format!("Permissions: {}", ext.permissions.join(", ")));
            }
        });
    }
}

fn render_flags_section(
    ui: &mut Ui,
    state: &AppState,
    q: &str,
    gecko_pref_filter_input: &mut String,
    glass_active: bool,
    output: &mut SettingsPageOutput,
) {
    let matching: Vec<_> = feature_flag_catalog()
        .iter()
        .filter(|spec| {
            q.is_empty()
                || spec.key.to_ascii_lowercase().contains(q)
                || spec.title.to_ascii_lowercase().contains(q)
                || spec.description.to_ascii_lowercase().contains(q)
        })
        .collect();

    for spec in matching {
        let cur = state.config.flag_state(spec.key);
        let default_label = if spec.default_enabled {
            "Default (On)"
        } else {
            "Default (Off)"
        };

        glass_card(ui, glass_active, |ui| {
            ui.spacing = 6.0;
            ui.horizontal(|ui| {
                ui.strong(spec.title);
                ui.spacer();
                let mut idx = match cur {
                    FlagOverride::Default => 0,
                    FlagOverride::Enabled => 1,
                    FlagOverride::Disabled => 2,
                };
                if ui
                    .add(
                        Segmented::new(&mut idx, &[default_label, "Enabled", "Disabled"])
                            .width(290.0),
                    )
                    .changed()
                {
                    let value = match idx {
                        1 => FlagOverride::Enabled,
                        2 => FlagOverride::Disabled,
                        _ => FlagOverride::Default,
                    };
                    output.commands.push(AppCommand::SetFeatureFlag {
                        key: spec.key.to_owned(),
                        value,
                    });
                }
            });
            ui.styled_text(
                &format!("#{}", spec.key),
                rust_glass::text::TextStyle::new(11.5),
                ui.ctx.theme.accent,
            );
            ui.caption(spec.description);
        });
    }

    // Live Mozilla Gecko Preferences (`about:config` / `Services.prefs`).
    glass_card(ui, glass_active, |ui| {
        ui.spacing = 8.0;
        ui.horizontal(|ui| {
            ui.strong("Mozilla Gecko Runtime Preferences (about:config)");
            ui.spacer();
            ui.caption(&format!("{} loaded", state.gecko_prefs.len()));
        });
        ui.horizontal(|ui| {
            let focus_mem = Id::new("aether-gecko-pref-filter-focused");
            let was_focused = ui.ctx.get::<bool>(focus_mem);
            let fw = (ui.available_width() - 150.0).max(160.0);
            let r = ui.add(
                TextEdit::new(gecko_pref_filter_input)
                    .search()
                    .hint("Filter Mozilla prefs (e.g. layout., gfx., network., privacy.)")
                    .width(fw),
            );
            let enter = (r.focused || was_focused) && ui.ctx.input.take_key(Key::Enter);
            ui.ctx.set(focus_mem, r.focused);
            if enter
                || ui
                    .add(Button::new("Query Gecko Prefs").small().static_press())
                    .clicked
            {
                output.commands.push(AppCommand::QueryGeckoPrefs {
                    filter: gecko_pref_filter_input.trim().to_owned(),
                });
            }
        });

        let gq = if gecko_pref_filter_input.trim().is_empty() {
            q.to_owned()
        } else {
            gecko_pref_filter_input.trim().to_ascii_lowercase()
        };

        let mut shown = 0usize;
        for pref in &state.gecko_prefs {
            if !gq.is_empty() && !pref.name.to_ascii_lowercase().contains(&gq) {
                continue;
            }
            if shown >= 80 {
                break;
            }
            shown += 1;

            ui.horizontal(|ui| {
                ui.spacing = 8.0;
                ui.scope(|ui| {
                    ui.spacing = 1.0;
                    if pref.modified {
                        ui.strong(&pref.name);
                    } else {
                        ui.label(&pref.name);
                    }
                    ui.caption(&format!(
                        "{} • {}",
                        pref.pref_type,
                        if pref.modified { "modified" } else { "default" }
                    ));
                });
                ui.spacer();
                if pref.pref_type == "bool" {
                    let mut val = pref.value_json.trim() == "true";
                    if ui.add(Toggle::new(&mut val)).changed() {
                        output.commands.push(AppCommand::SetGeckoPref {
                            name: pref.name.clone(),
                            pref_type: "bool".to_owned(),
                            value_json: if val { "true" } else { "false" }.to_owned(),
                        });
                    }
                } else {
                    ui.caption(&pref.value_json);
                    if pref.pref_type == "int" {
                        let cur_n: i64 = pref.value_json.trim().parse().unwrap_or(0);
                        if ui.add(Button::new("+1").small().static_press()).clicked {
                            output.commands.push(AppCommand::SetGeckoPref {
                                name: pref.name.clone(),
                                pref_type: "int".to_owned(),
                                value_json: (cur_n + 1).to_string(),
                            });
                        }
                    }
                }
                if pref.modified
                    && ui
                        .add(Button::icon_only(Icon::RotateCcw).small().static_press())
                        .clicked
                {
                    output.commands.push(AppCommand::ResetGeckoPref {
                        name: pref.name.clone(),
                    });
                }
            });
        }
    });
}

fn glass_card(ui: &mut Ui, glass_active: bool, f: impl FnOnce(&mut Ui)) {
    if glass_active {
        let mut m = ui.ctx.theme.regular;
        m.rim *= 0.85;
        ui.glass_panel(m, f);
    } else {
        ui.card(f);
    }
}

fn droplet_slider(
    ui: &mut Ui,
    label: &str,
    display_val: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    let mut changed = false;
    ui.scope(|ui| {
        ui.spacing = 4.0;
        ui.horizontal(|ui| {
            ui.label(label);
            ui.spacer();
            ui.caption(display_val);
        });
        let w = ui.available_width();
        changed = ui.add(Slider::new(value, range).width(w)).changed();
    });
    changed
}

fn render_about_section(
    ui: &mut Ui,
    props: &SettingsPageProps<'_>,
    output: &mut SettingsPageOutput,
) {
    use crate::version::{
        APP_NAME, APP_VERSION, AUTHOR_GITHUB_URL, AUTHOR_NAME, BUILD_COMMIT, CHANGELOG,
        LIQUID_GLASS_AUTHOR, LIQUID_GLASS_URL, REPO_URL, split_changelog,
    };

    let state = props.state;
    let upd = &state.updater;
    let cur_channel = state.config.updater.channel;
    let dark = ui.surface.darkness() > 0.5;
    let accent = ui.ctx.theme.accent.ensure_contrast_on(dark);

    // 1. Browser Version & Identity Card
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 10.0;
        ui.horizontal(|ui| {
            ui.spacing = 12.0;
            let logo_r = ui.allocate(Vec2::splat(46.0));
            let logo_img = aether_brand_logo(ui.ctx);
            ui.painter().image(
                logo_r,
                Corner::Radius(12.0),
                logo_img,
                rust_glass::geometry::rect(0.0, 0.0, 1.0, 1.0),
                Color::WHITE,
            );
            ui.scope(|ui| {
                ui.spacing = 2.0;
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    ui.heading(APP_NAME);
                    ui.styled_text(
                        &format!("v{APP_VERSION} • {}", cur_channel.display_label()),
                        rust_glass::text::TextStyle::new(13.0).weight(Weight::Semibold),
                        accent,
                    );
                });
                ui.caption(&format!(
                    "Built with Rust + Mozilla Gecko • Build {BUILD_COMMIT}"
                ));
            });
            ui.spacer();
            if ui
                .add(
                    Button::new("GitHub Repo")
                        .icon(Icon::Link)
                        .small()
                        .static_press(),
                )
                .clicked
            {
                output.commands.push(AppCommand::NewTab {
                    url: Some(REPO_URL.to_owned()),
                    private_mode: false,
                });
            }
        });
    });

    // 2. GitHub Releases & Multi-Branch Update Card
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                ui.spacing = 2.0;
                ui.strong("Updates & Branch Channel");
                ui.caption(&format!(
                    "Tracking github.com/remusiasty/aether-browser/tree/{}",
                    cur_channel.branch_name()
                ));
            });
            ui.spacer();
            if ui
                .add(
                    Button::new("Install Package (.exe)…")
                        .icon(Icon::Folder)
                        .small()
                        .static_press(),
                )
                .clicked
                && !upd.downloading
            {
                output.commands.push(AppCommand::InstallUpdateFromFile);
            }
            let check_lbl = if upd.checking {
                "Checking…"
            } else {
                "Check for Updates"
            };
            if ui
                .add(
                    Button::new(check_lbl)
                        .icon(Icon::RotateCw)
                        .prominent()
                        .small()
                        .static_press(),
                )
                .clicked
                && !upd.checking
                && !upd.downloading
            {
                output.commands.push(AppCommand::CheckForUpdates);
            }
        });

        SettingsRow::new("Release Branch / Update Channel")
            .icon(Icon::Layers, accent)
            .show(ui, |ui| {
                let mut chan_idx = match cur_channel {
                    UpdateChannel::Dev => 0,
                    UpdateChannel::Beta => 1,
                    UpdateChannel::Main => 2,
                };
                if ui
                    .add(
                        Segmented::new(&mut chan_idx, &["Dev", "Beta", "Stable (main)"])
                            .width(300.0),
                    )
                    .changed()
                {
                    let next_chan = match chan_idx {
                        0 => UpdateChannel::Dev,
                        1 => UpdateChannel::Beta,
                        _ => UpdateChannel::Main,
                    };
                    output
                        .commands
                        .push(AppCommand::SetUpdateChannel(next_chan));
                }
            });

        SettingsRow::new("Check GitHub for updates automatically at startup")
            .icon(Icon::Download, accent)
            .show(ui, |ui| {
                let mut auto = state.config.updater.auto_check_on_startup;
                if ui.add(Toggle::new(&mut auto)).changed() {
                    output.commands.push(AppCommand::SetAutoCheckUpdates(auto));
                }
            });

        if let Some(msg) = &upd.status_message {
            ui.secondary(msg);
        }

        if upd.downloading
            && let Some((received, total_opt)) = upd.download_progress
        {
            let (frac, pct_label) = match total_opt.filter(|&t| t > 0) {
                Some(tot) => {
                    let f = (received as f32 / tot as f32).clamp(0.02, 1.0);
                    (
                        f,
                        format!(
                            "Downloading update: {:.0}% ({} / {})",
                            f * 100.0,
                            crate::sidebar::downloads::format_download_bytes(
                                i64::try_from(received).unwrap_or(i64::MAX),
                            ),
                            crate::sidebar::downloads::format_download_bytes(
                                i64::try_from(tot).unwrap_or(i64::MAX),
                            ),
                        ),
                    )
                }
                None => (
                    0.35,
                    format!(
                        "Downloading update: {}",
                        crate::sidebar::downloads::format_download_bytes(
                            i64::try_from(received).unwrap_or(i64::MAX),
                        ),
                    ),
                ),
            };
            ui.caption(&pct_label);
            let track_w = ui.available_width().max(120.0);
            let track_rect = ui.allocate(vec2(track_w, 8.0));
            let track_col = ui.surface.text_color().alpha(0.14);
            let fill_rect = Rect::from_min_size(
                track_rect.min,
                vec2((track_rect.width() * frac).max(8.0), track_rect.height()),
            );
            let mut p = ui.painter();
            p.fill(track_rect, Corner::Capsule, track_col);
            p.fill(fill_rect, Corner::Capsule, accent);
        }

        if let Some(res) = &upd.result {
            if !res.release_status_note.is_empty() {
                if res.update_available {
                    ui.styled_text(
                        &res.release_status_note,
                        rust_glass::text::TextStyle::new(13.0).weight(Weight::Semibold),
                        accent,
                    );
                } else {
                    ui.secondary(&res.release_status_note);
                }
            }

            if res.latest_release.is_some()
                || res.update_available
                || upd.downloaded_installer.is_some()
            {
                let rel_url = res
                    .latest_release
                    .as_ref()
                    .map(|r| r.html_url.clone())
                    .unwrap_or_else(|| format!("{REPO_URL}/releases"));
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    if let Some(rel) = &res.latest_release {
                        ui.caption(&format!("Release: {} ({})", rel.title, rel.tag_name));
                    }
                    ui.spacer();
                    if upd
                        .downloaded_installer
                        .as_ref()
                        .is_some_and(|p| p.is_file())
                        && ui
                            .add(
                                Button::new("Run Installer & Restart")
                                    .icon(Icon::Flash)
                                    .prominent()
                                    .small()
                                    .static_press(),
                            )
                            .clicked
                    {
                        output.commands.push(AppCommand::DownloadAndInstallUpdate);
                    } else if res.update_available
                        && let Some(rel) = &res.latest_release
                    {
                        if rel.windows_installer_url.is_some() {
                            let dl_lbl: String = if upd.downloading {
                                "Downloading…".to_owned()
                            } else {
                                format!("Download & Update to {}", rel.tag_name)
                            };
                            if ui
                                .add(
                                    Button::new(&dl_lbl)
                                        .icon(Icon::Download)
                                        .prominent()
                                        .small()
                                        .static_press(),
                                )
                                .clicked
                                && !upd.downloading
                            {
                                output.commands.push(AppCommand::DownloadAndInstallUpdate);
                            }
                        } else if ui
                            .add(
                                Button::new("Select Update Package (.exe)…")
                                    .icon(Icon::Folder)
                                    .prominent()
                                    .small()
                                    .static_press(),
                            )
                            .clicked
                            && !upd.downloading
                        {
                            output.commands.push(AppCommand::InstallUpdateFromFile);
                        }
                    }
                    if ui
                        .add(
                            Button::new("View Release")
                                .icon(Icon::Link)
                                .small()
                                .static_press(),
                        )
                        .clicked
                    {
                        output.commands.push(AppCommand::NewTab {
                            url: Some(rel_url),
                            private_mode: false,
                        });
                    }
                });
            }

            if let Some(commit) = &res.main_commit {
                let bname = res.branch_name.as_str();
                let branch_flag = if commit.changed_vs_last || commit.changed_vs_build {
                    format!("New change on {bname}")
                } else {
                    format!("{bname} synced")
                };
                ui.horizontal(|ui| {
                    ui.spacing = 8.0;
                    ui.caption(&format!(
                        "[{branch_flag}] {bname} @ {}: {}",
                        commit.short_sha, commit.message
                    ));
                    ui.spacer();
                    if ui
                        .add(Button::new("View Commit").small().static_press())
                        .clicked
                    {
                        output.commands.push(AppCommand::NewTab {
                            url: Some(commit.html_url.clone()),
                            private_mode: false,
                        });
                    }
                });
            }

            if let Some(err) = &res.error {
                ui.caption(&format!("Notice: {err}"));
            }
        }
    });

    // 3. Author & Liquid Glass Components Card
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.strong("Creator & Open-Source Attribution");

        ui.horizontal(|ui| {
            ui.spacing = 8.0;
            ui.label(&format!("Author: {AUTHOR_NAME}"));
            ui.spacer();
            if ui
                .add(
                    Button::new("github.com/remusiasty")
                        .icon(Icon::User)
                        .small()
                        .static_press(),
                )
                .clicked
            {
                output.commands.push(AppCommand::NewTab {
                    url: Some(AUTHOR_GITHUB_URL.to_owned()),
                    private_mode: false,
                });
            }
            if ui
                .add(
                    Button::new("remusiasty/aether-browser")
                        .icon(Icon::Link)
                        .small()
                        .static_press(),
                )
                .clicked
            {
                output.commands.push(AppCommand::NewTab {
                    url: Some(REPO_URL.to_owned()),
                    private_mode: false,
                });
            }
        });

        ui.horizontal(|ui| {
            ui.spacing = 8.0;
            ui.label(&format!(
                "Liquid Glass UI Framework: {LIQUID_GLASS_AUTHOR} (rust-glass)"
            ));
            ui.spacer();
            if ui
                .add(
                    Button::new("github.com/MasterKPG/rust-glass")
                        .icon(Icon::Heart)
                        .small()
                        .static_press(),
                )
                .clicked
            {
                output.commands.push(AppCommand::NewTab {
                    url: Some(LIQUID_GLASS_URL.to_owned()),
                    private_mode: false,
                });
            }
        });
        ui.caption(
            "Special thanks to MasterKPG for creating rust-glass — the open-source Rust + wgpu optical shader framework powering Aether Browser's wallpaper blur, crystal edge refraction, spring-physics animations, and desktop UI controls.",
        );
    });

    // 4. Changelog Card (shows ONLY 2 latest versions by default; rest in expandable module)
    glass_card(ui, props.glass_active, |ui| {
        ui.spacing = 8.0;
        ui.horizontal(|ui| {
            ui.strong("Changelog");
            ui.spacer();
            ui.caption("Showing latest releases");
        });

        let (recent_two, older_rest) = split_changelog(CHANGELOG);
        let render_entry =
            |ui: &mut Ui, entry: &crate::version::ChangelogEntry, badge: Option<&str>| {
                ui.scope(|ui| {
                    ui.spacing = 3.0;
                    ui.horizontal(|ui| {
                        ui.spacing = 8.0;
                        ui.strong(&format!("v{}", entry.version));
                        if let Some(tag) = badge {
                            ui.styled_text(
                                tag,
                                rust_glass::text::TextStyle::new(11.5).weight(Weight::Semibold),
                                accent,
                            );
                        }
                        ui.caption(entry.date);
                    });
                    for note in entry.notes {
                        ui.secondary(&format!("• {note}"));
                    }
                });
            };

        for (i, entry) in recent_two.iter().enumerate() {
            let tag = match i {
                0 => Some("Current"),
                1 => Some("Previous"),
                _ => None,
            };
            render_entry(ui, entry, tag);
            if i + 1 < recent_two.len() {
                ui.separator();
            }
        }

        if !older_rest.is_empty() {
            let exp_mem = Id::new("aether-about-changelog-expanded");
            let mut expanded: bool = ui.ctx.get(exp_mem);
            ui.separator();
            let exp_lbl = if expanded {
                format!("Hide Older Versions ({})", older_rest.len())
            } else {
                format!("Expand Older Versions ({})", older_rest.len())
            };
            if ui
                .add(
                    Button::new(&exp_lbl)
                        .icon(if expanded {
                            Icon::ChevronUp
                        } else {
                            Icon::ChevronDown
                        })
                        .small()
                        .static_press(),
                )
                .clicked
            {
                expanded = !expanded;
                ui.ctx.set(exp_mem, expanded);
            }
            if expanded {
                ui.space(4.0);
                for (i, entry) in older_rest.iter().enumerate() {
                    render_entry(ui, entry, None);
                    if i + 1 < older_rest.len() {
                        ui.separator();
                    }
                }
            }
        }
    });
}
