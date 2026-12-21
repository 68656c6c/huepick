//! The key reference, as a card of its own and over the overlay.

use super::*;

/// The key reference over the overlay: drawn once, then stamped on each frame.
pub(super) fn overlay_keys(out: &mut PixmapMut, drawn: &mut Vec<Region>, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) {
    if !opt.keys {
        return;
    }
    let key = KeysKey {
        u: u.to_bits(),
        radius: opt.radius_scale.to_bits(),
        colours: [theme.surface, theme.outline, theme.primary, theme.on_primary, theme.on_surface, theme.on_surface_variant],
        hover: opt.keys_hover,
    };
    let (sw, sh) = keys_size(None);
    let sprite = {
        let mut kept = fonts.cache.keys.lock().unwrap_or_else(|e| e.into_inner());
        match &*kept {
            Some((k, sprite)) if *k == key => sprite.clone(),
            _ => {
                let mut pm = Pixmap::new((sw * u).ceil() as u32, (sh * u).ceil() as u32).expect("key card size");
                keys_on(&mut pm.as_mut(), 0.0, 0.0, None, opt.keys_hover, theme, fonts, opt, u);
                let sprite = Arc::new(Sprite::new(pm));
                *kept = Some((key, sprite.clone()));
                sprite
            }
        }
    };
    let (x, y) = overlay_keys_at(out.width(), u);
    sprite.stamp(out, x as i32, y as i32);
    drawn.push(rect(x, y, sw * u, sh * u));
}

/// A key and what it does. `keys` holds alternatives; a `+` inside one
/// joins keys pressed together.
pub type KeyRow<'a> = (&'a str, &'a [&'a str]);

/// Rows of the key reference that belong together.
pub type KeyGroup<'a> = &'a [KeyRow<'a>];

/// The overlay's keys.
pub const PICKER_KEYS: &[KeyGroup<'static>] = &[
    &[
        ("Pick the colour or the area", &["Click", "Enter"]),
        ("Sample an area", &["Drag"]),
        ("Grow or shrink the sample", &["Scroll"]),
    ],
    &[
        ("See it as colour blind eyes do", &["Tab"]),
        ("Change what gets copied", &["Alt"]),
        ("Show or hide this card", &["?"]),
    ],
    &[("Close this card or cancel", &["Esc"]), ("Drop a drag or cancel", &["Right click"])],
];

pub(super) const KEYS_W: f32 = 420.0;
/// Room around the panel for its shadow and corners.
pub(super) const KEYS_MARGIN: f32 = 14.0;
pub(super) const KEYS_PAD: f32 = 22.0;
/// The tag and the close button.
pub(super) const KEYS_HEAD: f32 = 26.0;
pub(super) const KEYS_ROW: f32 = 38.0;
pub(super) const KEYS_CHIP: f32 = 26.0;
/// Between groups, with the divider in the middle.
pub(super) const KEYS_GAP: f32 = 22.0;
pub(super) const KEYS_CLOSE_R: f32 = 13.0;

/// Where the key reference was drawn, in buffer pixels.
#[derive(Clone, Copy, Debug)]
pub struct KeysLayout {
    pub bounds: Region,
    /// The close button.
    pub close: Region,
}

impl KeysLayout {
    pub fn on_close(&self, x: f32, y: f32) -> bool {
        let r = self.close;
        x >= r.0 as f32 && y >= r.1 as f32 && x < (r.0 + r.2) as f32 && y < (r.1 + r.3) as f32
    }
}

pub(super) fn key_groups<'a>(extra: Option<KeyGroup<'a>>) -> impl Iterator<Item = KeyGroup<'a>> {
    PICKER_KEYS.iter().copied().chain(extra)
}

/// Logical size of the key reference, with an `extra` group after the
/// overlay's.
pub fn keys_size(extra: Option<KeyGroup>) -> (f32, f32) {
    let groups: Vec<_> = key_groups(extra).collect();
    let rows: usize = groups.iter().map(|g| g.len()).sum();
    let h = 2.0 * KEYS_PAD + KEYS_HEAD + groups.len() as f32 * KEYS_GAP + rows as f32 * KEYS_ROW - (KEYS_ROW - KEYS_CHIP);
    (KEYS_W + 2.0 * KEYS_MARGIN, h + 2.0 * KEYS_MARGIN)
}

