//! What the Android app asks of huepick's core. Everything here is plain
//! Rust and is tested on the machine that builds it; `jni` is the thin
//! layer the app calls through.

use huepick_core::{
    PixmapMut, PixmapRef,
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

    /// Samples `picture` at `sel` and draws the card for it at the top left
    /// of `out`, which must hold `card_extent(u)`. Returns the colour as
    /// 0xRRGGBB, the sampled rectangle (x, y, width, height), the card's
    /// width and height in `out`, the number of area rows, and for each of
    /// those its colour and its share in thousandths.
    pub fn card(&self, picture: PixmapRef, out: &mut PixmapMut, sel: &Selection, u: f32, copy: CopyFormat, dark: bool) -> Vec<i32> {
        let s = render::sample_in(picture, sel);
        let opt = Options { list: LIST, severity: SEVERITY, vision: Vision::Normal, radius_scale: 1.0, copy, keys: false, keys_hover: false };
        let (cw, ch) = render::card_alone(out, picture, &s, sel, u, self.theme(dark), &self.fonts, &opt);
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

/// The largest card there is at `u`: one with all three area rows.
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
    use huepick_core::{Pixmap, test_shot};

    /// The values are written out here as the desktop prints them, so that
    /// this does not hold a function up against itself.
    #[test]
    fn a_colour_is_described_as_the_desktop_writes_it() {
        let d = Picker::new().describe([0x3a, 0x7b, 0xd5]);
        assert_eq!(d.len(), 2 + 2 * 4 + 3 * 4);
        assert_eq!(d[0], "Soothing Sapphire");
        assert_eq!(d[1], "blue");
        assert_eq!(&d[2..10], ["hex", "#3A7BD5", "rgb", "rgb(58, 123, 213)", "hsl", "hsl(215, 65%, 53%)", "oklch", "oklch(0.586 0.153 257.2)"]);
        assert_eq!(&d[10..13], ["Protan", "#4F83D9", "Blue Jay"]);
        assert_eq!(d[13], "Deutan");
        assert_eq!(d[16], "Tritan");
        assert_eq!(d[19], "Greyscale");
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
        let r = p.card(shot.as_ref(), &mut out.as_mut(), &one, 1.0, CopyFormat::Hex, true);
        assert_eq!(unpacked(r[0]), render::pixel(&shot, 40, 50));
        assert_eq!(&r[1..5], [40, 50, 1, 1]);
        assert_eq!(r[7], 0);
        assert!(r[5] as u32 <= w && (r[6] as u32) < h, "a card without area rows is shorter than the largest");
        // the card was drawn: its panel is solid in the middle
        assert_eq!(out.data()[((r[6] as u32 / 2 * w + r[5] as u32 / 2) * 4 + 3) as usize], 255);

        let area = Selection { cursor: (120.0, 90.0), anchor: Some((20.0, 30.0)), hover_size: 1 };
        let r = p.card(shot.as_ref(), &mut out.as_mut(), &area, 1.0, CopyFormat::Rgb, false);
        assert_eq!(&r[1..5], [20, 30, 101, 61]);
        assert_eq!(unpacked(r[0]), render::sample(&shot, &area).colour);
        assert!((1..=3).contains(&r[7]));
        assert_eq!(r.len(), 8 + 2 * r[7] as usize);
        assert_eq!((r[5] as u32, r[6] as u32), render::card_extent(r[7] as usize, 1.0));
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
    }
}
