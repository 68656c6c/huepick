mod companion;
mod keys;
mod pick;

use std::{path::PathBuf, process::Command};

pub use companion::toggle as companion;
pub use keys::run as keys;
pub use keys::GLOBAL as KEYS;
pub use pick::run as pick;

pub fn find_font(family: Option<&str>, bold: bool) -> Option<PathBuf> {
    let family = family.unwrap_or("sans-serif");
    let pattern = if bold { format!("{family}:weight=200") } else { family.to_string() };
    let out = Command::new("fc-match").args(["-f", "%{file}", &pattern]).output().ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    (!path.trim().is_empty()).then(|| PathBuf::from(path.trim()))
}

pub fn copy(text: &str) {
    let _ = Command::new("wl-copy").arg(text).status();
}

/// For errors in modes started from a keybind, where stderr goes nowhere the
/// user sees.
pub fn notify(msg: &str) {
    let _ = Command::new("notify-send").args(["huepick", msg]).status();
}

/// Until noctalia's template has written a theme file.
pub fn base_theme() -> huepick_core::theme::Theme {
    huepick_core::theme::Theme::default()
}
