use rust_glass::paint::ImageId;
use rust_glass::prelude::*;
use std::collections::HashMap;

const LOGO_PX: u32 = 64;
const AETHER_BRAND_PNG_256: &[u8] = include_bytes!("../../liquid-glass/png/aether-256.png");
const AETHER_BRAND_PNG_64: &[u8] = include_bytes!("../../liquid-glass/png/aether-64.png");

#[derive(Clone, Default)]
struct CachedLogos {
    generation: u64,
    by_name: HashMap<String, ImageId>,
}

/// Decodes the bundled Aether 64x64 RGBA icon for OS window & taskbar chrome.
pub fn aether_window_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(AETHER_BRAND_PNG_64)
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    (w > 0 && h > 0).then(|| (w, h, img.into_raw()))
}

/// Retrieves or uploads the provided high-res Liquid Glass Aether brand logo texture.
pub fn aether_brand_logo(ctx: &mut Context) -> ImageId {
    let mem_id = Id::new("aether-engine-logo-atlas");
    let mut cache: CachedLogos = ctx.get(mem_id);
    if let Some(&id) = cache.by_name.get("__aether_brand__") {
        return id;
    }
    let (w, h, rgba) = image::load_from_memory(AETHER_BRAND_PNG_256)
        .ok()
        .map(|d| {
            let r = d.to_rgba8();
            let dims = r.dimensions();
            (dims.0, dims.1, r.into_raw())
        })
        .unwrap_or_else(|| (LOGO_PX, LOGO_PX, render_generic_globe_logo()));
    let img_id = ctx.add_image(w, h, rgba);
    cache.by_name.insert("__aether_brand__".to_owned(), img_id);
    ctx.set(mem_id, cache);
    img_id
}

/// Drop cached rasterized company logo textures after GPU surface loss.
pub fn invalidate_logo_cache(ctx: &mut Context) {
    let mem_id = Id::new("aether-engine-logo-atlas");
    let mut cache: CachedLogos = ctx.get(mem_id);
    for (_, id) in cache.by_name.drain() {
        ctx.remove_image(id);
    }
    cache.generation = cache.generation.wrapping_add(1);
    ctx.set(mem_id, cache);
}

/// Retrieve or lazily rasterize an anti-aliased 64x64 RGBA brand mark for supported search engines.
pub fn search_engine_logo(ctx: &mut Context, engine_name: &str) -> ImageId {
    let key = engine_name.trim().to_ascii_lowercase();
    let mem_id = Id::new("aether-engine-logo-atlas");
    let mut cache: CachedLogos = ctx.get(mem_id);
    if let Some(&id) = cache.by_name.get(&key) {
        return id;
    }
    let rgba = match key.as_str() {
        "google" => render_google_logo(),
        "bing" => render_bing_logo(),
        "brave" => render_brave_logo(),
        "duckduckgo" => render_duckduckgo_logo(),
        "startpage" => render_startpage_logo(),
        "ecosia" => render_ecosia_logo(),
        _ => render_generic_globe_logo(),
    };
    let img_id = ctx.add_image(LOGO_PX, LOGO_PX, rgba);
    cache.by_name.insert(key, img_id);
    ctx.set(mem_id, cache);
    img_id
}

fn new_rgba_canvas() -> Vec<u8> {
    vec![0u8; (LOGO_PX * LOGO_PX * 4) as usize]
}