/// The key reference at (x, y), the top left of `keys_size` times `u`;
/// `hover` lights the close button.
#[allow(clippy::too_many_arguments)]
pub fn keys(out: &mut Pixmap, x: f32, y: f32, extra: Option<KeyGroup>, hover: bool, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) -> KeysLayout {
    keys_on(&mut out.as_mut(), x, y, extra, hover, theme, fonts, opt, u)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn keys_on(out: &mut PixmapMut, x: f32, y: f32, extra: Option<KeyGroup>, hover: bool, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) -> KeysLayout {
    let (sw, sh) = keys_size(extra);
    let m = KEYS_MARGIN * u;
    let (px, py, pw, ph) = (x + m, y + m, sw * u - 2.0 * m, sh * u - 2.0 * m);
    let rad = opt.radius_scale;
    let r_panel = 16.0 * u * rad;
    for i in 1..=6 {
        let g = i as f32 * 2.0 * u;
        fill_round(out, px - g, py - g + 4.0 * u, pw + 2.0 * g, ph + 2.0 * g, r_panel + g, [0, 0, 0], 0.035);
    }
    fill_round(out, px, py, pw, ph, r_panel, theme.surface, 1.0);
    stroke_round(out, px, py, pw, ph, r_panel, u.max(1.0), theme.outline, 1.0);
    corners(out, (px - 4.0 * u, py - 4.0 * u, pw + 8.0 * u, ph + 8.0 * u), 10.0 * u, 2.0 * u.max(1.0), theme.primary);

    let pad = KEYS_PAD * u;
    let (ix, mut cy) = (px + pad, py + pad);
    let right = px + pw - pad;

    let tag = Text { font: &fonts.label, px: 11.0 * u, tracking: 1.3 * u };
    tag.draw(out, "FIG. 00 // KEYS", ix, cy + 5.0 * u, theme.primary, 0.9);
    let close = keys_close(x, y, u);
    let cr = KEYS_CLOSE_R * u;
    let (ccx, ccy) = (close.0 as f32 + 2.0 + cr, close.1 as f32 + 2.0 + cr);
    let (fill_a, cross) = if hover { (1.0, theme.on_primary) } else { (0.16, theme.on_surface) };
    fill_round(out, ccx - cr, ccy - cr, 2.0 * cr, 2.0 * cr, cr, theme.primary, fill_a);
    if !hover {
        stroke_round(out, ccx - cr, ccy - cr, 2.0 * cr, 2.0 * cr, cr, u.max(1.0), theme.outline, 1.0);
    }
    let arm = 4.5 * u;
    let lw = 1.6 * u.max(1.0);
    line(out, ccx - arm, ccy - arm, ccx + arm, ccy + arm, lw, cross, 1.0);
    line(out, ccx - arm, ccy + arm, ccx + arm, ccy - arm, lw, cross, 1.0);
    cy += KEYS_HEAD * u;

    let desc = Text { font: &fonts.body, px: 14.5 * u, tracking: 0.0 };
    let key = Text { font: &fonts.bold, px: 13.0 * u, tracking: 0.0 };
    let joint = Text { font: &fonts.body, px: 12.5 * u, tracking: 0.0 };
    let chip_h = KEYS_CHIP * u;
    let chip_w = |k: &str| key.width(k) + 18.0 * u;
    let sep = 8.0 * u;
    for g in key_groups(extra) {
        // a hairline in the middle of the gap above every group
        cy += KEYS_GAP * u / 2.0;
        fill(out, ix, cy, right - ix, u.max(1.0), theme.outline, 1.0);
        cy += KEYS_GAP * u / 2.0;
        for (what, alts) in g {
            // the keys sit flush right: lay them out from the right edge
            let mut parts: Vec<(&str, bool)> = Vec::new();
            for (n, alt) in alts.iter().enumerate() {
                if n > 0 {
                    parts.push(("or", false));
                }
                for (j, k) in alt.split('+').enumerate() {
                    if j > 0 {
                        parts.push(("+", false));
                    }
                    parts.push((k, true));
                }
            }
            let width = |(s, chip): &(&str, bool)| if *chip { chip_w(s) } else { joint.width(s) };
            let total: f32 = parts.iter().map(width).sum::<f32>() + sep * (parts.len() - 1) as f32;
            let mut kx = right - total;
            for p in &parts {
                let (s, chip) = *p;
                if chip {
                    let w = chip_w(s);
                    fill_round(out, kx, cy, w, chip_h, 6.0 * u * rad, theme.primary, 0.16);
                    stroke_round(out, kx, cy, w, chip_h, 6.0 * u * rad, u.max(1.0), theme.outline, 1.0);
                    key.draw_mid(out, s, kx + 9.0 * u, cy + chip_h / 2.0, theme.on_surface, 1.0);
                } else {
                    joint.draw_mid(out, s, kx, cy + chip_h / 2.0, theme.on_surface_variant, 1.0);
                }
                kx += width(p) + sep;
            }
            let room = right - total - ix - 12.0 * u;
            desc.draw_mid(out, &desc.fit(what, room), ix, cy + chip_h / 2.0, theme.on_surface, 1.0);
            cy += KEYS_ROW * u;
        }
    }

    KeysLayout { bounds: rect(x, y, sw * u, sh * u), close }
}

/// Where the overlay puts the key reference on a frame `width` wide.
pub fn overlay_keys_layout(width: u32, u: f32) -> KeysLayout {
    let (sw, sh) = keys_size(None);
    let (x, y) = overlay_keys_at(width, u);
    KeysLayout { bounds: rect(x, y, sw * u, sh * u), close: keys_close(x, y, u) }
}

/// On whole pixels, where the card kept from earlier frames can be stamped.
pub(super) fn overlay_keys_at(width: u32, u: f32) -> (f32, f32) {
    (((width as f32 - keys_size(None).0 * u) / 2.0).round(), (24.0 * u).round())
}

/// Matches the button `keys` draws; the panel is always KEYS_W wide.
pub(super) fn keys_close(x: f32, y: f32, u: f32) -> Region {
    let (sw, _) = keys_size(None);
    let m = KEYS_MARGIN * u;
    let cr = KEYS_CLOSE_R * u;
    let ccx = x + sw * u - m - KEYS_PAD * u - cr;
    let ccy = y + m + KEYS_PAD * u + cr - 5.0 * u;
    rect(ccx - cr, ccy - cr, 2.0 * cr, 2.0 * cr)
}
