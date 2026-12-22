//! What the Android app asks of huepick's core. Everything here is plain
//! Rust and is tested on the machine that builds it; `jni` is the thin
//! layer the app calls through.

use huepick_core::{
    Pixmap, PixmapMut, PixmapRef,
    colour::{self, CopyFormat, NameList, Vision},
    render::{self, Options, Selection},
    theme::{Fonts, Theme},
};

#[cfg(target_os = "android")]
mod jni;

/// The desktop's defaults: the app has no setting for either yet.
const LIST: NameList = NameList::Full;
const SEVERITY: f32 = 1.0;

/// The fonts, with the drawings kept between frames, and both themes.
pub struct Picker {
    fonts: Fonts,
    dark: Theme,
    light: Theme,
}

impl Default for Picker {
    fn default() -> Self {
        Self::new()
    }
}

impl Picker {
    pub fn new() -> Picker {
        Picker { fonts: Fonts::load(None, |_, _| None), dark: Theme::default(), light: Theme::light() }
    }

    fn theme(&self, dark: bool) -> &Theme {
        if dark { &self.dark } else { &self.light }
    }

    /// A colour in words, flat: its name and plain description, then a label
    /// and value for each copy format, then a label, hex and name for each
    /// kind of colour vision.
    pub fn describe(&self, rgb: [u8; 3]) -> Vec<String> {
        let mut out = vec![colour::nearest(rgb, LIST).name.to_string(), colour::plain_description(rgb)];
        for f in CopyFormat::ALL {
            out.push(f.label().to_string());
            out.push(f.value(rgb));
        }
        for v in Vision::DEFICIENT {
            let seen = colour::simulate(rgb, v, SEVERITY);
            out.push(render::vision_title(v).to_string());
            out.push(colour::hex(seen).to_uppercase());
            out.push(colour::nearest(seen, LIST).name.to_string());
        }
        out
    }

    /// Puts the phone's own colours in place of the built-in ones, in the
    /// order `theme_colours` gives them.
    pub fn set_theme(&mut self, dark: bool, colours: [i32; 7]) {
        let [background, surface, on_surface, on_surface_variant, primary, on_primary, outline] = colours.map(unpacked);
        let t = if dark { &mut self.dark } else { &mut self.light };
        *t = Theme { background, surface, on_surface, on_surface_variant, primary, on_primary, outline, font_family: None };
    }

    /// Samples `picture` at `sel` and draws the card for it at the top left
    /// of `out`, which must hold `card_extent(u)`. As on the desktop, the
    /// loupe and the marked vision row follow `view`, an index into `VIEWS`, and the
    /// colour is the picture's own. Returns the colour as
    /// 0xRRGGBB, the sampled rectangle (x, y, width, height), the card's
    /// width and height in `out`, the number of area rows, and for each of
    /// those its colour and its share in thousandths.
    pub fn card(&self, picture: PixmapRef, out: &mut PixmapMut, sel: &Selection, u: f32, copy: CopyFormat, view: usize, dark: bool) -> Vec<i32> {
        let s = render::sample_in(picture, sel);
        let vision = VIEWS.get(view).copied().unwrap_or(Vision::Normal);
        let opt = Options { list: LIST, severity: SEVERITY, vision, radius_scale: 1.0, copy, copy_word: false, keys: false, keys_hover: false };
        // what the loupe shows, as the view has it: only these pixels are needed
        let near = (vision != Vision::Normal).then(|| around(picture, sel.cursor, vision)).flatten();
        let mid = render::LOUPE as f32 / 2.0;
        let (loupe, at) = match &near {
            Some(n) => (n.as_ref(), Selection { cursor: (mid, mid), ..*sel }),
            None => (picture, *sel),
        };
        let (cw, ch) = render::card_alone(out, loupe, &s, &at, u, self.theme(dark), &self.fonts, &opt);
        let mut r = vec![packed(s.colour), s.rect.0 as i32, s.rect.1 as i32, s.rect.2 as i32, s.rect.3 as i32, cw as i32, ch as i32, s.dominant.len() as i32];
        for (c, share) in &s.dominant {
            r.push(packed(*c));
            r.push((share * 1000.0).round() as i32);
        }
        r
    }

