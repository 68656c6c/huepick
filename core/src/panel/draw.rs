//! The picture of the window.

use tiny_skia::{Color, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

use super::{Copied, Entry, KNOB, Panel, Rect, SIZE, Spot, along, code::hsv_to_rgb};
use crate::{
    Pixmap,
    colour::{self, CopyFormat, Vision},
    render::{RoundBox, Text, blend, fill, fill_round, strength, stroke_round, vision_name},
    render::Face,
};

/// Between a field's edge and its text.
const INSET: f32 = 14.0;

/// Fills a rounded box with a colour for each pixel, given as the share of
/// the way across and down.
fn paint(pm: &mut PixmapMut, (x, y, w, h): Rect, r: f32, colour: impl Fn(f32, f32) -> [u8; 3]) {
    let shape = RoundBox::new(x, y, w, h, r);
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    for py in (y.floor() as i32).max(0)..((y + h).ceil() as i32).min(ph) {
        for px in (x.floor() as i32).max(0)..((x + w).ceil() as i32).min(pw) {
            let k = strength(1.0, shape.cover(px, py));
            if k > 0 {
                let c = colour(((px as f32 + 0.5 - x) / w).clamp(0.0, 1.0), ((py as f32 + 0.5 - y) / h).clamp(0.0, 1.0));
                let at = ((py * pw + px) * 4) as usize;
                blend(&mut data[at..at + 4], c, k);
            }
        }
    }
}

fn mix(a: [u8; 3], b: [u8; 3], share: f32) -> [u8; 3] {
    [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * share).round() as u8)
}

/// `c` at opacity `alpha` over a chequerboard, at a place in pixels.
fn chequered(c: [u8; 3], alpha: f32, x: f32, y: f32, cell: f32) -> [u8; 3] {
    let dark = ((x / cell) as i32 + (y / cell) as i32) % 2 == 0;
    mix(if dark { [0x99; 3] } else { [0xee; 3] }, c, alpha)
}

/// Lines through `points`, for the signs on the buttons.
fn lines(pm: &mut PixmapMut, points: &[(f32, f32)], width: f32, c: [u8; 3]) {
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    points[1..].iter().for_each(|p| pb.line_to(p.0, p.1));
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(c[0], c[1], c[2], 255));
        let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// The first character shown of a text whose caret would lie past `room`.
fn first_shown(face: &Text, chars: &[char], caret: usize, room: f32) -> usize {
    let width = |from: usize| face.width(&chars[from..caret].iter().collect::<String>());
    (0..caret).find(|from| width(*from) <= room).unwrap_or(caret)
}

impl Panel {
    fn text<'a>(&'a self, face: &'a Face, px: f32, u: f32) -> Text<'a> {
        Text { font: face, px: px * u, tracking: 0.0 }
    }

    fn entry_size(e: Entry) -> f32 {
        if matches!(e, Entry::Format(_)) { 14.0 } else { 15.0 }
    }

