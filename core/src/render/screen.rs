//! Whole frames remade: a vision simulation, and the dimming around a sample.

use super::*;

/// A frame made from `src` a band of rows at a time, the bands shared out
/// between the cores: `f` fills its band from the same rows of `src`.
pub(super) fn remake(src: &Pixmap, f: impl Fn(&[u8], &mut [u8]) + Sync) -> Pixmap {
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

pub(super) const DIM: f32 = 0.35;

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
