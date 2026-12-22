//! The card beside the sample: swatch, loupe, values and the vision rows.

use super::*;

/// A rounded swatch with a hairline border, so dark colours still show an edge.
pub(super) fn swatch(pm: &mut PixmapMut, x: f32, y: f32, s: f32, r: f32, c: [u8; 3], theme: &Theme, u: f32) {
    fill_round(pm, x, y, s, s, r, c, 1.0);
    stroke_round(pm, x, y, s, s, r, u.max(1.0), theme.outline, 1.0);
}

pub(super) fn vision_name(v: Vision) -> &'static str {
    match v {
        Vision::Normal => "normal vision",
        Vision::Protan => "protan, red-weak",
        Vision::Deutan => "deutan, green-weak",
        Vision::Tritan => "tritan, blue-weak",
        Vision::Achroma => "greyscale",
    }
}

pub(super) fn vision_label(v: Vision) -> &'static str {
    match v {
        Vision::Normal => "normal",
        Vision::Protan => "protan",
        Vision::Deutan => "deutan",
        Vision::Tritan => "tritan",
        Vision::Achroma => "greyscale",
    }
}

/// The card beside the sample. Its panel, frames and labels are drawn once
/// and stamped; a frame draws only what the colour under the pointer changes.
/// `base` is what the loupe enlarges.
#[allow(clippy::too_many_arguments)]
pub(super) fn card(out: &mut PixmapMut, base: PixmapRef, u: f32, s: &Sample, sel: &Selection, (x, y): (f32, f32), theme: &Theme, fonts: &Fonts, opt: &Options) -> Region {
    let (cw, ch) = card_size(s.dominant.len(), u);

    let key = CardKey {
        u: u.to_bits(),
        radius: opt.radius_scale.to_bits(),
        colours: [theme.surface, theme.outline, theme.primary, theme.on_surface, theme.on_surface_variant],
        copy: opt.copy,
        copy_word: opt.copy_word,
        vision: opt.vision,
        dominant: s.dominant.len(),
    };
    let m = card_margin(u);
    let sprite = {
        let mut kept = fonts.cache.card.lock().unwrap_or_else(|e| e.into_inner());
        match &*kept {
            Some((k, sprite)) if *k == key => sprite.clone(),
            _ => {
                let mut pm = Pixmap::new((cw + 2.0 * m).ceil() as u32, (ch + 2.0 * m).ceil() as u32).expect("card size");
                card_layer(&mut pm.as_mut(), m, m, s.dominant.len(), None, theme, fonts, opt, u);
                let sprite = Arc::new(Sprite::new(pm));
                *kept = Some((key, sprite.clone()));
                sprite
            }
        }
    };
    sprite.stamp(out, (x - m) as i32, (y - m) as i32);
    card_layer(out, x, y, s.dominant.len(), Some((base, s, sel)), theme, fonts, opt, u);

    rect(x - 12.0 * u, y - 8.0 * u, cw + 24.0 * u, ch + 24.0 * u)
}

pub(super) const CARD_HEAD: f32 = 52.0;
pub(super) const CARD_VALUES: f32 = 2.0 * 12.0 + 96.0;
pub(super) const CARD_ROW: f32 = 30.0;
pub(super) const CARD_VISION: f32 = 12.0 + 22.0 + 4.0 * CARD_ROW + 6.0;
pub(super) const CARD_PAD: f32 = 16.0;
pub(super) const CARD_GAP: f32 = 10.0;

pub(super) fn card_area(dominant: usize) -> f32 {
    if dominant == 0 { 0.0 } else { CARD_GAP + 12.0 + 22.0 + dominant as f32 * CARD_ROW + 6.0 }
}

pub(super) fn card_size(dominant: usize, u: f32) -> (f32, f32) {
    (404.0 * u, (CARD_PAD + CARD_HEAD + CARD_GAP + CARD_VALUES + CARD_GAP + CARD_VISION + card_area(dominant) + CARD_PAD) * u)
}

