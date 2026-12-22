//! The selected colour and the ones before it, kept between runs. A pick made
//! without the window goes here too, so the window opens on it.

use std::path::{Path, PathBuf};

use super::code::{Shade, read};
use crate::colour::CopyFormat;

/// As many as the noctalia panel keeps, which is a row.
pub const KEPT: usize = 12;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Recent {
    pub selected: Option<Shade>,
    /// The newest first, each colour once.
    pub colours: Vec<Shade>,
}

fn path() -> Option<PathBuf> {
    crate::state_file("colours")
}

impl Recent {
    pub fn push(&mut self, shade: Shade) {
        self.colours.retain(|s| s.rgb != shade.rgb);
        self.colours.insert(0, shade.kept());
        self.colours.truncate(KEPT);
    }

    /// The selected colour on the first line, the others after it.
    pub(super) fn written(&self) -> String {
        let line = |s: &Shade| s.css(CopyFormat::Hex);
        let first = self.selected.as_ref().map(line).unwrap_or_default();
        std::iter::once(first).chain(self.colours.iter().map(line)).map(|l| l + "\n").collect()
    }

    /// Lines that are no colour are passed over.
    pub(super) fn from_text(text: &str) -> Recent {
        let mut lines = text.lines().map(|l| read(l, CopyFormat::Hex));
        let selected = lines.next().flatten();
        let mut recent = Recent { selected, colours: Vec::new() };
        for shade in lines.flatten().take(KEPT).collect::<Vec<_>>().into_iter().rev() {
            recent.push(shade);
        }
        recent
    }

    fn load_from(path: &Path) -> Recent {
        std::fs::read_to_string(path).map(|t| Recent::from_text(&t)).unwrap_or_default()
    }

    /// Written beside the file and moved over it, so another huepick never
    /// reads half of it.
    fn save_to(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let fresh = path.with_extension(format!("{}.new", std::process::id()));
        if std::fs::write(&fresh, self.written()).is_ok() && std::fs::rename(&fresh, path).is_err() {
            let _ = std::fs::remove_file(&fresh);
        }
    }

    pub fn load() -> Recent {
        path().map(|p| Recent::load_from(&p)).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(p) = path() {
            self.save_to(&p);
        }
    }
}

/// Says when the file has changed since it was last asked.
#[derive(Default)]
pub struct Watch(Option<std::time::SystemTime>);

impl Watch {
    pub fn changed(&mut self) -> Option<Recent> {
        self.look(&path()?)
    }

    fn look(&mut self, path: &Path) -> Option<Recent> {
        let at = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
        (self.0.replace(at) != Some(at)).then(|| Recent::load_from(path))
    }
}

/// Keeps a colour picked from the screen.
pub fn picked(rgb: [u8; 3]) {
    let mut recent = Recent::load();
    recent.selected = Some(Shade::solid(rgb));
    recent.push(Shade::solid(rgb));
    recent.save();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(v: u8) -> Shade {
        Shade::solid([v; 3])
    }

    #[test]
    fn the_newest_twelve_are_kept_each_once() {
        let mut r = Recent::default();
        for v in 0..20 {
            r.push(grey(v));
        }
        assert_eq!((r.colours.len(), r.colours[0], r.colours[11]), (KEPT, grey(19), grey(8)));
        r.push(Shade { alpha: 0.5, ..grey(10) });
        assert_eq!((r.colours.len(), r.colours[0].alpha), (KEPT, 128.0 / 255.0));
        assert_eq!(r.colours.iter().filter(|s| s.rgb == [10; 3]).count(), 1);
    }

    #[test]
    fn what_is_saved_is_loaded() {
        let dir = std::env::temp_dir().join(format!("huepick-recent-{}", std::process::id()));
        let file = dir.join("huepick/colours");
        let mut r = Recent { selected: Some(Shade::solid([1, 2, 3])), colours: Vec::new() };
        r.push(grey(7));
        r.push(grey(9));
        r.save_to(&file);
        assert_eq!(Recent::load_from(&file), r);
        let mut watch = Watch::default();
        assert_eq!((watch.look(&file), watch.look(&file)), (Some(r.clone()), None));
        std::thread::sleep(std::time::Duration::from_millis(20));
        r.selected = None;
        r.save_to(&file);
        assert_eq!(Recent::load_from(&file), r);
        assert_eq!(watch.look(&file), Some(r));
        assert_eq!(std::fs::read_dir(dir.join("huepick")).unwrap().count(), 1);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(Recent::load_from(&file), Recent::default());
        std::fs::remove_dir(dir.join("huepick")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_gives_what_can_be_read() {
        let r = Recent::from_text("junk\n#010203\n\n#zz\n#01020380\n#040506\n");
        assert_eq!(r.selected, None);
        assert_eq!(r.colours.iter().map(|s| s.rgb).collect::<Vec<_>>(), [[1, 2, 3], [4, 5, 6]]);
    }
}
