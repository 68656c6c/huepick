//! The picker from end to end, on a sway of its own that draws to memory:
//! the real binary, a pointer the compositor takes for a mouse, and what
//! ends up on screen and on stdout. Needs sway, grim and dbus on the PATH; without
//! them the tests pass unrun, unless HUEPICK_HEADLESS is set, as it is in the
//! package build, where they then fail.
#![cfg(target_os = "linux")]

#[allow(dead_code)]
#[path = "../examples/vptr.rs"]
mod vptr;

use std::{
    io::Read,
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
    /// The screen's size as the pointer moves on it, and how many pixels
    /// each of its points is across.
    extent: (u32, u32),
    scale: u32,
}

impl Desk {
    fn open() -> Option<Desk> {
        Self::with("", 1, SIZE, 1)
    }

    /// With more said than the first output's size: `config` is more lines
    /// for sway, `outputs` how many screens there are, `extent` and `scale`
    /// what that makes of the desk.
    fn with(config: &str, outputs: u32, extent: (u32, u32), scale: u32) -> Option<Desk> {
        Self::set(config, outputs, extent, scale, &[])
    }

    /// And with more in sway's environment.
    fn set(config: &str, outputs: u32, extent: (u32, u32), scale: u32, vars: &[(&str, &str)]) -> Option<Desk> {
        if !["sway", "grim", "dbus-daemon", "dbus-send"].into_iter().all(on_path) {
            assert!(std::env::var_os("HUEPICK_HEADLESS").is_none(), "HUEPICK_HEADLESS is set but sway, grim or dbus is missing");
            eprintln!("no sway, grim or dbus: not run");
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
            format!(
                "xwayland disable\noutput HEADLESS-1 resolution {}x{} scale {scale}\n{config}\noutput * bg {} fill\n",
                SIZE.0,
                SIZE.1,
                dir.join("card.png").display()
            ),
        )
        .unwrap();
        let mut sway = Command::new("sway");
        let log = std::fs::File::create(dir.join("sway.log")).unwrap();
        sway.arg("-c").arg(dir.join("sway.conf")).stdout(Stdio::null()).stderr(log);
        Self::env(&mut sway, &dir);
        sway.env("WLR_BACKENDS", "headless").env("WLR_RENDERER", "pixman").env("WLR_LIBINPUT_NO_DEVICES", "1");
        sway.env("WLR_HEADLESS_OUTPUTS", outputs.to_string()).envs(vars.iter().copied());
        let sway = sway.spawn().unwrap();
        let socket = dir.join("wayland-1");
        // an empty place to look for programs: the picker is to need none
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let mut desk = Desk { dir, sway, socket, card, extent, scale };
        // the wallpaper comes up a moment after the compositor, on one
        // screen after another: until then a screen is one colour from
        // corner to corner, and after it nothing changes any more
        let mut last = None;
        let mut papered = |s: Option<Pixmap>| {
            let flat = s.as_ref().is_none_or(|s| pixel(s, 10, 10) == pixel(s, s.width() - 10, s.height() - 10));
            let same = s.as_ref().map(|s| s.data().to_vec()) == last;
            last = s.map(|s| s.data().to_vec());
            same && !flat
        };
        let start = Instant::now();
        while !(desk.socket.exists() && papered(desk.shot())) {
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
        Pointer::connect(Some(&self.socket), self.extent).unwrap()
    }

    /// Has sway do `command`, as swaymsg would be typed.
    fn sway(&self, command: &[&str]) {
        let ipc = std::fs::read_dir(&self.dir).unwrap().flatten().map(|e| e.path());
        let ipc = ipc.into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("sway-ipc."))).expect("sway's own socket");
        let out = self.command("swaymsg").arg("-s").arg(ipc).args(command).output().unwrap();
        assert!(out.status.success(), "swaymsg {command:?}: {}", String::from_utf8_lossy(&out.stdout));
    }

    fn huepick(&self, args: &[&str]) -> Child {
        let mut c = self.command(env!("CARGO_BIN_EXE_huepick"));
        c.env("PATH", self.dir.join("bin")).args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        c.spawn().unwrap()
    }

    /// Moves to (x, y) until the picker's card shows beside it, and gives the
    /// screen as it then is.
    fn hover(&self, picker: &mut Child, pointer: &mut Pointer, x: u32, y: u32) -> Pixmap {
        let surface = Theme::default().surface;
        until("the card beside the pointer", || {
            if let Some(status) = picker.try_wait().unwrap() {
                let mut said = String::new();
                picker.stderr.take().unwrap().read_to_string(&mut said).unwrap();
                panic!("huepick ended before it showed anything ({status}): {said}");
            }
            pointer.move_to(x, y);
            // inside the card's top padding, where nothing else is drawn
            self.shot().filter(|s| pixel(s, (x + 223) * self.scale, (y + 31) * self.scale) == surface)
        })
    }

    /// Picks at (x, y) and gives the colour with what was there on screen
    /// before the picker came up.
    fn pick(&self, x: u32, y: u32) -> ([u8; 3], [u8; 3]) {
        let before = self.shot().unwrap();
        let mut pointer = self.pointer();
        let mut child = self.huepick(&[]);
        self.hover(&mut child, &mut pointer, x, y);
        pointer.button(LEFT, true);
        pointer.button(LEFT, false);
        (picked(&finished(child)), pixel(&before, x * self.scale + self.scale / 2, y * self.scale + self.scale / 2))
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
    let mut child = desk.huepick(&[]);
    desk.hover(&mut child, &mut pointer, 700, 400);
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
    let mut child = desk.huepick(&[]);
    // from the middle of one flat band to as far into the next
    desk.hover(&mut child, &mut pointer, 400, 600);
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
    let mut child = desk.huepick(&[]);
    desk.hover(&mut child, &mut pointer, 700, 400);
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
    let first = desk.hover(&mut child, &mut pointer, 500, 300);
    // around the sample the screen is dimmed, and the sample itself is not
    assert!(close(pixel(&first, 100, 900), pixel(&dimmed, 100, 900)));
    assert!(close(pixel(&first, 500, 300), pixel(&desk.card, 500, 300)));
    for step in 1..=20 {
        pointer.move_to(500 + step * 30, 300 + step * 15);
    }
    let second = desk.hover(&mut child, &mut pointer, 1100, 600);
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

#[test]
fn a_turned_screen_is_seen_the_way_it_is_shown() {
    for turn in ["90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270"] {
        let upright = matches!(turn, "180" | "flipped" | "flipped-180");
        let extent = if upright { SIZE } else { (SIZE.1, SIZE.0) };
        let Some(desk) = Desk::with(&format!("output HEADLESS-1 transform {turn}"), 1, extent, 1) else { return };
        // off every axis the screen could be mirrored or turned about
        let (got, want) = desk.pick(210, 460);
        assert!(close(got, want), "turned {turn}: {got:?} for {want:?}");
    }
}

#[test]
fn a_screen_of_two_pixels_to_the_point_is_seen_pixel_for_pixel() {
    let Some(desk) = Desk::with("", 1, (SIZE.0 / 2, SIZE.1 / 2), 2) else { return };
    let (got, want) = desk.pick(350, 200);
    assert!(close(got, want), "{got:?} for {want:?}");
}

#[test]
fn each_of_two_screens_is_seen_as_itself() {
    // side by side; the second is narrower, so the wallpaper lies otherwise on it
    let second = format!("output HEADLESS-1 position 0 0\noutput HEADLESS-2 resolution 1280x{} scale 1 position {} 0", SIZE.1, SIZE.0);
    let Some(desk) = Desk::with(&second, 2, (SIZE.0 + 1280, SIZE.1), 1) else { return };
    let shot = desk.shot().unwrap();
    assert_eq!(shot.width(), SIZE.0 + 1280);
    assert_ne!(pixel(&shot, 300, 460), pixel(&shot, SIZE.0 + 300, 460));
    for x in [300, SIZE.0 + 300] {
        let (got, want) = desk.pick(x, 460);
        assert!(close(got, want), "at {x}: {got:?} for {want:?}");
    }
}

#[test]
fn a_picker_told_to_stop_leaves_no_mark_that_it_runs() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let mut child = desk.huepick(&[]);
    desk.hover(&mut child, &mut pointer, 700, 400);
    let mark = desk.dir.join("huepick-pick.pid");
    assert!(mark.exists());
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    let out = finished(child);
    assert!(!out.status.success());
    assert!(!mark.exists(), "{mark:?} is still there");
}

