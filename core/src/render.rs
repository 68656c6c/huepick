use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use ab_glyph::{Font, FontArc, GlyphId, PxScale, ScaleFont, point};
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, PixmapMut, Stroke, Transform};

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

/// A frame made from `src` a band of rows at a time, the bands shared out
/// between the cores: `f` fills its band from the same rows of `src`.
fn remake(src: &Pixmap, f: impl Fn(&[u8], &mut [u8]) + Sync) -> Pixmap {
    let mut out = Pixmap::new(src.width(), src.height()).expect("a frame as large as its source");
    let stride = src.width() as usize * 4;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    let band = (src.height() as usize).div_ceil(threads).max(64) * stride;
    std::thread::scope(|s| {
        for (from, to) in src.data().chunks(band).zip(out.data_mut().chunks_mut(band)) {
            let f = &f;
            s.spawn(move || f(from, to));
        }
    });
    out
}

pub fn filter_frame(src: &Pixmap, v: Vision, severity: f32) -> Pixmap {
    if v == Vision::Normal {
        return src.clone();
    }
    let f = FrameFilter::new(v, severity);
    remake(src, |from, to| {
        // a screen is mostly runs of one colour: work each out once
        let mut last = ([0, 0, 0], f.apply([0, 0, 0]));
        for (d, s) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
            let c = [s[0], s[1], s[2]];
            if c != last.0 {
                last = (c, f.apply(c));
            }
            *d = [last.1[0], last.1[1], last.1[2], s[3]];
        }
    })
}

/// How strongly a colour of opacity `a` lands on a pixel it covers by `k`,
/// from 0 to 256.
fn strength(a: f32, k: f32) -> u32 {
    ((a * k).clamp(0.0, 1.0) * 256.0 + 0.5) as u32
}

/// Colour `c` over one premultiplied RGBA pixel, at a strength of 0 to 256.
#[inline(always)]
fn blend(px: &mut [u8], c: [u8; 3], s: u32) {
    let inv = 256 - s;
    px[0] = ((c[0] as u32 * s + px[0] as u32 * inv + 128) >> 8) as u8;
    px[1] = ((c[1] as u32 * s + px[1] as u32 * inv + 128) >> 8) as u8;
    px[2] = ((c[2] as u32 * s + px[2] as u32 * inv + 128) >> 8) as u8;
    px[3] = ((255 * s + px[3] as u32 * inv + 128) >> 8) as u8;
}

/// Colour `c` over a run of pixels.
fn fill_span(row: &mut [u8], c: [u8; 3], s: u32) {
    match s {
        0 => {}
        256 => {
            row.as_chunks_mut::<4>().0.fill([c[0], c[1], c[2], 255]);
        }
        _ => {
            // the weights add up to 256, so every sum fits sixteen bits
            let inv = (256 - s) as u16;
            let add = [c[0], c[1], c[2], 255].map(|v| v as u16 * s as u16 + 128);
            for d in row.as_chunks_mut::<4>().0 {
                for k in 0..4 {
                    d[k] = ((add[k] + d[k] as u16 * inv) >> 8) as u8;
                }
            }
        }
    }
}

/// A rectangle on whole pixels, its edges rounded to the nearest.
fn fill(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, c: [u8; 3], a: f32) {
    if !(w > 0.0 && h > 0.0) {
        return;
    }
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let (x0, y0) = (x.round() as i32, y.round() as i32);
    let (x1, y1) = (x0 + (w.round() as i32).max(1), y0 + (h.round() as i32).max(1));
    let (x0, x1, y0, y1) = (x0.clamp(0, pw) as usize, x1.clamp(0, pw) as usize, y0.clamp(0, ph) as usize, y1.clamp(0, ph) as usize);
    let s = strength(a, 1.0);
    let stride = pw as usize * 4;
    for row in pm.data_mut().chunks_exact_mut(stride).take(y1).skip(y0) {
        fill_span(&mut row[x0 * 4..x1 * 4], c, s);
    }
}

fn outline(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, width: f32, c: [u8; 3], a: f32) {
    let t = width;
    fill(pm, x, y, w, t, c, a);
    fill(pm, x, y + h - t, w, t, c, a);
    fill(pm, x, y + t, t, h - 2.0 * t, c, a);
    fill(pm, x + w - t, y + t, t, h - 2.0 * t, c, a);
}

/// A slanted line, for the cross on the close button.
fn line(pm: &mut PixmapMut, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: [u8; 3], a: f32) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8));
        paint.anti_alias = false;
        let stroke = Stroke { width, ..Default::default() };
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// A box with rounded corners, for the coverage of the pixels along its edge.
struct RoundBox {
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    r: f32,
}

impl RoundBox {
    fn new(x: f32, y: f32, w: f32, h: f32, r: f32) -> RoundBox {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        RoundBox { cx: x + w / 2.0, cy: y + h / 2.0, hw: w / 2.0, hh: h / 2.0, r }
    }

    /// How much of pixel (px, py) the box covers, from its distance to the edge.
    #[inline(always)]
    fn cover(&self, px: i32, py: i32) -> f32 {
        let qx = (px as f32 + 0.5 - self.cx).abs() - (self.hw - self.r);
        let qy = (py as f32 + 0.5 - self.cy).abs() - (self.hh - self.r);
        // only inside a corner's square is the distance one to its arc
        let d = if qx > 0.0 && qy > 0.0 { (qx * qx + qy * qy).sqrt() } else { qx.max(qy) } - self.r;
        (0.5 - d).clamp(0.0, 1.0)
    }

    /// The same for a pixel of row `py` away from the corners and the sides.
    fn cover_row(&self, py: i32) -> f32 {
        (0.5 - ((py as f32 + 0.5 - self.cy).abs() - self.hh)).clamp(0.0, 1.0)
    }

