use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::{
    colour::{self, FrameFilter, NameList, Vision},
    theme::{Fonts, Theme},
};

/// What the user is pointing at, in buffer pixels of one output.
#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub cursor: (f32, f32),
    /// Drag start; a drag of more than a pixel samples the whole rectangle.
    pub anchor: Option<(f32, f32)>,
    /// Edge of the hover sample square, in buffer pixels (odd).
    pub hover_size: u32,
}

impl Selection {
    pub fn rect(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let clampx = |v: f32| (v.max(0.0) as u32).min(w.saturating_sub(1));
        let clampy = |v: f32| (v.max(0.0) as u32).min(h.saturating_sub(1));
        match self.anchor {
            Some(a) if (a.0 - self.cursor.0).abs() >= 2.0 || (a.1 - self.cursor.1).abs() >= 2.0 => {
                let (x0, x1) = (clampx(a.0.min(self.cursor.0)), clampx(a.0.max(self.cursor.0)));
                let (y0, y1) = (clampy(a.1.min(self.cursor.1)), clampy(a.1.max(self.cursor.1)));
                (x0, y0, x1 - x0 + 1, y1 - y0 + 1)
            }
            _ => {
                let r = self.hover_size / 2;
                let cx = clampx(self.cursor.0);
                let cy = clampy(self.cursor.1);
                let x0 = cx.saturating_sub(r);
                let y0 = cy.saturating_sub(r);
                let x1 = (cx + r).min(w - 1);
                let y1 = (cy + r).min(h - 1);
                (x0, y0, x1 - x0 + 1, y1 - y0 + 1)
            }
        }
    }

    pub fn is_area(&self) -> bool {
        matches!(self.anchor, Some(a) if (a.0 - self.cursor.0).abs() >= 2.0 || (a.1 - self.cursor.1).abs() >= 2.0)
    }
}

pub struct Sample {
    pub colour: [u8; 3],
    /// Up to three most common colours in an area, with their share.
    pub dominant: Vec<([u8; 3], f32)>,
    pub rect: (u32, u32, u32, u32),
}

pub fn pixel(p: &Pixmap, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * p.width() + x) * 4) as usize;
    let d = p.data();
    [d[i], d[i + 1], d[i + 2]]
}

pub fn sample(shot: &Pixmap, sel: &Selection) -> Sample {
    let rect = sel.rect(shot.width(), shot.height());
    let (x0, y0, w, h) = rect;
    let mut sum = [0u64; 3];
    let mut bins = vec![(0u32, [0u64; 3]); 4096];
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let c = pixel(shot, x, y);
            for k in 0..3 {
                sum[k] += c[k] as u64;
            }
            let b = ((c[0] as usize >> 4) << 8) | ((c[1] as usize >> 4) << 4) | (c[2] as usize >> 4);
            bins[b].0 += 1;
            for k in 0..3 {
                bins[b].1[k] += c[k] as u64;
            }
        }
    }
    let n = (w * h) as u64;
    let colour = sum.map(|s| (s / n) as u8);
    let mut dominant = Vec::new();
    if sel.is_area() {
        let mut ranked: Vec<_> = bins.into_iter().filter(|b| b.0 > 0).collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0));
        for (count, s) in ranked.into_iter().take(3) {
            dominant.push((s.map(|v| (v / count as u64) as u8), count as f32 / n as f32));
        }
    }
    Sample { colour, dominant, rect }
}

pub fn filter_frame(src: &Pixmap, v: Vision, severity: f32) -> Pixmap {
    let mut out = src.clone();
    if v == Vision::Normal {
        return out;
    }
    let f = FrameFilter::new(v, severity);
    for px in out.data_mut().chunks_exact_mut(4) {
        let c = f.apply([px[0], px[1], px[2]]);
        px[..3].copy_from_slice(&c);
    }
    out
}

fn col(c: [u8; 3], a: f32) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8)
}

fn paint(c: [u8; 3], a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(col(c, a));
    p.anti_alias = false;
    p
}

