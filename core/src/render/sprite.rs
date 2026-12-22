//! A drawing kept to be stamped again, and the keys such copies are kept by.

use super::*;

/// A drawing kept to stamp onto later frames: premultiplied RGBA, with the
/// run of each row that is not empty and the run inside it that is opaque.
pub(super) struct Sprite {
    pm: Pixmap,
    /// What each byte lets through of the pixel under it: 255 less its
    /// pixel's alpha, so that blending is one pass over plain bytes.
    under: Vec<u8>,
    rows: Vec<[usize; 4]>,
}

impl Sprite {
    pub(super) fn new(pm: Pixmap) -> Sprite {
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
    pub(super) fn stamp(&self, out: &mut PixmapMut, x: i32, y: i32) {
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
pub(super) struct CardKey {
    pub(super) u: u32,
    pub(super) radius: u32,
    pub(super) colours: [[u8; 3]; 5],
    pub(super) copy: CopyFormat,
    pub(super) copy_word: bool,
    pub(super) vision: Vision,
    pub(super) dominant: usize,
}

/// What a `Fonts` has drawn before and can stamp again.
#[derive(Default)]
pub struct Cache {
    pub(super) card: Mutex<Option<(CardKey, Arc<Sprite>)>>,
    pub(super) keys: Mutex<Option<(KeysKey, Arc<Sprite>)>>,
}

/// What the key reference over the overlay looks like depends on.
#[derive(PartialEq)]
pub(super) struct KeysKey {
    pub(super) u: u32,
    pub(super) radius: u32,
    pub(super) colours: [[u8; 3]; 6],
    pub(super) hover: bool,
}
