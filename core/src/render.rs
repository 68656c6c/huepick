use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use tiny_skia::{Color, FillRule, FilterQuality, Paint, PathBuilder, Pattern, Pixmap, Rect, SpreadMode, Stroke, Transform};

use crate::{
    colour::{self, CopyFormat, FrameFilter, NameList, Vision},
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

    /// Height of a capital letter, for centring text on things beside it.
    pub fn cap_height(&self) -> f32 {
        let g = self.font.glyph_id('H').with_scale(PxScale::from(self.px));
        self.font.outline_glyph(g).map_or(self.px * 0.7, |o| o.px_bounds().height())
    }

    /// Draws with the middle of its capitals at `mid`; returns the advance.
    pub fn draw_mid(&self, pm: &mut Pixmap, s: &str, x: f32, mid: f32, c: [u8; 3], a: f32) -> f32 {
        self.draw(pm, s, x, mid - self.ascent() + self.cap_height() / 2.0, c, a)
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
    /// noctalia's shell.corner_radius_scale
    pub radius_scale: f32,
    /// Marked on the card; what a pick copies.
    pub copy: CopyFormat,
    /// The key reference is up, over the overlay.
    pub keys: bool,
    /// The pointer is on the key reference's close button.
    pub keys_hover: bool,
}

pub struct Frame<'a> {
    pub base: &'a Pixmap,
    /// `base` under the dimming around a sample, from `dim_frame`.
    pub dimmed: &'a Pixmap,
    /// The true colours, for sampling: the base may be a simulation.
    pub truth: &'a Pixmap,
    pub sel: Option<Selection>,
    /// Logical to buffer pixels.
    pub u: f32,
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    // cubic approximation of a quarter circle
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn fill_round(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
    if let Some(p) = rounded(x, y, w, h, r) {
        let mut paint = paint(c, a);
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn stroke_round(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: [u8; 3], a: f32) {
    let hw = width / 2.0;
    if let Some(p) = rounded(x + hw, y + hw, w - width, h - width, r - hw) {
        let mut paint = paint(c, a);
        paint.anti_alias = true;
        let stroke = Stroke { width, ..Default::default() };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

/// A rounded swatch with a hairline border, so dark colours still show an edge.
fn swatch(pm: &mut Pixmap, x: f32, y: f32, s: f32, r: f32, c: [u8; 3], theme: &Theme, u: f32) {
    fill_round(pm, x, y, s, s, r, c, 1.0);
    stroke_round(pm, x, y, s, s, r, u.max(1.0), theme.outline, 1.0);
}

/// A region of the frame, in buffer pixels: x, y, width, height.
pub type Region = (i32, i32, i32, i32);

/// Bounds of a float rectangle, two pixels wider on each side for antialiasing.
fn rect(x: f32, y: f32, w: f32, h: f32) -> Region {
    let (x0, y0) = ((x - 2.0).floor() as i32, (y - 2.0).floor() as i32);
    (x0, y0, (x + w + 2.0).ceil() as i32 - x0, (y + h + 2.0).ceil() as i32 - y0)
}

const DIM: f32 = 0.35;

/// The view as it looks around a sample. It changes only with the view, so a
/// frame copies it instead of blending the whole screen again.
pub fn dim_frame(base: &Pixmap, theme: &Theme) -> Pixmap {
    let mut out = base.clone();
    let (w, h) = (out.width() as f32, out.height() as f32);
    fill(&mut out, 0.0, 0.0, w, h, theme.background, DIM);
    out
}

/// Copies `r` of `src` into `out`, clipped to the frame.
fn restore(out: &mut Pixmap, src: &Pixmap, r: Region) {
    let (w, h) = (out.width() as i32, out.height() as i32);
    let (x0, y0) = (r.0.clamp(0, w), r.1.clamp(0, h));
    let (x1, y1) = ((r.0 + r.2).clamp(0, w), (r.1 + r.3).clamp(0, h));
    if x0 >= x1 {
        return;
    }
    let stride = w as usize * 4;
    for y in y0 as usize..y1 as usize {
        let span = y * stride + x0 as usize * 4..y * stride + x1 as usize * 4;
        out.data_mut()[span.clone()].copy_from_slice(&src.data()[span]);
    }
}

/// Draws the whole frame. Returns the regions that differ from the plain
/// background, for `render_over`.
pub fn render(out: &mut Pixmap, fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
    let bg = if fr.sel.is_some() { fr.dimmed } else { fr.base };
    out.data_mut().copy_from_slice(bg.data());
    draw(out, fr, theme, fonts, opt)
}

/// Draws a frame over the previous one, whose regions were `prev`. Both must
/// share the view and both have a selection or neither. Returns this frame's
/// regions; every pixel that changed lies in these or in `prev`.
pub fn render_over(out: &mut Pixmap, prev: &[Region], fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
    let bg = if fr.sel.is_some() { fr.dimmed } else { fr.base };
    for r in prev {
        restore(out, bg, *r);
    }
    draw(out, fr, theme, fonts, opt)
}

fn draw(out: &mut Pixmap, fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
    let mut drawn = Vec::new();
    let u = fr.u;
    let rad = opt.radius_scale;
    let (w, h) = (out.width() as f32, out.height() as f32);
    let bold = |px: f32| Text { font: &fonts.bold, px: px * u, tracking: 0.0 };

    // a simulated view says so, in a pill like noctalia's toasts
    if opt.vision != Vision::Normal {
        let t = bold(14.0);
        let msg = format!("Viewing as {}", vision_name(opt.vision));
        let tw = t.width(&msg);
        let (px, py) = (16.0 * u, 16.0 * u);
        drawn.push(rect(px, py, tw + 32.0 * u, 36.0 * u));
        fill_round(out, px, py, tw + 32.0 * u, 36.0 * u, 18.0 * u * rad, theme.surface, 0.96);
        stroke_round(out, px, py, tw + 32.0 * u, 36.0 * u, 18.0 * u * rad, u.max(1.0), theme.outline, 1.0);
        t.draw_mid(out, &msg, px + 16.0 * u, py + 18.0 * u, theme.primary, 1.0);
    }

    let Some(sel) = fr.sel else {
        overlay_keys(out, &mut drawn, theme, fonts, opt, u);
        return drawn;
    };
    let s = sample(fr.truth, &sel);
    let (rx, ry, rw, rh) = (s.rect.0 as f32, s.rect.1 as f32, s.rect.2 as f32, s.rect.3 as f32);

    // the sample itself stays undimmed
    restore(out, fr.base, (s.rect.0 as i32, s.rect.1 as i32, s.rect.2 as i32, s.rect.3 as i32));

    // The accent from 68656c6c.com: bracket corners and a figure tag on the sample.
    let pad = 3.0 * u;
    let (bx, by, bw, bh) = (rx - pad, ry - pad, rw + 2.0 * pad, rh + 2.0 * pad);
    let (bx, by, bw, bh) = if bw < 18.0 * u {
        let g = (18.0 * u - bw) / 2.0;
        (bx - g, by - g, bw + 2.0 * g, bh + 2.0 * g)
    } else {
        (bx, by, bw, bh)
    };
    outline(out, bx, by, bw, bh, u.max(1.0), theme.primary, 0.5);
    let t2 = 2.0 * u.max(1.0);
    corners(out, (bx, by, bw, bh), (8.0 * u).min(bw / 2.0), t2, theme.primary);
    let fig = if sel.is_area() {
        format!("FIG. 02 // {}×{}", s.rect.2, s.rect.3)
    } else {
        format!("FIG. 01 // {}PX", s.rect.2)
    };
    let tf = Text { font: &fonts.label, px: 11.0 * u, tracking: 1.3 * u };
    let fy = if by > 20.0 * u { by - 16.0 * u } else { by + bh + 6.0 * u };
    let fw = tf.draw(out, &fig, bx, fy, theme.primary, 0.9);
    drawn.push(rect(bx - t2, by - t2, bw + 2.0 * t2, bh + 2.0 * t2));
    drawn.push(rect(bx, fy, fw, 20.0 * u));

    drawn.push(card(out, fr, &s, &sel, (bx, by, bw, bh), theme, fonts, opt));

    // the crosshair runs over the card, broken only around the sample
    let (cx, cy) = sel.cursor;
    drawn.push(rect(0.0, cy, w, 1.0));
    drawn.push(rect(cx, 0.0, 1.0, h));
    line(out, 0.0, cy + 0.5, rx - 4.0 * u, cy + 0.5, 1.0, theme.primary, 0.3);
    line(out, rx + rw + 4.0 * u, cy + 0.5, w, cy + 0.5, 1.0, theme.primary, 0.3);
    line(out, cx + 0.5, 0.0, cx + 0.5, ry - 4.0 * u, 1.0, theme.primary, 0.3);
    line(out, cx + 0.5, ry + rh + 4.0 * u, cx + 0.5, h, 1.0, theme.primary, 0.3);
    overlay_keys(out, &mut drawn, theme, fonts, opt, u);
    drawn
}

fn overlay_keys(out: &mut Pixmap, drawn: &mut Vec<Region>, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) {
    if opt.keys {
        let (x, y) = overlay_keys_at(out.width(), u);
        drawn.push(keys(out, x, y, None, opt.keys_hover, theme, fonts, opt, u).bounds);
    }
}

fn vision_name(v: Vision) -> &'static str {
    match v {
        Vision::Normal => "normal vision",
        Vision::Protan => "protan, red-weak",
        Vision::Deutan => "deutan, green-weak",
        Vision::Tritan => "tritan, blue-weak",
        Vision::Achroma => "no colour",
    }
}

fn vision_label(v: Vision) -> &'static str {
    match v {
        Vision::Normal => "Normal",
        Vision::Protan => "Protan",
        Vision::Deutan => "Deutan",
        Vision::Tritan => "Tritan",
        Vision::Achroma => "Greyscale",
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn card(out: &mut Pixmap, fr: &Frame, s: &Sample, sel: &Selection, b: (f32, f32, f32, f32), theme: &Theme, fonts: &Fonts, opt: &Options) -> Region {
    let u = fr.u;
    let rad = opt.radius_scale;
    let (w, h) = (out.width() as f32, out.height() as f32);
    let body = |px: f32| Text { font: &fonts.body, px: px * u, tracking: 0.0 };
    let bold = |px: f32| Text { font: &fonts.bold, px: px * u, tracking: 0.0 };

    let named = colour::nearest(s.colour, opt.list);
    let cw = 404.0 * u;
    let pad = 16.0 * u;
    let inner = cw - 2.0 * pad;
    let gap = 10.0 * u;
    let r_panel = 16.0 * u * rad;
    let r_card = 12.0 * u * rad;
    let r_small = 6.0 * u * rad;

    let head_h = 52.0 * u;
    let values_h = 2.0 * 12.0 * u + 96.0 * u;
    let row = 30.0 * u;
    let vision_h = 12.0 * u + 22.0 * u + 4.0 * row + 6.0 * u;
    let area_h = if s.dominant.is_empty() { 0.0 } else { gap + 12.0 * u + 22.0 * u + s.dominant.len() as f32 * row + 6.0 * u };
    let ch = pad + head_h + gap + values_h + gap + vision_h + area_h + pad;

    // Hangs off the square's bottom right corner; it flips left at the right
    // edge and slides up at the bottom, over the crosshair if it must.
    let mut x = b.0 + b.2 + 14.0 * u;
    if x + cw > w - 8.0 * u {
        x = b.0 - 14.0 * u - cw;
    }
    x = x.clamp(8.0 * u, (w - cw - 8.0 * u).max(8.0 * u));
    let y = (b.1 + b.3 + 14.0 * u).clamp(8.0 * u, (h - ch - 8.0 * u).max(8.0 * u));

    // soft shadow, then the panel
    for i in 1..=6 {
        let g = i as f32 * 2.0 * u;
        fill_round(out, x - g, y - g + 4.0 * u, cw + 2.0 * g, ch + 2.0 * g, r_panel + g, [0, 0, 0], 0.035);
    }
    fill_round(out, x, y, cw, ch, r_panel, theme.surface, 1.0);
    stroke_round(out, x, y, cw, ch, r_panel, u.max(1.0), theme.outline, 1.0);

    // header: swatch tile, name, description, hex chip
    let (ix, mut cy) = (x + pad, y + pad);
    swatch(out, ix, cy, head_h, r_card, s.colour, theme, u);
    let tx = ix + head_h + 12.0 * u;
    let chip = bold(14.0);
    let hex = colour::hex(s.colour).to_uppercase();
    let chip_w = chip.width(&hex) + 20.0 * u;
    let name_w = x + cw - pad - chip_w - 10.0 * u - tx;
    let title = bold(20.0);
    let nm = title.fit(named.name, name_w);
    title.draw(out, &nm, tx, cy + 4.0 * u, theme.on_surface, 1.0);
    let sub = body(14.0);
    let desc = sub.fit(
        &format!(
            "{} · ΔE {:.1} · {}",
            capitalise(&colour::plain_description(s.colour)),
            named.delta_e,
            match (s.rect.2, s.rect.3) {
                (1, 1) => "1 px".to_string(),
                (w, h) => format!("{w}×{h} px average"),
            }
        ),
        inner - head_h - 12.0 * u,
    );
    sub.draw(out, &desc, tx, cy + 30.0 * u, theme.on_surface_variant, 1.0);
    let chx = x + cw - pad - chip_w;
    fill_round(out, chx, cy + 2.0 * u, chip_w, 26.0 * u, r_small, theme.primary, 1.0);
    chip.draw_mid(out, &hex, chx + 10.0 * u, cy + 15.0 * u, theme.on_primary, 1.0);
    cy += head_h + gap;

    // values card: loupe and the colour in each notation
    fill_round(out, ix, cy, inner, values_h, r_card, theme.surface, 1.0);
    stroke_round(out, ix, cy, inner, values_h, r_card, u.max(1.0), theme.outline, 1.0);
    let (lx, ly, ls) = (ix + 12.0 * u, cy + 12.0 * u, 96.0 * u);
    let n = 11i32;
    let cell = ls / n as f32;
    if let Some(mut lp) = Pixmap::new(ls.ceil() as u32, ls.ceil() as u32) {
        let (px, py) = (sel.cursor.0 as i32, sel.cursor.1 as i32);
        for j in 0..n {
            for i in 0..n {
                let sx = (px + i - n / 2).clamp(0, fr.base.width() as i32 - 1) as u32;
                let sy = (py + j - n / 2).clamp(0, fr.base.height() as i32 - 1) as u32;
                fill(&mut lp, i as f32 * cell, j as f32 * cell, cell + 1.0, cell + 1.0, pixel(fr.base, sx, sy), 1.0);
            }
        }
        let mid = (n / 2) as f32 * cell;
        outline(&mut lp, mid, mid, cell, cell, u.max(1.0), theme.on_surface, 1.0);
        if let Some(p) = rounded(lx, ly, ls, ls, r_small) {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.shader = Pattern::new(lp.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1.0, Transform::from_translate(lx, ly));
            out.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
        stroke_round(out, lx, ly, ls, ls, r_small, u.max(1.0), theme.outline, 1.0);
    }
    let vx = lx + ls + 16.0 * u;
    let [hh, hs, hl] = colour::hsl(s.colour);
    let [ol, oc, oh] = colour::oklch(s.colour);
    let rows = [
        ("Hex", colour::hex(s.colour).to_uppercase()),
        ("RGB", format!("{}, {}, {}", s.colour[0], s.colour[1], s.colour[2])),
        ("HSL", format!("{hh:.0}°, {hs:.0}%, {hl:.0}%")),
        ("OKLCH", format!("{ol:.2} {oc:.2} {oh:.0}°")),
    ];
    let (kt, vt) = (body(12.0), body(14.0));
    let mut ry = ly + 2.0 * u;
    for ((k, v), fmt) in rows.into_iter().zip(CopyFormat::ALL) {
        if fmt == opt.copy {
            // a tint and a word, so the choice does not rest on colour alone
            fill_round(out, vx - 6.0 * u, ry - 3.0 * u, ix + inner - vx, 22.0 * u, r_small, theme.primary, 0.16);
            let tag = "COPY";
            kt.draw_mid(out, tag, ix + inner - 14.0 * u - kt.width(tag), ry + 8.0 * u, theme.primary, 1.0);
        }
        kt.draw_mid(out, k, vx, ry + 8.0 * u, theme.on_surface_variant, 1.0);
        vt.draw_mid(out, &v, vx + 60.0 * u, ry + 8.0 * u, theme.on_surface, 1.0);
        ry += 24.0 * u;
    }
    cy += values_h + gap;

    // how each type of colour vision sees it
    let section = bold(14.0);
    fill_round(out, ix, cy, inner, vision_h, r_card, theme.surface, 1.0);
    stroke_round(out, ix, cy, inner, vision_h, r_card, u.max(1.0), theme.outline, 1.0);
    section.draw(out, "How it looks", ix + 12.0 * u, cy + 12.0 * u, theme.primary, 1.0);
    let mut ry = cy + 12.0 * u + 22.0 * u;
    for v in Vision::DEFICIENT {
        let sim = colour::simulate(s.colour, v, opt.severity);
        let sn = colour::nearest(sim, opt.list);
        let active = v == opt.vision;
        if active {
            fill_round(out, ix + 6.0 * u, ry - 3.0 * u, inner - 12.0 * u, 26.0 * u, r_small, theme.primary, 0.16);
        }
        swatch(out, ix + 12.0 * u, ry, 20.0 * u, 5.0 * u * rad, sim, theme, u);
        let lt = if active { bold(14.0) } else { body(14.0) };
        lt.draw_mid(out, vision_label(v), ix + 42.0 * u, ry + 10.0 * u, if active { theme.primary } else { theme.on_surface_variant }, 1.0);
        let t = body(14.0);
        let txt = t.fit(&format!("{} · {}", sn.name, colour::plain_description(sim)), inner - 144.0 * u);
        t.draw_mid(out, &txt, ix + 132.0 * u, ry + 10.0 * u, theme.on_surface, 1.0);
        ry += row;
    }
    cy += vision_h;

    if !s.dominant.is_empty() {
        cy += gap;
        fill_round(out, ix, cy, inner, area_h - gap, r_card, theme.surface, 1.0);
        stroke_round(out, ix, cy, inner, area_h - gap, r_card, u.max(1.0), theme.outline, 1.0);
        section.draw(out, "Most of the area", ix + 12.0 * u, cy + 12.0 * u, theme.primary, 1.0);
        let mut ry = cy + 12.0 * u + 22.0 * u;
        for (c, share) in &s.dominant {
            let dn = colour::nearest(*c, opt.list);
            swatch(out, ix + 12.0 * u, ry, 20.0 * u, 5.0 * u * rad, *c, theme, u);
            body(14.0).draw_mid(out, &format!("{:.0}%", share * 100.0), ix + 42.0 * u, ry + 10.0 * u, theme.on_surface_variant, 1.0);
            let t = body(14.0);
            let txt = t.fit(&format!("{} · {}", dn.name, colour::hex(*c).to_uppercase()), inner - 144.0 * u);
            t.draw_mid(out, &txt, ix + 132.0 * u, ry + 10.0 * u, theme.on_surface, 1.0);
            ry += row;
        }
    }

    rect(x - 12.0 * u, y - 8.0 * u, cw + 24.0 * u, ch + 24.0 * u)
}

/// Logical size of the companion chip.
pub const CHIP: (f32, f32) = (248.0, 46.0);

/// The companion's chip: swatch, name, plain description and hex, on a
/// transparent pixmap of `CHIP` times `u`.
pub fn chip(out: &mut Pixmap, c: [u8; 3], theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) {
    out.fill(Color::TRANSPARENT);
    let (w, h) = (CHIP.0 * u, CHIP.1 * u);
    let m = 2.0 * u;
    let r = 12.0 * u * opt.radius_scale;
    fill_round(out, 0.0, m, w, h - 2.0 * m, r + m, [0, 0, 0], 0.12);
    fill_round(out, m, m, w - 2.0 * m, h - 2.0 * m, r, theme.surface, 0.97);
    stroke_round(out, m, m, w - 2.0 * m, h - 2.0 * m, r, u.max(1.0), theme.outline, 1.0);

    let s = h - 2.0 * m - 16.0 * u;
    let (sx, sy) = (m + 8.0 * u, m + 8.0 * u);
    swatch(out, sx, sy, s, 8.0 * u * opt.radius_scale, c, theme, u);

    let tx = sx + s + 10.0 * u;
    let max = w - m - 10.0 * u - tx;
    let named = colour::nearest(c, opt.list);
    let title = Text { font: &fonts.bold, px: 14.0 * u, tracking: 0.0 };
    // two lines centred as a pair on the swatch
    title.draw_mid(out, &title.fit(named.name, max), tx, sy + s / 2.0 - 7.5 * u, theme.on_surface, 1.0);
    let sub = Text { font: &fonts.body, px: 12.0 * u, tracking: 0.0 };
    let line = format!("{} · {}", colour::plain_description(c), colour::hex(c).to_uppercase());
    sub.draw_mid(out, &sub.fit(&line, max), tx, sy + s / 2.0 + 8.0 * u, theme.on_surface_variant, 1.0);
}

/// The bracket corners from 68656c6c.com around (x, y, w, h): arms of `k`,
/// `t` thick, just outside the box.
fn corners(out: &mut Pixmap, (bx, by, bw, bh): (f32, f32, f32, f32), k: f32, t: f32, c: [u8; 3]) {
    for (x, y, dx, dy) in [(bx, by, 1.0, 1.0), (bx + bw, by, -1.0, 1.0), (bx, by + bh, 1.0, -1.0), (bx + bw, by + bh, -1.0, -1.0)] {
        let x0 = if dx > 0.0 { x - t } else { x - k };
        let y0 = if dy > 0.0 { y - t } else { y - k };
        fill(out, x0, if dy > 0.0 { y - t } else { y }, k + t, t, c, 1.0);
        fill(out, if dx > 0.0 { x - t } else { x }, y0, t, k + t, c, 1.0);
    }
}

/// A key and what it does. `keys` holds alternatives; a `+` inside one
/// joins keys pressed together.
pub type KeyRow<'a> = (&'a str, &'a [&'a str]);

/// Rows of the key reference that belong together.
pub type KeyGroup<'a> = &'a [KeyRow<'a>];

/// The overlay's keys.
pub const PICKER_KEYS: &[KeyGroup<'static>] = &[
    &[
        ("Pick the colour or the area", &["Click", "Enter"]),
        ("Sample an area", &["Drag"]),
        ("Grow or shrink the sample", &["Scroll"]),
    ],
    &[
        ("See it as colour blind eyes do", &["Tab"]),
        ("Change what gets copied", &["Alt"]),
        ("Show or hide this card", &["?"]),
    ],
    &[("Close this card or cancel", &["Esc"]), ("Drop a drag or cancel", &["Right click"])],
];

const KEYS_W: f32 = 420.0;
/// Room around the panel for its shadow and corners.
const KEYS_MARGIN: f32 = 14.0;
const KEYS_PAD: f32 = 22.0;
/// The tag and the close button.
const KEYS_HEAD: f32 = 26.0;
const KEYS_ROW: f32 = 38.0;
const KEYS_CHIP: f32 = 26.0;
/// Between groups, with the divider in the middle.
const KEYS_GAP: f32 = 22.0;
const KEYS_CLOSE_R: f32 = 13.0;

/// Where the key reference was drawn, in buffer pixels.
#[derive(Clone, Copy, Debug)]
pub struct KeysLayout {
    pub bounds: Region,
    /// The close button.
    pub close: Region,
}

impl KeysLayout {
    pub fn on_close(&self, x: f32, y: f32) -> bool {
        let r = self.close;
        x >= r.0 as f32 && y >= r.1 as f32 && x < (r.0 + r.2) as f32 && y < (r.1 + r.3) as f32
    }
}

fn key_groups<'a>(extra: Option<KeyGroup<'a>>) -> impl Iterator<Item = KeyGroup<'a>> {
    PICKER_KEYS.iter().copied().chain(extra)
}

/// Logical size of the key reference, with an `extra` group after the
/// overlay's.
pub fn keys_size(extra: Option<KeyGroup>) -> (f32, f32) {
    let groups: Vec<_> = key_groups(extra).collect();
    let rows: usize = groups.iter().map(|g| g.len()).sum();
    let h = 2.0 * KEYS_PAD + KEYS_HEAD + groups.len() as f32 * KEYS_GAP + rows as f32 * KEYS_ROW - (KEYS_ROW - KEYS_CHIP);
    (KEYS_W + 2.0 * KEYS_MARGIN, h + 2.0 * KEYS_MARGIN)
}

/// The key reference at (x, y), the top left of `keys_size` times `u`;
/// `hover` lights the close button.
#[allow(clippy::too_many_arguments)]
pub fn keys(out: &mut Pixmap, x: f32, y: f32, extra: Option<KeyGroup>, hover: bool, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) -> KeysLayout {
    let (sw, sh) = keys_size(extra);
    let m = KEYS_MARGIN * u;
    let (px, py, pw, ph) = (x + m, y + m, sw * u - 2.0 * m, sh * u - 2.0 * m);
    let rad = opt.radius_scale;
    let r_panel = 16.0 * u * rad;
    for i in 1..=6 {
        let g = i as f32 * 2.0 * u;
        fill_round(out, px - g, py - g + 4.0 * u, pw + 2.0 * g, ph + 2.0 * g, r_panel + g, [0, 0, 0], 0.035);
    }
    fill_round(out, px, py, pw, ph, r_panel, theme.surface, 1.0);
    stroke_round(out, px, py, pw, ph, r_panel, u.max(1.0), theme.outline, 1.0);
    corners(out, (px - 4.0 * u, py - 4.0 * u, pw + 8.0 * u, ph + 8.0 * u), 10.0 * u, 2.0 * u.max(1.0), theme.primary);

    let pad = KEYS_PAD * u;
    let (ix, mut cy) = (px + pad, py + pad);
    let right = px + pw - pad;

    let tag = Text { font: &fonts.label, px: 11.0 * u, tracking: 1.3 * u };
    tag.draw(out, "FIG. 00 // KEYS", ix, cy + 5.0 * u, theme.primary, 0.9);
    let close = keys_close(x, y, u);
    let cr = KEYS_CLOSE_R * u;
    let (ccx, ccy) = (close.0 as f32 + 2.0 + cr, close.1 as f32 + 2.0 + cr);
    let (fill_a, cross) = if hover { (1.0, theme.on_primary) } else { (0.16, theme.on_surface) };
    fill_round(out, ccx - cr, ccy - cr, 2.0 * cr, 2.0 * cr, cr, theme.primary, fill_a);
    if !hover {
        stroke_round(out, ccx - cr, ccy - cr, 2.0 * cr, 2.0 * cr, cr, u.max(1.0), theme.outline, 1.0);
    }
    let arm = 4.5 * u;
    let lw = 1.6 * u.max(1.0);
    line(out, ccx - arm, ccy - arm, ccx + arm, ccy + arm, lw, cross, 1.0);
    line(out, ccx - arm, ccy + arm, ccx + arm, ccy - arm, lw, cross, 1.0);
    cy += KEYS_HEAD * u;

    let desc = Text { font: &fonts.body, px: 14.5 * u, tracking: 0.0 };
    let key = Text { font: &fonts.bold, px: 13.0 * u, tracking: 0.0 };
    let joint = Text { font: &fonts.body, px: 12.5 * u, tracking: 0.0 };
    let chip_h = KEYS_CHIP * u;
    let chip_w = |k: &str| key.width(k) + 18.0 * u;
    let sep = 8.0 * u;
    for g in key_groups(extra) {
        // a hairline in the middle of the gap above every group
        cy += KEYS_GAP * u / 2.0;
        fill(out, ix, cy, right - ix, u.max(1.0), theme.outline, 1.0);
        cy += KEYS_GAP * u / 2.0;
        for (what, alts) in g {
            // the keys sit flush right: lay them out from the right edge
            let mut parts: Vec<(&str, bool)> = Vec::new();
            for (n, alt) in alts.iter().enumerate() {
                if n > 0 {
                    parts.push(("or", false));
                }
                for (j, k) in alt.split('+').enumerate() {
                    if j > 0 {
                        parts.push(("+", false));
                    }
                    parts.push((k, true));
                }
            }
            let width = |(s, chip): &(&str, bool)| if *chip { chip_w(s) } else { joint.width(s) };
            let total: f32 = parts.iter().map(width).sum::<f32>() + sep * (parts.len() - 1) as f32;
            let mut kx = right - total;
            for p in &parts {
                let (s, chip) = *p;
                if chip {
                    let w = chip_w(s);
                    fill_round(out, kx, cy, w, chip_h, 6.0 * u * rad, theme.primary, 0.16);
                    stroke_round(out, kx, cy, w, chip_h, 6.0 * u * rad, u.max(1.0), theme.outline, 1.0);
                    key.draw_mid(out, s, kx + 9.0 * u, cy + chip_h / 2.0, theme.on_surface, 1.0);
                } else {
                    joint.draw_mid(out, s, kx, cy + chip_h / 2.0, theme.on_surface_variant, 1.0);
                }
                kx += width(p) + sep;
            }
            let room = right - total - ix - 12.0 * u;
            desc.draw_mid(out, &desc.fit(what, room), ix, cy + chip_h / 2.0, theme.on_surface, 1.0);
            cy += KEYS_ROW * u;
        }
    }

    KeysLayout { bounds: rect(x, y, sw * u, sh * u), close }
}

/// Where the overlay puts the key reference on a frame `width` wide.
pub fn overlay_keys_layout(width: u32, u: f32) -> KeysLayout {
    let (sw, sh) = keys_size(None);
    let (x, y) = overlay_keys_at(width, u);
    KeysLayout { bounds: rect(x, y, sw * u, sh * u), close: keys_close(x, y, u) }
}

fn overlay_keys_at(width: u32, u: f32) -> (f32, f32) {
    ((width as f32 - keys_size(None).0 * u) / 2.0, 24.0 * u)
}

/// Matches the button `keys` draws; the panel is always KEYS_W wide.
fn keys_close(x: f32, y: f32, u: f32) -> Region {
    let (sw, _) = keys_size(None);
    let m = KEYS_MARGIN * u;
    let cr = KEYS_CLOSE_R * u;
    let ccx = x + sw * u - m - KEYS_PAD * u - cr;
    let ccy = y + m + KEYS_PAD * u + cr - 5.0 * u;
    rect(ccx - cr, ccy - cr, 2.0 * cr, 2.0 * cr)
}