fn fill(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, c: [u8; 3], a: f32) {
    if let Some(r) = Rect::from_xywh(x, y, w.max(0.0), h.max(0.0)) {
        pm.fill_rect(r, &paint(c, a), Transform::identity(), None);
    }
}

fn outline(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, width: f32, c: [u8; 3], a: f32) {
    let t = width;
    fill(pm, x, y, w, t, c, a);
    fill(pm, x, y + h - t, w, t, c, a);
    fill(pm, x, y + t, t, h - 2.0 * t, c, a);
    fill(pm, x + w - t, y + t, t, h - 2.0 * t, c, a);
}

fn line(pm: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: [u8; 3], a: f32) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    if let Some(path) = pb.finish() {
        let stroke = Stroke { width, ..Default::default() };
        pm.stroke_path(&path, &paint(c, a), &stroke, Transform::identity(), None);
    }
}

/// Text measured and drawn with optional extra tracking, like the website's
/// letter-spaced labels.
pub struct Text<'a> {
    pub font: &'a FontArc,
    pub px: f32,
    pub tracking: f32,
}

impl Text<'_> {
    pub fn width(&self, s: &str) -> f32 {
        let f = self.font.as_scaled(PxScale::from(self.px));
        let mut w = 0.0;
        let mut prev = None;
        for ch in s.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                w += f.kern(p, id);
            }
            w += f.h_advance(id) + self.tracking;
            prev = Some(id);
        }
        (w - self.tracking).max(0.0)
    }

    pub fn ascent(&self) -> f32 {
        self.font.as_scaled(PxScale::from(self.px)).ascent()
    }

    /// Draws with the top of the line at y; returns the advance.
    pub fn draw(&self, pm: &mut Pixmap, s: &str, x: f32, y: f32, c: [u8; 3], a: f32) -> f32 {
        let f = self.font.as_scaled(PxScale::from(self.px));
        let base = y + f.ascent();
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let mut cx = x;
        let mut prev = None;
        for ch in s.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                cx += f.kern(p, id);
            }
            let g = id.with_scale_and_position(PxScale::from(self.px), point(cx, base));
            if let Some(og) = self.font.outline_glyph(g) {
                let b = og.px_bounds();
                let data = pm.data_mut();
                og.draw(|gx, gy, cov| {
                    let px = b.min.x as i32 + gx as i32;
                    let py = b.min.y as i32 + gy as i32;
                    if px < 0 || py < 0 || px >= pw || py >= ph {
                        return;
                    }
                    let i = ((py * pw + px) * 4) as usize;
                    let k = (cov * a).clamp(0.0, 1.0);
                    for j in 0..3 {
                        data[i + j] = (c[j] as f32 * k + data[i + j] as f32 * (1.0 - k)) as u8;
                    }
                    data[i + 3] = data[i + 3].max((k * 255.0) as u8);
                });
            }
            cx += f.h_advance(id) + self.tracking;
            prev = Some(id);
        }
        cx - x
    }

    /// Cuts the string to fit, with an ellipsis.
    pub fn fit(&self, s: &str, max: f32) -> String {
        if self.width(s) <= max {
            return s.to_string();
        }
        let mut t: String = s.to_string();
        while !t.is_empty() && self.width(&format!("{t}…")) > max {
            t.pop();
        }
        format!("{}…", t.trim_end())
    }
}

pub struct Options {
    pub list: NameList,
    pub severity: f32,
    pub vision: Vision,
}

pub struct Frame<'a> {
    pub base: &'a Pixmap,
    /// The true colours, for sampling: the base may be a simulation.
    pub truth: &'a Pixmap,
    pub sel: Option<Selection>,
    /// Logical to buffer pixels.
    pub u: f32,
}

