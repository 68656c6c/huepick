pub use crate::oklab::*;

mod tables {
    include!(concat!(env!("OUT_DIR"), "/names.rs"));
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameList {
    Full,
    BestOf,
}

struct List {
    names: &'static [&'static str],
    rgb: &'static [[u8; 3]],
    lab: &'static [[f32; 3]],
    start: &'static [u32],
    items: &'static [u32],
}

fn list(which: NameList) -> List {
    use tables::*;
    match which {
        NameList::Full => List {
            names: FULL_NAMES,
            rgb: FULL_RGB,
            lab: FULL_LAB,
            start: FULL_CELL_START,
            items: FULL_CELL_ITEMS,
        },
        NameList::BestOf => List {
            names: BESTOF_NAMES,
            rgb: BESTOF_RGB,
            lab: BESTOF_LAB,
            start: BESTOF_CELL_START,
            items: BESTOF_CELL_ITEMS,
        },
    }
}


#[derive(Clone, Copy, Debug)]
pub struct Named {
    pub name: &'static str,
    pub rgb: [u8; 3],
    pub delta_e: f32,
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

#[cfg(test)]
pub fn delta_e(a: [u8; 3], b: [u8; 3]) -> f32 {
    dist2(rgb_to_oklab(a), rgb_to_oklab(b)).sqrt() * 100.0
}

/// Nearest name in OKLab. Searches grid shells outwards and stops once no
/// unvisited cell can hold anything closer than the best match so far.
pub fn nearest(rgb: [u8; 3], which: NameList) -> Named {
    let l = list(which);
    let q = rgb_to_oklab(rgb);
    let c = grid_cell(q);
    // smallest cell edge, which bounds the distance to the next shell
    let edge = (1.0 / GRID as f32).min(2.0 * AB / GRID as f32);
    let mut best = (f32::MAX, 0usize);
    for r in 0..GRID as i32 {
        if best.0 != f32::MAX && ((r - 1).max(0) as f32 * edge).powi(2) > best.0 {
            break;
        }
        for x in (c[0] as i32 - r)..=(c[0] as i32 + r) {
            for y in (c[1] as i32 - r)..=(c[1] as i32 + r) {
                for z in (c[2] as i32 - r)..=(c[2] as i32 + r) {
                    let on_shell = (x - c[0] as i32).abs() == r
                        || (y - c[1] as i32).abs() == r
                        || (z - c[2] as i32).abs() == r;
                    let g = GRID as i32;
                    if !on_shell || x < 0 || y < 0 || z < 0 || x >= g || y >= g || z >= g {
                        continue;
                    }
                    let cell = ((x * g + y) * g + z) as usize;
                    for &i in &l.items[l.start[cell] as usize..l.start[cell + 1] as usize] {
                        let d = dist2(q, l.lab[i as usize]);
                        if d < best.0 {
                            best = (d, i as usize);
                        }
                    }
                }
            }
        }
    }
    Named {
        name: l.names[best.1],
        rgb: l.rgb[best.1],
        delta_e: best.0.sqrt() * 100.0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vision {
    Normal,
    Protan,
    Deutan,
    Tritan,
    Achroma,
}

impl Vision {
    pub const ALL: [Vision; 5] = [
        Vision::Normal,
        Vision::Protan,
        Vision::Deutan,
        Vision::Tritan,
        Vision::Achroma,
    ];
    pub const DEFICIENT: [Vision; 4] = [Vision::Protan, Vision::Deutan, Vision::Tritan, Vision::Achroma];

    pub fn label(self) -> &'static str {
        match self {
            Vision::Normal => "normal",
            Vision::Protan => "protan",
            Vision::Deutan => "deutan",
            Vision::Tritan => "tritan",
            Vision::Achroma => "achroma",
        }
    }

    pub fn parse(s: &str) -> Option<Vision> {
        Vision::ALL.into_iter().find(|v| v.label() == s)
    }

    pub fn next(self) -> Vision {
        let i = Vision::ALL.iter().position(|v| *v == self).unwrap();
        Vision::ALL[(i + 1) % Vision::ALL.len()]
    }
}

// Machado, Oliveira and Fernandes (2009), severity 1.0, applied in linear RGB.
const PROTAN: [[f32; 3]; 3] = [
    [0.152_286, 1.052_583, -0.204_868],
    [0.114_503, 0.786_281, 0.099_216],
    [-0.003_882, -0.048_116, 1.051_998],
];
const DEUTAN: [[f32; 3]; 3] = [
    [0.367_322, 0.860_646, -0.227_968],
    [0.280_085, 0.672_501, 0.047_413],
    [-0.011_820, 0.042_940, 0.968_881],
];
const TRITAN: [[f32; 3]; 3] = [
    [1.255_528, -0.076_749, -0.178_779],
    [-0.078_411, 0.930_809, 0.147_602],
    [0.004_733, 0.691_367, 0.303_900],
];

/// A 3x3 matrix on linear RGB; severity blends from the identity.
pub fn vision_matrix(v: Vision, severity: f32) -> [[f32; 3]; 3] {
    let m = match v {
        Vision::Normal => return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        Vision::Protan => PROTAN,
        Vision::Deutan => DEUTAN,
        Vision::Tritan => TRITAN,
        Vision::Achroma => {
            let y = [0.212_6, 0.715_2, 0.072_2];
            [y, y, y]
        }
    };
    let s = severity.clamp(0.0, 1.0);
    let mut out = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            let id = if r == c { 1.0 } else { 0.0 };
            out[r][c] = id + (m[r][c] - id) * s;
        }
    }
    out
}

