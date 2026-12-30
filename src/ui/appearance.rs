use crate::config::{AppearanceMode, BackdropKind, ContainerProfile, GlassSettings};
use crate::core::state::ActiveAddonTheme;
use crate::platform::{app_data_dir, current_desktop_wallpaper_path, detect_system_dark_theme};
use rust_glass::material::Material;
use rust_glass::paint::ImageId;
use rust_glass::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const WALLPAPER_CACHE_MAGIC: &[u8; 8] = b"AETHWP02";

#[derive(Debug, Clone, PartialEq)]
struct BackdropCacheKey {
    kind: BackdropKind,
    custom_path: Option<String>,
    gradient_colors: Vec<String>,
    gradient_angle_bits: u32,
    gradient_grain_bits: u32,
}

impl BackdropCacheKey {
    fn from_glass(glass: &GlassSettings) -> Self {
        Self {
            kind: glass.backdrop_kind,
            custom_path: glass.custom_wallpaper_path.clone(),
            gradient_colors: glass.gradient_colors.clone(),
            gradient_angle_bits: glass.gradient_angle_deg.to_bits(),
            gradient_grain_bits: glass.gradient_grain.to_bits(),
        }
    }
}

struct DecodedBackdrop {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

struct WallpaperJob {
    done: AtomicBool,
    result: Mutex<Option<DecodedBackdrop>>,
}

/// Extract a representative vibrant accent `#RRGGBB` directly from a custom wallpaper image file.
pub fn extract_dominant_accent_from_image(path: &Path) -> Option<String> {
    let img = image::open(path).ok()?;
    let small = img.thumbnail(64, 64).to_rgba8();
    let mut best_col = Color::rgb(0.28, 0.56, 0.96);
    let mut best_score = 0.0f32;
    let mut sum_r = 0.0f32;
    let mut sum_g = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut count = 0.0f32;

    for px in small.pixels() {
        let r = f32::from(px[0]) / 255.0;
        let g = f32::from(px[1]) / 255.0;
        let b = f32::from(px[2]) / 255.0;
        sum_r += r;
        sum_g += g;
        sum_b += b;
        count += 1.0;

        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let sat = if max_c > 0.001 {
            (max_c - min_c) / max_c
        } else {
            0.0
        };
        if sat > 0.22 && max_c > 0.22 && max_c < 0.96 {
            let score = sat * (0.4 + 0.6 * max_c);
            if score > best_score {
                best_score = score;
                best_col = Color::rgb(r, g, b);
            }
        }
    }
    if best_score < 0.12 && count > 0.0 {
        best_col = Color::rgb(
            (sum_r / count).clamp(0.2, 0.85),
            (sum_g / count).clamp(0.2, 0.85),
            (sum_b / count).clamp(0.2, 0.85),
        );
    }
    Some(color_to_hex(best_col))
}

/// Parse `#RRGGBB` or `RRGGBB` into a `rust_glass::Color`.
pub fn parse_hex_color(raw: &str) -> Option<Color> {
    let trimmed = raw.trim().trim_start_matches('#');
    if trimmed.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
    let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
    let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
    Some(Color::rgb(
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    ))
}

/// Format a `rust_glass::Color` into `#RRGGBB`.
pub fn color_to_hex(c: Color) -> String {
    let [r, g, b, _] = c.to_array();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b))
}

/// Resolves `AppearanceMode::Default` and `AppearanceMode::DefaultExp` cleanly into concrete
/// Dark/Light variants based on OS preference so System Default shares identical surface tokens.
pub fn resolved_mode(mode: AppearanceMode) -> AppearanceMode {
    match mode {
        AppearanceMode::Default => {
            if detect_system_dark_theme() {
                AppearanceMode::Dark
            } else {
                AppearanceMode::Light
            }
        }
        AppearanceMode::DefaultExp => {
            if detect_system_dark_theme() {
                AppearanceMode::DarkExp
            } else {
                AppearanceMode::LightExp
            }
        }
        other => other,
    }
}

/// Returns `true` when the resolved mode uses dark foreground/background styling.
pub fn is_dark_appearance(mode: AppearanceMode) -> bool {
    matches!(
        resolved_mode(mode),
        AppearanceMode::Dark | AppearanceMode::DarkExp | AppearanceMode::Glass
    )
}

/// Manages the cached GPU backdrop texture behind `rust-glass` optical surfaces.
pub struct BackdropRenderer {
    active_key: Option<BackdropCacheKey>,
    using_placeholder: bool,
    image: Option<ImageId>,
    aspect: f32,
    cached_wallpaper: Option<DecodedBackdrop>,
    wallpaper_job: Arc<WallpaperJob>,
    custom_cache: Option<(String, DecodedBackdrop)>,
}

impl Default for BackdropRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl BackdropRenderer {
    pub fn new() -> Self {
        let wall_path = current_desktop_wallpaper_path();
        let cached_wallpaper = wall_path.as_deref().and_then(read_wallpaper_disk_cache);
        let job = Arc::new(WallpaperJob {
            done: AtomicBool::new(cached_wallpaper.is_some()),
            result: Mutex::new(None),
        });
        if cached_wallpaper.is_none() {
            let job_bg = Arc::clone(&job);
            let _ = std::thread::Builder::new()
                .name("aether-wallpaper-loader".to_owned())
                .spawn(move || {
                    let decoded = wall_path
                        .and_then(|p| {
                            let res = load_scaled_wallpaper(&p, 960, 600);
                            if let Some((w, h, ref rgba)) = res {
                                write_wallpaper_disk_cache(&p, w, h, rgba);
                            }
                            res
                        })
                        .map(|(w, h, rgba)| DecodedBackdrop { w, h, rgba });
                    if let Ok(mut slot) = job_bg.result.lock() {
                        *slot = decoded;
                    }
                    job_bg.done.store(true, Ordering::Release);
                });
        }

        Self {
            active_key: None,
            using_placeholder: false,
            image: None,
            aspect: 16.0 / 10.0,
            cached_wallpaper,
            wallpaper_job: job,
            custom_cache: None,
        }
    }

    pub fn invalidate(&mut self) {
        self.image = None;
        self.active_key = None;
        self.using_placeholder = false;
    }