    /// The theme's colours as 0xRRGGBB: background, surface, on_surface,
    /// on_surface_variant, primary, on_primary, outline.
    pub fn theme_colours(&self, dark: bool) -> [i32; 7] {
        let t = self.theme(dark);
        [t.background, t.surface, t.on_surface, t.on_surface_variant, t.primary, t.on_primary, t.outline].map(packed)
    }
}

/// The pixels of `picture` around `(x, y)` that the loupe enlarges, as
/// `vision` sees them.
fn around(picture: PixmapRef, (x, y): (f32, f32), vision: Vision) -> Option<Pixmap> {
    let n = render::LOUPE as i32;
    let mut near = Pixmap::new(render::LOUPE, render::LOUPE)?;
    for (i, d) in near.data_mut().chunks_exact_mut(4).enumerate() {
        let (i, j) = (i as i32 % n, i as i32 / n);
        let px = (x as i32 + i - n / 2).clamp(0, picture.width() as i32 - 1);
        let py = (y as i32 + j - n / 2).clamp(0, picture.height() as i32 - 1);
        let [r, g, b] = colour::simulate(render::pixel_in(picture, px as u32, py as u32), vision, SEVERITY);
        d.copy_from_slice(&[r, g, b, 255]);
    }
    Some(near)
}

/// The kinds of colour vision a picture can be looked at through, in the
/// order the app cycles them: as it is, then the four of the card's rows.
pub const VIEWS: [Vision; 5] = [Vision::Normal, Vision::Protan, Vision::Deutan, Vision::Tritan, Vision::Achroma];

/// Writes `picture` into `out` as `view` of `VIEWS` sees it, as the desktop
/// shows a whole screen. False, with `out` untouched, when the two are not
/// the same size or there is no such view.
pub fn filtered(picture: PixmapRef, out: &mut PixmapMut, view: usize) -> bool {
    let Some(&vision) = VIEWS.get(view) else { return false };
    if (picture.width(), picture.height()) != (out.width(), out.height()) {
        return false;
    }
    let (from, to) = (picture.data(), out.data_mut());
    if vision == Vision::Normal {
        to.copy_from_slice(from);
        return true;
    }
    let f = colour::FrameFilter::new(vision, SEVERITY);
    // neighbours are often one colour: work each out once
    let mut last = ([0, 0, 0], f.apply([0, 0, 0]));
    for (d, s) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
        let c = [s[0], s[1], s[2]];
        if c != last.0 {
            last = (c, f.apply(c));
        }
        d.copy_from_slice(&[last.1[0], last.1[1], last.1[2], s[3]]);
    }
    true
}

/// The largest card there is at `u`: one with all three area rows.
pub fn card_extent(u: f32) -> (u32, u32) {
    render::card_extent(3, u)
}

/// The room around the card that only its shadow is drawn in.
pub fn card_margin(u: f32) -> u32 {
    render::card_margin(u) as u32
}

pub fn packed(c: [u8; 3]) -> i32 {
    (c[0] as i32) << 16 | (c[1] as i32) << 8 | c[2] as i32
}

pub fn unpacked(rgb: i32) -> [u8; 3] {
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]
}

#[cfg(test)]
mod tests {
    use super::*;
    use huepick_core::test_shot;

