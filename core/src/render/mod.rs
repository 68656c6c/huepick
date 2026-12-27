use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use ab_glyph::{Font, FontArc, GlyphId, PxScale, ScaleFont, point};
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, PixmapMut, PixmapRef, Stroke, Transform};

use crate::{
    colour::{self, CopyFormat, FrameFilter, NameList, Vision},
    theme::{Fonts, Theme},
};

mod card;
mod keys;
mod overlay;
mod paint;
mod screen;
mod sprite;
mod text;

use self::card::*;
pub(crate) use self::card::vision_name;
pub use self::keys::*;
pub use self::overlay::*;
pub use self::paint::*;
pub use self::screen::*;
pub use self::sprite::*;
pub use self::text::*;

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
    pixel_in(p.as_ref(), x, y)
}

/// `pixel` of pixels held elsewhere, such as a picture another toolkit decoded.
pub fn pixel_in(p: PixmapRef, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * p.width() + x) * 4) as usize;
    let d = p.data();
    [d[i], d[i + 1], d[i + 2]]
}

pub fn sample(shot: &Pixmap, sel: &Selection) -> Sample {
    sample_in(shot.as_ref(), sel)
}

/// `sample` of pixels held elsewhere.
pub fn sample_in(shot: PixmapRef, sel: &Selection) -> Sample {
    let rect = sel.rect(shot.width(), shot.height());
    let (x0, y0, w, h) = rect;
    let mut sum = [0u64; 3];
    let mut bins = vec![(0u32, [0u64; 3]); 4096];
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let c = pixel_in(shot, x, y);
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

pub struct Options {
    pub list: NameList,
    pub severity: f32,
    pub vision: Vision,
    /// noctalia's shell.corner_radius_scale
    pub radius_scale: f32,
    /// Marked on the card; what a pick copies.
    pub copy: CopyFormat,
    /// Whether the mark also says "copy". On a touch screen, which has a
    /// button for that, the word would look like another one.
    pub copy_word: bool,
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
        let msg = format!("viewing as {}", vision_name(opt.vision));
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

    drawn.push(card(out, fr.base.as_ref(), u, &s, &sel, at, theme, fonts, opt));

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

/// Logical size of the companion chip.
pub const CHIP: (f32, f32) = (248.0, 46.0);

/// The companion's chip: swatch, name, plain description and hex, on a
/// transparent pixmap of `CHIP` times `u`.
/// Four colour quadrants in a circle: huepick's icon, for a tray.
pub fn icon(size: u32) -> Pixmap {
    let quads = [[0x3f, 0x7f, 0xd9], [0xe5, 0x4b, 0x4b], [0xf2, 0xc1, 0x4e], [0x4c, 0xaf, 0x50]];
    let mut out = Pixmap::new(size, size).expect("an icon has a size");
    let c = size as f32 / 2.0;
    for (i, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (dx, dy) = ((i as u32 % size) as f32 + 0.5 - c, (i as u32 / size) as f32 + 0.5 - c);
        let a = (c - 1.0 - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
        let q = quads[usize::from(dx >= 0.0) | usize::from(dy >= 0.0) << 1];
        for (d, s) in px.iter_mut().zip(q) {
            *d = (s as f32 * a) as u8;
        }
        px[3] = (a * 255.0) as u8;
    }
    out
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_shot;

    fn options() -> Options {
        Options { list: NameList::BestOf, severity: 1.0, vision: Vision::Normal, radius_scale: 1.0, copy: CopyFormat::Hex, copy_word: true, keys: false, keys_hover: false }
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

    /// A phone draws the picture itself and lays the card over it, so the
    /// card on its own must be the card a whole frame has.
    #[test]
    fn the_card_alone_is_the_card_of_a_whole_frame() {
        let (w, h) = (1000, 800);
        let shot = test_shot(w, h);
        let theme = Theme::default();
        let fonts = Fonts::load(None, |_, _| None);
        let dimmed = dim_frame(&shot, &theme);
        for (u, anchor) in [(1.0, None), (1.5, None), (1.0, Some((60.0, 70.0)))] {
            let sel = Selection { cursor: (100.0, 100.0), anchor, hover_size: 1 };
            let fr = Frame { base: &shot, dimmed: &dimmed, truth: &shot, sel: Some(sel), u };
            let mut whole = Pixmap::new(w, h).unwrap();
            render(&mut whole, &fr, &theme, &fonts, &options());
            let at = plan(w, h, &fr).unwrap().card;

            let s = sample_in(shot.as_ref(), &sel);
            let (ew, eh) = card_extent(s.dominant.len(), u);
            let mut alone = Pixmap::new(ew, eh).unwrap();
            alone.fill(Color::WHITE);
            let used = card_alone(&mut alone.as_mut(), shot.as_ref(), &s, &sel, u, &theme, &fonts, &options());
            assert_eq!(used, (ew, eh));
            let m = card_margin(u);
            let (mut solid, mut clear) = (0, 0);
            for y in 0..eh {
                for x in 0..ew {
                    let px = &alone.data()[((y * ew + x) * 4) as usize..][..4];
                    match px[3] {
                        255 => {
                            solid += 1;
                            let (fx, fy) = (at.0 as u32 + x - m as u32, at.1 as u32 + y - m as u32);
                            assert_eq!([px[0], px[1], px[2]], pixel(&whole, fx, fy), "at {x},{y} of the card at {u}×");
                        }
                        0 => clear += 1,
                        _ => {}
                    }
                }
            }
            // the panel is solid, and what was there before is gone from around it
            let (cw, ch) = card_size(s.dominant.len(), u);
            assert!(solid as f32 > cw * ch * 0.98, "{solid} solid of {}", cw * ch);
            assert!(clear > 0);
        }
    }

    #[test]
    fn a_sample_read_in_place_is_the_sample() {
        let shot = test_shot(200, 150);
        for anchor in [None, Some((20.0, 30.0))] {
            let sel = Selection { cursor: (90.0, 70.0), anchor, hover_size: 1 };
            let (a, b) = (sample(&shot, &sel), sample_in(shot.as_ref(), &sel));
            assert_eq!((a.colour, a.rect, a.dominant), (b.colour, b.rect, b.dominant));
        }
        assert_eq!(pixel_in(shot.as_ref(), 37, 20), pixel(&shot, 37, 20));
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
