//! The card on its own, for a picture that something else draws: a phone
//! lays it over a photo it shows itself, zoomed and moved about.

use super::*;

pub use super::card::LOUPE;

/// Room around the card for its shadow, which reaches 12 out and 4 down.
pub fn card_margin(u: f32) -> f32 {
    (18.0 * u).ceil()
}

/// The pixels a card with `dominant` area rows takes at `u`, shadow included.
pub fn card_extent(dominant: usize, u: f32) -> (u32, u32) {
    let (cw, ch) = card_size(dominant, u);
    let m = card_margin(u);
    ((cw + 2.0 * m).ceil() as u32, (ch + 2.0 * m).ceil() as u32)
}

/// Clears `out` and draws the card for `s` at its top left, shadow and all,
/// with nothing behind it. `picture` is what the loupe enlarges. Returns the
/// extent that was drawn in; `out` may be larger.
#[allow(clippy::too_many_arguments)]
pub fn card_alone(out: &mut PixmapMut, picture: PixmapRef, s: &Sample, sel: &Selection, u: f32, theme: &Theme, fonts: &Fonts, opt: &Options) -> (u32, u32) {
    out.fill(Color::TRANSPARENT);
    let m = card_margin(u);
    card(out, picture, u, s, sel, (m, m), theme, fonts, opt);
    card_extent(s.dominant.len(), u)
}

/// What the card calls a kind of colour vision in its "how it looks" rows.
pub fn vision_title(v: Vision) -> &'static str {
    vision_label(v)
}