#[test]
fn a_screen_unplugged_meanwhile_leaves_the_other_to_pick_from() {
    let second = format!("output HEADLESS-1 position 0 0\noutput HEADLESS-2 resolution 1280x{} scale 1 position {} 0", SIZE.1, SIZE.0);
    let Some(mut desk) = Desk::with(&second, 2, (SIZE.0 + 1280, SIZE.1), 1) else { return };
    let mut pointer = desk.pointer();
    let mut child = desk.huepick(&[]);
    desk.hover(&mut child, &mut pointer, 700, 400);
    desk.sway(&["output", "HEADLESS-2", "unplug"]);
    until("one screen", || desk.shot().filter(|s| s.width() == SIZE.0));
    desk.extent = SIZE;
    let mut pointer = desk.pointer();
    desk.hover(&mut child, &mut pointer, 600, 500);
    pointer.button(LEFT, true);
    pointer.button(LEFT, false);
    let got = picked(&finished(child));
    let want = pixel(&desk.card, 600, 500);
    assert!(close(got, want), "{got:?} for {want:?}");
}

#[test]
fn a_screen_plugged_in_meanwhile_is_covered_too() {
    let Some(mut desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let mut child = desk.huepick(&[]);
    desk.hover(&mut child, &mut pointer, 700, 400);
    desk.sway(&["create_output"]);
    let wide = until("two screens", || desk.shot().filter(|s| s.width() > SIZE.0));
    desk.extent = (wide.width(), wide.height());
    let mut pointer = desk.pointer();
    // the card only comes up where the picker has a surface of its own
    desk.hover(&mut child, &mut pointer, SIZE.0 + 300, 300);
    pointer.button(LEFT, true);
    pointer.button(LEFT, false);
    picked(&finished(child));
}

/// huepick's window on a desk, found by its colours: the top left corner of
/// the panel, and what is where on it as core/src/panel has it.
struct Window {
    child: Child,
    at: (u32, u32),
}

const PICK: (u32, u32) = (640, 30);
const COMPANION: (u32, u32) = (500, 30);
const COPY_RGB: (u32, u32) = (782, 363);
const TRITAN: (u32, u32) = (600, 221);
const COPY_MAIN: (u32, u32) = (395, 371);
const SWATCH: (u32, u32) = (35, 372);

impl Window {
    fn open(desk: &Desk, colour: &str) -> Window {
        std::fs::write(desk.dir.join("state/huepick/colours"), format!("{colour}\n")).unwrap();
        let child = desk.huepick(&["window"]);
        let ours = parse_hex(colour).unwrap();
        // in the middle of the bottom edge, a little off it
        let at = ((SIZE.0 - 812) / 2, SIZE.1 - 470 - 8);
        let w = Window { child, at };
        until("the window", || w.swatch(desk).filter(|c| *c == ours));
        w
    }

    fn swatch(&self, desk: &Desk) -> Option<[u8; 3]> {
        desk.shot().map(|s| pixel(&s, self.at.0 + SWATCH.0, self.at.1 + SWATCH.1))
    }

    fn click(&self, pointer: &mut Pointer, (x, y): (u32, u32)) {
        pointer.move_to(self.at.0 + x, self.at.1 + y);
        std::thread::sleep(Duration::from_millis(100));
        pointer.button(LEFT, true);
        pointer.button(LEFT, false);
    }
}

/// What is on the desk's clipboard.
fn clipboard(desk: &Desk) -> Option<String> {
    let out = finished(desk.huepick(&["clip", "read"]));
    out.status.success().then(|| String::from_utf8(out.stdout).unwrap())
}

#[test]
fn the_window_copies_what_its_buttons_say_and_leaves_it_there() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let mut w = Window::open(&desk, "#E0845B");
    w.click(&mut pointer, COPY_RGB);
    until("the copy", || clipboard(&desk).filter(|c| c == "rgb(224, 132, 91)"));
    // a row puts its colour in the fields, and copies nothing by itself
    w.click(&mut pointer, TRITAN);
    until("the colour of the row", || w.swatch(&desk).filter(|c| *c == [0xf3, 0x73, 0x7a]));
    assert_eq!(clipboard(&desk).as_deref(), Some("rgb(224, 132, 91)"));
    w.click(&mut pointer, COPY_MAIN);
    until("the second copy", || clipboard(&desk).filter(|c| c == "#F3737A"));
    // run again it closes, and what was copied outlives it
    assert!(finished(desk.huepick(&["window"])).status.success());
    until("the end of the window", || w.child.try_wait().unwrap());
    assert_eq!(clipboard(&desk).as_deref(), Some("#F3737A"));
}

