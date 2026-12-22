//! huepick's window, as noctalia's panel has it, without a display: what is
//! where, what a press or a key does, and the picture of it. The platforms
//! show the picture, pass on input and do what an `Action` asks.

pub mod code;
mod draw;
pub mod field;
pub mod recent;

use std::time::{Duration, Instant};

use crate::{
    colour::{self, CopyFormat, Vision},
    render::Options,
    theme::{Fonts, Theme},
};
use code::{Shade, hsv_to_rgb, read, read_alpha, rgb_to_hsv};
use field::{Field, Step};
use recent::Recent;

/// Logical size of the window.
pub const SIZE: (f32, f32) = (812.0, 470.0);

/// x, y, width and height in logical pixels.
type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry {
    /// The large one, in the format a pick copies.
    Main,
    Alpha,
    Format(CopyFormat),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Copied {
    Main,
    Format(CopyFormat),
    Vision(Vision),
}

/// Everything that can be pressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    Pick,
    Companion,
    Close,
    /// Saturation across, value up.
    Square,
    Hue,
    Alpha,
    Entry(Entry),
    Copy(Copied),
    Recent(usize),
    Vision(Vision),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    /// Put this on the clipboard.
    Copy(String),
    /// Give `paste` what is on the clipboard.
    Paste,
    /// Get out of the way, pick, come back and call `adopt`.
    Pick,
    /// Start the companion or stop it.
    Companion,
    /// `recent` has changed and is to be saved.
    Save,
    /// The pointer went down where there is nothing: it moves the window.
    Move,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    Enter,
    Escape,
    /// With Shift it goes back.
    Tab,
    SelectAll,
    Copy,
    Cut,
    Paste,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
    Cross,
}

/// How long a copy button says that it copied.
const SAID: Duration = Duration::from_millis(1200);
const TOLD: Duration = Duration::from_secs(8);

pub struct Panel {
    theme: Theme,
    fonts: Fonts,
    opt: Options,
    pub recent: Recent,
    selected: Shade,
    /// Where the sliders are. A grey has no hue and black no saturation, so
    /// the colour alone does not say.
    hsv: [f32; 3],
    /// The kind of vision whose colour the fields hold.
    chosen: Option<Vision>,
    /// The colour the window opened with, until it is changed.
    opened: Option<Shade>,
    focus: Option<Spot>,
    /// The focus was moved by key, and shows.
    ring: bool,
    /// The text of the focused entry.
    field: Field,
    hover: Option<Spot>,
    drag: Option<Spot>,
    said: Option<(Copied, Instant)>,
    /// Something that went wrong, shown for a while.
    told: Option<(String, Instant)>,
    /// Whether the companion runs; None where it cannot.
    companion: Option<bool>,
    dirty: bool,
}

/// How far along a slider `x` from its left end is. The knob stays within it,
/// so both ends are half a knob in.
fn along(x: f32) -> f32 {
    ((x - KNOB) / (400.0 - 2.0 * KNOB)).clamp(0.0, 1.0)
}

const KNOB: f32 = 8.0;