    fn take_preloaded_wallpaper(&mut self) -> (bool, Option<&DecodedBackdrop>) {
        if self.cached_wallpaper.is_some() {
            return (true, self.cached_wallpaper.as_ref());
        }
        if !self.wallpaper_job.done.load(Ordering::Acquire) {
            return (false, None);
        }
        if let Ok(mut slot) = self.wallpaper_job.result.lock()
            && let Some(decoded) = slot.take()
        {
            self.cached_wallpaper = Some(decoded);
        }
        (true, self.cached_wallpaper.as_ref())
    }

    fn ensure_backdrop(&mut self, ctx: &mut Context, glass: &GlassSettings) {
        let key = BackdropCacheKey::from_glass(glass);
        let needs_swap = match glass.backdrop_kind {
            BackdropKind::SystemWallpaper => {
                if self.using_placeholder && self.wallpaper_job.done.load(Ordering::Acquire) {
                    true
                } else {
                    self.image.is_none() || self.active_key.as_ref() != Some(&key)
                }
            }
            _ => self.image.is_none() || self.active_key.as_ref() != Some(&key),
        };
        if !needs_swap {
            if self.using_placeholder && glass.backdrop_kind == BackdropKind::SystemWallpaper {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            return;
        }

        let (w, h, rgba, placeholder) = match glass.backdrop_kind {
            BackdropKind::SystemWallpaper => {
                let (done, maybe) = self.take_preloaded_wallpaper();
                if let Some(d) = maybe {
                    (d.w, d.h, d.rgba.clone(), false)
                } else if done {
                    let (w, h, rgba) =
                        generate_preset_backdrop(288, 180, BackdropKind::NordicBorealis);
                    (w, h, rgba, false)
                } else {
                    let (w, h, rgba) =
                        generate_preset_backdrop(240, 150, BackdropKind::NordicBorealis);
                    (w, h, rgba, true)
                }
            }
            BackdropKind::CustomImage => {
                if let Some(path_str) = glass.custom_wallpaper_path.as_deref() {
                    let cached_hit = self
                        .custom_cache
                        .as_ref()
                        .filter(|(p, _)| p == path_str)
                        .map(|(_, d)| (d.w, d.h, d.rgba.clone()));
                    if let Some((w, h, rgba)) = cached_hit {
                        (w, h, rgba, false)
                    } else if let Some((w, h, rgba)) =
                        load_scaled_wallpaper(&PathBuf::from(path_str), 960, 600)
                    {
                        self.custom_cache = Some((
                            path_str.to_owned(),
                            DecodedBackdrop {
                                w,
                                h,
                                rgba: rgba.clone(),
                            },
                        ));
                        (w, h, rgba, false)
                    } else {
                        let (w, h, rgba) =
                            generate_preset_backdrop(288, 180, BackdropKind::DeepOcean);
                        (w, h, rgba, false)
                    }
                } else {
                    let (w, h, rgba) = generate_preset_backdrop(288, 180, BackdropKind::DeepOcean);
                    (w, h, rgba, false)
                }
            }
            BackdropKind::CustomGradient => {
                let (w, h, rgba) = generate_custom_gradient(
                    288,
                    180,
                    &glass.gradient_colors,
                    glass.gradient_angle_deg,
                    glass.gradient_grain,
                );
                (w, h, rgba, false)
            }
            preset => {
                let (w, h, rgba) = generate_preset_backdrop(288, 180, preset);
                (w, h, rgba, false)
            }
        };

        self.aspect = (w as f32) / (h.max(1) as f32);
        let img_id = match self.image {
            Some(id) => id,
            None => {
                let id = ctx.alloc_image();
                self.image = Some(id);
                id
            }
        };
        // Stream RGBA directly in-place: zero texture reallocation & zero CPU mipmap churn.
        ctx.update_image_rgba(img_id, w, h, rgba);
        if !matches!(glass.backdrop_kind, BackdropKind::CustomImage) {
            self.custom_cache = None;
        }
        self.active_key = Some(key);
        self.using_placeholder = placeholder;
        if placeholder {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    pub fn paint_background(
        &mut self,
        ctx: &mut Context,
        mode: AppearanceMode,
        glass: &GlassSettings,
    ) {
        let resolved = resolved_mode(mode);
        let solid_color = match resolved {
            AppearanceMode::Dark => Color::rgb(0.025, 0.028, 0.036),
            AppearanceMode::Light => Color::rgb(0.92, 0.935, 0.96),
            AppearanceMode::Glass | AppearanceMode::DarkExp | AppearanceMode::LightExp
                if glass.reduced_transparency || glass.low_end_mode =>
            {
                if resolved == AppearanceMode::LightExp {
                    Color::rgb(0.92, 0.935, 0.96)
                } else {
                    Color::rgb(0.05, 0.058, 0.08)
                }
            }
            AppearanceMode::Glass
            | AppearanceMode::Default
            | AppearanceMode::DefaultExp
            | AppearanceMode::DarkExp
            | AppearanceMode::LightExp => {
                ctx.clear_color = if resolved == AppearanceMode::LightExp {
                    Color::rgb(0.88, 0.90, 0.94)
                } else {
                    Color::rgb(0.04, 0.05, 0.075)
                };
                self.ensure_backdrop(ctx, glass);
                if let Some(img) = self.image {
                    let size = ctx.screen.size();
                    let view_aspect = size.x / size.y.max(1.0);
                    let (u, v) = if view_aspect > self.aspect {
                        (1.0, self.aspect / view_aspect)
                    } else {
                        (view_aspect / self.aspect, 1.0)
                    };
                    let uv = Rect::from_center_size(vec2(0.5, 0.5), vec2(u, v));
                    let border = vec2(64.0, 64.0);
                    let draw_rect = Rect {
                        min: ctx.screen.min,
                        max: ctx.screen.max + border,
                    };
                    let grow = vec2(
                        uv.width() * border.x / size.x.max(1.0),
                        uv.height() * border.y / size.y.max(1.0),
                    );
                    let padded_uv = Rect {
                        min: uv.min,
                        max: uv.max + grow,
                    };
                    ctx.background()
                        .image(draw_rect, 0.0, img, padded_uv, Color::WHITE);
                    // Darker toning veil over raw wallpaper on DarkExp so blurred obsidian stays deep charcoal.
                    if resolved == AppearanceMode::DarkExp {
                        ctx.background().fill(
                            draw_rect,
                            0.0,
                            Color::rgba(0.015, 0.018, 0.030, 0.48),
                        );
                    } else if resolved == AppearanceMode::LightExp {
                        ctx.background()
                            .fill(draw_rect, 0.0, Color::rgba(0.95, 0.96, 0.98, 0.42));
                    }
                }
                return;
            }
        };

        ctx.clear_color = solid_color;
        let full = ctx.screen.expand(64.0);
        ctx.background().fill(full, 0.0, solid_color);
    }
}

/// Parse common CSS colors emitted by Gecko LightweightThemeManager (`#RRGGBB`, `#RGB`,
/// `rgb(...)`, `rgba(...)`, or basic named colors) into a `rust_glass::Color`.
pub fn parse_css_color(raw: &str) -> Option<Color> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(Color::WHITE);
    }
    if s.eq_ignore_ascii_case("black") {
        return Some(Color::rgb(0.0, 0.0, 0.0));
    }
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 3 {
            let mut full = String::with_capacity(6);
            for ch in hex.chars() {
                full.push(ch);
                full.push(ch);
            }
            return parse_hex_color(&full);
        }
        if hex.len() == 6 {
            return parse_hex_color(hex);
        }
        if hex.len() == 8 {
            let base = parse_hex_color(&hex[..6])?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            return Some(base.alpha(f32::from(a) / 255.0));
        }
    }
    let lower = s.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() < 3 {
        return None;
    }
    let r = parts[0].parse::<f32>().ok()?.clamp(0.0, 255.0) / 255.0;
    let g = parts[1].parse::<f32>().ok()?.clamp(0.0, 255.0) / 255.0;
    let b = parts[2].parse::<f32>().ok()?.clamp(0.0, 255.0) / 255.0;
    let a = parts
        .get(3)
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(1.0)
        .clamp(0.0, 1.0);
    Some(Color::rgba(r, g, b, a))
}

