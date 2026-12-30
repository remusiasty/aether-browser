//! Segmented control.

use crate::accessibility::{Action, Role};
use crate::animation::Tuning;
use crate::color::Color;
use crate::context::{Cursor, Id, Response, Sense};
use crate::geometry::{Rect, lerp, vec2};
use crate::icon::Icon;
use crate::input::{Key, SLOP};
use crate::material::Corner;
use crate::paint::Feather;
use crate::text::{TextStyle, Weight};
use crate::ui::{Ui, Widget};
use crate::widgets::thumb::{
    FOLLOW, drag_target, load_thumb, store_thumb, thumb_glass, thumb_rect,
};

/// Pick one of a few options. The selected label is drawn inside the thumb and
/// seen through it, so it bends and splits at the rim while the thumb moves.
pub struct Segmented<'a> {
    selected: &'a mut usize,
    labels: &'a [&'a str],
    icons: Option<&'a [Icon]>,
    width: Option<f32>,
    scale: f32,
    knob: Option<Color>,
    track: Option<Color>,
    fit: bool,
    show_labels: bool,
    accent_selected: bool,
    accent_icon_only: bool,
    custom_id: Option<Id>,
    out_cells: Option<&'a mut Vec<Rect>>,
}

impl<'a> Segmented<'a> {
    /// Creates a control that sets `selected` to the index of the chosen label.
    pub fn new(selected: &'a mut usize, labels: &'a [&'a str]) -> Self {
        Self {
            selected,
            labels,
            icons: None,
            width: None,
            scale: 1.0,
            knob: None,
            track: None,
            fit: false,
            show_labels: true,
            accent_selected: true,
            accent_icon_only: false,
            custom_id: None,
            out_cells: None,
        }
    }
    /// Sets a stable widget identifier so the blob position is remembered cleanly across hide/show.
    pub fn id(mut self, id: Id) -> Self {
        self.custom_id = Some(id);
        self
    }
    /// Attaches one icon per segment (matched by index).
    pub fn icons(mut self, icons: &'a [Icon]) -> Self {
        self.icons = Some(icons);
        self
    }
    /// Hides labels when icons are attached (useful for compact icon dock bars).
    pub fn icon_only(mut self) -> Self {
        self.show_labels = false;
        self
    }
    /// Tints selected option icon/text with the theme accent (enabled by default).
    pub fn accent_selected(mut self, enabled: bool) -> Self {
        self.accent_selected = enabled;
        self
    }
    /// Tints only the active icon with the theme accent color while keeping label text neutral.
    pub fn accent_icon_only(mut self, enabled: bool) -> Self {
        self.accent_icon_only = enabled;
        self
    }
    /// Records each segment rectangle into `out` in render order.
    pub fn out_cells(mut self, out: &'a mut Vec<Rect>) -> Self {
        self.out_cells = Some(out);
        self
    }
    /// Sets the width. The default fits the labels.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// Scales the whole control.
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }
    /// Sets the color of the thumb at rest.
    pub fn thumb_color(mut self, color: Color) -> Self {
        self.knob = Some(color);
        self
    }
    /// Sets the color of the track.
    pub fn track_color(mut self, color: Color) -> Self {
        self.track = Some(color);
        self
    }
    /// Segments as wide as their label instead of equal.
    pub fn fit(mut self) -> Self {
        self.fit = true;
        self
    }
}