pub fn render(out: &mut Pixmap, fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) {
    out.data_mut().copy_from_slice(fr.base.data());
    let u = fr.u;
    let (w, h) = (out.width() as f32, out.height() as f32);
    let label = |px: f32| Text { font: &fonts.label, px: px * u, tracking: 0.12 * px * u };

    // frame tag, top left, as on the website's hero
    let tag = match opt.vision {
        Vision::Normal => "HUEPICK // OPERATING".to_string(),
        v => format!("HUEPICK // VIEWING AS {}", v.label().to_uppercase()),
    };
    let t = label(11.0);
    fill(out, 0.0, 0.0, w, 1.0 * u, theme.primary, 0.9);
    let tw = t.width(&tag);
    fill(out, 12.0 * u, 6.0 * u, tw + 12.0 * u, 18.0 * u, theme.background, 0.75);
    t.draw(out, &tag, 18.0 * u, 10.0 * u, theme.on_surface_variant, 1.0);

    let Some(sel) = fr.sel else { return };
    let s = sample(fr.truth, &sel);
    let (rx, ry, rw, rh) = (s.rect.0 as f32, s.rect.1 as f32, s.rect.2 as f32, s.rect.3 as f32);

    // dim everything but the sample
    let dim = 0.38;
    fill(out, 0.0, 0.0, w, ry, theme.background, dim);
    fill(out, 0.0, ry + rh, w, h - ry - rh, theme.background, dim);
    fill(out, 0.0, ry, rx, rh, theme.background, dim);
    fill(out, rx + rw, ry, w - rx - rw, rh, theme.background, dim);

    // crosshair strips across the output, faint
    let (cx, cy) = sel.cursor;
    line(out, 0.0, cy + 0.5, rx - 4.0 * u, cy + 0.5, 1.0, theme.primary, 0.35);
    line(out, rx + rw + 4.0 * u, cy + 0.5, w, cy + 0.5, 1.0, theme.primary, 0.35);
    line(out, cx + 0.5, 0.0, cx + 0.5, ry - 4.0 * u, 1.0, theme.primary, 0.35);
    line(out, cx + 0.5, ry + rh + 4.0 * u, cx + 0.5, h, 1.0, theme.primary, 0.35);

    // the sample, at least a visible square, with bracket corners
    let pad = 3.0 * u;
    let (bx, by, bw, bh) = (rx - pad, ry - pad, rw + 2.0 * pad, rh + 2.0 * pad);
    let (bx, by, bw, bh) = if bw < 18.0 * u {
        let g = (18.0 * u - bw) / 2.0;
        (bx - g, by - g, bw + 2.0 * g, bh + 2.0 * g)
    } else {
        (bx, by, bw, bh)
    };
    outline(out, bx, by, bw, bh, 1.0 * u.max(1.0), theme.primary, 0.55);
    let k = (8.0 * u).min(bw / 2.0);
    let t2 = 2.0 * u.max(1.0);
    for (x, y, dx, dy) in [(bx, by, 1.0, 1.0), (bx + bw, by, -1.0, 1.0), (bx, by + bh, 1.0, -1.0), (bx + bw, by + bh, -1.0, -1.0)] {
        let x0 = if dx > 0.0 { x - t2 } else { x - k };
        let y0 = if dy > 0.0 { y - t2 } else { y - k };
        fill(out, x0, if dy > 0.0 { y - t2 } else { y }, k + t2, t2, theme.primary, 1.0);
        fill(out, if dx > 0.0 { x - t2 } else { x }, y0, t2, k + t2, theme.primary, 1.0);
    }
    let fig = if sel.is_area() {
        format!("FIG. 02 // AREA {}×{}", s.rect.2, s.rect.3)
    } else {
        format!("FIG. 01 // {}PX", s.rect.2)
    };
    let tf = label(11.0);
    tf.draw(out, &fig, bx, by - 14.0 * u, theme.on_surface_variant, 1.0);

    card(out, fr, &s, &sel, (bx, by, bw, bh), theme, fonts, opt);
}