pub fn simulate(rgb: [u8; 3], v: Vision, severity: f32) -> [u8; 3] {
    let m = vision_matrix(v, severity);
    let l = rgb_to_linear(rgb);
    linear_to_rgb([0, 1, 2].map(|r| m[r][0] * l[0] + m[r][1] * l[1] + m[r][2] * l[2]))
}

/// Lookup tables for filtering a whole frame quickly: sRGB byte to linear.
pub struct FrameFilter {
    m: [[f32; 3]; 3],
    to_lin: [f32; 256],
    to_srgb: Vec<u8>,
}

const SRGB_STEPS: usize = 4096;

impl FrameFilter {
    pub fn new(v: Vision, severity: f32) -> Self {
        let mut to_lin = [0.0; 256];
        for (i, x) in to_lin.iter_mut().enumerate() {
            *x = srgb_to_linear(i as f32 / 255.0);
        }
        let to_srgb = (0..SRGB_STEPS)
            .map(|i| (linear_to_srgb(i as f32 / (SRGB_STEPS - 1) as f32) * 255.0).round() as u8)
            .collect();
        FrameFilter { m: vision_matrix(v, severity), to_lin, to_srgb }
    }

    pub fn apply(&self, rgb: [u8; 3]) -> [u8; 3] {
        let l = rgb.map(|c| self.to_lin[c as usize]);
        let m = &self.m;
        [0, 1, 2].map(|r| {
            let v = (m[r][0] * l[0] + m[r][1] * l[1] + m[r][2] * l[2]).clamp(0.0, 1.0);
            self.to_srgb[(v * (SRGB_STEPS - 1) as f32) as usize]
        })
    }
}

pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// What a pick copies to the clipboard. The overlay cycles it with Tab and
/// remembers it between runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CopyFormat {
    Hex,
    Rgb,
    Hsl,
    Oklch,
}

impl CopyFormat {
    pub const ALL: [CopyFormat; 4] = [CopyFormat::Hex, CopyFormat::Rgb, CopyFormat::Hsl, CopyFormat::Oklch];

    pub fn label(self) -> &'static str {
        match self {
            CopyFormat::Hex => "hex",
            CopyFormat::Rgb => "rgb",
            CopyFormat::Hsl => "hsl",
            CopyFormat::Oklch => "oklch",
        }
    }

    pub fn parse(s: &str) -> Option<CopyFormat> {
        CopyFormat::ALL.into_iter().find(|f| f.label() == s.trim())
    }

    pub fn next(self) -> CopyFormat {
        let i = CopyFormat::ALL.iter().position(|f| *f == self).unwrap();
        CopyFormat::ALL[(i + 1) % CopyFormat::ALL.len()]
    }

    /// The colour as CSS, ready to paste.
    pub fn value(self, rgb: [u8; 3]) -> String {
        match self {
            CopyFormat::Hex => hex(rgb).to_uppercase(),
            CopyFormat::Rgb => format!("rgb({}, {}, {})", rgb[0], rgb[1], rgb[2]),
            CopyFormat::Hsl => {
                let [h, s, l] = hsl(rgb);
                format!("hsl({:.0}, {s:.0}%, {l:.0}%)", hue(h, 1.0))
            }
            CopyFormat::Oklch => {
                let [l, c, h] = oklch(rgb);
                format!("oklch({l:.3} {c:.3} {:.1})", hue(h, 0.1))
            }
        }
    }

    fn state_path() -> Option<std::path::PathBuf> {
        crate::state_file("copy-format")
    }

    /// The format chosen last time, hex before the first choice.
    pub fn load() -> CopyFormat {
        Self::state_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| CopyFormat::parse(&s))
            .unwrap_or(CopyFormat::Hex)
    }

    pub fn save(self) {
        let Some(p) = Self::state_path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, self.label());
    }
}