    /// The values are written out here as the desktop prints them, so that
    /// this does not hold a function up against itself.
    #[test]
    fn a_colour_is_described_as_the_desktop_writes_it() {
        let d = Picker::new().describe([0x3a, 0x7b, 0xd5]);
        assert_eq!(d.len(), 2 + 2 * 4 + 3 * 4);
        assert_eq!(d[0], "Soothing Sapphire");
        assert_eq!(d[1], "blue");
        assert_eq!(&d[2..10], ["hex", "#3A7BD5", "rgb", "rgb(58, 123, 213)", "hsl", "hsl(215, 65%, 53%)", "oklch", "oklch(0.586 0.153 257.2)"]);
        assert_eq!(&d[10..13], ["protan", "#4F83D9", "Blue Jay"]);
        assert_eq!(d[13], "deutan");
        assert_eq!(d[16], "tritan");
        assert_eq!(d[19], "greyscale");
        // no colour at all is a grey
        let grey = unpacked(i32::from_str_radix(&d[20][1..], 16).unwrap());
        assert!(grey[0] == grey[1] && grey[1] == grey[2], "{grey:?}");
    }

    #[test]
    fn the_card_call_reports_the_sample() {
        let shot = test_shot(300, 200);
        let p = Picker::new();
        let (w, h) = card_extent(1.0);
        let mut out = Pixmap::new(w, h).unwrap();

        let one = Selection { cursor: (40.0, 50.0), anchor: None, hover_size: 1 };
        let r = p.card(shot.as_ref(), &mut out.as_mut(), &one, 1.0, CopyFormat::Hex, 0, true);
        assert_eq!(unpacked(r[0]), render::pixel(&shot, 40, 50));
        assert_eq!(&r[1..5], [40, 50, 1, 1]);
        assert_eq!(r[7], 0);
        assert!(r[5] as u32 <= w && (r[6] as u32) < h, "a card without area rows is shorter than the largest");
        // the card was drawn: its panel is solid in the middle
        assert_eq!(out.data()[((r[6] as u32 / 2 * w + r[5] as u32 / 2) * 4 + 3) as usize], 255);

        let area = Selection { cursor: (120.0, 90.0), anchor: Some((20.0, 30.0)), hover_size: 1 };
        let r = p.card(shot.as_ref(), &mut out.as_mut(), &area, 1.0, CopyFormat::Rgb, 0, false);
        assert_eq!(&r[1..5], [20, 30, 101, 61]);
        assert_eq!(unpacked(r[0]), render::sample(&shot, &area).colour);
        assert!((1..=3).contains(&r[7]));
        assert_eq!(r.len(), 8 + 2 * r[7] as usize);
        assert_eq!((r[5] as u32, r[6] as u32), render::card_extent(r[7] as usize, 1.0));
    }