    /// The gap between characters of the focused entry nearest to `x`.
    pub(super) fn character(&self, e: Entry, x: f32) -> usize {
        let Some(r) = self.place(Spot::Entry(e)) else { return 0 };
        let face = self.text(&self.fonts.body, Self::entry_size(e), 1.0);
        let chars: Vec<char> = self.field.text().chars().collect();
        let from = first_shown(&face, &chars, self.field.caret(), r.2 - 2.0 * INSET);
        let x = x - r.0 - INSET;
        let off = |to: usize| (face.width(&chars[from..to].iter().collect::<String>()) - x).abs();
        (from..=chars.len()).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0)
    }

    /// Draws the window on a pixmap of `SIZE` times `u`.
    pub fn draw(&self, out: &mut Pixmap, u: f32) {
        out.fill(Color::TRANSPARENT);
        let pm = &mut out.as_mut();
        let t = &self.theme;
        let rad = self.opt.radius_scale;
        let line = u.max(1.0);
        let r = 8.0 * u * rad;
        let (w, h) = (SIZE.0 * u, SIZE.1 * u);
        fill_round(pm, 0.0, 0.0, w, h, 14.0 * u * rad, t.surface, 1.0);
        stroke_round(pm, 0.0, 0.0, w, h, 14.0 * u * rad, line, t.outline, 1.0);

        let (small, bold) = (self.text(&self.fonts.body, 13.0, u), self.text(&self.fonts.bold, 13.0, u));
        self.text(&self.fonts.bold, 18.0, u).draw_mid(pm, "huepick", 14.0 * u, 30.0 * u, t.primary, 1.0);

        if let Some((what, _)) = &self.told {
            let from = 98.0;
            let room = if self.companion.is_some() { 485.0 } else { 609.0 } - from - 14.0;
            small.draw_mid(pm, &small.fit(what, room * u), from * u, 31.0 * u, t.on_surface, 1.0);
        }

        for (spot, (x, y, w, h)) in self.spots() {
            let (x, y, w, h) = (x * u, y * u, w * u, h * u);
            let hover = self.hover == Some(spot) && self.drag.is_none();
            let mid = y + h / 2.0;
            match spot {
                Spot::Pick | Spot::Companion | Spot::Close => {
                    let on = spot == Spot::Companion && self.companion == Some(true);
                    let (face, ink) = if on { (t.primary, t.on_primary) } else { (t.on_surface, t.on_surface) };
                    fill_round(pm, x, y, w, h, r, face, if on { 1.0 } else if hover { 0.14 } else { 0.05 });
                    stroke_round(pm, x, y, w, h, r, line, if on { t.primary } else { t.outline }, 1.0);
                    let label = match spot {
                        Spot::Pick => "pick from screen",
                        Spot::Companion => "companion",
                        _ => {
                            let (cx, k) = (x + w / 2.0, 4.5 * u);
                            lines(pm, &[(cx - k, mid - k), (cx + k, mid + k)], 1.6 * u, ink);
                            lines(pm, &[(cx - k, mid + k), (cx + k, mid - k)], 1.6 * u, ink);
                            continue;
                        }
                    };
                    let face = self.text(&self.fonts.body, 14.0, u);
                    let from = x + (w - face.width(label) - 19.0 * u) / 2.0;
                    self.sign(pm, spot, from + 6.0 * u, mid, u, ink);
                    face.draw_mid(pm, label, from + 19.0 * u, mid, ink, 1.0);
                }
                Spot::Square => {
                    let pure = hsv_to_rgb([self.hsv[0], 1.0, 1.0]);
                    paint(pm, (x, y, w, h), 4.0 * u * rad, |fx, fy| mix([0; 3], mix([255; 3], pure, fx), 1.0 - fy));
                    stroke_round(pm, x, y, w, h, 4.0 * u * rad, line, t.outline, 1.0);
                }
                Spot::Hue => paint(pm, (x, y, w, h), h / 2.0, |fx, _| hsv_to_rgb([along(fx * 400.0) * 360.0, 1.0, 1.0])),
                Spot::Alpha => {
                    let c = self.selected.rgb;
                    paint(pm, (x, y, w, h), h / 2.0, |fx, fy| chequered(c, along(fx * 400.0), fx * w, fy * h, 4.0 * u));
                }
                Spot::Entry(e) => self.entry(pm, e, (x, y, w, h), hover, u),
                Spot::Copy(what) => {
                    let main = what == Copied::Main;
                    let said = self.said.is_some_and(|(s, _)| s == what);
                    if main || said || hover {
                        fill_round(pm, x, y, w, h, r, t.primary, if main { if hover { 0.85 } else { 1.0 } } else { 0.2 });
                    }
                    let ink = if main { t.on_primary } else if said || hover { t.primary } else { t.on_surface };
                    let cx = x + w / 2.0;
                    if said {
                        lines(pm, &[(cx - 5.0 * u, mid), (cx - 1.5 * u, mid + 4.0 * u), (cx + 5.5 * u, mid - 4.0 * u)], 1.8 * u, ink);
                    } else {
                        self.sign(pm, spot, cx, mid, u, ink);
                    }
                }
                Spot::Recent(i) => {
                    let s = self.recent.colours[i];
                    paint(pm, (x, y, w, h), w / 2.0, |fx, fy| chequered(s.rgb, s.alpha, fx * w, fy * h, 7.0 * u));
                    stroke_round(pm, x, y, w, h, w / 2.0, if hover { 2.0 * line } else { line }, if hover { t.primary } else { t.outline }, 1.0);
                }
                Spot::Vision(v) => self.vision(pm, v, (x, y, w, h), hover, u),
            }
            if self.ring && self.focus == Some(spot) {
                let g = 2.0 * u;
                stroke_round(pm, x - g, y - g, w + 2.0 * g, h + 2.0 * g, r + g, 2.0 * line, t.primary, 1.0);
            }
        }

        // where the sliders are
        let knob = |share: f32| 14.0 + KNOB + (400.0 - 2.0 * KNOB) * share;
        let sat = (14.0 + 400.0 * self.hsv[1], 59.0 + 240.0 * (1.0 - self.hsv[2]));
        self.knob(pm, sat, 9.0, self.selected.rgb, u);
        self.knob(pm, (knob(self.hsv[0] / 360.0), 312.0), KNOB, hsv_to_rgb([self.hsv[0], 1.0, 1.0]), u);
        self.knob(pm, (knob(self.selected.alpha), 332.0), KNOB, mix([0xc4; 3], self.selected.rgb, self.selected.alpha), u);

        let shown = self.shown();
        let s = 42.0 * u;
        paint(pm, (14.0 * u, 351.0 * u, s, s), r, |fx, fy| chequered(shown.rgb, shown.alpha, fx * s, fy * s, 7.0 * u));
        stroke_round(pm, 14.0 * u, 351.0 * u, s, s, r, line, t.outline, 1.0);
        small.draw_mid(pm, "a", 252.0 * u, 371.0 * u, t.on_surface_variant, 1.0);
        bold.draw_mid(pm, "recent colours", 14.0 * u, 413.0 * u, t.primary, 1.0);
        if self.recent.colours.is_empty() {
            small.draw_mid(pm, "no colours yet", 14.0 * u, 441.0 * u, t.on_surface_variant, 1.0);
        }

        let (x, room) = (438.0 * u, 360.0 * u);
        let c = self.selected.rgb;
        let named = colour::nearest(c, self.opt.list);
        let title = self.text(&self.fonts.bold, 20.0, u);
        title.draw_mid(pm, &title.fit(named.name, room), x, 72.0 * u, t.on_surface, 1.0);
        let near = colour::hex(named.rgb).to_uppercase();
        let about = format!("{} · nearest named colour {near}, ΔE {:.1}", colour::plain_description(c), named.delta_e);
        small.draw_mid(pm, &small.fit(&about, room), x, 101.0 * u, t.on_surface_variant, 1.0);
        bold.draw_mid(pm, "how it looks", x, 124.0 * u, t.primary, 1.0);
        let heading = match self.chosen {
            Some(v) => format!("formats · {}", short_name(v)),
            None => "formats".to_string(),
        };
        bold.draw_mid(pm, &heading, x, 295.0 * u, t.primary, 1.0);
        for (i, f) in CopyFormat::ALL.into_iter().enumerate() {
            let label = match f {
                CopyFormat::Rgb => "rgb(a)",
                CopyFormat::Hsl => "hsl(a)",
                f => f.label(),
            };
            small.draw_mid(pm, label, x, (325.0 + 38.0 * i as f32) * u, t.on_surface_variant, 1.0);
        }
    }

    /// The ring that marks a place on a slider: white in black, to be seen on any colour.
    fn knob(&self, pm: &mut PixmapMut, (x, y): (f32, f32), size: f32, c: [u8; 3], u: f32) {
        let (x, y, s) = (x * u, y * u, size * u);
        fill_round(pm, x - s, y - s, 2.0 * s, 2.0 * s, s, [0; 3], 0.45);
        let s = s - u;
        fill_round(pm, x - s, y - s, 2.0 * s, 2.0 * s, s, [255; 3], 1.0);
        let s = s - 2.0 * u;
        fill_round(pm, x - s, y - s, 2.0 * s, 2.0 * s, s, c, 1.0);
    }

    /// The drawing on a button, its middle at (x, y).
    fn sign(&self, pm: &mut PixmapMut, spot: Spot, x: f32, y: f32, u: f32, c: [u8; 3]) {
        let line = 1.4 * u;
        let at = |points: &[(f32, f32)]| points.iter().map(|p| (x + p.0 * u, y + p.1 * u)).collect::<Vec<_>>();
        match spot {
            // a pipette
            Spot::Pick => {
                lines(pm, &at(&[(1.0, -2.5), (-4.5, 3.0), (-5.0, 5.0), (-3.0, 4.5), (2.5, -1.0)]), line, c);
                lines(pm, &at(&[(-0.5, -4.0), (4.0, 0.5)]), line, c);
                lines(pm, &at(&[(1.8, -1.8), (4.0, -4.0)]), 3.2 * u, c);
            }
            // a pointer with its chip
            Spot::Companion => {
                lines(pm, &at(&[(-5.0, -5.0), (-5.0, 2.0), (-3.0, 0.2), (0.2, 0.0), (-5.0, -5.0)]), line, c);
                stroke_round(pm, x - 0.5 * u, y + 1.5 * u, 6.5 * u, 4.0 * u, 1.2 * u, line, c, 1.0);
            }
            // two sheets
            _ => {
                stroke_round(pm, x - 2.5 * u, y - 2.5 * u, 8.0 * u, 8.0 * u, 1.8 * u, line, c, 1.0);
                lines(pm, &at(&[(-4.6, 2.2), (-4.8, 1.6), (-4.8, -3.8), (-3.8, -4.8), (1.6, -4.8), (2.2, -4.6)]), line, c);
            }
        }
    }

    fn entry(&self, pm: &mut PixmapMut, e: Entry, (x, y, w, h): Rect, hover: bool, u: f32) {
        let t = &self.theme;
        let r = 8.0 * u * self.opt.radius_scale;
        let focused = self.focus == Some(Spot::Entry(e));
        fill_round(pm, x, y, w, h, r, t.on_surface, if hover || focused { 0.08 } else { 0.05 });
        stroke_round(pm, x, y, w, h, r, u.max(1.0), if focused { t.primary } else { t.outline }, 1.0);
        let face = self.text(&self.fonts.body, Self::entry_size(e), u);
        let (left, room, mid) = (x + INSET * u, w - 2.0 * INSET * u, y + h / 2.0);
        if !focused {
            face.draw_mid(pm, &face.fit(&self.entry_text(e), room), left, mid, t.on_surface, 1.0);
            return;
        }
        let chars: Vec<char> = self.field.text().chars().collect();
        let from = first_shown(&face, &chars, self.field.caret(), room);
        let width = |to: usize| face.width(&chars[from..to.max(from)].iter().collect::<String>());
        let to = (from..=chars.len()).rev().find(|to| width(*to) <= room).unwrap_or(from);
        let (a, b) = self.field.selection();
        if a != b {
            let (a, b) = (width(a.min(to)), width(b.min(to)));
            fill(pm, left + a, mid - 10.0 * u, b - a, 20.0 * u, t.primary, 0.35);
        }
        face.draw_mid(pm, &chars[from..to].iter().collect::<String>(), left, mid, t.on_surface, 1.0);
        fill(pm, left + width(self.field.caret()), mid - 9.0 * u, 1.5 * u, 18.0 * u, t.primary, 1.0);
    }

    fn vision(&self, pm: &mut PixmapMut, v: Vision, (x, y, w, h): Rect, hover: bool, u: f32) {
        let t = &self.theme;
        let r = 8.0 * u * self.opt.radius_scale;
        let chosen = self.chosen == Some(v);
        let (face, a) = if chosen { (t.primary, 0.16) } else if hover { (t.primary, 0.08) } else { (t.on_surface, 0.03) };
        fill_round(pm, x, y, w, h, r, face, a);
        stroke_round(pm, x, y, w, h, r, u.max(1.0), if chosen { t.primary } else { t.outline }, 1.0);
        let (rgb, mid) = (self.seen(v).rgb, y + h / 2.0);
        fill_round(pm, x + 6.0 * u, mid - 9.0 * u, 18.0 * u, 18.0 * u, 4.0 * u * self.opt.radius_scale, rgb, 1.0);
        stroke_round(pm, x + 6.0 * u, mid - 9.0 * u, 18.0 * u, 18.0 * u, 4.0 * u * self.opt.radius_scale, u.max(1.0), t.outline, 1.0);
        let small = self.text(&self.fonts.body, 13.0, u);
        small.draw_mid(pm, vision_name(v), x + 32.0 * u, mid, if chosen { t.primary } else { t.on_surface_variant }, 1.0);
        let what = format!("{} · {}", colour::nearest(rgb, self.opt.list).name, colour::plain_description(rgb));
        small.draw_mid(pm, &small.fit(&what, 166.0 * u), x + 156.0 * u, mid, t.on_surface, 1.0);
    }
}

/// "protan" of "protan, red-weak".
fn short_name(v: Vision) -> &'static str {
    vision_name(v).split(',').next().unwrap_or_default()
}