impl Widget for Segmented<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let k = self.scale;
        let h = 34.0 * k;
        let font = 12.8 * k;
        let icon_sz = 14.5 * k;
        let has_icons = self.icons.is_some();
        if self.labels.is_empty() {
            return ui.allocate_response(vec2(self.width.unwrap_or(0.0), h), Sense::Hover);
        }
        let n = self.labels.len();
        let quiet = TextStyle::new(font).weight(Weight::Medium);
        let loud = TextStyle::new(font).weight(Weight::Semibold);
        let texts: Vec<_> = self
            .labels
            .iter()
            .map(|l| {
                if self.show_labels {
                    (
                        Some(ui.layout_text(l, &quiet)),
                        Some(ui.layout_text(l, &loud)),
                    )
                } else {
                    (None, None)
                }
            })
            .collect();
        let icon_extra = if has_icons {
            if self.show_labels {
                icon_sz + 6.0 * k
            } else {
                icon_sz + 18.0 * k
            }
        } else {
            0.0
        };
        let natural: Vec<f32> = texts
            .iter()
            .map(|t| match &t.1 {
                Some(l) => l.size.x + 36.0 * k + icon_extra,
                None => icon_extra.max(36.0 * k),
            })
            .collect();
        let total: f32 = if self.fit {
            natural.iter().sum()
        } else {
            natural.iter().cloned().fold(0.0, f32::max) * n as f32
        };
        let least: f32 = if self.show_labels {
            self.labels
                .iter()
                .map(|l| {
                    ui.text_min_width(l, &loud.truncate(0.0))
                        + 24.0 * k
                        + if has_icons { icon_sz } else { 0.0 }
                })
                .sum()
        } else {
            (n as f32) * 28.0 * k
        };
        let size = vec2(self.width.unwrap_or(total), h);
        let rect = ui.allocate_min(size, vec2(least.min(size.x), h));
        let id = self.custom_id.unwrap_or_else(|| ui.next_id());
        let sense = if ui.enabled {
            Sense::Drag
        } else {
            Sense::Hover
        };
        let mut r = ui.interact(id, rect, sense);
        let w = r.rect.width();
        let widths: Vec<f32> = if self.fit {
            natural.iter().map(|x| x * w / total.max(1.0)).collect()
        } else {
            vec![w / n as f32; n]
        };
        let texts: Vec<_> = texts
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let (Some(q_l), Some(l_l)) = t else {
                    return (None, None);
                };
                let pad = if has_icons {
                    12.0 * k + icon_sz + 5.0 * k
                } else {
                    12.0 * k
                };
                let room = (widths.get(i).copied().unwrap_or(w) - pad).max(16.0);
                if l_l.size.x <= room + 0.5 {
                    return (Some(q_l), Some(l_l));
                }
                let label = self.labels[i];
                (
                    Some(ui.layout_text(label, &quiet.truncate(room))),
                    Some(ui.layout_text(label, &loud.truncate(room))),
                )
            })
            .collect();
        if ui.enabled {
            ui.focusable(r.id);
        }
        let rect = r.rect;
        let mut x = rect.min.x;
        let cells: Vec<Rect> = widths
            .iter()
            .map(|cw| {
                let c = Rect::from_min_size(vec2(x, rect.min.y), vec2(*cw, h));
                x += cw;
                c
            })
            .collect();
        if let Some(out) = self.out_cells {
            *out = cells.clone();
        }

        let before = *self.selected;
        *self.selected = before.min(n - 1);
        let ox = rect.min.x;
        let first = cells[0].center().x - ox;
        let last = cells[n - 1].center().x - ox;
        let mut d = load_thumb(ui.ctx, r.id, (first, last), n);
        // Snap immediately to the selected cell on first mount or after stop count reset so
        // the blob never flies in from the left edge when reopening a sidebar/panel.
        if d.pos.value < first - 24.0 || d.pos.value > last + 24.0 || !d.pos.value.is_finite() {
            d.pos.value = cells[*self.selected].center().x - ox;
            d.pos.velocity = 0.0;
        }
        let drag = if ui.enabled {
            drag_target(ui.ctx, r.id, &r, ox, d.pos.value, first, last, 8.0 * k)
        } else {
            crate::widgets::thumb::ThumbDrag {
                target: None,
                moved: false,
                max_dx: 0.0,
            }
        };
        let nearest = |x: f32| {
            (0..n)
                .min_by(|a, b| {
                    let da = (cells[*a].center().x - ox - x).abs();
                    let db = (cells[*b].center().x - ox - x).abs();
                    da.total_cmp(&db)
                })
                .unwrap_or(0)
        };
        if ui.enabled && r.released {
            let p = r.pointer.map_or(d.pos.value + ox, |p| p.x);
            let clicked_cell = cells
                .iter()
                .position(|c| p >= c.min.x && p < c.max.x)
                .unwrap_or_else(|| nearest(p - ox));
            let press_x = ui.ctx.input.press_origin.x;
            let pressed_cell = cells
                .iter()
                .position(|c| press_x >= c.min.x && press_x < c.max.x)
                .unwrap_or_else(|| nearest(press_x - ox));
            *self.selected = if drag.moved && pressed_cell == before {
                if (p - press_x).abs() > SLOP * 2.0 {
                    clicked_cell
                } else {
                    nearest(d.pos.value)
                }
            } else {
                clicked_cell
            };
        }
        if ui.enabled && r.focused {
            if ui.ctx.input.take_key(Key::Right) {
                *self.selected = (*self.selected + 1).min(n - 1);
            }
            if ui.ctx.input.take_key(Key::Left) {
                *self.selected = self.selected.saturating_sub(1);
            }
        }
        if ui.enabled && r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        for (i, cell) in cells.iter().enumerate() {
            let sid = r.id.with(("segment", i));
            if ui.enabled && ui.ctx.access_requested(sid, &Action::Click) {
                *self.selected = i;
            }
            let sel = *self.selected == i;
            if let Some(node) = ui.access(sid, Role::Tab, *cell) {
                node.label(self.labels.get(i).copied().unwrap_or_default())
                    .selected(sel);
            }
        }
        r.changed = ui.enabled && before != *self.selected;

        let sel = *self.selected;
        let target = drag.target.unwrap_or(cells[sel].center().x - ox);
        let hover_cell = nearest(target);
        let share = cells[hover_cell].width() / rect.width().max(1.0);
        let cell_w = ui.ctx.animate(r.id.with("w"), share, Tuning::SMOOTH) * rect.width();
        let ppp = ui.ctx.pixels_per_point;
        let inset = (0.5 * k * ppp).round().max(1.0) / ppp;
        let rest = vec2(cell_w, h - 2.0 * inset);
        let lifted = vec2(cell_w * 1.07 + 2.8 * k, h * 1.34 - 1.2 * k);
        let follow = if drag.target.is_some() && !r.pressed {
            FOLLOW
        } else {
            Tuning::new(0.36, 0.80)
        };
        if r.changed && d.lift.value < 0.3 {
            d.lift.value = 0.31;
        }
        let f = d.step(ui.ctx, target, follow, ui.enabled && r.held, rest, lifted);
        store_thumb(ui.ctx, r.id, d);

        let thumb = thumb_rect(ui.ctx, vec2(ox + d.pos.value, rect.center().y), &f);
        let lift = f.lift.clamp(0.0, 1.0);
        let disabled_fade = if ui.enabled { 1.0 } else { 0.44 };
        let (track_c, own) = ui.surface.segment_colors();
        let track_c = self.track.unwrap_or(track_c).fade(disabled_fade);
        let knob = self.knob.unwrap_or(own).fade(disabled_fade);
        let dark_surface = ui.surface.darkness() > 0.5;
        let base_text_c = Color::BLACK.lerp(Color::WHITE, ui.surface.darkness());
        let accent_c = ui
            .ctx
            .theme
            .accent
            .ensure_contrast_on(dark_surface)
            .fade(disabled_fade);
        let selected_text_c = if self.accent_selected && !self.accent_icon_only {
            accent_c
        } else {
            base_text_c.fade(disabled_fade)
        };
        let selected_icon_c = if self.accent_selected || self.accent_icon_only {
            accent_c
        } else {
            base_text_c.fade(disabled_fade)
        };
        let quiet_c = ui.surface.secondary_color().fade(0.78 * disabled_fade);
        let flat_mode = ui.ctx.theme.reduce_transparency || ui.ctx.theme.lens.refraction <= 0.05;
        let mut glass = thumb_glass(ui.ctx, thumb, &f, knob, k);
        glass.material.tint = None;
        glass.material.blur = 0.0;
        if flat_mode {
            glass.material.refraction = 0.0;
            glass.material.outer_refraction = 0.0;
            glass.material.dispersion = 0.0;
            glass.material.dark_edge = 0.0;
            glass.material.inner_glow = 0.0;
            glass.material.inner_shadow = 0.0;
            glass.material.rim = 0.08 * disabled_fade;
            glass.material.shadow *= 0.25 * disabled_fade;
        } else {
            glass.material.refraction *= 0.88;
            glass.material.depth *= 0.75;
            glass.material.dispersion = if ui.ctx.theme.lens.dispersion > 0.01 {
                0.015 * lift
            } else {
                0.0
            };
            glass.material.rim = (0.75 + 0.25 * lift) * disabled_fade;
            glass.material.edge_sides = 0.0;
            glass.material.dark_edge *= 0.115;
            glass.material.inner_glow *= 2.4;
            glass.material.inner_shadow = 0.09 * lift;
            glass.material.shadow *= lerp(0.17, 0.54, lift);
            glass.material.shadow_radius *= 1.0 + 0.84 * lift;
            glass.material.shadow_y *= 1.0 + 0.23 * lift;
            glass.material.shadow_tint = 0.0;
            glass.material.shadow_hollow = 0.0;
        }
        glass.material.saturation = ui.ctx.theme.lens.saturation.min(1.0);
        glass.material.light_range.0 = 0.0;
        glass.material.dark_range.0 = 0.0;
        let grow = if flat_mode { 1.0 } else { 1.0 + 0.15 * lift };
        let dark = if self.knob.is_some() {
            0.0
        } else {
            ui.surface.darkness()
        };
        let rest_fade = if flat_mode { 1.0 } else { 0.52 };
        let clear = lerp(0.68 * (1.0 - dark), 0.92, ui.ctx.theme.tint_amount());

        let draw_cell_content = |p: &mut crate::paint::Painter,
                                 cell: Rect,
                                 idx: usize,
                                 text_layout: Option<&std::rc::Rc<crate::text::TextLayout>>,
                                 icon_col: Color,
                                 text_col: Color,
                                 scale_factor: f32| {
            let ic = self.icons.and_then(|arr| arr.get(idx).copied());
            match (ic, text_layout) {
                (Some(icon), Some(tl)) => {
                    let gap = 5.0 * k * scale_factor;
                    let total_w = icon_sz * scale_factor + gap + tl.size.x;
                    let start = cell.center().x - total_w * 0.5;
                    p.icon(
                        vec2(start + icon_sz * scale_factor * 0.5, cell.center().y),
                        icon_sz * scale_factor,
                        icon,
                        icon_col,
                    );
                    let tr = Rect::from_center_size(
                        vec2(
                            start + icon_sz * scale_factor + gap + tl.size.x * 0.5,
                            cell.center().y,
                        ),
                        tl.size,
                    );
                    p.text_centered(tr, tl, text_col, scale_factor);
                }
                (Some(icon), None) => {
                    p.icon(cell.center(), icon_sz * 1.15 * scale_factor, icon, icon_col);
                }
                (None, Some(tl)) => {
                    p.text_centered(cell, tl, text_col, scale_factor);
                }
                (None, None) => {}
            }
        };

        let mut p = ui.painter();
        p.fill(rect, Corner::Capsule, track_c);
        let outside = p.add_mask(thumb, Corner::Capsule, true, Feather::default());
        p.with_mask(outside, |p| {
            for (i, c) in cells.iter().enumerate() {
                draw_cell_content(p, *c, i, texts[i].0.as_ref(), quiet_c, quiet_c, 1.0);
            }
        });
        p.fill(
            thumb,
            Corner::Capsule,
            knob.fade(lerp(rest_fade, clear, lift)),
        );
        let inside = p.add_mask(thumb, Corner::Capsule, false, Feather::default());
        p.with_mask(inside, |p| {
            for (i, c) in cells.iter().enumerate() {
                draw_cell_content(
                    p,
                    *c,
                    i,
                    texts[i].1.as_ref(),
                    selected_icon_c,
                    selected_text_c,
                    grow,
                );
            }
        });
        p.glass(&glass);
        ui.focus_ring(r.id, rect, Corner::Capsule);
        r
    }
}

impl Ui<'_> {
    /// Adds a segmented control that sets `selected` to the index of the
    /// chosen label.
    pub fn segmented(&mut self, selected: &mut usize, labels: &[&str]) -> Response {
        self.add(Segmented::new(selected, labels))
    }
}