    #[test]
    fn the_card_follows_the_view_but_the_colour_does_not() {
        // blue on the left, red on the right, aimed at the last blue pixel
        let mut two = Pixmap::new(40, 40).unwrap();
        for (i, p) in two.data_mut().chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(if i % 40 < 20 { &[0x3a, 0x7b, 0xd5, 255] } else { &[0xe9, 0x4f, 0x37, 255] });
        }
        let p = Picker::new();
        let (w, h) = card_extent(1.0);
        let at = Selection { cursor: (19.5, 20.5), anchor: None, hover_size: 1 };
        let draw = |view| {
            let mut out = Pixmap::new(w, h).unwrap();
            let r = p.card(two.as_ref(), &mut out.as_mut(), &at, 1.0, CopyFormat::Hex, view, true);
            (out, r)
        };
        let ((normal, a), (protan, b)) = (draw(0), draw(1));
        assert_eq!(a, b);
        assert_eq!(unpacked(b[0]), [0x3a, 0x7b, 0xd5]);
        // the loupe: 96 across, its left side blue and its right side red
        let m = render::card_margin(1.0) as u32;
        let (lx, ly) = (m + 16 + 12, m + 16 + 52 + 10 + 12);
        for (x, c) in [(lx + 12, [0x3a, 0x7b, 0xd5]), (lx + 84, [0xe9, 0x4f, 0x37])] {
            assert_eq!(render::pixel(&normal, x, ly + 20), c);
            assert_eq!(render::pixel(&protan, x, ly + 20), colour::simulate(c, Vision::Protan, 1.0));
        }
        // the row of that kind of vision is marked, and only it
        let row = |pm: &Pixmap, i: u32| render::pixel(pm, m + 16 + 9, ly - 12 + 120 + 10 + 34 + 30 * i + 10);
        assert_ne!(row(&protan, 0), row(&normal, 0));
        assert_eq!(row(&protan, 1), row(&normal, 1));
    }

    #[test]
    fn the_format_to_copy_is_marked_without_a_word() {
        let shot = test_shot(300, 200);
        let p = Picker::new();
        let (w, h) = card_extent(1.0);
        let at = Selection { cursor: (40.0, 50.0), anchor: None, hover_size: 1 };
        let m = render::card_margin(1.0) as u32;
        let surface = unpacked(p.theme_colours(true)[1]);
        for (chosen, copy) in CopyFormat::ALL.into_iter().enumerate() {
            let mut out = Pixmap::new(w, h).unwrap();
            p.card(shot.as_ref(), &mut out.as_mut(), &at, 1.0, copy, 0, true);
            for row in 0..4 {
                // the end of the row, where the desktop has the word: one colour throughout
                let y = m + 92 + 24 * row as u32;
                let tint = render::pixel(&out, m + 340, y + 8);
                for (x, y) in (m + 340..m + 376).flat_map(|x| (y + 2..y + 14).map(move |y| (x, y))) {
                    assert_eq!(render::pixel(&out, x, y), tint, "{copy:?}: at {x},{y}");
                }
                assert_eq!(tint != surface, row == chosen, "{copy:?}: row {row}");
            }
        }
    }

    #[test]
    fn a_picture_is_shown_as_each_kind_of_vision_sees_it() {
        let shot = test_shot(64, 48);
        let mut out = Pixmap::new(64, 48).unwrap();
        // as it is: the same picture
        assert!(filtered(shot.as_ref(), &mut out.as_mut(), 0));
        assert_eq!(out.data(), shot.data());
        // each other view is the desktop's own filter of the whole picture
        for (i, v) in VIEWS.iter().enumerate().skip(1) {
            assert!(filtered(shot.as_ref(), &mut out.as_mut(), i));
            assert_eq!(out.data(), render::filter_frame(&shot, *v, 1.0).data(), "{v:?}");
            assert_ne!(out.data(), shot.data(), "{v:?}");
        }
        // the last is no colour at all
        assert!(out.pixels().iter().all(|p| p.red() == p.green() && p.green() == p.blue()));
        // what cannot be done leaves the picture it was given alone
        let before = out.data().to_vec();
        assert!(!filtered(shot.as_ref(), &mut out.as_mut(), 5));
        let mut small = Pixmap::new(10, 10).unwrap();
        assert!(!filtered(shot.as_ref(), &mut small.as_mut(), 1));
        assert_eq!(out.data(), before);
    }

    #[test]
    fn a_colour_packs_into_a_number_and_back() {
        assert_eq!(packed([0x12, 0xab, 0xff]), 0x12abff);
        assert_eq!(unpacked(0x12abff), [0x12, 0xab, 0xff]);
        // Android's colours carry alpha on top; it is dropped
        assert_eq!(unpacked(0xff12abffu32 as i32), [0x12, 0xab, 0xff]);
    }

    #[test]
    fn both_themes_give_their_colours() {
        let p = Picker::new();
        assert_eq!(p.theme_colours(true)[4], 0xd0bcff);
        assert_eq!(p.theme_colours(false)[4], 0x65558f);
        // the phone's own take the place of one theme and leave the other
        let mut p = p;
        p.set_theme(true, [1, 2, 3, 4, 0x80c0ff, 6, 7]);
        assert_eq!(p.theme_colours(true), [1, 2, 3, 4, 0x80c0ff, 6, 7]);
        assert_eq!(p.theme_colours(false)[4], 0x65558f);
    }
}