#[inline]
fn blend_pixel(buf: &mut [u8], x: u32, y: u32, r: f32, g: f32, b: f32, a: f32) {
    if x >= LOGO_PX || y >= LOGO_PX || a <= 0.001 {
        return;
    }
    let idx = ((y * LOGO_PX + x) * 4) as usize;
    let src_a = a.clamp(0.0, 1.0);
    let dst_r = f32::from(buf[idx]) / 255.0;
    let dst_g = f32::from(buf[idx + 1]) / 255.0;
    let dst_b = f32::from(buf[idx + 2]) / 255.0;
    let dst_a = f32::from(buf[idx + 3]) / 255.0;

    let out_a = src_a + dst_a * (1.0 - src_a);
    if out_a <= 0.0001 {
        return;
    }
    let out_r = (r * src_a + dst_r * dst_a * (1.0 - src_a)) / out_a;
    let out_g = (g * src_a + dst_g * dst_a * (1.0 - src_a)) / out_a;
    let out_b = (b * src_a + dst_b * dst_a * (1.0 - src_a)) / out_a;

    buf[idx] = (out_r.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 1] = (out_g.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 2] = (out_b.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn fill_sdf(buf: &mut [u8], mut color_fn: impl FnMut(f32, f32) -> (f32, f32, f32, f32)) {
    for y in 0..LOGO_PX {
        for x in 0..LOGO_PX {
            // 2x2 subpixel supersampling in normalized [-1, 1] coordinates.
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;
            for sy in 0..2 {
                for sx in 0..2 {
                    let px = (x as f32 + 0.25 + 0.5 * sx as f32) / LOGO_PX as f32 * 2.0 - 1.0;
                    let py = (y as f32 + 0.25 + 0.5 * sy as f32) / LOGO_PX as f32 * 2.0 - 1.0;
                    let (r, g, b, a) = color_fn(px, py);
                    acc_r += r * a;
                    acc_g += g * a;
                    acc_b += b * a;
                    acc_a += a;
                }
            }
            if acc_a > 0.001 {
                let n = 4.0;
                let a = acc_a / n;
                blend_pixel(buf, x, y, acc_r / acc_a, acc_g / acc_a, acc_b / acc_a, a);
            }
        }
    }
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    out + qx.max(qy).min(0.0) - r
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-6)).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

/// Official Google four-color 'G' mark on crisp white pill.
fn render_google_logo() -> Vec<u8> {
    let mut buf = new_rgba_canvas();
    fill_sdf(&mut buf, |px, py| {
        let d_bg = sd_rounded_box(px, py, 0.92, 0.92, 0.44);
        let bg_a = 1.0 - smoothstep(-0.04, 0.04, d_bg);
        if bg_a <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let r = (px * px + py * py).sqrt();
        let angle = py.atan2(px); // radians in [-PI, PI], 0 right, -PI/2 top
        let ring = (r - 0.46).abs() - 0.14;
        // Cut right gap above horizontal bar: angle in (-0.34, 0.0) except bar
        let in_gap = angle > -0.44 && angle < 0.0;
        let on_bar = (-0.02..=0.59).contains(&px) && py.abs() <= 0.13 && r <= 0.62;
        let ring_a = if in_gap && !on_bar {
            0.0
        } else {
            1.0 - smoothstep(-0.04, 0.04, ring)
        };
        let bar_a = if on_bar {
            1.0 - smoothstep(-0.04, 0.04, (py.abs() - 0.13).max(px - 0.59))
        } else {
            0.0
        };
        let g_a = ring_a.max(bar_a);
        if g_a <= 0.0 {
            return (0.98, 0.985, 0.995, bg_a);
        }
        let (cr, cg, cb) = if on_bar || (0.0..0.72).contains(&angle) {
            (0.26, 0.52, 0.96) // #4285F4 blue
        } else if (0.72..2.40).contains(&angle) {
            (0.20, 0.66, 0.33) // #34A853 green
        } else if angle >= 2.40 || angle < -2.35 {
            (0.98, 0.74, 0.02) // #FBBC05 yellow
        } else {
            (0.92, 0.26, 0.21) // #EA4335 red
        };
        (
            0.98 * (1.0 - g_a) + cr * g_a,
            0.985 * (1.0 - g_a) + cg * g_a,
            0.995 * (1.0 - g_a) + cb * g_a,
            bg_a,
        )
    });
    buf
}

/// Microsoft Bing ribbon 'b' mark on modern teal-cyan gradient card.
fn render_bing_logo() -> Vec<u8> {
    let mut buf = new_rgba_canvas();
    fill_sdf(&mut buf, |px, py| {
        let d_bg = sd_rounded_box(px, py, 0.92, 0.92, 0.36);
        let bg_a = 1.0 - smoothstep(-0.04, 0.04, d_bg);
        if bg_a <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        // Dark azure-teal card gradient
        let t = ((px + py + 2.0) * 0.25).clamp(0.0, 1.0);
        let br = 0.04 * (1.0 - t) + 0.07 * t;
        let bg = 0.42 * (1.0 - t) + 0.64 * t;
        let bb = 0.46 * (1.0 - t) + 0.88 * t;

        // Stylized angular ribbon stem + lower loop of Bing 'b'
        let stem = sd_segment(px, py, -0.26, -0.58, -0.26, 0.34) - 0.14;
        let top_diag = sd_segment(px, py, -0.26, -0.58, 0.02, -0.34) - 0.11;
        let hook_up = sd_segment(px, py, -0.26, 0.34, 0.36, 0.04) - 0.13;
        let right_bowl = sd_segment(px, py, -0.02, -0.10, 0.36, 0.04) - 0.13;
        let d = stem.min(top_diag).min(hook_up).min(right_bowl);
        let mark_a = 1.0 - smoothstep(-0.04, 0.04, d);
        let (mr, mg, mb) = if px > 0.04 && py < 0.02 {
            (0.45, 0.92, 0.98)
        } else {
            (0.98, 0.99, 1.0)
        };
        (
            br * (1.0 - mark_a) + mr * mark_a,
            bg * (1.0 - mark_a) + mg * mark_a,
            bb * (1.0 - mark_a) + mb * mark_a,
            bg_a,
        )
    });
    buf
}

/// Brave geometric lion shield crest in signature flame orange gradient.
fn render_brave_logo() -> Vec<u8> {
    let mut buf = new_rgba_canvas();
    fill_sdf(&mut buf, |px, py| {
        // Tapered shield polygon approximation
        let top_w = 0.66 - (py + 0.72).max(0.0) * 0.24;
        let in_y = (py - 0.06).abs() - 0.78;
        let d_shield = (px.abs() - top_w).max(in_y) - 0.08;
        let sh_a = 1.0 - smoothstep(-0.04, 0.04, d_shield);
        if sh_a <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let grad = ((py + 0.8) * 0.62).clamp(0.0, 1.0);
        let sr = 0.99;
        let sg = 0.27 * (1.0 - grad) + 0.56 * grad;
        let sb = 0.12;

        // Crisp white inner faceted lion face & nose
        let crown = sd_segment(px, py, -0.34, -0.44, 0.34, -0.44) - 0.10;
        let cheek_l = sd_segment(px, py, -0.34, -0.42, -0.18, 0.24) - 0.12;
        let cheek_r = sd_segment(px, py, 0.34, -0.42, 0.18, 0.24) - 0.12;
        let chin = sd_segment(px, py, -0.18, 0.24, 0.0, 0.48)
            .min(sd_segment(px, py, 0.18, 0.24, 0.0, 0.48))
            - 0.09;
        let mask_d = crown.min(cheek_l).min(cheek_r).min(chin);
        let inner_fill = ((px.abs() / 0.34).max((py + 0.06).abs() / 0.38)) - 1.0;
        let lion_a = 1.0 - smoothstep(-0.04, 0.04, mask_d.min(inner_fill * 0.2));
        // Dark orange eyes cutout
        let eye_l = ((px + 0.14).powi(2) + (py + 0.08).powi(2)).sqrt() - 0.07;
        let eye_r = ((px - 0.14).powi(2) + (py + 0.08).powi(2)).sqrt() - 0.07;
        let eye_a = 1.0 - smoothstep(-0.03, 0.03, eye_l.min(eye_r));

        let white_a = (lion_a - eye_a).max(0.0);
        (
            sr * (1.0 - white_a) + 0.99 * white_a,
            sg * (1.0 - white_a) + 0.97 * white_a,
            sb * (1.0 - white_a) + 0.94 * white_a,
            sh_a,
        )
    });
    buf
}

/// DuckDuckGo warm terracotta badge with white duck & golden-orange bill.
fn render_duckduckgo_logo() -> Vec<u8> {
    let mut buf = new_rgba_canvas();
    fill_sdf(&mut buf, |px, py| {
        let d_circle = (px * px + py * py).sqrt() - 0.90;
        let bg_a = 1.0 - smoothstep(-0.04, 0.04, d_circle);
        if bg_a <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let mut r = 0.87;
        let mut g = 0.34;
        let mut b = 0.20;

        // White circle rim + white duck head + neck
        let head = ((px + 0.04).powi(2) + (py + 0.10).powi(2)).sqrt() - 0.38;
        let neck = sd_rounded_box(px + 0.08, py - 0.44, 0.24, 0.38, 0.14);
        let white_a = 1.0 - smoothstep(-0.04, 0.04, head.min(neck));
        r = r * (1.0 - white_a) + 0.99 * white_a;
        g = g * (1.0 - white_a) + 0.99 * white_a;
        b = b * (1.0 - white_a) + 0.99 * white_a;

        // Golden bill extending right
        let bill = sd_segment(px, py, 0.06, -0.02, 0.56, 0.05) - 0.11;
        let bill_a = 1.0 - smoothstep(-0.03, 0.03, bill);
        r = r * (1.0 - bill_a) + 0.98 * bill_a;
        g = g * (1.0 - bill_a) + 0.72 * bill_a;
        b = b * (1.0 - bill_a) + 0.12 * bill_a;

        // Dark eye
        let eye = ((px + 0.02).powi(2) + (py + 0.18).powi(2)).sqrt() - 0.065;
        let eye_a = 1.0 - smoothstep(-0.03, 0.03, eye);
        r = r * (1.0 - eye_a) + 0.12 * eye_a;
        g = g * (1.0 - eye_a) + 0.16 * eye_a;
        b = b * (1.0 - eye_a) + 0.24 * eye_a;

        // Teal bowtie accent at collar
        let tie = sd_segment(px, py, -0.22, 0.54, 0.14, 0.54) - 0.09;
        let tie_a = 1.0 - smoothstep(-0.03, 0.03, tie);
        r = r * (1.0 - tie_a) + 0.22 * tie_a;
        g = g * (1.0 - tie_a) + 0.64 * tie_a;
        b = b * (1.0 - tie_a) + 0.86 * tie_a;

        (r, g, b, bg_a)
    });
    buf
}

/// Startpage royal indigo badge with dual-curve privacy ribbon.
fn render_startpage_logo() -> Vec<u8> {
    let mut buf = new_rgba_canvas();
    fill_sdf(&mut buf, |px, py| {
        let d_bg = sd_rounded_box(px, py, 0.92, 0.92, 0.44);
        let bg_a = 1.0 - smoothstep(-0.04, 0.04, d_bg);
        if bg_a <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let br = 0.27;
        let bg = 0.34;
        let bb = 0.95;

        // Crisp stylized 'S' + red swoosh accent
        let top_arc = (((px + 0.04).powi(2) + (py + 0.22).powi(2)).sqrt() - 0.22).abs() - 0.09;
        let bot_arc = (((px - 0.04).powi(2) + (py - 0.22).powi(2)).sqrt() - 0.22).abs() - 0.09;
        let d_s = if py < 0.0 { top_arc } else { bot_arc };
        let s_a = 1.0 - smoothstep(-0.04, 0.04, d_s);

        let slash = sd_segment(px, py, -0.44, 0.44, 0.46, -0.44) - 0.08;
        let slash_a = 1.0 - smoothstep(-0.04, 0.04, slash);

        let mut r = br * (1.0 - s_a) + 0.98 * s_a;
        let mut g = bg * (1.0 - s_a) + 0.99 * s_a;
        let mut b = bb * (1.0 - s_a) + 1.0 * s_a;

        r = r * (1.0 - slash_a) + 0.95 * slash_a;
        g = g * (1.0 - slash_a) + 0.34 * slash_a;
        b = b * (1.0 - slash_a) + 0.32 * slash_a;

        (r, g, b, bg_a)
    });
    buf
}

/// Ecosia emerald earth badge with clean leaf sprout and ocean arc.
fn render_ecosia_logo() -> Vec<u8> {
    let mut buf = new_rgba_canvas();
    fill_sdf(&mut buf, |px, py| {
        let d_circle = (px * px + py * py).sqrt() - 0.90;
        let bg_a = 1.0 - smoothstep(-0.04, 0.04, d_circle);
        if bg_a <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        // Sky upper half, ocean bottom curve
        let ocean = py - 0.28 + 0.10 * (px * 2.2).sin();
        let in_ocean = smoothstep(-0.04, 0.04, ocean);
        let mut r = 0.20 * (1.0 - in_ocean) + 0.14 * in_ocean;
        let mut g = 0.72 * (1.0 - in_ocean) + 0.44 * in_ocean;
        let mut b = 0.42 * (1.0 - in_ocean) + 0.84 * in_ocean;

        // Crisp white stem + left/right leaves
        let stem = sd_segment(px, py, 0.0, 0.30, 0.0, -0.34) - 0.07;
        let leaf_r = sd_segment(px, py, 0.02, -0.14, 0.40, -0.36) - 0.13;
        let leaf_l = sd_segment(px, py, -0.02, 0.02, -0.38, -0.18) - 0.12;
        let d_leaf = stem.min(leaf_r).min(leaf_l);
        let leaf_a = 1.0 - smoothstep(-0.04, 0.04, d_leaf);
        r = r * (1.0 - leaf_a) + 0.97 * leaf_a;
        g = g * (1.0 - leaf_a) + 0.99 * leaf_a;
        b = b * (1.0 - leaf_a) + 0.96 * leaf_a;

        (r, g, b, bg_a)
    });
    buf
}

fn render_generic_globe_logo() -> Vec<u8> {
    let mut buf = new_rgba_canvas();
    fill_sdf(&mut buf, |px, py| {
        let d_circle = (px * px + py * py).sqrt() - 0.88;
        let bg_a = 1.0 - smoothstep(-0.04, 0.04, d_circle);
        if bg_a <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let ring = ((px * px + py * py).sqrt() - 0.56).abs() - 0.07;
        let equator = (py.abs() - 0.06).max((px * px + py * py).sqrt() - 0.60);
        let mark_a = 1.0 - smoothstep(-0.04, 0.04, ring.min(equator));
        (
            0.22 * (1.0 - mark_a) + 0.95 * mark_a,
            0.48 * (1.0 - mark_a) + 0.98 * mark_a,
            0.88 * (1.0 - mark_a) + 1.0 * mark_a,
            bg_a,
        )
    });
    buf
}
