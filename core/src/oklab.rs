// Shared with build.rs through include!, so no crate imports here.

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

pub fn rgb_to_linear(rgb: [u8; 3]) -> [f32; 3] {
    rgb.map(|c| srgb_to_linear(c as f32 / 255.0))
}

pub fn linear_to_rgb(lin: [f32; 3]) -> [u8; 3] {
    lin.map(|c| (linear_to_srgb(c) * 255.0).round() as u8)
}

pub fn linear_to_oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub fn rgb_to_oklab(rgb: [u8; 3]) -> [f32; 3] {
    linear_to_oklab(rgb_to_linear(rgb))
}

pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    let h = h.strip_prefix("0x").unwrap_or(h);
    // only digits: a length in bytes says nothing about other characters,
    // and a sign would pass as part of a number
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let full: String = match h.len() {
        3 | 4 => h.chars().take(3).flat_map(|c| [c, c]).collect(),
        6 | 8 => h[..6].to_string(),
        _ => return None,
    };
    let v = u32::from_str_radix(&full, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

// Grid over OKLab for the name lookup: L in [0, 1], a and b in [-AB, AB].
pub const GRID: usize = 24;
pub const AB: f32 = 0.35;

pub fn grid_cell(lab: [f32; 3]) -> [usize; 3] {
    let f = |v: f32, lo: f32, hi: f32| {
        (((v - lo) / (hi - lo)) * GRID as f32).floor().clamp(0.0, GRID as f32 - 1.0) as usize
    };
    [f(lab[0], 0.0, 1.0), f(lab[1], -AB, AB), f(lab[2], -AB, AB)]
}
