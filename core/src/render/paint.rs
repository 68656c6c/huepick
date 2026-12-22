//! Filling and blending on a pixmap: spans, rectangles, rounded shapes.

use super::*;

/// How strongly a colour of opacity `a` lands on a pixel it covers by `k`,
/// from 0 to 256.
pub(crate) fn strength(a: f32, k: f32) -> u32 {
    ((a * k).clamp(0.0, 1.0) * 256.0 + 0.5) as u32
}

/// Colour `c` over one premultiplied RGBA pixel, at a strength of 0 to 256.
#[inline(always)]
pub(crate) fn blend(px: &mut [u8], c: [u8; 3], s: u32) {
    let inv = 256 - s;
    px[0] = ((c[0] as u32 * s + px[0] as u32 * inv + 128) >> 8) as u8;
    px[1] = ((c[1] as u32 * s + px[1] as u32 * inv + 128) >> 8) as u8;
    px[2] = ((c[2] as u32 * s + px[2] as u32 * inv + 128) >> 8) as u8;
    px[3] = ((255 * s + px[3] as u32 * inv + 128) >> 8) as u8;
}

/// Colour `c` over a run of pixels.
pub(super) fn fill_span(row: &mut [u8], c: [u8; 3], s: u32) {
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
pub(crate) fn fill(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, c: [u8; 3], a: f32) {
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

pub(super) fn outline(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, width: f32, c: [u8; 3], a: f32) {
    let t = width;
    fill(pm, x, y, w, t, c, a);
    fill(pm, x, y + h - t, w, t, c, a);
    fill(pm, x, y + t, t, h - 2.0 * t, c, a);
    fill(pm, x + w - t, y + t, t, h - 2.0 * t, c, a);
}

/// A slanted line, for the cross on the close button.
pub(super) fn line(pm: &mut PixmapMut, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: [u8; 3], a: f32) {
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
pub(crate) struct RoundBox {
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    r: f32,
}

impl RoundBox {
    pub(crate) fn new(x: f32, y: f32, w: f32, h: f32, r: f32) -> RoundBox {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        RoundBox { cx: x + w / 2.0, cy: y + h / 2.0, hw: w / 2.0, hh: h / 2.0, r }
    }

    /// How much of pixel (px, py) the box covers, from its distance to the edge.
    #[inline(always)]
    pub(crate) fn cover(&self, px: i32, py: i32) -> f32 {
        let qx = (px as f32 + 0.5 - self.cx).abs() - (self.hw - self.r);
        let qy = (py as f32 + 0.5 - self.cy).abs() - (self.hh - self.r);
        // only inside a corner's square is the distance one to its arc
        let d = if qx > 0.0 && qy > 0.0 { (qx * qx + qy * qy).sqrt() } else { qx.max(qy) } - self.r;
        (0.5 - d).clamp(0.0, 1.0)
    }

    /// The same for a pixel of row `py` away from the corners and the sides.
    pub(super) fn cover_row(&self, py: i32) -> f32 {
        (0.5 - ((py as f32 + 0.5 - self.cy).abs() - self.hh)).clamp(0.0, 1.0)
    }

    /// Where row `py` crosses the left edge: the columns from the first the
    /// box touches to the first it covers as fully as the middle of the row.
    /// The right edge mirrors it. None for a row the box does not reach.
    pub(super) fn edge(&self, py: i32) -> Option<(f32, f32)> {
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
pub(super) fn round_shape(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, ring: Option<f32>, c: [u8; 3], a: f32) {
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

pub(crate) fn fill_round(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
    round_shape(pm, x, y, w, h, r, None, c, a);
}

pub(crate) fn stroke_round(pm: &mut PixmapMut, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: [u8; 3], a: f32) {
    round_shape(pm, x, y, w, h, r, Some(width), c, a);
}

/// A region of the frame, in buffer pixels: x, y, width, height.
pub type Region = (i32, i32, i32, i32);

/// Bounds of a float rectangle, two pixels wider on each side for antialiasing.
pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Region {
    let (x0, y0) = ((x - 2.0).floor() as i32, (y - 2.0).floor() as i32);
    (x0, y0, (x + w + 2.0).ceil() as i32 - x0, (y + h + 2.0).ceil() as i32 - y0)
}

/// Copies `r` of `src` into `out`, clipped to the frame.
pub(super) fn restore(out: &mut PixmapMut, src: &Pixmap, r: Region) {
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
pub(super) fn outside(r: Region, hole: Region) -> impl Iterator<Item = Region> {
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
