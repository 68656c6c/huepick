//! Times the work behind one frame of the picker, with no display:
//! `cargo run --release -p huepick-core --example bench [width height scale]`.

use std::time::Instant;

use huepick_core::{
    Pixmap,
    colour::{self, CopyFormat, NameList, Vision},
    render::{self, Frame, Options, Selection},
    test_shot,
    theme::{Fonts, Theme},
};

fn time(name: &str, n: u32, mut f: impl FnMut(u32)) -> f64 {
    f(0);
    let t = Instant::now();
    for i in 0..n {
        f(i);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    println!("{name:<44} {ms:>9.3} ms");
    ms
}

fn main() {
    let args: Vec<f32> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let arg = |i: usize, default: f32| args.get(i).copied().unwrap_or(default);
    let (w, h, u) = (arg(0, 3840.0) as u32, arg(1, 2160.0) as u32, arg(2, 2.0));
    println!("{w}×{h} at {u}×");
    let shot = test_shot(w, h);
    let theme = Theme::default();
    let fonts = Fonts::load(None, |_, _| None);
    let opt = Options { list: NameList::Full, severity: 1.0, vision: Vision::Normal, radius_scale: 1.0, copy: CopyFormat::Hex, mark_copy: true, keys: false, keys_hover: false };

    time("filter_frame (protan)", 5, |_| {
        std::hint::black_box(render::filter_frame(&shot, Vision::Protan, 1.0));
    });
    let base = render::filter_frame(&shot, Vision::Normal, 1.0);
    time("dim_frame", 5, |_| {
        std::hint::black_box(render::dim_frame(&base, &theme));
    });
    let dimmed = render::dim_frame(&base, &theme);

    // a pointer crossing the screen, a few pixels a frame
    let sel = |i: u32| Selection {
        cursor: ((w / 4 + (i * 7) % (w / 2)) as f32, (h / 4 + (i * 3) % (h / 2)) as f32),
        anchor: None,
        hover_size: 1,
    };
    let mut out = Pixmap::new(w, h).unwrap();
    let mut wire = vec![0u8; (w * h * 4) as usize];

    let full = time("frame drawn whole, then converted", 30, |i| {
        let fr = Frame { base: &base, dimmed: &dimmed, truth: &shot, sel: Some(sel(i)), u };
        render::render(&mut out, &fr, &theme, &fonts, &opt);
        render::to_bgrx(out.data(), &mut wire);
    });

    // As the picker does it: two buffers shown in turn, each drawn on
    // directly, where only what it last held and what this frame draws changes.
    let fr = Frame { base: &base, dimmed: &dimmed, truth: &shot, sel: Some(sel(0)), u };
    let mut buffers = [out.clone(), out];
    let mut held = buffers.each_mut().map(|b| render::render(b, &fr, &theme, &fonts, &opt));
    let part = time("frame drawn on the buffer where it changed", 600, |i| {
        let fr = Frame { base: &base, dimmed: &dimmed, truth: &shot, sel: Some(sel(i)), u };
        let b = i as usize % 2;
        held[b] = render::render_over(&mut buffers[b], &held[b], &fr, &theme, &fonts, &opt);
    });
    println!("{:<44} {:>9.1} ×", "whole over changed", full / part);

    let mut seed = 0x1234_5678u32;
    time("nearest name", 20000, |_| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        std::hint::black_box(colour::nearest([(seed >> 16) as u8, (seed >> 8) as u8, seed as u8], NameList::Full));
    });
    let (kw, kh) = render::keys_size(None);
    let mut card = Pixmap::new((kw * 2.0).ceil() as u32, (kh * 2.0).ceil() as u32).unwrap();
    time("key card", 100, |_| {
        render::keys(&mut card, 0.0, 0.0, None, false, &theme, &fonts, &opt, 2.0);
    });
    let mut chip = Pixmap::new((render::CHIP.0 * 2.0) as u32, (render::CHIP.1 * 2.0) as u32).unwrap();
    time("companion chip", 300, |i| {
        render::chip(&mut chip, [i as u8, 135, 58], &theme, &fonts, &opt, 2.0);
    });
}
