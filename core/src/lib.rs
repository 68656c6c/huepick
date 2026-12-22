//! Everything huepick does that needs no display: colour names, vision
//! simulation, and drawing the overlay and chip into a pixmap. The platform
//! backends capture the screen, show what this draws and feed it input.

pub mod colour;
pub mod oklab;
pub mod panel;
pub mod render;
pub mod theme;

pub use tiny_skia::{Pixmap, PixmapMut, PixmapRef};

pub fn load_ppm(bytes: &[u8]) -> Option<Pixmap> {
    // P6 <w> <h> <max> then raw RGB; grim writes no comments
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let s = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(std::str::from_utf8(&bytes[s..i]).ok()?.to_string());
    }
    i += 1;
    if fields[0] != "P6" || fields[3] != "255" {
        return None;
    }
    let (w, h): (u32, u32) = (fields[1].parse().ok()?, fields[2].parse().ok()?);
    // counted in full: a size from the header can be anything
    let len = (w as usize).checked_mul(h as usize)?.checked_mul(3)?;
    let rgb = bytes.get(i..i.checked_add(len)?)?;
    let mut pm = Pixmap::new(w, h)?;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
        d[..3].copy_from_slice(s);
        d[3] = 255;
    }
    Some(pm)
}

/// A test card for previews: hue sweep, a red/green row that protan and deutan
/// eyes confuse, and a grey ramp.
pub fn test_shot(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let data = pm.data_mut();
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let c = if y < h / 2 {
                let lch = [0.7 - 0.3 * (y as f32 / (h / 2) as f32), 0.15, fx * 360.0];
                let (a, b) = (lch[1] * lch[2].to_radians().cos(), lch[1] * lch[2].to_radians().sin());
                oklab_to_rgb([lch[0], a, b])
            } else if y < h * 3 / 4 {
                let band = (x * 8 / w) as usize;
                [[196, 60, 52], [112, 140, 48], [204, 120, 40], [92, 160, 90], [214, 76, 120], [86, 110, 200], [120, 92, 170], [60, 150, 160]][band]
            } else {
                let g = (fx * 255.0) as u8;
                [g, g, g]
            };
            let i = ((y * w + x) * 4) as usize;
            data[i..i + 3].copy_from_slice(&c);
            data[i + 3] = 255;
        }
    }
    pm
}

fn oklab_to_rgb([l, a, b]: [f32; 3]) -> [u8; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    oklab::linear_to_rgb([
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ])
}

pub const MAX_HOVER: u32 = 255;
/// Scroll distance of one notch from a touchpad, in Wayland axis units.
pub const SCROLL_NOTCH: f64 = 10.0;

/// Next sample size, odd so the square stays centred on the pointer. Steps grow
/// with the size, so a few notches go from one pixel to a large patch.
pub fn resize(size: u32, grow: bool) -> u32 {
    let step = (size / 4).max(1) * 2;
    let next = if grow { size + step } else { size.saturating_sub(step).max(1) };
    (next | 1).min(MAX_HOVER)
}

#[cfg(test)]
mod tests {
    use super::{load_ppm, resize};

    #[test]
    fn a_ppm_is_read_as_its_pixels() {
        let pm = load_ppm(b"P6\n2 1\n255\n\x01\x02\x03\xfa\xfb\xfc").unwrap();
        assert_eq!(pm.data(), [1, 2, 3, 255, 250, 251, 252, 255]);
    }

    #[test]
    fn a_ppm_that_claims_more_than_it_holds_is_refused() {
        assert!(load_ppm(b"P6\n2 2\n255\n\x01\x02\x03").is_none());
        // a size whose byte count wraps round 32 bits to one this data covers
        let mut wrapped = b"P6\n37838 37838\n255\n".to_vec();
        wrapped.resize(wrapped.len() + 175_436, 0);
        assert!(load_ppm(&wrapped).is_none());
        assert!(load_ppm(b"P6 1 1").is_none());
    }

    #[test]
    fn resize_stays_odd_and_round_trips_to_one() {
        let mut s = 1;
        let mut ups = 0;
        while s < super::MAX_HOVER {
            s = resize(s, true);
            assert_eq!(s % 2, 1);
            ups += 1;
        }
        assert!(ups < 20, "{ups} notches to the maximum");
        for _ in 0..40 {
            s = resize(s, false);
        }
        assert_eq!(s, 1);
    }
}

/// A file in huepick's state directory: `$XDG_STATE_HOME/huepick` on Linux,
/// `%LOCALAPPDATA%\huepick` on Windows.
pub fn state_file(name: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("huepick").join(name))
}

/// True the first time it is asked about `name`, and never again.
pub fn first_time(name: &str) -> bool {
    let Some(p) = state_file(name) else { return false };
    if p.exists() {
        return false;
    }
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(p, "").is_ok()
}