#[test]
fn a_pick_from_the_window_sees_behind_it_and_brings_it_back() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let mut w = Window::open(&desk, "#E0845B");
    // where the window's own swatch is, so a window in the picture would show
    let under = (w.at.0 + SWATCH.0, w.at.1 + SWATCH.1);
    let behind = pixel(&desk.card, under.0, under.1);
    w.click(&mut pointer, PICK);
    let pid = desk.dir.join("huepick-pick.pid");
    until("the pick", || pid.exists().then_some(()));
    until("the picker's card", || {
        pointer.move_to(under.0 - 1, under.1);
        pointer.move_to(under.0, under.1);
        let s = desk.shot()?;
        (!close(pixel(&s, 5, 5), pixel(&desk.card, 5, 5))).then_some(())
    });
    std::thread::sleep(Duration::from_millis(300));
    pointer.button(LEFT, true);
    pointer.button(LEFT, false);
    until("the window with the pick", || w.swatch(&desk).filter(|c| close(*c, behind)));
    until("the end of the pick", || (!pid.exists()).then_some(()));
    let kept = std::fs::read_to_string(desk.dir.join("state/huepick/colours")).unwrap();
    assert!(close(parse_hex(kept.lines().next().unwrap()).unwrap(), behind), "{kept}");
    assert!(close(parse_hex(clipboard(&desk).unwrap().trim()).unwrap(), behind));
    // and it takes presses again
    w.click(&mut pointer, TRITAN);
    w.click(&mut pointer, COPY_RGB);
    until("a copy after the pick", || clipboard(&desk).filter(|c| c.starts_with("rgb(")));
    w.child.kill().unwrap();
    w.child.wait().unwrap();
}