#[allow(clippy::too_many_arguments)]
fn card(out: &mut Pixmap, fr: &Frame, s: &Sample, sel: &Selection, b: (f32, f32, f32, f32), theme: &Theme, fonts: &Fonts, opt: &Options) {
    let u = fr.u;
    let (w, h) = (out.width() as f32, out.height() as f32);
    let label = |px: f32| Text { font: &fonts.label, px: px * u, tracking: 0.12 * px * u };
    let body = |px: f32| Text { font: &fonts.body, px: px * u, tracking: 0.0 };

    let named = colour::nearest(s.colour, opt.list);
    let cw = 348.0 * u;
    let pad = 14.0 * u;
    let inner = cw - 2.0 * pad;
    let rows_area = if s.dominant.is_empty() { 0.0 } else { 26.0 * u + s.dominant.len() as f32 * 24.0 * u };
    let ch = 20.0 * u + pad + 30.0 * u + 18.0 * u + 12.0 * u + 96.0 * u + 18.0 * u + 26.0 * u + 4.0 * 24.0 * u + rows_area + 26.0 * u;

    // hug the sample: right of it, else left, top edges aligned, kept on screen
    let gap = 10.0 * u;
    let mut x = b.0 + b.2 + gap;
    if x + cw > w - 8.0 * u {
        x = b.0 - gap - cw;
    }
    x = x.clamp(8.0 * u, (w - cw - 8.0 * u).max(8.0 * u));
    let y = b.1.clamp(30.0 * u, (h - ch - 8.0 * u).max(8.0 * u));

    // leader from the sample corner to the card
    let lx = if x > b.0 { b.0 + b.2 } else { b.0 };
    let cx = if x > b.0 { x } else { x + cw };
    line(out, lx, b.1, cx, y + 8.0 * u, 1.0 * u.max(1.0), theme.primary, 0.8);

    fill(out, x, y, cw, ch, theme.surface, 0.95);
    let mut sy = y + 20.0 * u;
    while sy < y + ch {
        fill(out, x, sy, cw, 1.0, theme.on_surface, 0.025);
        sy += 3.0 * u;
    }
    outline(out, x, y, cw, ch, 1.0 * u.max(1.0), theme.outline, 1.0);

    // header strip with the meter stripes
    fill(out, x, y, cw, 20.0 * u, theme.primary, 1.0);
    let head = format!("SAMPLE // 0X{}", colour::hex(s.colour)[1..].to_uppercase());
    label(11.0).draw(out, &head, x + 10.0 * u, y + 4.0 * u, theme.on_primary, 1.0);
    let mut sx = x + cw - 10.0 * u - 70.0 * u;
    while sx < x + cw - 10.0 * u {
        fill(out, sx, y + 7.0 * u, 2.0 * u, 6.0 * u, theme.on_primary, 1.0);
        sx += 7.0 * u;
    }

    let mut cy = y + 20.0 * u + pad;
    let name = body(24.0);
    let nm = name.fit(named.name, inner);
    name.draw(out, &nm, x + pad, cy, theme.on_surface, 1.0);
    cy += 30.0 * u;
    let plain = format!(
        "{} · ΔE {:.1} · REF {}",
        colour::plain_description(s.colour).to_uppercase(),
        named.delta_e,
        colour::hex(named.rgb).to_uppercase()
    );
    label(11.0).draw(out, &plain, x + pad, cy, theme.on_surface_variant, 1.0);
    cy += 18.0 * u + 12.0 * u;

    // loupe over the view as it is shown (simulated when a vision mode is on)
    let n = 11i32;
    let cell = 96.0 * u / n as f32;
    let (px, py) = (sel.cursor.0 as i32, sel.cursor.1 as i32);
    for j in 0..n {
        for i in 0..n {
            let sx = (px + i - n / 2).clamp(0, fr.base.width() as i32 - 1) as u32;
            let sy = (py + j - n / 2).clamp(0, fr.base.height() as i32 - 1) as u32;
            let c = pixel(fr.base, sx, sy);
            fill(out, x + pad + i as f32 * cell, cy + j as f32 * cell, cell, cell, c, 1.0);
        }
    }
    outline(out, x + pad, cy, 96.0 * u, 96.0 * u, 1.0 * u.max(1.0), theme.outline, 1.0);
    let mid = n as f32 / 2.0 - 0.5;
    outline(out, x + pad + mid * cell, cy + mid * cell, cell, cell, 1.0 * u.max(1.0), theme.primary, 1.0);

    // swatch and values
    let vx = x + pad + 96.0 * u + 12.0 * u;
    fill(out, vx, cy, 36.0 * u, 96.0 * u, s.colour, 1.0);
    outline(out, vx, cy, 36.0 * u, 96.0 * u, 1.0 * u.max(1.0), theme.outline, 1.0);
    let tx = vx + 36.0 * u + 12.0 * u;
    let [hh, hs, hl] = colour::hsl(s.colour);
    let [ol, oc, oh] = colour::oklch(s.colour);
    let rows = [
        ("HEX", colour::hex(s.colour).to_uppercase()),
        ("RGB", format!("{} {} {}", s.colour[0], s.colour[1], s.colour[2])),
        ("HSL", format!("{hh:.0} {hs:.0}% {hl:.0}%")),
        ("OKLCH", format!("{ol:.2} {oc:.2} {oh:.0}")),
    ];
    let mut ry = cy + 6.0 * u;
    for (k, v) in rows {
        label(11.0).draw(out, k, tx, ry, theme.on_surface_variant, 1.0);
        label(11.0).draw(out, &v, tx + 50.0 * u, ry, theme.on_surface, 1.0);
        ry += 24.0 * u;
    }
    cy += 96.0 * u + 18.0 * u;

    // how each type of colour vision sees it
    section(out, &label(11.0), "LAYER:02 // VISION", x + pad, cy, inner, u, theme);
    cy += 26.0 * u;
    for v in Vision::DEFICIENT {
        let sim = colour::simulate(s.colour, v, opt.severity);
        let sn = colour::nearest(sim, opt.list);
        let active = v == opt.vision;
        fill(out, x + pad, cy, 18.0 * u, 18.0 * u, sim, 1.0);
        outline(out, x + pad, cy, 18.0 * u, 18.0 * u, 1.0 * u.max(1.0), if active { theme.primary } else { theme.outline }, 1.0);
        label(11.0).draw(out, &v.label().to_uppercase(), x + pad + 28.0 * u, cy + 3.0 * u, if active { theme.primary } else { theme.on_surface_variant }, 1.0);
        let t = body(14.0);
        let txt = t.fit(&format!("{} · {}", sn.name, colour::plain_description(sim)), inner - 110.0 * u);
        t.draw(out, &txt, x + pad + 104.0 * u, cy + 1.0 * u, theme.on_surface, 1.0);
        cy += 24.0 * u;
    }

    if !s.dominant.is_empty() {
        cy += 2.0 * u;
        section(out, &label(11.0), "LAYER:03 // MOST OF THE AREA", x + pad, cy, inner, u, theme);
        cy += 26.0 * u;
        for (c, share) in &s.dominant {
            let dn = colour::nearest(*c, opt.list);
            fill(out, x + pad, cy, 18.0 * u, 18.0 * u, *c, 1.0);
            outline(out, x + pad, cy, 18.0 * u, 18.0 * u, 1.0 * u.max(1.0), theme.outline, 1.0);
            label(11.0).draw(out, &format!("{:>3.0}%", share * 100.0), x + pad + 28.0 * u, cy + 3.0 * u, theme.on_surface_variant, 1.0);
            let t = body(14.0);
            let txt = t.fit(&format!("{} · {}", dn.name, colour::hex(*c)), inner - 110.0 * u);
            t.draw(out, &txt, x + pad + 104.0 * u, cy + 1.0 * u, theme.on_surface, 1.0);
            cy += 24.0 * u;
        }
    }

    let foot = format!(
        "X {} Y {} · TAB VIEW · SCROLL SIZE · ESC",
        sel.cursor.0 as u32, sel.cursor.1 as u32
    );
    let tf = label(11.0);
    let fw = tf.width(&foot);
    tf.draw(out, &foot, x + cw - pad - fw, y + ch - 16.0 * u, theme.on_surface_variant, 0.9);
}

fn section(out: &mut Pixmap, t: &Text, name: &str, x: f32, y: f32, w: f32, u: f32, theme: &Theme) {
    let tw = t.draw(out, name, x, y, theme.primary, 1.0);
    let ly = y + t.ascent() * 0.6;
    fill(out, x + tw + 8.0 * u, ly, w - tw - 8.0 * u, 1.0 * u.max(1.0), theme.outline, 1.0);
}