fn within((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && py >= y && px < x + w && py < y + h
}

impl Panel {
    pub fn new(theme: Theme, fonts: Fonts, opt: Options, recent: Recent) -> Panel {
        let selected = recent.selected.unwrap_or(Shade::solid(theme.primary));
        Panel {
            theme,
            fonts,
            opt,
            recent,
            selected,
            hsv: rgb_to_hsv(selected.rgb),
            chosen: None,
            opened: Some(selected),
            focus: None,
            ring: false,
            field: Field::default(),
            hover: None,
            drag: None,
            said: None,
            told: None,
            companion: None,
            dirty: true,
        }
    }

    /// True once after anything that changes the picture.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// When the picture changes by itself.
    pub fn wake(&self) -> Option<Duration> {
        let said = self.said.map(|(_, at)| SAID.saturating_sub(at.elapsed()));
        let told = self.told.as_ref().map(|(_, at)| TOLD.saturating_sub(at.elapsed()));
        said.into_iter().chain(told).min()
    }

    /// To be called once `wake` has passed.
    pub fn tick(&mut self) {
        let said = self.said.take_if(|(_, at)| at.elapsed() >= SAID).is_some();
        let told = self.told.take_if(|(_, at)| at.elapsed() >= TOLD).is_some();
        self.dirty |= said || told;
    }

    /// Shows what went wrong beside the title.
    pub fn tell(&mut self, what: &str) {
        self.told = Some((what.to_string(), Instant::now()));
        self.dirty = true;
    }

    /// The colour behind everything, for a window larger than the panel.
    pub fn ground(&self) -> [u8; 3] {
        self.theme.surface
    }

    pub fn set_companion(&mut self, runs: Option<bool>) {
        self.dirty |= self.companion != runs;
        self.companion = runs;
    }

    /// Whether keys go into a field.
    pub fn typing(&self) -> bool {
        matches!(self.focus, Some(Spot::Entry(_)))
    }

    /// Whether something is being dragged, which is no time to `adopt`.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Takes over what another huepick saved, a pick most of all.
    pub fn adopt(&mut self, recent: Recent) {
        if recent == self.recent {
            return;
        }
        if let Some(s) = recent.selected.filter(|s| *s != self.selected) {
            self.selected = s;
            self.follow();
            self.chosen = None;
            self.opened = Some(s);
            self.refill();
        }
        self.recent = recent;
        self.dirty = true;
    }

    /// What the fields hold and copy: the selected colour, or the one that
    /// was pressed under "how it looks".
    pub fn shown(&self) -> Shade {
        match self.chosen {
            Some(v) => self.seen(v),
            None => self.selected,
        }
    }

    fn seen(&self, v: Vision) -> Shade {
        Shade { rgb: colour::simulate(self.selected.rgb, v, self.opt.severity), ..self.selected }
    }

    fn entry_text(&self, e: Entry) -> String {
        match e {
            Entry::Main => self.shown().short(self.opt.copy),
            Entry::Alpha => self.shown().percent(),
            Entry::Format(f) => self.shown().short(f),
        }
    }

    /// Moves the sliders to the selected colour, as far as it says where.
    fn follow(&mut self) {
        let [h, s, v] = rgb_to_hsv(self.selected.rgb);
        if v > 0.0 {
            if s > 0.0 {
                self.hsv[0] = h;
            }
            self.hsv[1] = s;
        }
        self.hsv[2] = v;
    }

    /// The first change keeps the colour the window opened with.
    fn changing(&mut self, to: [u8; 3]) {
        if let Some(s) = self.opened.take_if(|s| s.rgb != to) {
            self.recent.push(s);
        }
    }

    fn select(&mut self, shade: Shade) -> Vec<Action> {
        self.changing(shade.rgb);
        self.selected = shade;
        self.chosen = None;
        self.follow();
        self.settled()
    }

    fn settled(&mut self) -> Vec<Action> {
        self.selected = self.selected.kept();
        self.recent.selected = Some(self.selected);
        self.refill();
        self.dirty = true;
        vec![Action::Save]
    }

    /// The focused entry holds the colour's text again.
    fn refill(&mut self) {
        if let Some(Spot::Entry(e)) = self.focus {
            self.field = Field::new(&self.entry_text(e));
        }
    }

    /// Takes what was typed in the focused entry, or puts back what stood
    /// there when that is no colour.
    fn submit(&mut self) -> Vec<Action> {
        let Some(Spot::Entry(e)) = self.focus else { return Vec::new() };
        let text = self.field.text();
        if text == self.entry_text(e) {
            return Vec::new();
        }
        self.dirty = true;
        let shade = match e {
            Entry::Alpha => {
                // the field shows percent, so a bare 1 is one of them
                let percent = text.trim().bytes().all(|b| b.is_ascii_digit());
                let Some(alpha) = read_alpha(&if percent { format!("{text}%") } else { text }) else {
                    self.refill();
                    return Vec::new();
                };
                self.selected.alpha = alpha;
                return self.settled();
            }
            Entry::Main => read(&text, self.opt.copy),
            Entry::Format(f) => read(&text, f),
        };
        match shade {
            Some(s) => self.select(s),
            None => {
                self.refill();
                Vec::new()
            }
        }
    }

    fn set_focus(&mut self, to: Option<Spot>, ring: bool) {
        self.dirty |= self.focus != to || self.ring != ring;
        self.focus = to;
        self.ring = ring;
        self.refill();
    }

    fn copy(&mut self, what: Copied) -> Action {
        self.said = Some((what, Instant::now()));
        self.dirty = true;
        Action::Copy(match what {
            Copied::Main => self.shown().css(self.opt.copy),
            Copied::Format(f) => self.shown().css(f),
            Copied::Vision(v) => self.seen(v).css(CopyFormat::Hex),
        })
    }

    /// What there is to press and where, in the order Tab goes through it.
    fn spots(&self) -> Vec<(Spot, Rect)> {
        const RIGHT: f32 = 438.0;
        let mut s = vec![(Spot::Pick, (609.0, 14.0, 149.0, 32.0))];
        if self.companion.is_some() {
            s.push((Spot::Companion, (485.0, 14.0, 116.0, 32.0)));
        }
        s.extend([
            (Spot::Close, (766.0, 14.0, 32.0, 32.0)),
            (Spot::Square, (14.0, 59.0, 400.0, 240.0)),
            (Spot::Hue, (14.0, 306.0, 400.0, 12.0)),
            (Spot::Alpha, (14.0, 326.0, 400.0, 12.0)),
            (Spot::Entry(Entry::Main), (64.0, 352.0, 182.0, 38.0)),
            (Spot::Entry(Entry::Alpha), (266.0, 352.0, 102.0, 38.0)),
            (Spot::Copy(Copied::Main), (376.0, 352.0, 38.0, 38.0)),
        ]);
        for i in 0..self.recent.colours.len() {
            s.push((Spot::Recent(i), (14.0 + 33.0 * i as f32, 427.0, 28.0, 28.0)));
        }
        for (i, v) in Vision::DEFICIENT.into_iter().enumerate() {
            let y = 138.0 + 34.0 * i as f32;
            s.push((Spot::Vision(v), (RIGHT, y, 360.0, 30.0)));
            s.push((Spot::Copy(Copied::Vision(v)), (766.0, y + 1.0, 28.0, 28.0)));
        }
        for (i, f) in CopyFormat::ALL.into_iter().enumerate() {
            let y = 309.0 + 38.0 * i as f32;
            s.push((Spot::Entry(Entry::Format(f)), (498.0, y, 260.0, 32.0)));
            s.push((Spot::Copy(Copied::Format(f)), (766.0, y, 32.0, 32.0)));
        }
        s
    }

    fn place(&self, spot: Spot) -> Option<Rect> {
        self.spots().into_iter().find(|(s, _)| *s == spot).map(|(_, r)| r)
    }

    fn at(&self, x: f32, y: f32) -> Option<Spot> {
        let mut found = None;
        for (spot, r) in self.spots() {
            // the sliders are thin; a little beside them still counts
            let r = if matches!(spot, Spot::Hue | Spot::Alpha) { (r.0, r.1 - 4.0, r.2, r.3 + 8.0) } else { r };
            if within(r, x, y) {
                // a later one lies on top: the button in a row
                found = Some(spot);
            }
        }
        found
    }

    /// Whether there is nothing to press at (x, y), so that a drag there moves the window.
    pub fn bare(&self, x: f32, y: f32) -> bool {
        self.at(x, y).is_none()
    }

    pub fn cursor(&self) -> Cursor {
        match self.drag.or(self.hover) {
            None => Cursor::Arrow,
            Some(Spot::Entry(_)) => Cursor::Text,
            Some(Spot::Square) => Cursor::Cross,
            Some(_) => Cursor::Hand,
        }
    }

    /// Puts what is being dragged where the pointer is, off its end too.
    fn slide(&mut self, spot: Spot, x: f32, y: f32) {
        let Some(r) = self.place(spot) else { return };
        let (fx, fy) = (if spot == Spot::Square { ((x - r.0) / r.2).clamp(0.0, 1.0) } else { along(x - r.0) }, ((y - r.1) / r.3).clamp(0.0, 1.0));
        match spot {
            Spot::Square => self.turn([self.hsv[0], fx, 1.0 - fy]),
            Spot::Hue => self.turn([fx * 360.0, self.hsv[1], self.hsv[2]]),
            Spot::Alpha => {
                self.selected.alpha = (fx * 100.0).round() / 100.0;
                self.dirty = true;
                self.refill();
            }
            _ => {}
        }
    }

    fn turn(&mut self, hsv: [f32; 3]) {
        let rgb = hsv_to_rgb(hsv);
        self.changing(rgb);
        self.hsv = hsv;
        self.selected.rgb = rgb;
        self.chosen = None;
        self.dirty = true;
        self.refill();
    }

    pub fn moved(&mut self, x: f32, y: f32) {
        match self.drag {
            Some(Spot::Entry(e)) => {
                let at = self.character(e, x);
                self.field.place(at, true);
                self.dirty = true;
            }
            Some(spot) => self.slide(spot, x, y),
            None => {
                let hover = self.at(x, y);
                self.dirty |= hover != self.hover;
                self.hover = hover;
            }
        }
    }

    pub fn left(&mut self) {
        self.dirty |= self.hover.take().is_some();
    }

    /// The left button goes down; `twice` for the second of a double click.
    pub fn pressed(&mut self, x: f32, y: f32, twice: bool) -> Vec<Action> {
        self.moved(x, y);
        let spot = self.at(x, y);
        if let (Some(Spot::Entry(e)), true) = (spot, spot == self.focus) {
            let at = self.character(e, x);
            self.field.place(at, false);
            if twice {
                self.field.select_all();
            } else {
                self.drag = spot;
            }
            self.ring = false;
            self.dirty = true;
            return Vec::new();
        }
        // what was typed elsewhere counts before anything else happens
        let mut out = self.submit();
        match spot {
            None => {
                self.set_focus(None, false);
                out.push(Action::Move);
            }
            Some(Spot::Entry(e)) => {
                self.set_focus(spot, false);
                let at = self.character(e, x);
                self.field.place(at, false);
                self.drag = spot;
            }
            Some(s @ (Spot::Square | Spot::Hue | Spot::Alpha)) => {
                self.set_focus(None, false);
                self.drag = spot;
                self.slide(s, x, y);
            }
            Some(s) => {
                self.set_focus(None, false);
                out.extend(self.activate(s));
            }
        }
        out
    }

    pub fn released(&mut self, x: f32, y: f32) -> Vec<Action> {
        let out = match self.drag.take() {
            Some(Spot::Square | Spot::Hue | Spot::Alpha) => self.settled(),
            _ => Vec::new(),
        };
        self.moved(x, y);
        out
    }

    fn activate(&mut self, spot: Spot) -> Vec<Action> {
        match spot {
            Spot::Pick => {
                self.hover = None;
                vec![Action::Pick]
            }
            Spot::Companion => vec![Action::Companion],
            Spot::Close => vec![Action::Close],
            Spot::Copy(what) => vec![self.copy(what)],
            Spot::Recent(i) => self.recent.colours.get(i).copied().map_or(Vec::new(), |s| self.select(s)),
            Spot::Vision(v) => {
                self.chosen = if self.chosen == Some(v) { None } else { Some(v) };
                self.dirty = true;
                Vec::new()
            }
            Spot::Square | Spot::Hue | Spot::Alpha | Spot::Entry(_) => Vec::new(),
        }
    }

    fn tab(&mut self, back: bool) -> Vec<Action> {
        let out = self.submit();
        let order: Vec<Spot> = self.spots().into_iter().map(|(s, _)| s).collect();
        let n = order.len();
        let next = match self.focus.and_then(|f| order.iter().position(|s| *s == f)) {
            Some(i) => (i + if back { n - 1 } else { 1 }) % n,
            None if back => n - 1,
            None => 0,
        };
        self.set_focus(Some(order[next]), true);
        out
    }

    /// An arrow key on a slider: one step, or ten with Shift.
    fn nudge(&mut self, spot: Spot, key: Key, shift: bool) -> Vec<Action> {
        let by = if shift { 10.0 } else { 1.0 };
        let (dx, dy) = match key {
            Key::Left => (-by, 0.0),
            Key::Right => (by, 0.0),
            Key::Up => (0.0, by),
            Key::Down => (0.0, -by),
            _ => return Vec::new(),
        };
        let [h, s, v] = self.hsv;
        match spot {
            Spot::Square => self.turn([h, (s + dx / 100.0).clamp(0.0, 1.0), (v + dy / 100.0).clamp(0.0, 1.0)]),
            Spot::Hue => self.turn([(h + dx + dy).clamp(0.0, 360.0), s, v]),
            Spot::Alpha => self.selected.alpha = (((self.selected.alpha * 100.0).round() + dx + dy) / 100.0).clamp(0.0, 1.0),
            _ => return Vec::new(),
        }
        self.settled()
    }

    pub fn key(&mut self, key: Key, shift: bool) -> Vec<Action> {
        if key == Key::Tab {
            return self.tab(shift);
        }
        let Some(Spot::Entry(_)) = self.focus else {
            return match (key, self.focus) {
                (Key::Escape, _) => vec![Action::Close],
                (Key::Copy, _) => vec![self.copy(Copied::Main)],
                (Key::Paste, _) => vec![Action::Paste],
                (Key::Enter, Some(s)) => self.activate(s),
                (_, Some(s)) => self.nudge(s, key, shift),
                _ => Vec::new(),
            };
        };
        self.dirty = true;
        match key {
            Key::Left => self.field.step(Step::Left, shift),
            Key::Right => self.field.step(Step::Right, shift),
            Key::Home | Key::Up => self.field.step(Step::Home, shift),
            Key::End | Key::Down => self.field.step(Step::End, shift),
            Key::Backspace => self.field.delete(false),
            Key::Delete => self.field.delete(true),
            Key::SelectAll => self.field.select_all(),
            Key::Copy | Key::Cut => {
                let text = self.field.selected();
                if text.is_empty() {
                    return Vec::new();
                }
                if key == Key::Cut {
                    self.field.cut();
                }
                return vec![Action::Copy(text)];
            }
            Key::Paste => return vec![Action::Paste],
            Key::Enter => return self.submit(),
            Key::Escape => self.set_focus(None, false),
            Key::Tab => {}
        }
        Vec::new()
    }

    pub fn typed(&mut self, text: &str) -> Vec<Action> {
        match self.focus {
            Some(Spot::Entry(_)) => {
                self.field.insert(text);
                self.dirty = true;
                Vec::new()
            }
            // as a button takes it anywhere else
            Some(s) if text == " " => self.activate(s),
            _ => Vec::new(),
        }
    }

    /// What was on the clipboard: text for the focused entry, else a colour.
    pub fn paste(&mut self, text: &str) -> Vec<Action> {
        if let Some(Spot::Entry(_)) = self.focus {
            self.field.insert(text.trim());
            self.dirty = true;
            return Vec::new();
        }
        read(text, CopyFormat::Hex).map_or(Vec::new(), |s| self.select(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{colour::NameList, render::Options};

    const BLUE: Shade = Shade { rgb: [58, 123, 213], alpha: 1.0 };
    const RED: Shade = Shade { rgb: [209, 73, 91], alpha: 128.0 / 255.0 };

    fn panel() -> Panel {
        let opt = Options {
            list: NameList::BestOf,
            severity: 1.0,
            vision: Vision::Normal,
            radius_scale: 1.0,
            copy: CopyFormat::Hex,
            copy_word: true,
            keys: false,
            keys_hover: false,
        };
        let recent = Recent { selected: Some(BLUE), colours: vec![RED] };
        let mut p = Panel::new(Theme::default(), Fonts::load(None, |_, _| None), opt, recent);
        p.set_companion(Some(false));
        p
    }

    fn middle(p: &Panel, spot: Spot) -> (f32, f32) {
        let r = p.place(spot).unwrap();
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    fn click(p: &mut Panel, spot: Spot) -> Vec<Action> {
        let (x, y) = middle(p, spot);
        let mut out = p.pressed(x, y, false);
        out.extend(p.released(x, y));
        out
    }

    fn copy(text: &str) -> Vec<Action> {
        vec![Action::Copy(text.into())]
    }

    #[test]
    fn nothing_overlaps_but_a_button_in_its_row() {
        let mut p = panel();
        for v in 0..12 {
            p.recent.push(Shade::solid([v; 3]));
        }
        let spots = p.spots();
        for (i, (a, r)) in spots.iter().enumerate() {
            assert!(r.0 >= 14.0 && r.1 >= 14.0 && r.0 + r.2 <= SIZE.0 - 14.0 && r.1 + r.3 <= SIZE.1 - 14.0, "{a:?} at the edge");
            for (b, q) in &spots[i + 1..] {
                let apart = r.0 + r.2 <= q.0 || q.0 + q.2 <= r.0 || r.1 + r.3 <= q.1 || q.1 + q.3 <= r.1;
                let inside = matches!((a, b), (Spot::Vision(v), Spot::Copy(Copied::Vision(w))) if v == w);
                assert!(apart || inside, "{a:?} and {b:?}");
            }
            let (x, y) = middle(&p, *a);
            assert_eq!(p.at(x, y), Some(*a));
        }
    }

    #[test]
    fn a_row_puts_its_colour_in_the_fields_and_its_button_only_copies() {
        let mut p = panel();
        let seen = p.seen(Vision::Tritan);
        assert_eq!(click(&mut p, Spot::Copy(Copied::Vision(Vision::Tritan))), copy(&seen.css(CopyFormat::Hex)));
        assert_eq!(p.shown(), BLUE);
        assert_eq!(click(&mut p, Spot::Vision(Vision::Tritan)), []);
        assert_eq!(p.shown(), seen);
        assert_eq!(p.entry_text(Entry::Format(CopyFormat::Rgb)), seen.short(CopyFormat::Rgb));
        assert_eq!(click(&mut p, Spot::Copy(Copied::Format(CopyFormat::Hsl))), copy(&seen.css(CopyFormat::Hsl)));
        assert_eq!(p.recent.selected, Some(BLUE), "looking is not choosing");
        click(&mut p, Spot::Vision(Vision::Tritan));
        assert_eq!(p.shown(), BLUE);
    }

    #[test]
    fn the_colour_it_opened_with_is_kept_at_the_first_change_only() {
        let mut p = panel();
        assert_eq!(click(&mut p, Spot::Recent(0)), [Action::Save]);
        assert_eq!((p.shown(), p.recent.selected), (RED, Some(RED)));
        assert_eq!(p.recent.colours, [BLUE, RED]);
        p.pressed(200.0, 100.0, false);
        p.moved(300.0, 150.0);
        p.moved(-500.0, 9000.0);
        assert_eq!(p.released(-500.0, 9000.0), [Action::Save]);
        assert_eq!(p.shown().rgb, [0, 0, 0]);
        assert_eq!(p.recent.colours, [BLUE, RED]);
    }

    #[test]
    fn the_sliders_remember_what_a_grey_does_not_say() {
        let mut p = panel();
        let hue = p.hsv[0];
        // to the left edge, where every hue is a grey, and back
        p.pressed(14.0, 100.0, false);
        p.moved(14.0, 100.0);
        assert_eq!(p.shown().rgb[0], p.shown().rgb[2]);
        p.released(14.0, 100.0);
        p.paste("#808080");
        assert_eq!(p.hsv[0], hue);
        p.paste("#000000");
        assert_eq!(p.hsv[0], hue);
        p.pressed(413.9, 59.0, false);
        assert_eq!(p.shown().rgb, hsv_to_rgb([hue, p.hsv[1], 1.0]));
    }

    #[test]
    fn what_is_typed_counts_with_enter_tab_or_a_press_elsewhere() {
        let main = Spot::Entry(Entry::Main);
        let type_in = |p: &mut Panel, text: &str| {
            click(p, main);
            p.key(Key::SelectAll, false);
            p.typed(text);
        };
        let mut p = panel();
        type_in(&mut p, "#102030");
        assert_eq!(p.shown(), BLUE);
        assert_eq!(p.key(Key::Enter, false), [Action::Save]);
        assert_eq!(p.shown().rgb, [0x10, 0x20, 0x30]);
        type_in(&mut p, "#405060");
        p.key(Key::Tab, false);
        assert_eq!((p.shown().rgb, p.focus), ([0x40, 0x50, 0x60], Some(Spot::Entry(Entry::Alpha))));
        type_in(&mut p, "#708090");
        // the button copies what was typed, not what stood there before
        assert_eq!(click(&mut p, Spot::Copy(Copied::Main)), [Action::Save, Action::Copy("#708090".into())]);
        type_in(&mut p, "#000000");
        p.key(Key::Escape, false);
        assert_eq!((p.shown().rgb, p.focus), ([0x70, 0x80, 0x90], None));
        type_in(&mut p, "no colour");
        assert_eq!(p.key(Key::Enter, false), []);
        assert_eq!((p.shown().rgb, p.field.text().as_str()), ([0x70, 0x80, 0x90], "#708090"));
        assert_eq!(p.key(Key::Escape, false), []);
        assert_eq!(p.key(Key::Escape, false), [Action::Close]);
    }

    #[test]
    fn passing_through_a_field_changes_nothing() {
        let mut p = panel();
        for e in [Entry::Main, Entry::Alpha].into_iter().chain(CopyFormat::ALL.map(Entry::Format)) {
            click(&mut p, Spot::Entry(e));
            assert_eq!(p.key(Key::Enter, false), []);
        }
        assert_eq!((p.shown(), p.recent.colours.len()), (BLUE, 1));
    }

    #[test]
    fn opacity_is_typed_or_dragged() {
        let mut p = panel();
        click(&mut p, Spot::Entry(Entry::Alpha));
        p.key(Key::SelectAll, false);
        p.typed("25");
        p.key(Key::Enter, false);
        assert_eq!(p.shown().css(CopyFormat::Hex), "#3A7BD540");
        assert_eq!(p.recent.colours, [RED], "the colour is the same one");
        click(&mut p, Spot::Alpha);
        assert_eq!(p.entry_text(Entry::Alpha), "50%");
    }

    #[test]
    fn a_colour_is_pasted_anywhere_and_text_into_a_field() {
        let mut p = panel();
        assert_eq!(p.key(Key::Paste, false), [Action::Paste]);
        assert_eq!(p.paste("rgb(1, 2, 3)\n"), [Action::Save]);
        assert_eq!(p.shown().rgb, [1, 2, 3]);
        assert_eq!(p.paste("a shopping list"), []);
        click(&mut p, Spot::Entry(Entry::Format(CopyFormat::Rgb)));
        p.key(Key::SelectAll, false);
        p.paste(" 4, 5, 6 ");
        p.key(Key::Enter, false);
        assert_eq!(p.shown().rgb, [4, 5, 6]);
        assert_eq!(p.key(Key::SelectAll, false), []);
        assert_eq!(p.key(Key::Cut, false), copy("4, 5, 6"));
        assert_eq!(p.key(Key::Copy, false), [], "nothing is selected");
    }

    #[test]
    fn everything_can_be_reached_and_used_by_key() {
        let mut p = panel();
        let n = p.spots().len();
        let mut met = Vec::new();
        for _ in 0..n {
            p.key(Key::Tab, false);
            met.push(p.focus.unwrap());
        }
        assert_eq!(met, p.spots().into_iter().map(|(s, _)| s).collect::<Vec<_>>());
        p.key(Key::Tab, false);
        assert_eq!((p.focus, p.key(Key::Enter, false)), (Some(Spot::Pick), vec![Action::Pick]));
        p.key(Key::Tab, true);
        assert_eq!(p.focus, Some(Spot::Copy(Copied::Format(CopyFormat::Oklch))));
        p.set_focus(Some(Spot::Alpha), true);
        p.key(Key::Left, true);
        assert_eq!(p.entry_text(Entry::Alpha), "90%");
        p.set_focus(Some(Spot::Companion), true);
        assert_eq!(p.typed(" "), [Action::Companion]);
    }

    #[test]
    fn a_pick_made_meanwhile_is_taken_over() {
        let mut p = panel();
        p.take_dirty();
        let mut other = p.recent.clone();
        p.adopt(other.clone());
        assert!(!p.take_dirty());
        other.selected = Some(Shade::solid([9, 9, 9]));
        other.push(Shade::solid([9, 9, 9]));
        p.adopt(other);
        assert!(p.take_dirty());
        assert_eq!(p.shown().rgb, [9, 9, 9]);
    }

    #[test]
    fn its_own_save_is_not_taken_for_a_pick() {
        // every share a person can set comes back from the file as it went in
        for percent in 0..=100 {
            let mut p = panel();
            click(&mut p, Spot::Entry(Entry::Alpha));
            p.key(Key::SelectAll, false);
            p.typed(&percent.to_string());
            p.key(Key::Enter, false);
            assert_eq!(p.entry_text(Entry::Alpha), format!("{percent}%"));
            let saved = Recent::from_text(&p.recent.written());
            assert_eq!(saved, p.recent, "{percent}%");
            click(&mut p, Spot::Vision(Vision::Protan));
            p.adopt(saved);
            assert_eq!(p.chosen, Some(Vision::Protan));
        }
    }

    #[test]
    fn what_is_being_typed_survives_news_of_the_recent_colours() {
        let mut p = panel();
        click(&mut p, Spot::Entry(Entry::Main));
        p.key(Key::SelectAll, false);
        p.typed("#12");
        let mut other = p.recent.clone();
        other.push(Shade::solid([1, 1, 1]));
        p.adopt(other);
        assert_eq!((p.field.text().as_str(), p.recent.colours.len()), ("#12", 2));
    }

    #[test]
    fn bare_ground_moves_the_window() {
        let mut p = panel();
        assert!(p.bare(300.0, 30.0) && !p.bare(640.0, 30.0));
        assert_eq!(p.pressed(300.0, 30.0, false), [Action::Move]);
        assert_eq!(p.cursor(), Cursor::Arrow);
        p.moved(700.0, 160.0);
        assert_eq!(p.cursor(), Cursor::Hand);
    }

    #[test]
    fn the_picture_shows_the_colours_where_they_are() {
        let mut p = panel();
        for u in [1.0, 1.5, 2.0] {
            let mut pm = crate::Pixmap::new((SIZE.0 * u) as u32, (SIZE.1 * u) as u32).unwrap();
            p.draw(&mut pm, u);
            let at = |x: f32, y: f32| crate::render::pixel(&pm, (x * u) as u32, (y * u) as u32);
            assert_eq!(at(35.0, 372.0), BLUE.rgb, "the swatch at {u}");
            let (h, near) = (p.hsv[0], |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 4));
            assert!(near(at(214.0, 179.0), hsv_to_rgb([h, 0.5, 0.5])), "the middle of the square at {u}");
            assert!(near(at(150.0, 312.0), [0, 255, 0]), "green on the hues at {u}");
            assert_eq!(pm.pixel(0, 0).unwrap().alpha(), 0, "a rounded corner");
        }
        click(&mut p, Spot::Entry(Entry::Main));
        assert!(p.take_dirty());
    }
}