fn relative_luminance(col: Color) -> f32 {
    let [r, g, b, _] = col.to_array();
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Resolve whether an active Mozilla WebExtension theme represents a dark palette.
pub fn addon_theme_effective_dark(theme: &ActiveAddonTheme, fallback_dark: bool) -> bool {
    if let Some(d) = theme.is_dark {
        return d;
    }
    if let Some(frame) =
        parse_css_color(&theme.frame_color).or_else(|| parse_css_color(&theme.toolbar_color))
    {
        return relative_luminance(frame) < 0.50;
    }
    if let Some(text) = parse_css_color(&theme.text_color) {
        return relative_luminance(text) > 0.55;
    }
    fallback_dark
}

/// Apply an active Mozilla WebExtension theme onto `rust_glass::Theme` chrome tokens.
pub fn apply_addon_theme_to_glass(ctx: &mut Context, theme: &ActiveAddonTheme) {
    let dark = addon_theme_effective_dark(theme, ctx.theme.dark);
    ctx.theme.dark = dark;
    ctx.theme.adaptive = false;
    if let Some(accent) = parse_css_color(&theme.accent_color) {
        ctx.theme.accent = Color::rgb(accent.r, accent.g, accent.b);
    }
}

/// Paint an active Mozilla WebExtension theme's frame/toolbar colors behind Aether chrome.
pub fn paint_addon_theme_background(ctx: &mut Context, theme: &ActiveAddonTheme) -> bool {
    let frame =
        parse_css_color(&theme.frame_color).or_else(|| parse_css_color(&theme.toolbar_color));
    let Some(frame_col) = frame else {
        return false;
    };
    let solid = Color::rgb(frame_col.r, frame_col.g, frame_col.b);
    ctx.clear_color = solid;
    let full = ctx.screen.expand(64.0);
    ctx.background().fill(full, 0.0, solid);
    if let Some(toolbar_col) = parse_css_color(&theme.toolbar_color) {
        let top_band = Rect::from_min_size(
            ctx.screen.min - vec2(16.0, 16.0),
            vec2(ctx.screen.width() + 32.0, 118.0),
        );
        ctx.background().fill(
            top_band,
            0.0,
            toolbar_col.alpha(toolbar_col.a.clamp(0.35, 0.85)),
        );
    }
    true
}

/// Synchronize `rust_glass::Theme` optical glass parameters with clean edge & text contrast.
pub fn sync_theme_to_glass(
    ctx: &mut Context,
    mode: AppearanceMode,
    glass: &GlassSettings,
    specular_refraction: bool,
) {
    let g = glass.normalized();
    let effective = resolved_mode(mode);
    let dark = effective != AppearanceMode::Light && effective != AppearanceMode::LightExp;
    ctx.theme.dark = dark;
    let default_accent = if !dark {
        Color::rgb(0.14, 0.42, 0.90)
    } else {
        Color::rgb(0.32, 0.58, 0.98)
    };
    ctx.theme.accent = g
        .accent_hex
        .as_deref()
        .and_then(parse_hex_color)
        .unwrap_or(default_accent);
    ctx.theme.reduce_motion = false;
    ctx.theme.increase_contrast = true;
    ctx.theme.body_size = 14.5;
    ctx.theme.caption_size = 12.5;
    ctx.theme.title_size = 24.0;
    // Keep non-Liquid-Glass panels locked to the selected dark/light theme instead of flipping brightness.
    ctx.theme.adaptive = effective == AppearanceMode::Glass;

    // Blurred-wallpaper System/Dark/Light themes: clean Gaussian blur through panels without edge refraction.
    if matches!(
        effective,
        AppearanceMode::DarkExp | AppearanceMode::LightExp
    ) && !g.reduced_transparency
        && !g.low_end_mode
    {
        ctx.theme.reduce_transparency = false;
        let frosted = g.blur_strength.clamp(0.15, 1.0);
        let blur_px = 14.0 + frosted * 14.0;
        ctx.theme.glass_tint = if dark { 0.82 } else { 0.72 };
        let exp_range_dark = (0.042, 0.155);
        let exp_range_light = (0.64, 0.92);
        let exp_tint = if dark {
            Some(Color::rgba(0.02, 0.026, 0.044, 0.52))
        } else {
            None
        };
        ctx.theme.regular = Material {
            refraction: 0.0,
            depth: 0.0,
            outer_refraction: 0.0,
            outer_depth: 0.0,
            pinch: 0.0,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: blur_px * 0.82,
            dark_range: exp_range_dark,
            light_range: exp_range_light,
            range_slope: (0.34, 0.90),
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: if dark { 0.08 } else { 0.10 },
            rim_base: if dark { 0.35 } else { 0.50 },
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            tint: exp_tint,
            tint_follow: 0.25,
            shadow_tint: 0.0,
            ..Material::REGULAR
        };
        ctx.theme.thick = Material {
            refraction: 0.0,
            depth: 0.0,
            outer_refraction: 0.0,
            outer_depth: 0.0,
            pinch: 0.0,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: blur_px,
            dark_range: exp_range_dark,
            light_range: exp_range_light,
            range_slope: (0.34, 0.90),
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: if dark { 0.09 } else { 0.12 },
            rim_base: if dark { 0.35 } else { 0.50 },
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            shadow: 0.16,
            tint: exp_tint,
            tint_follow: 0.25,
            shadow_tint: 0.0,
            ..Material::THICK
        };
        ctx.theme.clear = Material {
            refraction: 0.0,
            outer_refraction: 0.0,
            pinch: 0.0,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            dark_edge: 0.0,
            edge_sides: 0.0,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            rim: if dark { 0.08 } else { 0.10 },
            ..ctx.theme.regular
        };
        let blob_lens = if g.low_end_mode || g.reduced_transparency {
            Material {
                refraction: 0.0,
                outer_refraction: 0.0,
                pinch: 0.0,
                dispersion: 0.0,
                across_dispersion: 0.0,
                corner_dispersion: 0.0,
                blur: 0.0,
                dark_edge: 0.0,
                edge_sides: 0.0,
                light_spill: 0.0,
                inner_glow: 0.0,
                inner_shadow: 0.0,
                rim: 0.08,
                rim_base: 0.5,
                shadow_tint: 0.0,
                ..Material::LENS
            }
        } else {
            Material {
                refraction: 16.0,
                depth: 12.0,
                outer_refraction: 2.2,
                outer_depth: 3.5,
                dispersion: 0.0,
                across_dispersion: 0.0,
                corner_dispersion: 0.0,
                blur: 0.8,
                dark_edge: 0.0,
                edge_sides: 0.0,
                rim: if dark { 0.68 } else { 0.82 },
                rim_base: 0.34,
                light_spill: 0.0,
                inner_glow: 0.12,
                inner_shadow: 0.0,
                shadow_tint: 0.0,
                ..Material::LENS
            }
        };
        ctx.theme.lens = blob_lens;
        ctx.theme.blob = ctx.theme.lens;
        ctx.theme.blob_labels = ctx.theme.lens;
        return;
    }

    if g.reduced_transparency || g.low_end_mode {
        ctx.theme.reduce_transparency = true;
        ctx.theme.glass_tint = 0.94;
        // Zero optical rim refraction/dispersion/vibrance across every surface when low-end/reduced-transparency is active.
        ctx.theme.regular = Material {
            refraction: 0.0,
            depth: 0.0,
            outer_refraction: 0.0,
            outer_depth: 0.0,
            pinch: 0.0,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: 0.0,
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: if dark { 0.08 } else { 0.10 },
            rim_base: 0.5,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            ..Material::REGULAR
        };
        ctx.theme.thick = Material {
            refraction: 0.0,
            depth: 0.0,
            outer_refraction: 0.0,
            outer_depth: 0.0,
            pinch: 0.0,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: 0.0,
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: if dark { 0.09 } else { 0.11 },
            rim_base: 0.5,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            ..Material::THICK
        };
        ctx.theme.clear = ctx.theme.regular;
        ctx.theme.lens = Material {
            refraction: 0.0,
            outer_refraction: 0.0,
            pinch: 0.0,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: 0.0,
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: 0.08,
            rim_base: 0.5,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            shadow_tint: 0.0,
            ..Material::LENS
        };
        ctx.theme.blob = ctx.theme.lens;
        ctx.theme.blob_labels = ctx.theme.lens;
        return;
    }

    if !effective.uses_blurred_wallpaper() {
        // Non-blurred Dark/Light matte themes keep cards flat with zero rainbow glint while
        // preserving optical blob refraction on all slider/toggle/segmented thumbs when low-end is off.
        ctx.theme.reduce_transparency = false;
        ctx.theme.glass_tint = 0.96;
        ctx.theme.regular = Material {
            refraction: 0.0,
            depth: 0.0,
            outer_refraction: 0.0,
            outer_depth: 0.0,
            pinch: 0.0,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: 0.0,
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: if dark { 0.08 } else { 0.10 },
            rim_base: 0.5,
            light_spill: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            ..Material::REGULAR
        };
        ctx.theme.thick = ctx.theme.regular;
        ctx.theme.clear = ctx.theme.regular;
        ctx.theme.lens = Material {
            refraction: 16.0,
            depth: 12.0,
            outer_refraction: 2.2,
            outer_depth: 3.5,
            dispersion: 0.0,
            across_dispersion: 0.0,
            corner_dispersion: 0.0,
            blur: 0.8,
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: if dark { 0.68 } else { 0.82 },
            rim_base: 0.34,
            light_spill: 0.0,
            inner_glow: 0.12,
            inner_shadow: 0.0,
            shadow_tint: 0.0,
            ..Material::LENS
        };
        ctx.theme.blob = ctx.theme.lens;
        ctx.theme.blob_labels = ctx.theme.lens;
        return;
    }

    ctx.theme.reduce_transparency = false;
    // Tint controls veil milkyness; Frosted controls blur; Refraction/Edge controls optical bend.
    let opacity = g.opacity_percent();
    let frosted = g.blur_strength;
    let tint = g.intensity;
    let edge_refract = g.reflection_intensity;

    ctx.theme.glass_tint = (0.14 + tint * 0.56 + opacity * 0.24).clamp(0.14, 0.92);

    // Crystal (~1.3px) -> Liquid (~3.0px, softens overlapping webpage words while keeping luminous crystal clarity) -> Frosted (~17-24px).
    let blur_px = 0.8 + frosted * 12.0 + frosted * frosted * 11.2;
    let refraction_px = 14.0 + edge_refract * 22.0 * (1.0 - frosted * 0.35);
    let depth_px = 12.0 + edge_refract * 15.0;
    let rim_strength = if specular_refraction {
        0.34 + edge_refract * 0.50
    } else {
        0.20 + edge_refract * 0.26
    };
    let dispersion = if specular_refraction {
        0.05 + edge_refract * 0.10 * (1.0 - frosted * 0.5)
    } else {
        0.0
    };

    // Keep Liquid Glass truly translucent and luminous (no opaque Dark-Mode charcoal slab);
    // controls & tab pills supply their own subtle smoked contrast where text sits over bright content.
    let lo_dark = (0.07 + opacity * 0.10).clamp(0.07, 0.28);
    let hi_dark = (0.42 + opacity * 0.22).clamp(0.42, 0.70);
    let lo_light = (0.56 - opacity * 0.08).clamp(0.44, 0.72);
    let reg_sat = (0.58 - frosted * 0.12).clamp(0.42, 0.62);
    let thick_sat = (0.54 - frosted * 0.12).clamp(0.38, 0.58);
    ctx.theme.regular = Material {
        refraction: refraction_px * 0.85,
        depth: depth_px * 0.85,
        outer_refraction: 2.4 + edge_refract * 2.2,
        outer_depth: 3.8,
        dispersion,
        blur: blur_px * 0.75,
        dark_range: (lo_dark, hi_dark),
        light_range: (lo_light, 0.992),
        rim: rim_strength * 0.85,
        rim_base: 0.36,
        dark_edge: 0.24,
        edge_sides: 1.0,
        saturation: reg_sat,
        light_spill: 0.0,
        inner_glow: 0.14 + edge_refract * 0.16,
        tint: None,
        tint_follow: 1.0,
        shadow_tint: 0.0,
        ..Material::REGULAR
    };

    ctx.theme.thick = Material {
        refraction: refraction_px,
        depth: depth_px,
        outer_refraction: 2.2 + edge_refract * 2.2,
        outer_depth: 4.0,
        dispersion,
        blur: (blur_px * 1.10).max(blur_px),
        saturation: thick_sat,
        dark_range: (lo_dark, hi_dark),
        light_range: (lo_light, 0.992),
        rim: rim_strength,
        rim_base: 0.38,
        dark_edge: 0.24,
        edge_sides: 1.0,
        light_spill: 0.0,
        inner_glow: 0.16 + edge_refract * 0.18,
        tint: None,
        tint_follow: 1.0,
        shadow: 0.14 + opacity * 0.10,
        shadow_tint: 0.0,
        ..Material::THICK
    };
    ctx.theme.clear = ctx.theme.regular;
    ctx.theme.lens = Material {
        refraction: 14.0 + edge_refract * 18.0,
        depth: 11.0 + edge_refract * 11.0,
        outer_refraction: 2.0 + edge_refract * 1.6,
        outer_depth: 3.2,
        dispersion: if specular_refraction {
            0.04 + edge_refract * 0.08
        } else {
            0.0
        },
        blur: 0.5 + frosted * 2.0,
        saturation: 0.60,
        rim: (0.72 + edge_refract * 0.26).clamp(0.5, 0.98),
        rim_base: 0.34,
        light_spill: 0.0,
        inner_shadow: 0.0,
        shadow_tint: 0.0,
        ..Material::LENS
    };
    ctx.theme.blob = ctx.theme.lens;
    ctx.theme.blob_labels = ctx.theme.lens;
}

fn wallpaper_cache_file() -> PathBuf {
    app_data_dir().join("wallpaper_cache.bin")
}

fn file_sig(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

fn read_wallpaper_disk_cache(path: &Path) -> Option<DecodedBackdrop> {
    let (flen, mtime) = file_sig(path)?;
    let bytes = std::fs::read(wallpaper_cache_file()).ok()?;
    if bytes.len() < 32 || &bytes[..8] != WALLPAPER_CACHE_MAGIC {
        return None;
    }
    let stored_len = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let stored_mtime = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let w = u32::from_le_bytes(bytes[24..28].try_into().ok()?);
    let h = u32::from_le_bytes(bytes[28..32].try_into().ok()?);
    if stored_len != flen || stored_mtime != mtime || bytes.len() < 36 {
        return None;
    }
    let plen = u32::from_le_bytes(bytes[32..36].try_into().ok()?) as usize;
    let p_end = 36 + plen;
    if bytes.len() < p_end {
        return None;
    }
    let cached_path = std::str::from_utf8(&bytes[36..p_end]).ok()?;
    if cached_path != path.to_string_lossy() {
        return None;
    }
    let expected = (w as usize) * (h as usize) * 4;
    if bytes.len() != p_end + expected {
        return None;
    }
    Some(DecodedBackdrop {
        w,
        h,
        rgba: bytes[p_end..].to_vec(),
    })
}

fn write_wallpaper_disk_cache(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    let Some((flen, mtime)) = file_sig(path) else {
        return;
    };
    let path_str = path.to_string_lossy();
    let pbytes = path_str.as_bytes();
    let cache_path = wallpaper_cache_file();
    if let Some(parent) = cache_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = Vec::with_capacity(36 + pbytes.len() + rgba.len());
    out.extend_from_slice(WALLPAPER_CACHE_MAGIC);
    out.extend_from_slice(&flen.to_le_bytes());
    out.extend_from_slice(&mtime.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&(pbytes.len() as u32).to_le_bytes());
    out.extend_from_slice(pbytes);
    out.extend_from_slice(rgba);
    let _ = std::fs::write(cache_path, out);
}

fn load_scaled_wallpaper(path: &Path, max_w: u32, max_h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::open(path).ok()?;
    let resized = img.resize_to_fill(max_w, max_h, image::imageops::FilterType::Triangle);
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut bytes = rgba.into_raw();
    for chunk in bytes.as_chunks_mut::<4>().0 {
        chunk[0] = ((chunk[0] as u16 * 185) / 255) as u8;
        chunk[1] = ((chunk[1] as u16 * 185) / 255) as u8;
        chunk[2] = ((chunk[2] as u16 * 195) / 255) as u8;
        chunk[3] = 255;
    }
    Some((w, h, bytes))
}

fn generate_preset_backdrop(w: u32, h: u32, kind: BackdropKind) -> (u32, u32, Vec<u8>) {
    let (stops, angle, grain) = match kind {
        BackdropKind::ObsidianEmber => (
            ["#0B0914", "#4A1525", "#B45309"]
                .map(str::to_owned)
                .to_vec(),
            128.0,
            0.14,
        ),
        BackdropKind::CyberHorizon => (
            ["#080C1F", "#1E298A", "#0F766E"]
                .map(str::to_owned)
                .to_vec(),
            42.0,
            0.12,
        ),
        BackdropKind::DeepOcean => (
            ["#040B1A", "#0C3559", "#0E7490"]
                .map(str::to_owned)
                .to_vec(),
            155.0,
            0.10,
        ),
        BackdropKind::SlateVelvet => (
            ["#090C12", "#1E293B", "#334155"]
                .map(str::to_owned)
                .to_vec(),
            115.0,
            0.18,
        ),
        _ => (
            ["#0B1224", "#1D4ED8", "#0F766E"]
                .map(str::to_owned)
                .to_vec(),
            132.0,
            0.12,
        ),
    };
    generate_custom_gradient(w, h, &stops, angle, grain)
}

fn generate_custom_gradient(
    w: u32,
    h: u32,
    hex_stops: &[String],
    angle_deg: f32,
    grain: f32,
) -> (u32, u32, Vec<u8>) {
    let parsed: Vec<[f32; 3]> = hex_stops
        .iter()
        .take(3)
        .filter_map(|s| parse_hex_color(s))
        .map(|c| {
            let [r, g, b, _] = c.to_array();
            [r, g, b]
        })
        .collect();
    let stops = if parsed.is_empty() {
        vec![[0.06, 0.09, 0.16], [0.12, 0.30, 0.72], [0.68, 0.14, 0.38]]
    } else {
        parsed
    };

    let rad = angle_deg.to_radians();
    let dir_x = rad.cos();
    let dir_y = rad.sin();
    let grain_amp = grain.clamp(0.0, 1.0) * 0.14;

    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    let wf = w.max(1) as f32;
    let hf = h.max(1) as f32;

    for y in 0..h {
        let ny = y as f32 / hf - 0.5;
        for x in 0..w {
            let nx = x as f32 / wf - 0.5;
            // Smooth rotated directional coordinate + gentle organic warp
            let proj = nx * dir_x + ny * dir_y;
            let ortho = -nx * dir_y + ny * dir_x;
            let warp = (ortho * 3.2).sin() * 0.08;
            let t = (proj + 0.5 + warp).clamp(0.0, 1.0);

            let mut rgb = sample_stops(&stops, t);
            if grain_amp > 0.001 {
                let n = hash_noise(x, y);
                for ch in &mut rgb {
                    *ch = (*ch + n * grain_amp).clamp(0.0, 1.0);
                }
            }
            let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
            buf[idx] = (rgb[0] * 255.0).round() as u8;
            buf[idx + 1] = (rgb[1] * 255.0).round() as u8;
            buf[idx + 2] = (rgb[2] * 255.0).round() as u8;
            buf[idx + 3] = 255;
        }
    }
    (w, h, buf)
}

fn sample_stops(stops: &[[f32; 3]], t: f32) -> [f32; 3] {
    match stops.len() {
        0 => [0.08, 0.1, 0.15],
        1 => stops[0],
        2 => [
            stops[0][0] + (stops[1][0] - stops[0][0]) * t,
            stops[0][1] + (stops[1][1] - stops[0][1]) * t,
            stops[0][2] + (stops[1][2] - stops[0][2]) * t,
        ],
        _ => {
            if t < 0.5 {
                let k = t * 2.0;
                [
                    stops[0][0] + (stops[1][0] - stops[0][0]) * k,
                    stops[0][1] + (stops[1][1] - stops[0][1]) * k,
                    stops[0][2] + (stops[1][2] - stops[0][2]) * k,
                ]
            } else {
                let k = (t - 0.5) * 2.0;
                [
                    stops[1][0] + (stops[2][0] - stops[1][0]) * k,
                    stops[1][1] + (stops[2][1] - stops[1][1]) * k,
                    stops[1][2] + (stops[2][2] - stops[1][2]) * k,
                ]
            }
        }
    }
}

fn hash_noise(x: u32, y: u32) -> f32 {
    let mut n = x
        .wrapping_mul(374_761_393)
        .wrapping_add(y.wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    let bits = (n ^ (n >> 16)) & 0xFFFF;
    (bits as f32 / 65535.0) - 0.5
}

/// Visual identity (label, optional emoji, vector icon & accent color) resolved for a container.
#[derive(Debug, Clone)]
pub struct ContainerVisual {
    pub name: String,
    pub emoji: String,
    pub icon: Icon,
    pub color: Color,
}

/// Maps a persisted container `icon_key` string onto a built-in vector [`Icon`].
pub fn container_vector_icon(key: &str) -> Icon {
    match key.trim().to_ascii_lowercase().as_str() {
        "globe" | "circle" => Icon::Globe,
        "layers" | "work" | "briefcase" => Icon::Layers,
        "star" | "shopping" => Icon::Star,
        "shield" | "banking" => Icon::Shield,
        "lock" | "vault" => Icon::Lock,
        "flash" | "dev" => Icon::Flash,
        "heart" | "social" => Icon::Heart,
        "folder" => Icon::Folder,
        "calendar" => Icon::Calendar,
        "pin" => Icon::Pin,
        "flag" => Icon::Flag,
        _ => Icon::User,
    }
}

/// Resolves visual badge metadata for `container_id` (handling Private / legacy IDs cleanly).
pub fn resolve_container_visual(
    containers: &[ContainerProfile],
    container_id: u32,
) -> ContainerVisual {
    if container_id == 1 {
        return ContainerVisual {
            name: "Private".to_owned(),
            emoji: "🕵️".to_owned(),
            icon: Icon::Incognito,
            color: Color::rgb(0.68, 0.45, 0.98),
        };
    }
    if let Some(cont) = containers.iter().find(|c| c.id == container_id) {
        return ContainerVisual {
            name: cont.name.clone(),
            emoji: cont.emoji.clone(),
            icon: container_vector_icon(&cont.icon_key),
            color: parse_hex_color(&cont.color_hex).unwrap_or(Color::rgb(0.32, 0.58, 0.96)),
        };
    }
    ContainerVisual {
        name: format!("Container {container_id}"),
        emoji: String::new(),
        icon: Icon::Layers,
        color: Color::rgb(0.50, 0.56, 0.66),
    }
}

/// Normalizes any `http(s)` URL into its canonical host key for cached site favicon lookup.
pub fn favicon_host_key(url: &str) -> String {
    let trimmed = url.trim();
    let without = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without.split(['/', '?', '#']).next().unwrap_or(without);
    host.strip_prefix("www.")
        .unwrap_or(host)
        .to_ascii_lowercase()
}

/// Resolves a website favicon from per-session icons first, falling back to persisted host icons.
pub fn lookup_favicon_for_session_or_url(
    session_id: Option<&str>,
    url: &str,
    tab_favicons: &std::collections::HashMap<String, ImageId>,
    host_favicons: &std::collections::HashMap<String, ImageId>,
) -> Option<ImageId> {
    if let Some(sid) = session_id
        && let Some(&img) = tab_favicons.get(sid)
    {
        return Some(img);
    }
    let host = favicon_host_key(url);
    if !host.is_empty()
        && let Some(&img) = host_favicons.get(&host)
    {
        return Some(img);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_keeps_legible_bounds_and_opaque_web_viewport() {
        let mut ctx = Context::new();
        let extreme = GlassSettings {
            intensity: 1.0,
            blur_strength: 1.0,
            transparency: 1.0,
            reflection_intensity: 1.0,
            reduced_transparency: false,
            animations_enabled: true,
            ..GlassSettings::default()
        };
        sync_theme_to_glass(&mut ctx, AppearanceMode::Glass, &extreme, true);
        assert!(!ctx.theme.reduce_transparency);
        assert!(ctx.theme.glass_tint >= 0.14 && ctx.theme.glass_tint <= 0.92);
        assert!(ctx.theme.thick.blur > 10.0);

        let liquid = GlassSettings::default();
        sync_theme_to_glass(&mut ctx, AppearanceMode::Glass, &liquid, true);
        assert!(
            ctx.theme.thick.blur < 6.0 && ctx.theme.thick.refraction >= 14.0,
            "AppleLiquid preset must stay clear refractive glass (blur={}, refrac={})",
            ctx.theme.thick.blur,
            ctx.theme.thick.refraction
        );
        assert!(
            ctx.theme.thick.saturation <= 0.60 && ctx.theme.regular.saturation <= 0.64,
            "AppleLiquid preset must suppress color oversaturation (thick={}, reg={})",
            ctx.theme.thick.saturation,
            ctx.theme.regular.saturation
        );

        let reduced = GlassSettings {
            reduced_transparency: true,
            ..extreme
        };
        sync_theme_to_glass(&mut ctx, AppearanceMode::Glass, &reduced, false);
        assert!(ctx.theme.reduce_transparency);
        assert_eq!(ctx.theme.regular.refraction, 0.0);
    }

    #[test]
    fn generates_rotated_gradient_with_grain() {
        let (w, h, rgba) = generate_custom_gradient(
            64,
            32,
            &["#112233".to_owned(), "#445566".to_owned()],
            90.0,
            0.25,
        );
        assert_eq!((w, h), (64, 32));
        assert_eq!(rgba.len(), 64 * 32 * 4);
    }

    #[test]
    fn gpu_liquid_glass_stays_clear_and_never_oversaturates() {
        use crate::config::GlassPreset;
        use rust_glass::headless::Headless;
        use rust_glass::material::Corner;
        use rust_glass::widgets::popup::popup_below;
        use rust_glass::{App, FrameInfo};

        let Ok(mut host) = Headless::new(360, 260, 1.0) else {
            return;
        };

        struct GlassScene {
            glass: GlassSettings,
        }
        impl App for GlassScene {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                sync_theme_to_glass(ctx, AppearanceMode::Glass, &self.glass, true);
                let screen = ctx.screen;
                // Vivid high-chroma striped backdrop (rich cobalt blue + bright coral red)
                // to expose any frostiness or stacked color oversaturation.
                let mut bg = ctx.background();
                bg.fill(screen.expand(32.0), 0.0, Color::rgb(0.10, 0.42, 0.90));
                bg.fill(
                    Rect::from_min_size(vec2(140.0, 0.0), vec2(220.0, 260.0)),
                    0.0,
                    Color::rgb(0.88, 0.22, 0.16),
                );
                // Crisp white button inside Sidebar region (like a bright webpage pill) to verify white text contrast!
                bg.fill(
                    Rect::from_min_size(vec2(16.0, 204.0), vec2(170.0, 32.0)),
                    0.0,
                    Color::WHITE,
                );
                // Crisp vertical stripe inside Sidebar region to test Liquid clarity vs Frosted blur
                bg.fill(
                    Rect::from_min_size(vec2(90.0, 0.0), vec2(22.0, 200.0)),
                    0.0,
                    Color::rgb(0.95, 0.85, 0.20),
                );

                // Sidebar Panel (Order::Bar) with a foreground Button sitting directly over pure #FFFFFF!
                let sb = Rect::from_min_size(vec2(12.0, 12.0), vec2(190.0, 236.0));
                Panel::new("test-gpu-sb", sb)
                    .corner(Corner::Radius(20.0))
                    .show(ctx, |ui| {
                        ui.label("Sidebar");
                        ui.in_rect(
                            "test-btn-over-white",
                            Rect::from_min_size(vec2(24.0, 206.0), vec2(120.0, 28.0)),
                            |ui| {
                                let _ = ui.add(
                                    rust_glass::widgets::button::Button::new("Tab")
                                        .small()
                                        .static_press()
                                        .width(110.0),
                                );
                            },
                        );
                    });

                // Overlapping Popup (Order::Popup) directly over Sidebar (covers y ~ 50..130, x ~ 80..230)!
                let anchor = Rect::from_min_size(vec2(80.0, 20.0), vec2(60.0, 24.0));
                let pop_id = Id::new("test-gpu-overlap-pop");
                ctx.set_popup(pop_id, true);
                popup_below(ctx, pop_id, anchor, Corner::Radius(16.0), 150.0, |ui| {
                    ui.label("Menu Item 1");
                    ui.label("Menu Item 2");
                    ui.label("Menu Item 3");
                });
            }
        }

        let px_at = |px: &[u8], x: usize, y: usize| -> [u8; 3] {
            let i = (y * 360 + x) * 4;
            [px[i], px[i + 1], px[i + 2]]
        };
        let hsv_sat = |rgb: [u8; 3]| -> f32 {
            let r = f32::from(rgb[0]) / 255.0;
            let g = f32::from(rgb[1]) / 255.0;
            let b = f32::from(rgb[2]) / 255.0;
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            if mx > 1e-4 { (mx - mn) / mx } else { 0.0 }
        };

        // 1. Measure AppleLiquid (default Liquid Glass preset)
        let mut liq = GlassScene {
            glass: GlassSettings::default(),
        };
        host.settle(&mut liq, 1.0);
        let px_liq = host.pixels().to_vec();
        let sb_blue = px_at(&px_liq, 50, 170);
        let sb_red = px_at(&px_liq, 175, 180);
        let sb_over_white = px_at(&px_liq, 165, 220);
        let btn_over_white = px_at(&px_liq, 40, 220);
        let pop_blue = px_at(&px_liq, 125, 72);
        let pop_red = px_at(&px_liq, 175, 72);
        // Sample inside and just outside the sharp yellow stripe (x=90..112) inside Sidebar (y=150)
        let liq_stripe_in = px_at(&px_liq, 101, 150);
        let liq_stripe_out = px_at(&px_liq, 55, 150);
        let liq_edge_contrast = (i32::from(liq_stripe_in[0]) - i32::from(liq_stripe_out[0])).abs();

        eprintln!(
            "LIQUID GPU: sb_blue={sb_blue:?}(s={:.2}) sb_red={sb_red:?}(s={:.2}) sb_over_white={sb_over_white:?} btn_over_white={btn_over_white:?} pop_blue={pop_blue:?}(s={:.2}) pop_red={pop_red:?}(s={:.2}) stripe_contrast={liq_edge_contrast}",
            hsv_sat(sb_blue),
            hsv_sat(sb_red),
            hsv_sat(pop_blue),
            hsv_sat(pop_red),
        );

        assert!(
            sb_over_white[0] >= 90 && sb_over_white[1] >= 90 && sb_over_white[2] >= 90,
            "Liquid Glass Sidebar over white must stay luminous & translucent, not opaque dark mode (got {sb_over_white:?})"
        );
        assert!(
            btn_over_white[0] <= 95 && btn_over_white[1] <= 95 && btn_over_white[2] <= 105,
            "Foreground pill button over white on dark Liquid Glass must keep crisp dark contrast (got {btn_over_white:?})"
        );
        assert!(
            hsv_sat(sb_blue) <= 0.68 && hsv_sat(sb_red) <= 0.64,
            "Liquid Glass Sidebar must calm vivid wallpaper saturation (blue={sb_blue:?}, red={sb_red:?})"
        );
        assert!(
            hsv_sat(pop_blue) <= 0.45 && hsv_sat(pop_red) <= 0.45,
            "Overlapping Popup over Liquid Glass Sidebar must stay clean (blue={pop_blue:?}, red={pop_red:?})"
        );

        // 2. Compare clarity against FrostedMist: Liquid Glass must preserve much sharper stripe contrast than FrostedMist!
        let mut fr_cfg = GlassSettings::default();
        GlassPreset::FrostedMist.apply_to(&mut fr_cfg);
        let mut fr = GlassScene { glass: fr_cfg };
        host.settle(&mut fr, 1.0);
        let px_fr = host.pixels().to_vec();
        let fr_stripe_in = px_at(&px_fr, 101, 150);
        let fr_stripe_out = px_at(&px_fr, 55, 150);
        let fr_edge_contrast = (i32::from(fr_stripe_in[0]) - i32::from(fr_stripe_out[0])).abs();
        eprintln!(
            "FROSTED GPU: stripe_in={fr_stripe_in:?} stripe_out={fr_stripe_out:?} stripe_contrast={fr_edge_contrast}"
        );
        assert!(
            liq_edge_contrast > fr_edge_contrast + 8,
            "Liquid preset Sidebar must be noticeably clearer (less blurred) than Frosted preset ({liq_edge_contrast} vs {fr_edge_contrast})"
        );
    }

    #[test]
    fn addon_theme_color_parsing_and_glass_application() {
        assert_eq!(parse_css_color("#1a2238"), parse_hex_color("1a2238"));
        assert!(parse_css_color("#abc").is_some());
        assert!(parse_css_color("rgb(26, 34, 56)").is_some());
        assert!(parse_css_color("rgba(255, 255, 255, 0.5)").is_some());

        let dark_theme = ActiveAddonTheme {
            id: "dark@themes.mozilla.org".to_owned(),
            frame_color: "rgb(20, 24, 38)".to_owned(),
            toolbar_color: "#242c44".to_owned(),
            text_color: "#f1f5f9".to_owned(),
            accent_color: "#38bdf8".to_owned(),
            is_dark: None,
        };
        assert!(addon_theme_effective_dark(&dark_theme, false));

        let mut ctx = Context::new();
        ctx.begin_frame(vec2(800.0, 600.0), 1.0, 0.1, &[]);
        apply_addon_theme_to_glass(&mut ctx, &dark_theme);
        assert!(ctx.theme.dark);
        assert!(!ctx.theme.adaptive);
        assert!(paint_addon_theme_background(&mut ctx, &dark_theme));
        ctx.end_frame();
    }
}
