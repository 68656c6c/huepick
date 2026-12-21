//! Fonts and the drawing of text, with what was measured and drawn kept.

use super::*;

/// One glyph's coverage at a size and a quarter-pixel offset.
pub(super) struct Raster {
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
pub(super) struct Seen {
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

    pub(super) fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The glyph of `ch` and the pen's way to it and past it: the kerning
    /// after `prev`, then its advance.
    pub(super) fn step(&self, seen: &mut Seen, px: f32, prev: Option<GlyphId>, ch: char) -> (GlyphId, f32, f32) {
        let size = px.to_bits();
        let f = self.font.as_scaled(PxScale::from(px));
        let (id, advance) = *seen.glyphs.entry((size, ch)).or_insert_with(|| {
            let id = f.glyph_id(ch);
            (id, f.h_advance(id))
        });
        let kern = prev.map_or(0.0, |p| *seen.kerns.entry((size, p, id)).or_insert_with(|| f.kern(p, id)));
        (id, kern, advance)
    }

    pub(super) fn raster(&self, seen: &mut Seen, id: GlyphId, px: f32, sub: (u8, u8)) -> Arc<Raster> {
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
pub(super) fn quarter(v: f32) -> (i32, u8) {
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