    /// Where row `py` crosses the left edge: the columns from the first the
    /// box touches to the first it covers as fully as the middle of the row.
    /// The right edge mirrors it. None for a row the box does not reach.
    fn edge(&self, py: i32) -> Option<(f32, f32)> {
        let left = self.cx - self.hw;
        let qy = (py as f32 + 0.5 - self.cy).abs() - (self.hh - self.r);
        if qy >= self.r + 0.5 {
            return None;
        }
        // on the arc of a corner the edge sits `inset` in, and slants: the
        // flatter it runs, the more columns it crosses
        let across = (self.r * self.r - qy * qy).max(0.0).sqrt();
        Some(if qy <= 0.0 {
            (left - 1.0, left + 1.0)
        } else if across < 1.0 {
            (left - 1.0, left + self.r + 1.0)
        } else {
            let (inset, half) = (self.r - across, 0.5 * self.r / across + 1.0);
            ((left + inset - half).max(left - 1.0), (left + inset + half).min(left + self.r + 1.0))
        })
    }
}

/// A rounded rectangle, filled, or with `ring` only its border of that width
/// inside the edge. Only the pixels an edge crosses are weighed one by one;
/// the rest of a row is one run.
#[allow(clippy::too_many_arguments)]
fn round_shape(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, ring: Option<f32>, c: [u8; 3], a: f32) {
    if !(w > 0.0 && h > 0.0) {
        return;
    }
    let outer = RoundBox::new(x, y, w, h, r);
    let inner = ring.filter(|t| w > 2.0 * t && h > 2.0 * t).map(|t| RoundBox::new(x + t, y + t, w - 2.0 * t, h - 2.0 * t, outer.r - t));
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let (x0, x1) = ((x.floor() as i32).clamp(0, pw), ((x + w).ceil() as i32).clamp(0, pw));
    let (y0, y1) = ((y.floor() as i32).clamp(0, ph), ((y + h).ceil() as i32).clamp(0, ph));
    if x0 >= x1 {
        return;
    }
    let mid = x + w / 2.0;
    let stride = pw as usize * 4;
    for py in y0..y1 {
        let Some((from, to)) = outer.edge(py) else { continue };
        // a border is weighed from its outer edge to its inner one
        let to = inner.as_ref().and_then(|i| i.edge(py)).map_or(to, |(_, t)| t.max(to));
        // columns [la, lb) and [ra, rb) are weighed; [lb, ra) is one run
        let (la, lb) = ((from.floor() as i32).clamp(x0, x1), (to.ceil() as i32).clamp(x0, x1));
        let (ra, rb) = (((2.0 * mid - to).floor() as i32).clamp(lb, x1), ((2.0 * mid - from).ceil() as i32).clamp(lb, x1));
        let row = &mut pm.data_mut()[py as usize * stride..(py as usize + 1) * stride];
        for px in (la..lb).chain(ra..rb) {
            let k = outer.cover(px, py) - inner.as_ref().map_or(0.0, |i| i.cover(px, py));
            let s = strength(a, k);
            if s > 0 {
                blend(&mut row[px as usize * 4..px as usize * 4 + 4], c, s);
            }
        }
        let k = outer.cover_row(py) - inner.as_ref().map_or(0.0, |i| i.cover_row(py));
        fill_span(&mut row[lb as usize * 4..ra as usize * 4], c, strength(a, k));
    }
}

/// One glyph's coverage at a size and a quarter-pixel offset.
struct Raster {
    /// From the whole pixel of the pen to the top left of `cover`.
    x: i32,
    y: i32,
    w: usize,
    cover: Vec<u8>,
}

/// What a font has been asked before, by size in bits. A variable font works
/// out an advance from its deltas each time, and an outline costs far more
/// than a copy of it; a frame repeats nearly all of the last one's text.
#[derive(Default)]
struct Seen {
    /// A character's glyph and advance.
    glyphs: HashMap<(u32, char), (GlyphId, f32)>,
    kerns: HashMap<(u32, GlyphId, GlyphId), f32>,
    /// A glyph at quarter-pixel offsets.
    rasters: HashMap<(u32, GlyphId, u8, u8), Arc<Raster>>,
    /// Height of a capital.
    caps: HashMap<u32, f32>,
}

/// A font and what it has measured and drawn so far.
pub struct Face {
    font: FontArc,
    seen: Mutex<Seen>,
}

impl Face {
    pub fn new(font: FontArc) -> Face {
        Face { font, seen: Mutex::default() }
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The glyph of `ch` and the pen's way to it and past it: the kerning
    /// after `prev`, then its advance.
    fn step(&self, seen: &mut Seen, px: f32, prev: Option<GlyphId>, ch: char) -> (GlyphId, f32, f32) {
        let size = px.to_bits();
        let f = self.font.as_scaled(PxScale::from(px));
        let (id, advance) = *seen.glyphs.entry((size, ch)).or_insert_with(|| {
            let id = f.glyph_id(ch);
            (id, f.h_advance(id))
        });
        let kern = prev.map_or(0.0, |p| *seen.kerns.entry((size, p, id)).or_insert_with(|| f.kern(p, id)));
        (id, kern, advance)
    }

    fn raster(&self, seen: &mut Seen, id: GlyphId, px: f32, sub: (u8, u8)) -> Arc<Raster> {
        let key = (px.to_bits(), id, sub.0, sub.1);
        if let Some(r) = seen.rasters.get(&key) {
            return r.clone();
        }
        let g = id.with_scale_and_position(PxScale::from(px), point(sub.0 as f32 / 4.0, sub.1 as f32 / 4.0));
        let r = match self.font.outline_glyph(g) {
            Some(og) => {
                let b = og.px_bounds();
                let (w, h) = (b.width().ceil() as usize, b.height().ceil() as usize);
                let mut cover = vec![0u8; w * h];
                og.draw(|gx, gy, k| {
                    if let Some(c) = cover.get_mut(gy as usize * w + gx as usize) {
                        *c = (k.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    }
                });
                Raster { x: b.min.x as i32, y: b.min.y as i32, w, cover }
            }
            None => Raster { x: 0, y: 0, w: 0, cover: Vec::new() },
        };
        if seen.rasters.len() >= 8192 {
            seen.rasters.clear();
        }
        let r = Arc::new(r);
        seen.rasters.insert(key, r.clone());
        r
    }
}

/// A position as its whole pixel and the nearest quarter past it.
fn quarter(v: f32) -> (i32, u8) {
    let q = (v * 4.0).round() as i32;
    (q.div_euclid(4), q.rem_euclid(4) as u8)
}

/// Text measured and drawn with optional extra tracking, like the website's
/// letter-spaced labels.
pub struct Text<'a> {
    pub font: &'a Face,
    pub px: f32,
    pub tracking: f32,
}

impl Text<'_> {
    pub fn width(&self, s: &str) -> f32 {
        let seen = &mut *self.font.seen();
        let mut w = 0.0;
        let mut prev = None;
        for ch in s.chars() {
            let (id, kern, advance) = self.font.step(seen, self.px, prev, ch);
            w += kern + advance + self.tracking;
            prev = Some(id);
        }
        (w - self.tracking).max(0.0)
    }