/// A hue as it is written to the nearest `step` degrees: one that would
/// round up to a full turn is 0.
pub fn hue(h: f32, step: f32) -> f32 {
    let rounded = (h / step).round() * step;
    if rounded >= 360.0 { 0.0 } else { rounded }
}

pub fn oklch(rgb: [u8; 3]) -> [f32; 3] {
    let [l, a, b] = rgb_to_oklab(rgb);
    let h = b.atan2(a).to_degrees();
    [l, (a * a + b * b).sqrt(), if h < 0.0 { h + 360.0 } else { h }]
}

pub fn hsl(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return [0.0, 0.0, l * 100.0];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    [h, s * 100.0, l * 100.0]
}

/// A plain hue word, for when the evocative name says little about the hue
/// itself ("Midnight Express" is a blue). Bands are on OKLCH hue, where pure red
/// is at 29, orange at 71 and pure yellow at 110.
pub fn hue_word(rgb: [u8; 3]) -> &'static str {
    let [l, c, h] = oklch(rgb);
    if c < 0.03 {
        return if l < 0.2 {
            "black"
        } else if l > 0.93 {
            "white"
        } else {
            "grey"
        };
    }
    let base = match h {
        h if h < 15.0 => "pink",
        h if h < 31.0 => "red",
        h if h < 78.0 => "orange",
        h if h < 112.0 => "yellow",
        h if h < 160.0 => "green",
        h if h < 200.0 => "teal",
        h if h < 270.0 => "blue",
        h if h < 310.0 => "purple",
        h if h < 345.0 => "magenta",
        _ => "pink",
    };
    match (base, l) {
        ("orange", l) if l < 0.55 => "brown",
        ("yellow", l) if l < 0.6 => "olive",
        _ => base,
    }
}

pub fn tone_word(rgb: [u8; 3]) -> &'static str {
    let [l, c, _] = oklch(rgb);
    match (l, c) {
        (l, _) if l < 0.3 => "very dark",
        (l, _) if l < 0.5 => "dark",
        (l, c) if l > 0.85 && c < 0.08 => "pale",
        (l, _) if l > 0.75 => "light",
        (_, c) if c > 0.17 => "vivid",
        (_, c) if c < 0.06 => "muted",
        _ => "",
    }
}

pub fn plain_description(rgb: [u8; 3]) -> String {
    let t = tone_word(rgb);
    let h = hue_word(rgb);
    if t.is_empty() || matches!(h, "black" | "white") {
        h.to_string()
    } else {
        format!("{t} {h}")
    }
}

pub fn json_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

/// Everything the panel shows about one colour, as one JSON object.
pub fn describe_json(rgb: [u8; 3], list: NameList, severity: f32) -> String {
    let n = nearest(rgb, list);
    let [ol, oc, oh] = oklch(rgb);
    let [hh, hs, hl] = hsl(rgb);
    let mut sims = Vec::new();
    for v in Vision::DEFICIENT {
        let s = simulate(rgb, v, severity);
        let sn = nearest(s, list);
        sims.push(format!(
            "\"{}\":{{\"hex\":\"{}\",\"name\":\"{}\",\"plain\":\"{}\"}}",
            v.label(),
            hex(s),
            json_escape(sn.name),
            plain_description(s)
        ));
    }
    format!(
        "{{\"hex\":\"{}\",\"rgb\":[{},{},{}],\"hsl\":[{:.0},{:.0},{:.0}],\"oklch\":[{:.3},{:.3},{:.1}],\"name\":\"{}\",\"name_hex\":\"{}\",\"delta_e\":{:.1},\"plain\":\"{}\",\"vision\":{{{}}}}}",
        hex(rgb),
        rgb[0],
        rgb[1],
        rgb[2],
        hue(hh, 1.0),
        hs,
        hl,
        ol,
        oc,
        hue(oh, 0.1),
        json_escape(n.name),
        hex(n.rgb),
        n.delta_e,
        plain_description(rgb),
        sims.join(",")
    )
}

