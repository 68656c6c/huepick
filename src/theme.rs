use std::{fs, path::PathBuf, process::Command};

use ab_glyph::FontArc;

use crate::colour::parse_hex;

static DEPARTURE: &[u8] = include_bytes!("../assets/DepartureMono-Regular.otf");

/// Colours by Material role, as noctalia's template writes them. The defaults
/// are a dark red palette for when no template output exists yet.
#[derive(Clone)]
pub struct Theme {
    pub background: [u8; 3],
    pub surface: [u8; 3],
    pub on_surface: [u8; 3],
    pub on_surface_variant: [u8; 3],
    pub primary: [u8; 3],
    pub on_primary: [u8; 3],
    pub outline: [u8; 3],
    pub font_family: Option<String>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            background: [0x05, 0x02, 0x03],
            surface: [0x08, 0x03, 0x04],
            on_surface: [0xe9, 0xd9, 0xc9],
            on_surface_variant: [0x9c, 0x7c, 0x76],
            primary: [0xe0, 0x41, 0x3f],
            on_primary: [0x05, 0x02, 0x03],
            outline: [0x7d, 0x24, 0x26],
            font_family: None,
        }
    }
}

pub fn default_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("huepick/theme.conf")
}

impl Theme {
    /// `key = value` lines; unknown keys and bad values are ignored.
    pub fn load(path: Option<PathBuf>, font: Option<String>) -> Theme {
        let mut t = Theme { font_family: font.clone(), ..Theme::default() };
        let Ok(text) = fs::read_to_string(path.unwrap_or_else(default_path)) else {
            return t;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim().trim_matches('"'));
            if k == "font" && font.is_none() {
                if !v.is_empty() {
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
    pub label: FontArc,
    pub body: FontArc,
}

impl Fonts {
    pub fn load(family: Option<&str>) -> Fonts {
        let label = FontArc::try_from_slice(DEPARTURE).expect("embedded font");
        let body = family
            .and_then(|f| {
                let out = Command::new("fc-match").args(["-f", "%{file}", f]).output().ok()?;
                let path = String::from_utf8(out.stdout).ok()?;
                FontArc::try_from_vec(fs::read(path.trim()).ok()?).ok()
            })
            .unwrap_or_else(|| label.clone());
        Fonts { label, body }
    }
}