    pub fn ascent(&self) -> f32 {
        self.font.font.as_scaled(PxScale::from(self.px)).ascent()
    }

    /// Height of a capital letter, for centring text on things beside it.
    pub fn cap_height(&self) -> f32 {
        *self.font.seen().caps.entry(self.px.to_bits()).or_insert_with(|| {
            let g = self.font.font.glyph_id('H').with_scale(PxScale::from(self.px));
            self.font.font.outline_glyph(g).map_or(self.px * 0.7, |o| o.px_bounds().height())
        })
    }

    /// Draws with the middle of its capitals at `mid`; returns the advance.
    pub fn draw_mid(&self, pm: &mut PixmapMut, s: &str, x: f32, mid: f32, c: [u8; 3], a: f32) -> f32 {
        self.draw(pm, s, x, mid - self.ascent() + self.cap_height() / 2.0, c, a)
    }

    /// Draws with the top of the line at y; returns the advance.
    pub fn draw(&self, pm: &mut PixmapMut, s: &str, x: f32, y: f32, c: [u8; 3], a: f32) -> f32 {
        let seen = &mut *self.font.seen();
        let (by, sy) = quarter(y + self.ascent());
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let a = (a.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
        let ink = [c[0] as u32, c[1] as u32, c[2] as u32, 255];
        let data = pm.data_mut();
        let mut cx = x;
        let mut prev = None;
        for ch in s.chars() {
            let (id, kern, advance) = self.font.step(seen, self.px, prev, ch);
            cx += kern;
            let (bx, sx) = quarter(cx);
            let g = self.font.raster(seen, id, self.px, (sx, sy));
            let (gx, gy) = (bx + g.x, by + g.y);
            // the columns of the glyph that are on the pixmap
            let (c0, c1) = ((-gx).clamp(0, g.w as i32) as usize, (pw - gx).clamp(0, g.w as i32) as usize);
            for (j, line) in g.cover.chunks_exact(g.w.max(1)).enumerate() {
                let py = gy + j as i32;
                if py < 0 || py >= ph || c0 >= c1 {
                    continue;
                }
                let at = ((py * pw + gx + c0 as i32) * 4) as usize;
                // every pixel of the run alike, empty ones too, so the
                // compiler can take several at a time
                for (d, &k) in data[at..at + (c1 - c0) * 4].as_chunks_mut::<4>().0.iter_mut().zip(&line[c0..c1]) {
                    let s = ((k as u32 * a + 128) * 257) >> 16;
                    for j in 0..4 {
                        d[j] = ((ink[j] * s + d[j] as u32 * (256 - s) + 128) >> 8) as u8;
                    }
                }
            }
            cx += advance + self.tracking;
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

fn fill_round(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
    round_shape(pm, x, y, w, h, r, None, c, a);
}

fn stroke_round(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: [u8; 3], a: f32) {
    round_shape(pm, x, y, w, h, r, Some(width), c, a);
}

/// A rounded swatch with a hairline border, so dark colours still show an edge.
fn swatch(pm: &mut PixmapMut, x: f32, y: f32, s: f32, r: f32, c: [u8; 3], theme: &Theme, u: f32) {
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
    let s = strength(DIM, 1.0) as u16;
    let add = [theme.background[0], theme.background[1], theme.background[2], 255].map(|v| v as u16 * s + 128);
    remake(base, |from, to| {
        for (d, px) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
            for k in 0..4 {
                d[k] = ((add[k] + px[k] as u16 * (256 - s)) >> 8) as u8;
            }
        }
    })
}

/// Copies `r` of `src` into `out`, clipped to the frame.
fn restore(out: &mut PixmapMut, src: &Pixmap, r: Region) {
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

/// tiny-skia's RGBA to the opaque BGRX of a wl_shm XRGB8888 buffer.
pub fn to_bgrx(src: &[u8], dst: &mut [u8]) {
    for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
        *d = [s[2], s[1], s[0], 255];
    }
}

/// `r` clipped to a frame of `w` by `h`: x0, y0, x1, y1, or None when nothing is left.
pub fn clip(r: Region, w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    let (x0, y0) = (r.0.clamp(0, w), r.1.clamp(0, h));
    let (x1, y1) = ((r.0 + r.2).clamp(0, w), (r.1 + r.3).clamp(0, h));
    (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
}

/// What is left of `r` outside `hole`, in up to four pieces.
fn outside(r: Region, hole: Region) -> impl Iterator<Item = Region> {
    let (x0, y0, x1, y1) = (r.0, r.1, r.0 + r.2, r.1 + r.3);
    let (hx0, hy0) = (hole.0.clamp(x0, x1), hole.1.clamp(y0, y1));
    let (hx1, hy1) = ((hole.0 + hole.2).clamp(hx0, x1), (hole.1 + hole.3).clamp(hy0, y1));
    let parts = if hx0 == hx1 || hy0 == hy1 {
        [r, (0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0)]
    } else {
        [(x0, y0, x1 - x0, hy0 - y0), (x0, hy1, x1 - x0, y1 - hy1), (x0, hy0, hx0 - x0, hy1 - hy0), (hx1, hy0, x1 - hx1, hy1 - hy0)]
    };
    parts.into_iter().filter(|p| p.2 > 0 && p.3 > 0)
}

/// What a frame with a selection shows, worked out before any of it is drawn.
struct Plan {
    s: Sample,
    /// The brackets around the sample: x, y, width, height.
    b: (f32, f32, f32, f32),
    /// The card's top left, on whole pixels so that the parts of it that are
    /// stamped and those that are drawn line up.
    card: (f32, f32),
}

fn plan(w: u32, h: u32, fr: &Frame) -> Option<Plan> {
    let sel = fr.sel?;
    let u = fr.u;
    let (w, h) = (w as f32, h as f32);
    let s = sample(fr.truth, &sel);
    let (rx, ry, rw, rh) = (s.rect.0 as f32, s.rect.1 as f32, s.rect.2 as f32, s.rect.3 as f32);
    let pad = 3.0 * u;
    let (bx, by, bw, bh) = (rx - pad, ry - pad, rw + 2.0 * pad, rh + 2.0 * pad);
    let b = if bw < 18.0 * u {
        let g = (18.0 * u - bw) / 2.0;
        (bx - g, by - g, bw + 2.0 * g, bh + 2.0 * g)
    } else {
        (bx, by, bw, bh)
    };
    // Hangs off the square's bottom right corner; it flips left at the right
    // edge and slides up at the bottom, over the crosshair if it must.
    let (cw, ch) = card_size(s.dominant.len(), u);
    let mut x = b.0 + b.2 + 14.0 * u;
    if x + cw > w - 8.0 * u {
        x = b.0 - 14.0 * u - cw;
    }
    let x = x.clamp(8.0 * u, (w - cw - 8.0 * u).max(8.0 * u)).round();
    let y = (b.1 + b.3 + 14.0 * u).clamp(8.0 * u, (h - ch - 8.0 * u).max(8.0 * u)).round();
    Some(Plan { s, b, card: (x, y) })
}

impl Plan {
    /// The parts of the card that hide everything under them: two bars
    /// that make up the panel short of its rounded corners and its edge.
    fn solid(&self, u: f32, opt: &Options) -> [Region; 2] {
        let (cw, ch) = card_size(self.s.dominant.len(), u);
        let r = (16.0 * u * opt.radius_scale).min(cw / 2.0).min(ch / 2.0).max(0.0).ceil() as i32 + 1;
        let (x, y, w, h) = (self.card.0 as i32, self.card.1 as i32, cw.floor() as i32, ch.floor() as i32);
        [(x + r, y + 1, w - 2 * r, h - 2), (x + 1, y + r, w - 2, h - 2 * r)]
    }
}

/// Draws the whole frame. Returns the regions that differ from the plain
/// background, for `render_over`.
pub fn render(out: &mut Pixmap, fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
    render_on(&mut out.as_mut(), fr, theme, fonts, opt)
}

/// Draws a frame over the previous one, whose regions were `prev`. Both must
/// share the view and both have a selection or neither. Returns this frame's
/// regions; every pixel that changed lies in these or in `prev`.
pub fn render_over(out: &mut Pixmap, prev: &[Region], fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
    render_over_on(&mut out.as_mut(), prev, fr, theme, fonts, opt)
}

/// `render` onto pixels held elsewhere, such as a buffer the compositor reads.
pub fn render_on(out: &mut PixmapMut, fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
    let bg = if fr.sel.is_some() { fr.dimmed } else { fr.base };
    out.data_mut().copy_from_slice(bg.data());
    let plan = plan(out.width(), out.height(), fr);
    draw(out, fr, plan, theme, fonts, opt)
}

/// `render_over` onto pixels held elsewhere; `prev` is what was last drawn on
/// these pixels, which with several buffers is not the last frame shown.
pub fn render_over_on(out: &mut PixmapMut, prev: &[Region], fr: &Frame, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
    let bg = if fr.sel.is_some() { fr.dimmed } else { fr.base };
    let plan = plan(out.width(), out.height(), fr);
    // what the card is about to cover needs no background first
    let [tall, wide] = plan.as_ref().map_or([(0, 0, 0, 0); 2], |p| p.solid(fr.u, opt));
    for r in prev {
        for part in outside(*r, tall).flat_map(|part| outside(part, wide)) {
            restore(out, bg, part);
        }
    }
    draw(out, fr, plan, theme, fonts, opt)
}

fn draw(out: &mut PixmapMut, fr: &Frame, plan: Option<Plan>, theme: &Theme, fonts: &Fonts, opt: &Options) -> Vec<Region> {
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

    let (Some(sel), Some(Plan { s, b: (bx, by, bw, bh), card: at })) = (fr.sel, plan) else {
        overlay_keys(out, &mut drawn, theme, fonts, opt, u);
        return drawn;
    };
    let (rx, ry, rw, rh) = (s.rect.0 as f32, s.rect.1 as f32, s.rect.2 as f32, s.rect.3 as f32);

    // the sample itself stays undimmed
    restore(out, fr.base, (s.rect.0 as i32, s.rect.1 as i32, s.rect.2 as i32, s.rect.3 as i32));

    // The accent from 68656c6c.com: bracket corners and a figure tag on the sample.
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

    drawn.push(card(out, fr, &s, &sel, at, theme, fonts, opt));

    // the crosshair runs over the card, broken only around the sample
    let (cx, cy) = sel.cursor;
    drawn.push(rect(0.0, cy, w, 1.0));
    drawn.push(rect(cx, 0.0, 1.0, h));
    fill(out, 0.0, cy, rx - 4.0 * u, 1.0, theme.primary, 0.3);
    fill(out, rx + rw + 4.0 * u, cy, w - (rx + rw + 4.0 * u), 1.0, theme.primary, 0.3);
    fill(out, cx, 0.0, 1.0, ry - 4.0 * u, theme.primary, 0.3);
    fill(out, cx, ry + rh + 4.0 * u, 1.0, h - (ry + rh + 4.0 * u), theme.primary, 0.3);
    overlay_keys(out, &mut drawn, theme, fonts, opt, u);
    drawn
}

/// The key reference over the overlay: drawn once, then stamped on each frame.
fn overlay_keys(out: &mut PixmapMut, drawn: &mut Vec<Region>, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) {
    if !opt.keys {
        return;
    }
    let key = KeysKey {
        u: u.to_bits(),
        radius: opt.radius_scale.to_bits(),
        colours: [theme.surface, theme.outline, theme.primary, theme.on_primary, theme.on_surface, theme.on_surface_variant],
        hover: opt.keys_hover,
    };
    let (sw, sh) = keys_size(None);
    let sprite = {
        let mut kept = fonts.cache.keys.lock().unwrap_or_else(|e| e.into_inner());
        match &*kept {
            Some((k, sprite)) if *k == key => sprite.clone(),
            _ => {
                let mut pm = Pixmap::new((sw * u).ceil() as u32, (sh * u).ceil() as u32).expect("key card size");
                keys_on(&mut pm.as_mut(), 0.0, 0.0, None, opt.keys_hover, theme, fonts, opt, u);
                let sprite = Arc::new(Sprite::new(pm));
                *kept = Some((key, sprite.clone()));
                sprite
            }
        }
    };
    let (x, y) = overlay_keys_at(out.width(), u);
    sprite.stamp(out, x as i32, y as i32);
    drawn.push(rect(x, y, sw * u, sh * u));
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

/// A drawing kept to stamp onto later frames: premultiplied RGBA, with the
/// run of each row that is not empty and the run inside it that is opaque.
struct Sprite {
    pm: Pixmap,
    /// What each byte lets through of the pixel under it: 255 less its
    /// pixel's alpha, so that blending is one pass over plain bytes.
    under: Vec<u8>,
    rows: Vec<[usize; 4]>,
}

impl Sprite {
    fn new(pm: Pixmap) -> Sprite {
        let w = pm.width() as usize;
        let rows = pm
            .data()
            .chunks_exact(w * 4)
            .map(|row| {
                let alpha = |x: usize| row[x * 4 + 3];
                let first = (0..w).find(|&x| alpha(x) > 0).unwrap_or(w);
                let last = (first..w).rfind(|&x| alpha(x) > 0).map_or(first, |x| x + 1);
                let solid = (first..last).find(|&x| alpha(x) == 255).unwrap_or(last);
                let solid_end = (solid..last).find(|&x| alpha(x) < 255).unwrap_or(last);
                [first, solid, solid_end, last]
            })
            .collect();
        let under = pm.data().as_chunks::<4>().0.iter().flat_map(|px| [255 - px[3]; 4]).collect();
        Sprite { pm, under, rows }
    }

    /// Stamps the sprite with its top left at (x, y).
    fn stamp(&self, out: &mut PixmapMut, x: i32, y: i32) {
        let (ow, oh) = (out.width() as i32, out.height() as i32);
        let sw = self.pm.width() as usize;
        let over = |d: &mut [u8], s: &[u8], under: &[u8]| {
            for ((d, s), u) in d.iter_mut().zip(s).zip(under) {
                // a rounded division by 255 that stays in sixteen bits
                let v = *d as u16 * *u as u16 + 128;
                *d = s + ((v + (v >> 8)) >> 8) as u8;
            }
        };
        for (j, (src, runs)) in self.pm.data().chunks_exact(sw * 4).zip(&self.rows).enumerate() {
            let py = y + j as i32;
            if py < 0 || py >= oh {
                continue;
            }
            // each run clipped to the columns that are on the frame
            let col = |v: usize| (v as i32).clamp(-x, ow - x).max(0) as usize;
            let [first, solid, solid_end, last] = runs.map(col);
            let under = &self.under[j * sw * 4..(j + 1) * sw * 4];
            let dst = &mut out.data_mut()[(py * ow) as usize * 4..(py * ow + ow) as usize * 4];
            let at = |v: usize| (v as i32 + x) as usize * 4;
            if first < solid {
                over(&mut dst[at(first)..at(solid)], &src[first * 4..solid * 4], &under[first * 4..solid * 4]);
            }
            if solid < solid_end {
                dst[at(solid)..at(solid_end)].copy_from_slice(&src[solid * 4..solid_end * 4]);
            }
            if solid_end < last {
                over(&mut dst[at(solid_end)..at(last)], &src[solid_end * 4..last * 4], &under[solid_end * 4..last * 4]);
            }
        }
    }
}

/// What the parts of the card that stay the same from frame to frame depend on.
#[derive(PartialEq)]
struct CardKey {
    u: u32,
    radius: u32,
    colours: [[u8; 3]; 5],
    copy: CopyFormat,
    vision: Vision,
    dominant: usize,
}

/// What a `Fonts` has drawn before and can stamp again.
#[derive(Default)]
pub struct Cache {
    card: Mutex<Option<(CardKey, Arc<Sprite>)>>,
    keys: Mutex<Option<(KeysKey, Arc<Sprite>)>>,
}

/// What the key reference over the overlay looks like depends on.
#[derive(PartialEq)]
struct KeysKey {
    u: u32,
    radius: u32,
    colours: [[u8; 3]; 6],
    hover: bool,
}

/// The card beside the sample. Its panel, frames and labels are drawn once
/// and stamped; a frame draws only what the colour under the pointer changes.
#[allow(clippy::too_many_arguments)]
fn card(out: &mut PixmapMut, fr: &Frame, s: &Sample, sel: &Selection, (x, y): (f32, f32), theme: &Theme, fonts: &Fonts, opt: &Options) -> Region {
    let u = fr.u;
    let (cw, ch) = card_size(s.dominant.len(), u);

    let key = CardKey {
        u: u.to_bits(),
        radius: opt.radius_scale.to_bits(),
        colours: [theme.surface, theme.outline, theme.primary, theme.on_surface, theme.on_surface_variant],
        copy: opt.copy,
        vision: opt.vision,
        dominant: s.dominant.len(),
    };
    // room for the shadow, which reaches 12 out and 4 down
    let m = (18.0 * u).ceil();
    let sprite = {
        let mut kept = fonts.cache.card.lock().unwrap_or_else(|e| e.into_inner());
        match &*kept {
            Some((k, sprite)) if *k == key => sprite.clone(),
            _ => {
                let mut pm = Pixmap::new((cw + 2.0 * m).ceil() as u32, (ch + 2.0 * m).ceil() as u32).expect("card size");
                card_layer(&mut pm.as_mut(), m, m, s.dominant.len(), None, theme, fonts, opt, u);
                let sprite = Arc::new(Sprite::new(pm));
                *kept = Some((key, sprite.clone()));
                sprite
            }
        }
    };
    sprite.stamp(out, (x - m) as i32, (y - m) as i32);
    card_layer(out, x, y, s.dominant.len(), Some((fr, s, sel)), theme, fonts, opt, u);

    rect(x - 12.0 * u, y - 8.0 * u, cw + 24.0 * u, ch + 24.0 * u)
}

const CARD_HEAD: f32 = 52.0;
const CARD_VALUES: f32 = 2.0 * 12.0 + 96.0;
const CARD_ROW: f32 = 30.0;
const CARD_VISION: f32 = 12.0 + 22.0 + 4.0 * CARD_ROW + 6.0;
const CARD_PAD: f32 = 16.0;
const CARD_GAP: f32 = 10.0;

fn card_area(dominant: usize) -> f32 {
    if dominant == 0 { 0.0 } else { CARD_GAP + 12.0 + 22.0 + dominant as f32 * CARD_ROW + 6.0 }
}

fn card_size(dominant: usize, u: f32) -> (f32, f32) {
    (404.0 * u, (CARD_PAD + CARD_HEAD + CARD_GAP + CARD_VALUES + CARD_GAP + CARD_VISION + card_area(dominant) + CARD_PAD) * u)
}

/// One of the card's two layers with its top left at (x, y): without `live`
/// what never changes, with it what the sample decides.
#[allow(clippy::too_many_arguments)]
fn card_layer(out: &mut PixmapMut, x: f32, y: f32, dominant: usize, live: Option<(&Frame, &Sample, &Selection)>, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) {
    let rad = opt.radius_scale;
    let body = |px: f32| Text { font: &fonts.body, px: px * u, tracking: 0.0 };
    let bold = |px: f32| Text { font: &fonts.bold, px: px * u, tracking: 0.0 };

    let (cw, ch) = card_size(dominant, u);
    let pad = CARD_PAD * u;
    let inner = cw - 2.0 * pad;
    let gap = CARD_GAP * u;
    let r_panel = 16.0 * u * rad;
    let r_card = 12.0 * u * rad;
    let r_small = 6.0 * u * rad;

    let head_h = CARD_HEAD * u;
    let values_h = CARD_VALUES * u;
    let row = CARD_ROW * u;
    let vision_h = CARD_VISION * u;
    let area_h = card_area(dominant) * u;

    if live.is_none() {
        // soft shadow, then the panel
        for i in 1..=6 {
            let g = i as f32 * 2.0 * u;
            fill_round(out, x - g, y - g + 4.0 * u, cw + 2.0 * g, ch + 2.0 * g, r_panel + g, [0, 0, 0], 0.035);
        }
        fill_round(out, x, y, cw, ch, r_panel, theme.surface, 1.0);
        stroke_round(out, x, y, cw, ch, r_panel, u.max(1.0), theme.outline, 1.0);
    }

    // header: swatch tile, name, description, hex chip
    let (ix, mut cy) = (x + pad, y + pad);
    if let Some((_, s, _)) = live {
        let named = colour::nearest(s.colour, opt.list);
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
    }
    cy += head_h + gap;

    // values card: loupe and the colour in each notation
    if live.is_none() {
        fill_round(out, ix, cy, inner, values_h, r_card, theme.surface, 1.0);
        stroke_round(out, ix, cy, inner, values_h, r_card, u.max(1.0), theme.outline, 1.0);
    }
    let (lx, ly, ls) = (ix + 12.0 * u, cy + 12.0 * u, 96.0 * u);
    if let Some((fr, _, sel)) = live {
        loupe(out, fr.base, sel.cursor, (lx, ly, ls), r_small, theme, u);
    }
    let vx = lx + ls + 16.0 * u;
    let rows = live.map(|(_, s, _)| {
        let [hh, hs, hl] = colour::hsl(s.colour);
        let [ol, oc, oh] = colour::oklch(s.colour);
        [
            colour::hex(s.colour).to_uppercase(),
            format!("{}, {}, {}", s.colour[0], s.colour[1], s.colour[2]),
            format!("{:.0}°, {hs:.0}%, {hl:.0}%", colour::hue(hh, 1.0)),
            format!("{ol:.2} {oc:.2} {:.0}°", colour::hue(oh, 1.0)),
        ]
    });
    let (kt, vt) = (body(12.0), body(14.0));
    let mut ry = ly + 2.0 * u;
    for (i, (k, fmt)) in ["Hex", "RGB", "HSL", "OKLCH"].into_iter().zip(CopyFormat::ALL).enumerate() {
        match &rows {
            Some(rows) => {
                vt.draw_mid(out, &rows[i], vx + 60.0 * u, ry + 8.0 * u, theme.on_surface, 1.0);
            }
            None => {
                if fmt == opt.copy {
                    // a tint and a word, so the choice does not rest on colour alone
                    fill_round(out, vx - 6.0 * u, ry - 3.0 * u, ix + inner - vx, 22.0 * u, r_small, theme.primary, 0.16);
                    let tag = "COPY";
                    kt.draw_mid(out, tag, ix + inner - 14.0 * u - kt.width(tag), ry + 8.0 * u, theme.primary, 1.0);
                }
                kt.draw_mid(out, k, vx, ry + 8.0 * u, theme.on_surface_variant, 1.0);
            }
        }
        ry += 24.0 * u;
    }
    cy += values_h + gap;

    // how each type of colour vision sees it
    let section = bold(14.0);
    if live.is_none() {
        fill_round(out, ix, cy, inner, vision_h, r_card, theme.surface, 1.0);
        stroke_round(out, ix, cy, inner, vision_h, r_card, u.max(1.0), theme.outline, 1.0);
        section.draw(out, "How it looks", ix + 12.0 * u, cy + 12.0 * u, theme.primary, 1.0);
    }
    let mut ry = cy + 12.0 * u + 22.0 * u;
    for v in Vision::DEFICIENT {
        let active = v == opt.vision;
        match live {
            Some((_, s, _)) => {
                let sim = colour::simulate(s.colour, v, opt.severity);
                let sn = colour::nearest(sim, opt.list);
                swatch(out, ix + 12.0 * u, ry, 20.0 * u, 5.0 * u * rad, sim, theme, u);
                let t = body(14.0);
                let txt = t.fit(&format!("{} · {}", sn.name, colour::plain_description(sim)), inner - 144.0 * u);
                t.draw_mid(out, &txt, ix + 132.0 * u, ry + 10.0 * u, theme.on_surface, 1.0);
            }
            None => {
                if active {
                    fill_round(out, ix + 6.0 * u, ry - 3.0 * u, inner - 12.0 * u, 26.0 * u, r_small, theme.primary, 0.16);
                }
                let lt = if active { bold(14.0) } else { body(14.0) };
                lt.draw_mid(out, vision_label(v), ix + 42.0 * u, ry + 10.0 * u, if active { theme.primary } else { theme.on_surface_variant }, 1.0);
            }
        }
        ry += row;
    }
    cy += vision_h;

    if dominant > 0 {
        cy += gap;
        if live.is_none() {
            fill_round(out, ix, cy, inner, area_h - gap, r_card, theme.surface, 1.0);
            stroke_round(out, ix, cy, inner, area_h - gap, r_card, u.max(1.0), theme.outline, 1.0);
            section.draw(out, "Most of the area", ix + 12.0 * u, cy + 12.0 * u, theme.primary, 1.0);
        }
        let mut ry = cy + 12.0 * u + 22.0 * u;
        for (c, share) in live.iter().flat_map(|(_, s, _)| &s.dominant) {
            let dn = colour::nearest(*c, opt.list);
            swatch(out, ix + 12.0 * u, ry, 20.0 * u, 5.0 * u * rad, *c, theme, u);
            body(14.0).draw_mid(out, &format!("{:.0}%", share * 100.0), ix + 42.0 * u, ry + 10.0 * u, theme.on_surface_variant, 1.0);
            let t = body(14.0);
            let txt = t.fit(&format!("{} · {}", dn.name, colour::hex(*c).to_uppercase()), inner - 144.0 * u);
            t.draw_mid(out, &txt, ix + 132.0 * u, ry + 10.0 * u, theme.on_surface, 1.0);
            ry += row;
        }
    }
}

/// The pixels around the pointer, eleven across, enlarged into a square of
/// `ls` at (lx, ly) with the middle one outlined.
fn loupe(out: &mut PixmapMut, base: &Pixmap, cursor: (f32, f32), (lx, ly, ls): (f32, f32, f32), r: f32, theme: &Theme, u: f32) {
    const N: i32 = 11;
    let (lx, ly, size) = (lx.round(), ly.round(), ls.round());
    let cell = size / N as f32;
    let (px, py) = (cursor.0 as i32, cursor.1 as i32);
    for j in 0..N {
        let sy = (py + j - N / 2).clamp(0, base.height() as i32 - 1) as u32;
        let (y0, y1) = (ly + (j as f32 * cell).round(), ly + ((j + 1) as f32 * cell).round());
        for i in 0..N {
            let sx = (px + i - N / 2).clamp(0, base.width() as i32 - 1) as u32;
            let (x0, x1) = (lx + (i as f32 * cell).round(), lx + ((i + 1) as f32 * cell).round());
            fill(out, x0, y0, x1 - x0, y1 - y0, pixel(base, sx, sy), 1.0);
        }
    }
    let mid = (N / 2) as f32 * cell;
    outline(out, lx + mid, ly + mid, cell, cell, u.max(1.0), theme.on_surface, 1.0);
    // the square's corners, rounded off with the card behind them
    let k = r.min(size / 2.0).ceil() + 1.0;
    let round = RoundBox::new(lx, ly, size, size, r);
    let (pw, ph) = (out.width() as i32, out.height() as i32);
    for (cx, cy) in [(lx, ly), (lx + size - k, ly), (lx, ly + size - k), (lx + size - k, ly + size - k)] {
        for y in (cy as i32).max(0)..((cy + k) as i32).min(ph) {
            for x in (cx as i32).max(0)..((cx + k) as i32).min(pw) {
                let s = strength(1.0, 1.0 - round.cover(x, y));
                if s > 0 {
                    let at = ((y * pw + x) * 4) as usize;
                    blend(&mut out.data_mut()[at..at + 4], theme.surface, s);
                }
            }
        }
    }
    stroke_round(out, lx, ly, size, size, r, u.max(1.0), theme.outline, 1.0);
}

/// Logical size of the companion chip.
pub const CHIP: (f32, f32) = (248.0, 46.0);

/// The companion's chip: swatch, name, plain description and hex, on a
/// transparent pixmap of `CHIP` times `u`.
pub fn chip(out: &mut Pixmap, c: [u8; 3], theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) {
    out.fill(Color::TRANSPARENT);
    let out = &mut out.as_mut();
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
fn corners(out: &mut PixmapMut, (bx, by, bw, bh): (f32, f32, f32, f32), k: f32, t: f32, c: [u8; 3]) {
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
    keys_on(&mut out.as_mut(), x, y, extra, hover, theme, fonts, opt, u)
}

#[allow(clippy::too_many_arguments)]
fn keys_on(out: &mut PixmapMut, x: f32, y: f32, extra: Option<KeyGroup>, hover: bool, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) -> KeysLayout {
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

/// On whole pixels, where the card kept from earlier frames can be stamped.
fn overlay_keys_at(width: u32, u: f32) -> (f32, f32) {
    (((width as f32 - keys_size(None).0 * u) / 2.0).round(), (24.0 * u).round())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_shot;

    fn options() -> Options {
        Options { list: NameList::BestOf, severity: 1.0, vision: Vision::Normal, radius_scale: 1.0, copy: CopyFormat::Hex, keys: false, keys_hover: false }
    }

    /// The picker draws each frame over what a buffer last held, which with
    /// two buffers is the frame before last. Whatever the pointer does, that
    /// must leave the same pixels as drawing the frame from nothing.
    #[test]
    fn drawing_over_an_old_frame_matches_drawing_afresh() {
        let (w, h) = (640, 480);
        let shot = test_shot(w, h);
        let theme = Theme::default();
        let fonts = Fonts::load(None, |_, _| None);
        for u in [1.0, 1.25, 2.0] {
            let base = filter_frame(&shot, Vision::Deutan, 1.0);
            let dimmed = dim_frame(&base, &theme);
            let mut opt = Options { vision: Vision::Deutan, ..options() };
            let mut buffers = [Pixmap::new(w, h).unwrap(), Pixmap::new(w, h).unwrap()];
            let mut held: [Option<Vec<Region>>; 2] = [None, None];
            let mut fresh = Pixmap::new(w, h).unwrap();
            let mut seed = 0x2545_f491u32;
            let mut next = |n: u32| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed % n
            };
            let mut sel = Selection { cursor: (320.0, 240.0), anchor: None, hover_size: 1 };
            for i in 0..400 {
                match next(12) {
                    // into a corner, where the card flips and slides
                    0 => sel.cursor = ([0.0, w as f32 - 1.0][next(2) as usize], [0.0, h as f32 - 1.0][next(2) as usize]),
                    1 => sel.cursor = (next(w) as f32, next(h) as f32),
                    2 => sel.anchor = if sel.anchor.is_some() { None } else { Some(sel.cursor) },
                    3 => sel.hover_size = crate::resize(sel.hover_size, next(2) == 0),
                    4 => opt.keys = !opt.keys,
                    5 => opt.keys_hover = !opt.keys_hover,
                    6 => opt.copy = opt.copy.next(),
                    _ => {
                        let step = |v: f32, max: u32, d: u32| (v + d as f32 - 4.0).clamp(0.0, max as f32 - 1.0);
                        sel.cursor = (step(sel.cursor.0, w, next(9)), step(sel.cursor.1, h, next(9)));
                    }
                }
                let fr = Frame { base: &base, dimmed: &dimmed, truth: &shot, sel: Some(sel), u };
                let b = i % 2;
                held[b] = Some(match held[b].take() {
                    Some(prev) => render_over(&mut buffers[b], &prev, &fr, &theme, &fonts, &opt),
                    None => render(&mut buffers[b], &fr, &theme, &fonts, &opt),
                });
                render(&mut fresh, &fr, &theme, &fonts, &opt);
                let differ = buffers[b].data().as_chunks::<4>().0.iter().zip(fresh.data().as_chunks::<4>().0).position(|(a, b)| a != b);
                assert_eq!(differ.map(|p| (p as u32 % w, p as u32 / w)), None, "frame {i} at {u}×, {sel:?}");
            }
        }
    }

    fn painted(pm: &Pixmap) -> f32 {
        pm.data().as_chunks::<4>().0.iter().map(|px| px[3] as f32 / 255.0).sum()
    }

    #[test]
    fn rounded_shapes_cover_their_area() {
        let (x, y, w, h, r) = (10.3, 7.6, 61.0, 40.5, 9.0);
        let mut pm = Pixmap::new(96, 64).unwrap();
        fill_round(&mut pm.as_mut(), x, y, w, h, r, [200, 100, 50], 1.0);
        let area = w * h - (4.0 - std::f32::consts::PI) * r * r;
        assert!((painted(&pm) - area).abs() < area * 0.01, "{} for {area}", painted(&pm));
        // solid well inside, untouched outside, and round at the corner
        assert_eq!(pixel(&pm, 40, 30), [200, 100, 50]);
        assert_eq!(pm.data()[(3 * 96 + 40) * 4 + 3], 0);
        assert_eq!(pm.data()[(8 * 96 + 11) * 4 + 3], 0);

        let mut ring = Pixmap::new(96, 64).unwrap();
        stroke_round(&mut ring.as_mut(), x, y, w, h, r, 2.0, [200, 100, 50], 1.0);
        let inner = (w - 4.0) * (h - 4.0) - (4.0 - std::f32::consts::PI) * (r - 2.0) * (r - 2.0);
        assert!((painted(&ring) - (area - inner)).abs() < (area - inner) * 0.03, "{} for {}", painted(&ring), area - inner);
        assert_eq!(ring.data()[(30 * 96 + 40) * 4 + 3], 0);
    }

    #[test]
    fn a_stamp_matches_drawing_in_place() {
        let draw = |pm: &mut PixmapMut, x: f32, y: f32| {
            for i in 1..=4 {
                let g = i as f32 * 2.0;
                fill_round(pm, x - g, y - g + 3.0, 40.0 + 2.0 * g, 30.0 + 2.0 * g, 8.0 + g, [0, 0, 0], 0.05);
            }
            fill_round(pm, x, y, 40.0, 30.0, 8.0, [33, 31, 38], 1.0);
            stroke_round(pm, x, y, 40.0, 30.0, 8.0, 1.0, [73, 69, 79], 1.0);
        };
        let mut kept = Pixmap::new(64, 56).unwrap();
        draw(&mut kept.as_mut(), 12.0, 12.0);
        let sprite = Sprite::new(kept);
        // partly off each edge too
        for (x, y) in [(20, 16), (-30, 10), (70, 50), (5, -20)] {
            let mut direct = test_shot(96, 80);
            let mut stamped = direct.clone();
            draw(&mut direct.as_mut(), x as f32 + 12.0, y as f32 + 12.0);
            sprite.stamp(&mut stamped.as_mut(), x, y);
            let worst = direct.data().iter().zip(stamped.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 3, "off by {worst} at {x},{y}");
        }
    }

    #[test]
    fn frames_are_filtered_and_dimmed_like_single_colours() {
        let shot = test_shot(200, 150);
        let theme = Theme::default();
        let view = filter_frame(&shot, Vision::Protan, 0.8);
        let dimmed = dim_frame(&view, &theme);
        let filter = FrameFilter::new(Vision::Protan, 0.8);
        for (x, y) in [(0, 0), (199, 149), (37, 20), (150, 100), (10, 140)] {
            let seen = filter.apply(pixel(&shot, x, y));
            assert_eq!(pixel(&view, x, y), seen);
            let mut px = [seen[0], seen[1], seen[2], 255];
            blend(&mut px, theme.background, strength(DIM, 1.0));
            assert_eq!(pixel(&dimmed, x, y), [px[0], px[1], px[2]]);
        }
    }

    #[test]
    fn red_and_blue_change_places() {
        let mut wire = [0u8; 8];
        to_bgrx(&[1, 2, 3, 4, 250, 251, 252, 0], &mut wire);
        assert_eq!(wire, [3, 2, 1, 255, 252, 251, 250, 255]);
    }
}