#[test]
fn the_window_is_dragged_and_comes_back_there_after_a_pick() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let mut w = Window::open(&desk, "#E0845B");
    let bare = (300, 30);
    let from = (w.at.0 + bare.0, w.at.1 + bare.1);
    pointer.move_to(from.0, from.1);
    std::thread::sleep(Duration::from_millis(100));
    pointer.button(LEFT, true);
    for i in 1..=30 {
        pointer.move_to(from.0 - 10 * i, from.1 - 8 * i);
        std::thread::sleep(Duration::from_millis(15));
    }
    // it has caught up once the pointer rests
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(60));
        pointer.move_to(from.0 - 300, from.1 - 240);
    }
    pointer.button(LEFT, false);
    w.at = (w.at.0 - 300, w.at.1 - 240);
    until("the window where it was dragged", || w.swatch(&desk).filter(|c| *c == [0xe0, 0x84, 0x5b]));
    // its edge too, to the pixel
    let s = desk.shot().unwrap();
    let (x, y) = (w.at.0, w.at.1 + 200);
    assert!(close(pixel(&s, x - 1, y), pixel(&desk.card, x - 1, y)) && !close(pixel(&s, x + 2, y), pixel(&desk.card, x + 2, y)));
    w.click(&mut pointer, PICK);
    let pid = desk.dir.join("huepick-pick.pid");
    until("the pick", || pid.exists().then_some(()));
    until("the picker's card", || {
        pointer.move_to(1199, 200);
        pointer.move_to(1200, 200);
        let s = desk.shot()?;
        (!close(pixel(&s, 5, 5), pixel(&desk.card, 5, 5))).then_some(())
    });
    std::thread::sleep(Duration::from_millis(300));
    pointer.button(RIGHT, true);
    pointer.button(RIGHT, false);
    until("the end of the pick", || (!pid.exists()).then_some(()));
    until("the window back in its place", || w.swatch(&desk).filter(|c| *c == [0xe0, 0x84, 0x5b]));
    w.child.kill().unwrap();
    w.child.wait().unwrap();
}

