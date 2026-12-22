//! A colour with its opacity, written and read in each format.

use crate::{
    colour::{self, CopyFormat},
    oklab_to_rgb,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shade {
    pub rgb: [u8; 3],
    /// From 0 to 1.
    pub alpha: f32,
}

impl Shade {
    pub fn solid(rgb: [u8; 3]) -> Shade {
        Shade { rgb, alpha: 1.0 }
    }

    /// With the opacity as eight bits hold it, which is how it is saved: a
    /// colour that comes back from the file is then the same one.
    pub fn kept(self) -> Shade {
        Shade { alpha: (self.alpha * 255.0).round() / 255.0, ..self }
    }

    /// Whether there is any opacity to write: one that rounds to all of it is none.
    fn clear(self) -> bool {
        self.alpha < 0.995
    }

    /// The colour as CSS, ready to paste.
    pub fn css(self, format: CopyFormat) -> String {
        let solid = format.value(self.rgb);
        if !self.clear() {
            return solid;
        }
        let a = self.alpha;
        match format {
            CopyFormat::Hex => format!("{solid}{:02X}", (a * 255.0).round() as u8),
            CopyFormat::Rgb => format!("rgba{}, {a:.2})", solid[3..].trim_end_matches(')')),
            CopyFormat::Hsl => format!("hsla{}, {a:.2})", solid[3..].trim_end_matches(')')),
            CopyFormat::Oklch => format!("{} / {a:.2})", solid.trim_end_matches(')')),
        }
    }

    /// The same without the name around it, as a field shows it.
    pub fn short(self, format: CopyFormat) -> String {
        let css = self.css(format);
        match css.split_once('(') {
            Some((_, inner)) => inner.trim_end_matches(')').to_string(),
            None => css,
        }
    }

    pub fn percent(self) -> String {
        format!("{:.0}%", self.alpha * 100.0)
    }
}

/// An opacity written as 0.5, 50 or 50%.
pub fn read_alpha(text: &str) -> Option<f32> {
    let t = text.trim();
    let v: f32 = t.trim_end_matches('%').trim().parse().ok().filter(|v: &f32| v.is_finite() && *v >= 0.0)?;
    Some(if t.ends_with('%') || v > 1.0 { v / 100.0 } else { v }.min(1.0))
}

/// What a person typed or pasted: a code in `format`, or in any other that
/// says itself what it is ("#…", "rgb(…)"). Without an opacity it is solid.
pub fn read(text: &str, format: CopyFormat) -> Option<Shade> {
    let t = text.trim().trim_end_matches(';').to_ascii_lowercase();
    let (format, inner) = match t.split_once('(') {
        Some((name, inner)) => {
            let format = CopyFormat::parse(name.trim().trim_end_matches('a'))?;
            (format, inner.trim_end().strip_suffix(')')?)
        }
        None if t.starts_with('#') => (CopyFormat::Hex, &t[..]),
        None => (format, &t[..]),
    };
    if format == CopyFormat::Hex {
        let rgb = colour::parse_hex(inner)?;
        let digits = inner.trim().trim_start_matches('#');
        let digits = digits.strip_prefix("0x").unwrap_or(digits);
        let alpha = match digits.len() {
            4 => u8::from_str_radix(&digits[3..], 16).ok()? * 17,
            8 => u8::from_str_radix(&digits[6..], 16).ok()?,
            _ => 255,
        };
        return Some(Shade { rgb, alpha: alpha as f32 / 255.0 });
    }
    let parts: Vec<&str> = inner.split([',', '/', ' ', '\t']).filter(|p| !p.is_empty()).collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let number = |p: &str, max: f32| -> Option<f32> {
        let p = p.trim_end_matches("deg").trim_end_matches(['%', '°']);
        p.parse().ok().filter(|v: &f32| (0.0..=max).contains(v))
    };
    let rgb = match format {
        CopyFormat::Rgb => {
            let mut rgb = [0; 3];
            for (to, p) in rgb.iter_mut().zip(&parts) {
                *to = number(p, 255.0)?.round() as u8;
            }
            rgb
        }
        CopyFormat::Hsl => hsl_to_rgb([number(parts[0], 360.0)?, number(parts[1], 100.0)?, number(parts[2], 100.0)?]),
        _ => {
            let l = if parts[0].ends_with('%') { number(parts[0], 100.0)? / 100.0 } else { number(parts[0], 1.0)? };
            let (c, h) = (number(parts[1], 0.5)?, number(parts[2], 360.0)?.to_radians());
            oklab_to_rgb([l, c * h.cos(), c * h.sin()])
        }
    };
    let alpha = match parts.get(3) {
        Some(p) => read_alpha(p)?,
        None => 1.0,
    };
    Some(Shade { rgb, alpha })
}

pub fn hsl_to_rgb([h, s, l]: [f32; 3]) -> [u8; 3] {
    let (s, l) = (s / 100.0, l / 100.0);
    let v = l + s * l.min(1.0 - l);
    hsv_to_rgb([h, if v == 0.0 { 0.0 } else { 2.0 * (1.0 - l / v) }, v])
}

/// Hue in degrees, saturation and value from 0 to 1.
pub fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let f = |n: f32| {
        let k = (n + h / 60.0) % 6.0;
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    [f(5.0), f(3.0), f(1.0)]
}

pub fn rgb_to_hsv(rgb: [u8; 3]) -> [f32; 3] {
    let [h, ..] = colour::hsl(rgb);
    let max = rgb.into_iter().max().unwrap_or(0) as f32;
    let min = rgb.into_iter().min().unwrap_or(0) as f32;
    [h, if max == 0.0 { 0.0 } else { (max - min) / max }, max / 255.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Shade = Shade { rgb: [58, 123, 213], alpha: 0.5 };

    #[test]
    fn a_solid_colour_is_written_as_a_pick_copies_it() {
        for f in CopyFormat::ALL {
            assert_eq!(Shade::solid(HALF.rgb).css(f), f.value(HALF.rgb));
        }
    }

    #[test]
    fn opacity_is_written_the_way_css_does() {
        assert_eq!(HALF.css(CopyFormat::Hex), "#3A7BD580");
        assert_eq!(HALF.css(CopyFormat::Rgb), "rgba(58, 123, 213, 0.50)");
        assert_eq!(HALF.css(CopyFormat::Hsl), "hsla(215, 65%, 53%, 0.50)");
        assert!(HALF.css(CopyFormat::Oklch).ends_with(" / 0.50)"));
        assert_eq!(HALF.short(CopyFormat::Rgb), "58, 123, 213, 0.50");
        assert_eq!(HALF.short(CopyFormat::Hex), "#3A7BD580");
        assert_eq!(HALF.percent(), "50%");
    }

    #[test]
    fn what_is_written_is_read_back() {
        for shade in [HALF, Shade::solid([1, 2, 3]), Shade::solid([255, 255, 255]), Shade::solid([0, 0, 0])] {
            for text in [shade.css(CopyFormat::Rgb), shade.short(CopyFormat::Rgb)] {
                assert_eq!(read(&text, CopyFormat::Rgb), Some(shade), "{text}");
            }
            let hex = read(&shade.css(CopyFormat::Hex), CopyFormat::Oklch).unwrap();
            assert_eq!(hex.rgb, shade.rgb);
            assert!((hex.alpha - shade.alpha).abs() < 0.005);
            // three decimals of OKLCH come within a step of the colour
            for text in [shade.css(CopyFormat::Oklch), shade.short(CopyFormat::Oklch)] {
                let back = read(&text, CopyFormat::Oklch).unwrap();
                assert!(back.rgb.iter().zip(shade.rgb).all(|(a, b)| a.abs_diff(b) <= 1), "{text}: {back:?}");
            }
        }
        assert_eq!(read("hsl(0, 100%, 50%)", CopyFormat::Hex), Some(Shade::solid([255, 0, 0])));
        assert_eq!(read("120, 100%, 25%", CopyFormat::Hsl), Some(Shade::solid([0, 128, 0])));
        assert_eq!(read("240 100 50", CopyFormat::Hsl), Some(Shade::solid([0, 0, 255])));
        assert_eq!(read(" 3a7bd5 ", CopyFormat::Hex), Some(Shade::solid(HALF.rgb)));
        assert_eq!(read("#abcf", CopyFormat::Rgb), Some(Shade::solid([0xaa, 0xbb, 0xcc])));
    }

    #[test]
    fn what_is_no_colour_is_not_read() {
        for (text, f) in [
            ("", CopyFormat::Hex),
            ("#12345", CopyFormat::Hex),
            ("#ééé", CopyFormat::Hex),
            ("256, 0, 0", CopyFormat::Rgb),
            ("1, 2", CopyFormat::Rgb),
            ("1, 2, 3, 4, 5", CopyFormat::Rgb),
            ("nan, 1, 1", CopyFormat::Rgb),
            ("-1, 2, 3", CopyFormat::Rgb),
            ("rgb(1, 2, 3", CopyFormat::Rgb),
            ("lab(1 2 3)", CopyFormat::Rgb),
            ("361, 10, 10", CopyFormat::Hsl),
            ("1.2 0.1 20", CopyFormat::Oklch),
            ("0.5 0.6 20", CopyFormat::Oklch),
        ] {
            assert_eq!(read(text, f), None, "{text}");
        }
    }

    #[test]
    fn an_opacity_is_read_as_a_share_or_in_percent() {
        assert_eq!(read_alpha("50%"), Some(0.5));
        assert_eq!(read_alpha("50"), Some(0.5));
        assert_eq!(read_alpha("0.5"), Some(0.5));
        assert_eq!(read_alpha("1%"), Some(0.01));
        assert_eq!(read_alpha("400"), Some(1.0));
        for bad in ["", "x", "-1", "nan", "inf"] {
            assert_eq!(read_alpha(bad), None, "{bad}");
        }
    }

    #[test]
    fn every_channel_survives_hue_saturation_and_value() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let c = [r as u8, g as u8, b as u8];
                    assert_eq!(hsv_to_rgb(rgb_to_hsv(c)), c);
                    assert_eq!(hsl_to_rgb(colour::hsl(c)), c);
                }
            }
        }
    }
}
