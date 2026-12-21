use std::{fs, path::PathBuf};

use ab_glyph::{FontArc, FontVec, VariableFont};

use crate::{
    colour::parse_hex,
    render::{Cache, Face},
};

static DEPARTURE: &[u8] = include_bytes!("../assets/DepartureMono-Regular.otf");
/// The default body font: drawn for low vision, with letters that are hard to mistake.
static ATKINSON: &[u8] = include_bytes!("../assets/AtkinsonHyperlegibleNext.ttf");

/// Colours by noctalia's Material roles, as its template writes them. The
/// defaults stand in until the template has run once.
#[derive(Clone)]
pub struct Theme {
    /// Dims the screen around the sample (noctalia's surface)
    pub background: [u8; 3],
    /// Panel and card fill (surface_container)
    pub surface: [u8; 3],
    pub on_surface: [u8; 3],
    pub on_surface_variant: [u8; 3],
    pub primary: [u8; 3],
    pub on_primary: [u8; 3],
    /// Borders (outline_variant)
    pub outline: [u8; 3],
    pub font_family: Option<String>,
}

/// The font the card is set in, for text drawn beside it by something else.
/// Variable: its `wght` axis is set to 400 for text and `BOLD` for headings.
pub fn body_font() -> &'static [u8] {
    ATKINSON
}

pub const BOLD: f32 = 650.0;

impl Default for Theme {
    fn default() -> Self {
        Theme {
            background: [0x14, 0x12, 0x18],
            surface: [0x21, 0x1f, 0x26],
            on_surface: [0xe6, 0xe0, 0xe9],
            on_surface_variant: [0xca, 0xc4, 0xd0],
            primary: [0xd0, 0xbc, 0xff],
            on_primary: [0x38, 0x1e, 0x72],
            outline: [0x49, 0x45, 0x4f],
            font_family: None,
        }
    }
}

impl Theme {
    pub fn light() -> Self {
        Theme {
            background: [0xfe, 0xf7, 0xff],
            surface: [0xf3, 0xed, 0xf7],
            on_surface: [0x1d, 0x1b, 0x20],
            on_surface_variant: [0x49, 0x45, 0x4f],
            primary: [0x65, 0x55, 0x8f],
            on_primary: [0xff, 0xff, 0xff],
            outline: [0xca, 0xc4, 0xd0],
            font_family: None,
        }
    }
}

pub fn default_path() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("huepick/theme.conf")
}

impl Theme {
    pub fn load(path: Option<PathBuf>, font: Option<String>) -> Theme {
        Self::load_over(Theme::default(), path, font)
    }

    /// `key = value` lines over `base`; unknown keys and bad values are ignored.
    pub fn load_over(base: Theme, path: Option<PathBuf>, font: Option<String>) -> Theme {
        let mut t = Theme { font_family: font.clone().or(base.font_family.clone()), ..base };
        let Ok(text) = fs::read_to_string(path.unwrap_or_else(default_path)) else {
            return t;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim().trim_matches('"'));
            if k == "font" {
                if font.is_none() && !v.is_empty() {
                    t.font_family = Some(v.to_string());
                }
                continue;
            }
            let Some(c) = parse_hex(v) else { continue };
            match k {
                "background" => t.background = c,
                "surface" => t.surface = c,
                "on_surface" => t.on_surface = c,
                "on_surface_variant" => t.on_surface_variant = c,
                "primary" => t.primary = c,
                "on_primary" => t.on_primary = c,
                "outline" => t.outline = c,
                _ => {}
            }
        }
        t
    }
}

pub struct Fonts {
    /// Departure Mono, for the figure tag on the sample
    pub label: Face,
    pub body: Face,
    pub bold: Face,
    /// Drawings made with these fonts, kept between frames.
    pub(crate) cache: Cache,
}

/// Finds the file of a font family at regular or bold weight.
pub type FindFont = fn(family: &str, bold: bool) -> Option<PathBuf>;

/// A font file at a weight: variable fonts get their wght axis set.
fn load(path: &PathBuf, weight: f32) -> Option<FontArc> {
    at_weight(fs::read(path).ok()?, weight)
}

fn at_weight(data: Vec<u8>, weight: f32) -> Option<FontArc> {
    let mut f = FontVec::try_from_vec(data).ok()?;
    f.set_variation(b"wght", weight);
    Some(FontArc::new(f))
}

impl Fonts {
    /// `family` from --font or the theme file; without one, or when it is not
    /// found, the embedded Atkinson Hyperlegible Next.
    pub fn load(family: Option<&str>, find: FindFont) -> Fonts {
        let label = FontArc::try_from_slice(DEPARTURE).expect("embedded font");
        let found = |bold: bool, weight: f32| family.and_then(|f| find(f, bold)).and_then(|p| load(&p, weight));
        let embedded = |weight: f32| at_weight(ATKINSON.to_vec(), weight).expect("embedded font");
        let body = found(false, 400.0).unwrap_or_else(|| embedded(400.0));
        let bold = found(true, BOLD).unwrap_or_else(|| embedded(BOLD));
        Fonts { label: Face::new(label), body: Face::new(body), bold: Face::new(bold), cache: Cache::default() }
    }
}
