//! The picker from end to end, on a sway of its own that draws to memory:
//! the real binary, a pointer the compositor takes for a mouse, and what
//! ends up on screen and on stdout. Needs sway and grim on the PATH; without
//! them the tests pass unrun, unless HUEPICK_HEADLESS is set, as it is in the
//! package build, where they then fail.
#![cfg(target_os = "linux")]

#[allow(dead_code)]
#[path = "../examples/vptr.rs"]
mod vptr;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

use huepick_core::{
    Pixmap,
    colour::parse_hex,
    load_ppm,
    render::{dim_frame, pixel},
    test_shot,
    theme::Theme,
};
use vptr::linux::{LEFT, Pointer, RIGHT};

const SIZE: (u32, u32) = (1920, 1080);
const PATIENCE: Duration = Duration::from_secs(20);

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// Tries `f` until it gives something, for as long as `PATIENCE`.
fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(start.elapsed() < PATIENCE, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

/// A compositor showing the test card, and nothing of the session the tests
/// were started from.
struct Desk {
    dir: PathBuf,
    sway: Child,
    socket: PathBuf,
    card: Pixmap,
}

impl Desk {
    fn open() -> Option<Desk> {
        if !(on_path("sway") && on_path("grim")) {
            assert!(std::env::var_os("HUEPICK_HEADLESS").is_none(), "HUEPICK_HEADLESS is set but sway or grim is missing");
            eprintln!("no sway or grim: not run");
            return None;
        }
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("huepick-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(dir.join("state/huepick")).unwrap();
        // the key card shows on a first run only; these are not first runs
        std::fs::write(dir.join("state/huepick/seen-keys"), "").unwrap();
        let card = test_shot(SIZE.0, SIZE.1);
        card.save_png(dir.join("card.png")).unwrap();
        std::fs::write(
            dir.join("sway.conf"),
            format!("xwayland disable\noutput HEADLESS-1 resolution {}x{} scale 1\noutput * bg {} fill\n", SIZE.0, SIZE.1, dir.join("card.png").display()),
        )
        .unwrap();
        let mut sway = Command::new("sway");
        let log = std::fs::File::create(dir.join("sway.log")).unwrap();
        sway.arg("-c").arg(dir.join("sway.conf")).stdout(Stdio::null()).stderr(log);
        Self::env(&mut sway, &dir);
        sway.env("WLR_BACKENDS", "headless").env("WLR_RENDERER", "pixman").env("WLR_LIBINPUT_NO_DEVICES", "1");
        let sway = sway.spawn().unwrap();
        let socket = dir.join("wayland-1");
        let mut desk = Desk { dir, sway, socket, card };
        // the wallpaper comes up a moment after the compositor
        let want = pixel(&desk.card, 10, 10);
        let start = Instant::now();
        while !(desk.socket.exists() && desk.shot().is_some_and(|s| close(pixel(&s, 10, 10), want))) {
            let stopped = desk.sway.try_wait().unwrap();
            if stopped.is_some() || start.elapsed() > PATIENCE {
                let log = std::fs::read_to_string(desk.dir.join("sway.log")).unwrap_or_default();
                panic!("sway did not come up ({stopped:?}):\n{log}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Some(desk)
    }

    /// The environment of everything on this desk: its own runtime, state and
    /// home, and no word of another display.
    fn env(c: &mut Command, dir: &Path) {
        c.env("XDG_RUNTIME_DIR", dir).env("XDG_STATE_HOME", dir.join("state")).env("XDG_CONFIG_HOME", dir.join("config")).env("HOME", dir);
        c.env("WAYLAND_DISPLAY", "wayland-1").env_remove("DISPLAY").env_remove("SWAYSOCK");
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut c = Command::new(program);
        Self::env(&mut c, &self.dir);
        c
    }

    /// What is on screen now.
    fn shot(&self) -> Option<Pixmap> {
        let out = self.command("grim").args(["-t", "ppm", "-"]).stderr(Stdio::null()).output().ok()?;
        load_ppm(&out.stdout)
    }

    fn pointer(&self) -> Pointer {
        Pointer::connect(Some(&self.socket), SIZE).unwrap()
    }

    fn huepick(&self, args: &[&str]) -> Child {
        self.command(env!("CARGO_BIN_EXE_huepick")).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
    }

    /// Moves to (x, y) until the picker's card shows beside it, and gives the
    /// screen as it then is.
    fn hover(&self, pointer: &mut Pointer, x: u32, y: u32) -> Pixmap {
        let surface = Theme::default().surface;
        until("the card beside the pointer", || {
            pointer.move_to(x, y);
            // inside the card's top padding, where nothing else is drawn
            self.shot().filter(|s| pixel(s, x + 223, y + 31) == surface)
        })
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = self.sway.kill();
        let _ = self.sway.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The picker's output once it has ended by itself.
fn finished(mut child: Child) -> Output {
    until("huepick to end", || child.try_wait().unwrap());
    child.wait_with_output().unwrap()
}

fn picked(out: &Output) -> [u8; 3] {
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{:?}: {}", out.status, String::from_utf8_lossy(&out.stderr));
    parse_hex(text.trim()).unwrap_or_else(|| panic!("not a colour: {text:?}"))
}

#[test]
fn a_click_picks_the_colour_under_the_pointer() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let child = desk.huepick(&[]);
    desk.hover(&mut pointer, 700, 400);
    pointer.button(LEFT, true);
    pointer.button(LEFT, false);
    let got = picked(&finished(child));
    let want = pixel(&desk.card, 700, 400);
    assert!(close(got, want), "{got:?} for {want:?}");
}

#[test]
fn a_drag_picks_the_average_of_the_area() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let child = desk.huepick(&[]);
    // from the middle of one flat band to as far into the next
    desk.hover(&mut pointer, 400, 600);
    pointer.button(LEFT, true);
    for step in 1..=10 {
        pointer.move_to(400 + step * 159 / 10, 600 + step * 10);
    }
    pointer.button(LEFT, false);
    let got = picked(&finished(child));
    let (a, b) = (pixel(&desk.card, 400, 600), pixel(&desk.card, 559, 700));
    assert_ne!(a, b);
    let want = [0, 1, 2].map(|k| ((a[k] as u32 + b[k] as u32) / 2) as u8);
    assert!(close(got, want), "{got:?} for {want:?}, between {a:?} and {b:?}");
}

#[test]
fn a_right_click_picks_nothing() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let child = desk.huepick(&[]);
    desk.hover(&mut pointer, 700, 400);
    pointer.button(RIGHT, true);
    pointer.button(RIGHT, false);
    let out = finished(child);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

#[test]
fn the_card_follows_the_pointer_and_leaves_nothing_behind() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let mut child = desk.huepick(&[]);
    let dimmed = dim_frame(&desk.card, &Theme::default());
    let before = desk.shot().unwrap();
    let first = desk.hover(&mut pointer, 500, 300);
    // around the sample the screen is dimmed, and the sample itself is not
    assert!(close(pixel(&first, 100, 900), pixel(&dimmed, 100, 900)));
    assert!(close(pixel(&first, 500, 300), pixel(&desk.card, 500, 300)));
    for step in 1..=20 {
        pointer.move_to(500 + step * 30, 300 + step * 15);
    }
    let second = desk.hover(&mut pointer, 1100, 600);
    // where the card, the brackets and the crosshair were, the dimmed screen is back
    for (x, y) in [(723, 331), (800, 500), (500, 100), (100, 300), (491, 291)] {
        assert!(!close(pixel(&first, x, y), pixel(&dimmed, x, y)), "nothing was drawn at {x},{y}");
        assert!(close(pixel(&second, x, y), pixel(&dimmed, x, y)), "left behind at {x},{y}: {:?}", pixel(&second, x, y));
    }
    // and nothing was on screen before the picker was pointed anywhere
    assert!(close(pixel(&before, 723, 331), pixel(&desk.card, 723, 331)));
    child.kill().unwrap();
    child.wait().unwrap();
}