/// One of the card's two layers with its top left at (x, y): without `live`
/// what never changes, with it what the sample decides.
#[allow(clippy::too_many_arguments)]
pub(super) fn card_layer(out: &mut PixmapMut, x: f32, y: f32, dominant: usize, live: Option<(PixmapRef, &Sample, &Selection)>, theme: &Theme, fonts: &Fonts, opt: &Options, u: f32) {
    let rad = opt.radius_scale;
    let body = |px: f32| Text { font: &fonts.body, px: px * u, tracking: 0.0 };
    let bold = |px: f32| Text { font: &fonts.bold, px: px * u, tracking: 0.0 };

    let (cw, ch) = card_size(dominant, u);
    let pad = CARD_PAD * u;
    let inner = cw - 2.0 * pad;
    let gap = CARD_GAP * u;
    let r_panel = 16.0 * u * rad;
    let r_card = 12.0 * u * rad;
    let r_small = 6.0 * u * rad;

    let head_h = CARD_HEAD * u;
    let values_h = CARD_VALUES * u;
    let row = CARD_ROW * u;
    let vision_h = CARD_VISION * u;
    let area_h = card_area(dominant) * u;

    if live.is_none() {
        // soft shadow, then the panel
        for i in 1..=6 {
            let g = i as f32 * 2.0 * u;
            fill_round(out, x - g, y - g + 4.0 * u, cw + 2.0 * g, ch + 2.0 * g, r_panel + g, [0, 0, 0], 0.035);
        }
        fill_round(out, x, y, cw, ch, r_panel, theme.surface, 1.0);
        stroke_round(out, x, y, cw, ch, r_panel, u.max(1.0), theme.outline, 1.0);
    }

    // header: swatch tile, name, description, hex chip
    let (ix, mut cy) = (x + pad, y + pad);
    if let Some((_, s, _)) = live {
        let named = colour::nearest(s.colour, opt.list);
        swatch(out, ix, cy, head_h, r_card, s.colour, theme, u);
        let tx = ix + head_h + 12.0 * u;
        let chip = bold(14.0);
        let hex = colour::hex(s.colour).to_uppercase();
        let chip_w = chip.width(&hex) + 20.0 * u;
        let name_w = x + cw - pad - chip_w - 10.0 * u - tx;
        let title = bold(20.0);
        let nm = title.fit(named.name, name_w);
        title.draw(out, &nm, tx, cy + 4.0 * u, theme.on_surface, 1.0);
        let sub = body(14.0);
        let desc = sub.fit(
            &format!(
                "{} · ΔE {:.1} · {}",
                colour::plain_description(s.colour),
                named.delta_e,
                match (s.rect.2, s.rect.3) {
                    (1, 1) => "1 px".to_string(),
                    (w, h) => format!("{w}×{h} px area average"),
                }
            ),
            inner - head_h - 12.0 * u,
        );
        sub.draw(out, &desc, tx, cy + 30.0 * u, theme.on_surface_variant, 1.0);
        let chx = x + cw - pad - chip_w;
        fill_round(out, chx, cy + 2.0 * u, chip_w, 26.0 * u, r_small, theme.primary, 1.0);
        chip.draw_mid(out, &hex, chx + 10.0 * u, cy + 15.0 * u, theme.on_primary, 1.0);
    }
    cy += head_h + gap;

    // values card: loupe and the colour in each notation
    if live.is_none() {
        fill_round(out, ix, cy, inner, values_h, r_card, theme.surface, 1.0);
        stroke_round(out, ix, cy, inner, values_h, r_card, u.max(1.0), theme.outline, 1.0);
    }
    let (lx, ly, ls) = (ix + 12.0 * u, cy + 12.0 * u, 96.0 * u);
    if let Some((base, _, sel)) = live {
        loupe(out, base, sel.cursor, (lx, ly, ls), r_small, theme, u);
    }
    let vx = lx + ls + 16.0 * u;
    let rows = live.map(|(_, s, _)| {
        let [hh, hs, hl] = colour::hsl(s.colour);
        let [ol, oc, oh] = colour::oklch(s.colour);
        [
            colour::hex(s.colour).to_uppercase(),
            format!("{}, {}, {}", s.colour[0], s.colour[1], s.colour[2]),
            format!("{:.0}°, {hs:.0}%, {hl:.0}%", colour::hue(hh, 1.0)),
            format!("{ol:.2} {oc:.2} {:.0}°", colour::hue(oh, 1.0)),
        ]
    });
    let (kt, vt) = (body(12.0), body(14.0));
    let mut ry = ly + 2.0 * u;
    for (i, fmt) in CopyFormat::ALL.into_iter().enumerate() {
        match &rows {
            Some(rows) => {
                vt.draw_mid(out, &rows[i], vx + 60.0 * u, ry + 8.0 * u, theme.on_surface, 1.0);
            }
            None => {
                if fmt == opt.copy {
                    fill_round(out, vx - 6.0 * u, ry - 3.0 * u, ix + inner - vx, 22.0 * u, r_small, theme.primary, 0.16);
                    if opt.copy_word {
                        let tag = "copy";
                        kt.draw_mid(out, tag, ix + inner - 14.0 * u - kt.width(tag), ry + 8.0 * u, theme.primary, 1.0);
                    }
                }
                // without the word the name is bold, so the choice does not rest on colour alone
                let marked = fmt == opt.copy && !opt.copy_word;
                let kt = if marked { bold(12.0) } else { body(12.0) };
                kt.draw_mid(out, fmt.label(), vx, ry + 8.0 * u, if marked { theme.primary } else { theme.on_surface_variant }, 1.0);
            }
        }
        ry += 24.0 * u;
    }
    cy += values_h + gap;

    // how each type of colour vision sees it
    let section = bold(14.0);
    if live.is_none() {
        fill_round(out, ix, cy, inner, vision_h, r_card, theme.surface, 1.0);
        stroke_round(out, ix, cy, inner, vision_h, r_card, u.max(1.0), theme.outline, 1.0);
        section.draw(out, "how it looks", ix + 12.0 * u, cy + 12.0 * u, theme.primary, 1.0);
    }
    let mut ry = cy + 12.0 * u + 22.0 * u;
    for v in Vision::DEFICIENT {
        let active = v == opt.vision;
        match live {
            Some((_, s, _)) => {
                let sim = colour::simulate(s.colour, v, opt.severity);
                let sn = colour::nearest(sim, opt.list);
                swatch(out, ix + 12.0 * u, ry, 20.0 * u, 5.0 * u * rad, sim, theme, u);
                let t = body(14.0);
                let txt = t.fit(&format!("{} · {}", sn.name, colour::plain_description(sim)), inner - 144.0 * u);
                t.draw_mid(out, &txt, ix + 132.0 * u, ry + 10.0 * u, theme.on_surface, 1.0);
            }
            None => {
                if active {
                    fill_round(out, ix + 6.0 * u, ry - 3.0 * u, inner - 12.0 * u, 26.0 * u, r_small, theme.primary, 0.16);
                }
                let lt = if active { bold(14.0) } else { body(14.0) };
                lt.draw_mid(out, vision_label(v), ix + 42.0 * u, ry + 10.0 * u, if active { theme.primary } else { theme.on_surface_variant }, 1.0);
            }
        }
        ry += row;
    }
    cy += vision_h;

    if dominant > 0 {
        cy += gap;
        if live.is_none() {
            fill_round(out, ix, cy, inner, area_h - gap, r_card, theme.surface, 1.0);
            stroke_round(out, ix, cy, inner, area_h - gap, r_card, u.max(1.0), theme.outline, 1.0);
            section.draw(out, "most of the area", ix + 12.0 * u, cy + 12.0 * u, theme.primary, 1.0);
        }
        let mut ry = cy + 12.0 * u + 22.0 * u;
        for (c, share) in live.iter().flat_map(|(_, s, _)| &s.dominant) {
            let dn = colour::nearest(*c, opt.list);
            swatch(out, ix + 12.0 * u, ry, 20.0 * u, 5.0 * u * rad, *c, theme, u);
            body(14.0).draw_mid(out, &format!("{:.0}%", share * 100.0), ix + 42.0 * u, ry + 10.0 * u, theme.on_surface_variant, 1.0);
            let t = body(14.0);
            let txt = t.fit(&format!("{} · {}", dn.name, colour::hex(*c).to_uppercase()), inner - 144.0 * u);
            t.draw_mid(out, &txt, ix + 132.0 * u, ry + 10.0 * u, theme.on_surface, 1.0);
            ry += row;
        }
    }
}