#[test]
fn the_window_starts_the_companion_and_stops_it() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let mut w = Window::open(&desk, "#E0845B");
    let pid = desk.dir.join("huepick-companion.pid");
    w.click(&mut pointer, COMPANION);
    until("the companion", || pid.exists().then_some(()));
    std::thread::sleep(Duration::from_millis(700));
    w.click(&mut pointer, COMPANION);
    until("the end of the companion", || (!pid.exists()).then_some(()));
    w.child.kill().unwrap();
    w.child.wait().unwrap();
}

#[test]
fn a_release_without_a_press_picks_nothing() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    // held down before the picker is up, as on the button that starts it
    pointer.move_to(700, 400);
    pointer.button(LEFT, true);
    let mut child = desk.huepick(&[]);
    std::thread::sleep(Duration::from_millis(1500));
    pointer.button(LEFT, false);
    std::thread::sleep(Duration::from_millis(500));
    assert!(child.try_wait().unwrap().is_none(), "it picked by itself");
    desk.hover(&mut child, &mut pointer, 700, 400);
    pointer.button(LEFT, true);
    pointer.button(LEFT, false);
    assert!(close(picked(&finished(child)), pixel(&desk.card, 700, 400)));
}

#[test]
fn the_companion_outlives_the_window_that_started_it() {
    let second = format!("output HEADLESS-1 position 0 0\noutput HEADLESS-2 resolution 1280x{} scale 1 position {} 0", SIZE.1, SIZE.0);
    let Some(desk) = Desk::with(&second, 2, (SIZE.0 + 1280, SIZE.1), 1) else { return };
    let mut pointer = desk.pointer();
    std::fs::write(desk.dir.join("state/huepick/colours"), "#E0845B\n").unwrap();
    pointer.move_to(900, 500);
    let mut w = desk.huepick(&["window"]);
    let at = until("the window on one of the screens", || {
        let s = desk.shot()?;
        [(SIZE.0 - 812) / 2, SIZE.0 + (1280 - 812) / 2]
            .into_iter()
            .map(|x| (x, SIZE.1 - 470 - 8))
            .find(|a| pixel(&s, a.0 + SWATCH.0, a.1 + SWATCH.1) == [0xe0, 0x84, 0x5b])
    });
    pointer.move_to(at.0 + COMPANION.0, at.1 + COMPANION.1);
    std::thread::sleep(Duration::from_millis(100));
    pointer.button(LEFT, true);
    pointer.button(LEFT, false);
    let pid = desk.dir.join("huepick-companion.pid");
    until("the companion", || pid.exists().then_some(()));
    std::thread::sleep(Duration::from_millis(700));
    w.kill().unwrap();
    w.wait().unwrap();
    // from screen to screen, where it has something to say each time
    for _ in 0..4 {
        for x in [500, 2500] {
            pointer.move_to(x, 300);
            pointer.move_to(x + 5, 305);
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let id: i32 = std::fs::read_to_string(&pid).expect("the companion ended with the window").parse().unwrap();
    assert_eq!(unsafe { libc::kill(id, 0) }, 0, "the companion ended with the window");
    assert!(finished(desk.huepick(&["companion"])).status.success());
    until("the end of the companion", || (!pid.exists()).then_some(()));
}

#[test]
fn a_pick_in_a_sandbox_is_copied_before_it_ends() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    std::fs::create_dir_all(desk.dir.join("app/a.sandbox")).unwrap();
    let start = |args: &[&str]| {
        let mut c = desk.command(env!("CARGO_BIN_EXE_huepick"));
        c.env("FLATPAK_ID", "a.sandbox").env("PATH", desk.dir.join("bin")).args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        c.spawn().unwrap()
    };
    // the end of a pick races with the look at its pid file, so more than once
    for x in (300..1500).step_by(150) {
        let mut child = start(&["pick", "--autocopy"]);
        desk.hover(&mut child, &mut pointer, x, 400);
        pointer.button(LEFT, true);
        pointer.button(LEFT, false);
        let hex = picked(&finished(child));
        assert_eq!(clipboard(&desk).and_then(|c| parse_hex(&c)), Some(hex), "at {x}");
    }
    // and one start stops another, whose process it cannot know
    let mut first = start(&["keys"]);
    let pid = desk.dir.join("app/a.sandbox/huepick-keys.pid");
    until("the key card", || pid.exists().then_some(()));
    assert!(finished(start(&["keys"])).status.success());
    until("the end of the key card", || first.try_wait().unwrap());
}

/// huepick's icon on a session bus with no bar on it: the tests press it and
/// its menu as a bar would.
struct Tray {
    bus: Child,
    child: Child,
    address: String,
    name: String,
}

impl Tray {
    fn start(desk: &Desk) -> Tray {
        let conf = desk.dir.join("bus.conf");
        let address = format!("unix:path={}", desk.dir.join("bus").display());
        std::fs::write(
            &conf,
            format!(
                "<busconfig><type>session</type><listen>{address}</listen><auth>EXTERNAL</auth><policy context=\"default\">\
                 <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>"
            ),
        )
        .unwrap();
        let bus = desk.command("dbus-daemon").arg("--nofork").arg(format!("--config-file={}", conf.display())).spawn().expect("dbus-daemon");
        until("the bus", || desk.dir.join("bus").exists().then_some(()));
        let child = Self::command(desk, &address, &["tray"]).spawn().unwrap();
        let name = format!("org.kde.StatusNotifierItem-{}-1", child.id());
        let tray = Tray { bus, child, address, name };
        until("the icon", || tray.send(desk, "/StatusNotifierItem", "org.freedesktop.DBus.Peer.Ping", &[]));
        tray
    }

    fn command(desk: &Desk, address: &str, args: &[&str]) -> Command {
        let mut c = desk.command(env!("CARGO_BIN_EXE_huepick"));
        c.env("PATH", desk.dir.join("bin")).env("DBUS_SESSION_BUS_ADDRESS", address).env_remove("APPIMAGE").args(args);
        c
    }

    /// What the icon answers.
    fn send(&self, desk: &Desk, path: &str, method: &str, args: &[&str]) -> Option<String> {
        let mut c = desk.command("dbus-send");
        c.arg(format!("--bus={}", self.address)).args(["--print-reply", "--reply-timeout=5000"]);
        let out = c.arg(format!("--dest={}", self.name)).args([path, method]).args(args).output().expect("dbus-send");
        out.status.success().then(|| String::from_utf8(out.stdout).unwrap())
    }

    /// The menu's entries: number, words, and whether each is checked.
    fn menu(&self, desk: &Desk) -> Vec<(i32, String, bool)> {
        let said = self.send(desk, "/MenuBar", "com.canonical.dbusmenu.GetLayout", &["int32:0", "int32:-1", "array:string:"]).expect("a menu");
        let mut all: Vec<(i32, String, bool)> = Vec::new();
        let mut lines = said.lines().map(str::trim);
        while let Some(l) = lines.next() {
            if l.ends_with("struct {") {
                all.push((lines.next().unwrap().strip_prefix("int32 ").unwrap().parse().unwrap(), String::new(), false));
            } else if l == "string \"label\"" {
                all.last_mut().unwrap().1 = lines.next().unwrap().split('"').nth(1).unwrap().into();
            } else if l == "string \"toggle-state\"" {
                all.last_mut().unwrap().2 = lines.next().unwrap().ends_with("int32 1");
            }
        }
        all.retain(|e| !e.1.is_empty());
        all
    }

    fn checked(&self, desk: &Desk, label: &str) -> bool {
        self.menu(desk).iter().find(|e| e.1 == label).expect("the entry").2
    }

    fn press(&self, desk: &Desk, label: &str) {
        let id = self.menu(desk).into_iter().find(|e| e.1 == label).expect("the entry").0;
        let id = format!("int32:{id}");
        // "quit" may end it before it answers
        self.send(desk, "/MenuBar", "com.canonical.dbusmenu.Event", &[&id, "string:clicked", "variant:int32:0", "uint32:0"]);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        for c in [&mut self.child, &mut self.bus] {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[test]
fn the_tray_opens_the_window_and_quits() {
    let Some(desk) = Desk::open() else { return };
    let mut tray = Tray::start(&desk);
    let labels: Vec<String> = tray.menu(&desk).into_iter().map(|e| e.1).collect();
    assert_eq!(labels, ["open huepick", "pick a colour", "companion", "start at login", "keys", "quit"]);
    let window = desk.dir.join("huepick-window.pid");
    let press = |t: &Tray| t.send(&desk, "/StatusNotifierItem", "org.kde.StatusNotifierItem.Activate", &["int32:0", "int32:0"]).expect("a press");
    press(&tray);
    // passed on twice, as Waybar does at times, it is one press
    press(&tray);
    until("the window", || window.exists().then_some(()));
    // it takes the word to close once it is up
    std::thread::sleep(Duration::from_millis(700));
    assert!(window.exists(), "the second press closed it");
    press(&tray);
    until("the end of the window", || (!window.exists()).then_some(()));
    // started once more it opens the window, and leaves one icon
    assert!(Tray::command(&desk, &tray.address, &["tray"]).status().unwrap().success());
    until("the window again", || window.exists().then_some(()));
    tray.press(&desk, "quit");
    let status = until("the end of the tray", || tray.child.try_wait().unwrap());
    assert!(status.success());
    assert!(window.exists(), "the window went with the tray");
    std::thread::sleep(Duration::from_millis(700));
    assert!(finished(desk.huepick(&["window"])).status.success());
}

#[test]
fn what_goes_wrong_behind_the_tray_is_said() {
    let Some(desk) = Desk::open() else { return };
    let tray = Tray::start(&desk);
    let log = desk.dir.join("notes");
    let mut listener = desk.command("dbus-monitor");
    listener.args(["--address", &tray.address, "member=Notify"]).stdout(std::fs::File::create(&log).unwrap());
    let mut listener = listener.spawn().expect("dbus-monitor");
    std::thread::sleep(Duration::from_millis(500));
    // there is no mouse on this desk, and no program that shows a message
    tray.press(&desk, "companion");
    let start = Instant::now();
    let said = loop {
        let said = std::fs::read_to_string(&log).unwrap();
        if said.contains("no pointer") || start.elapsed() > Duration::from_secs(8) {
            break said;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = listener.kill();
    let _ = listener.wait();
    assert!(said.contains("no pointer"), "{said}");
}

#[test]
fn the_companion_says_what_it_needs_where_the_pointer_is_drawn_in_software() {
    let Some(desk) = Desk::set("", 1, SIZE, 1, &[("WLR_NO_HARDWARE_CURSORS", "1")]) else { return };
    let mut pointer = desk.pointer();
    let mut child = desk.huepick(&["companion"]);
    let mut x = 300;
    until("the companion to give up", || {
        x += 5;
        pointer.move_to(x, 400);
        child.try_wait().unwrap()
    });
    let out = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(said.contains("hardware cursor"), "{said}");
}

#[test]
fn a_pick_from_the_tray_is_copied() {
    let Some(desk) = Desk::open() else { return };
    let mut pointer = desk.pointer();
    let tray = Tray::start(&desk);
    tray.press(&desk, "pick a colour");
    let pid = desk.dir.join("huepick-pick.pid");
    until("the pick", || pid.exists().then_some(()));
    until("the picker's card", || {
        pointer.move_to(699, 400);
        pointer.move_to(700, 400);
        desk.shot().filter(|s| pixel(s, 923, 431) == Theme::default().surface)
    });
    pointer.button(LEFT, true);
    pointer.button(LEFT, false);
    until("the end of the pick", || (!pid.exists()).then_some(()));
    let got = until("the copy", || clipboard(&desk).and_then(|c| parse_hex(&c)));
    assert!(close(got, pixel(&desk.card, 700, 400)), "{got:?}");
}

#[test]
fn the_tray_shows_what_is_on() {
    let Some(desk) = Desk::open() else { return };
    // the companion has none to follow without it
    let _pointer = desk.pointer();
    let tray = Tray::start(&desk);
    // started by something else, it is seen all the same
    let mut companion = desk.huepick(&["companion"]);
    until("the check at the companion", || tray.checked(&desk, "companion").then_some(()));
    tray.press(&desk, "companion");
    until("the end of the companion", || companion.try_wait().unwrap());
    until("no check at the companion", || (!tray.checked(&desk, "companion")).then_some(()));

    let entry = desk.dir.join("config/autostart/io.github._68656c6c.huepick.desktop");
    tray.press(&desk, "start at login");
    until("the check at the start", || tray.checked(&desk, "start at login").then_some(()));
    let said = std::fs::read_to_string(&entry).unwrap();
    assert!(said.contains(&format!("\nExec={} tray\n", env!("CARGO_BIN_EXE_huepick"))), "{said}");
    tray.press(&desk, "start at login");
    until("no check at the start", || (!tray.checked(&desk, "start at login")).then_some(()));
    assert!(!entry.exists());
}