/// `describe_json` of a colour that was picked, with what the card marked to
/// be copied: whoever does the copying copies that.
pub fn picked_json(rgb: [u8; 3], list: NameList, severity: f32, copy: CopyFormat) -> String {
    let mut out = describe_json(rgb, list, severity);
    out.pop();
    out + &format!(",\"copy\":{{\"format\":\"{}\",\"value\":\"{}\"}}}}", copy.label(), json_escape(&copy.value(rgb)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute(rgb: [u8; 3], which: NameList) -> &'static str {
        let l = list(which);
        let q = rgb_to_oklab(rgb);
        let mut best = (f32::MAX, 0);
        for (i, lab) in l.lab.iter().enumerate() {
            let d = dist2(q, *lab);
            if d < best.0 {
                best = (d, i);
            }
        }
        l.names[best.1]
    }

    #[test]
    fn grid_matches_brute_force() {
        let mut seed = 0x1234_5678u32;
        for _ in 0..400 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let rgb = [(seed >> 16) as u8, (seed >> 8) as u8, seed as u8];
            for w in [NameList::Full, NameList::BestOf] {
                assert_eq!(nearest(rgb, w).name, brute(rgb, w), "{}", hex(rgb));
            }
        }
        for rgb in [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 0, 255], [0, 255, 0]] {
            assert_eq!(nearest(rgb, NameList::Full).name, brute(rgb, NameList::Full));
        }
    }

    #[test]
    fn well_known_colours_get_the_word_people_use() {
        for (word, colours) in [
            ("red", &["#ff0000", "#dc143c", "#b22222", "#8b0000", "#e34234", "#cd5c5c", "#fa8072", "#f44336"][..]),
            ("orange", &["#dd835b", "#e2725b", "#ff6347", "#ff4500", "#ff7f50", "#ff8c00", "#ffa500", "#f59e0b", "#d2691e", "#cd853f"]),
            ("brown", &["#a0522d", "#b7410e", "#8b4513", "#795548"]),
            ("yellow", &["#ffff00", "#ffd700", "#ffbf00", "#daa520", "#f0e68c", "#b8860b"]),
            ("olive", &["#808000"]),
            ("green", &["#00ff00", "#008000", "#9acd32", "#7fff00", "#adff2f", "#6b8e23"]),
            ("teal", &["#008080", "#00ffff"]),
            ("blue", &["#0000ff", "#000080", "#1e90ff"]),
            ("purple", &["#663399", "#8a2be2"]),
            ("pink", &["#ffc0cb", "#ff69b4"]),
        ] {
            for c in colours {
                assert_eq!(hue_word(parse_hex(c).unwrap()), word, "{c} {:?}", oklch(parse_hex(c).unwrap()));
            }
        }
    }

    #[test]
    fn exact_names() {
        assert_eq!(nearest([0, 0, 0], NameList::Full).delta_e, 0.0);
        assert_eq!(parse_hex("#3a7bd5"), Some([0x3a, 0x7b, 0xd5]));
        assert_eq!(parse_hex("fff"), Some([255, 255, 255]));
    }

    #[test]
    fn protan_collapses_red_green() {
        let r = simulate([200, 60, 50], Vision::Protan, 1.0);
        let g = simulate([90, 140, 50], Vision::Protan, 1.0);
        assert!(delta_e(r, g) < delta_e([200, 60, 50], [90, 140, 50]));
    }

    #[test]
    fn copy_formats_are_css() {
        let c = [161, 135, 58];
        assert_eq!(CopyFormat::Hex.value(c), "#A1873A");
        assert_eq!(CopyFormat::Rgb.value(c), "rgb(161, 135, 58)");
        assert!(CopyFormat::Hsl.value(c).starts_with("hsl(45, 47%, 43%"));
        assert!(CopyFormat::Oklch.value(c).starts_with("oklch(0."));
        let mut f = CopyFormat::Hex;
        for _ in 0..CopyFormat::ALL.len() {
            assert_eq!(CopyFormat::parse(f.label()), Some(f));
            f = f.next();
        }
        assert_eq!(f, CopyFormat::Hex);
    }

    #[test]
    fn a_pick_says_what_its_card_marked() {
        let c = [0x3a, 0x7b, 0xd5];
        let plain = describe_json(c, NameList::BestOf, 1.0);
        let picked = picked_json(c, NameList::BestOf, 1.0, CopyFormat::Hsl);
        assert_eq!(picked, format!("{},\"copy\":{{\"format\":\"hsl\",\"value\":\"hsl(215, 65%, 53%)\"}}}}", &plain[..plain.len() - 1]));
    }

    #[test]
    fn a_colour_that_is_not_hex_is_no_colour() {
        // eight bytes, but the sixth falls inside a character
        assert_eq!(parse_hex("aa€€"), None);
        assert_eq!(parse_hex("ééé"), None);
        assert_eq!(parse_hex("+12345"), None);
        assert_eq!(parse_hex("#0x3A7BD5"), Some([0x3a, 0x7b, 0xd5]));
        assert_eq!(parse_hex("3a7bd5ff"), Some([0x3a, 0x7b, 0xd5]));
    }

    #[test]
    fn a_hue_that_rounds_to_a_full_turn_is_written_as_zero() {
        assert!(CopyFormat::Hsl.value([255, 0, 1]).starts_with("hsl(0, "), "{}", CopyFormat::Hsl.value([255, 0, 1]));
        assert!(describe_json([255, 0, 1], NameList::BestOf, 1.0).contains("\"hsl\":[0,"));
    }
}