/// How many pixels across the loupe shows.
pub const LOUPE: u32 = 11;

/// The pixels around the pointer, `LOUPE` across, enlarged into a square of
/// `ls` at (lx, ly) with the middle one outlined.
pub(super) fn loupe(out: &mut PixmapMut, base: PixmapRef, cursor: (f32, f32), (lx, ly, ls): (f32, f32, f32), r: f32, theme: &Theme, u: f32) {
    const N: i32 = LOUPE as i32;
    let (lx, ly, size) = (lx.round(), ly.round(), ls.round());
    let cell = size / N as f32;
    let (px, py) = (cursor.0 as i32, cursor.1 as i32);
    for j in 0..N {
        let sy = (py + j - N / 2).clamp(0, base.height() as i32 - 1) as u32;
        let (y0, y1) = (ly + (j as f32 * cell).round(), ly + ((j + 1) as f32 * cell).round());
        for i in 0..N {
            let sx = (px + i - N / 2).clamp(0, base.width() as i32 - 1) as u32;
            let (x0, x1) = (lx + (i as f32 * cell).round(), lx + ((i + 1) as f32 * cell).round());
            fill(out, x0, y0, x1 - x0, y1 - y0, pixel_in(base, sx, sy), 1.0);
        }
    }
    let mid = (N / 2) as f32 * cell;
    outline(out, lx + mid, ly + mid, cell, cell, u.max(1.0), theme.on_surface, 1.0);
    // the square's corners, rounded off with the card behind them
    let k = r.min(size / 2.0).ceil() + 1.0;
    let round = RoundBox::new(lx, ly, size, size, r);
    let (pw, ph) = (out.width() as i32, out.height() as i32);
    for (cx, cy) in [(lx, ly), (lx + size - k, ly), (lx, ly + size - k), (lx + size - k, ly + size - k)] {
        for y in (cy as i32).max(0)..((cy + k) as i32).min(ph) {
            for x in (cx as i32).max(0)..((cx + k) as i32).min(pw) {
                let s = strength(1.0, 1.0 - round.cover(x, y));
                if s > 0 {
                    let at = ((y * pw + x) * 4) as usize;
                    blend(&mut out.data_mut()[at..at + 4], theme.surface, s);
                }
            }
        }
    }
    stroke_round(out, lx, ly, size, size, r, u.max(1.0), theme.outline, 1.0);
}
