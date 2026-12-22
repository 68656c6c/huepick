//! `huepick window`: the panel as a window of its own. Run again, it closes.

use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers, RepeatInfo},
        pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
    },
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};

use huepick_core::{
    Pixmap,
    panel::{Action, Cursor, Key, Panel, SIZE, recent::{Recent, Watch}},
};

use super::clip;
use crate::Args;

const BTN_LEFT: u32 = 0x110;
/// As the desktop entry is called, so a bar finds the icon.
const APP_ID: &str = "io.github._68656c6c.huepick";
const TWICE: Duration = Duration::from_millis(400);
/// How often the companion is looked for, which others start and stop too.
const LOOK: Duration = Duration::from_millis(500);
/// The window is given this long to be gone from the screen before a pick
/// takes its picture, should the compositor not say that it is.
const GONE: Duration = Duration::from_millis(250);
/// Pictures the compositor has shown without the window when a pick starts.
const FRAMES: u8 = 3;

/// The window while a pick runs. It stays where it is and turns invisible:
/// one that is closed and opened again comes up where the compositor likes.
enum Away {
    Going { frames: u8, since: Instant },
    Picking(Child),
}

struct App {
    registry: RegistryState,
    compositor: CompositorState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    window: Window,
    pool: SlotPool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<(wl_seat::WlSeat, ThemedPointer)>,
    modifiers: Modifiers,
    /// The delay and the pace of a held key, and the key with its next turn.
    repeat: Option<(Duration, Duration)>,
    held: Option<(KeyEvent, Instant)>,
    last_press: Option<(Instant, (f64, f64))>,
    panel: Panel,
    recent: Watch,
    /// The window's logical size.
    size: (u32, u32),
    scale: i32,
    configured: bool,
    frame_pending: bool,
    redraw: bool,
    away: Option<Away>,
    companion: Option<Child>,
    /// The compositor has what the companion needs.
    can_follow: bool,
    looked: Instant,
    /// The options this was started with, for the picks it starts.
    forward: Vec<String>,
    exit: bool,
}

pub fn run(args: &Args) -> Result<(), String> {
    if super::stop("window") {
        return Ok(());
    }
    let claim = super::Claim::take("window");
    let res = show(args);
    drop(claim);
    if let Err(e) = &res {
        super::notify(e);
    }
    res
}

fn show(args: &Args) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "no wl_compositor")?;
    let shell = XdgShell::bind(&globals, &qh).map_err(|_| "compositor has no windows")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "no wl_shm")?;

    let window = shell.create_window(compositor.create_surface(&qh), WindowDecorations::ClientOnly, &qh);
    let size = (SIZE.0 as u32, SIZE.1 as u32);
    window.set_title("huepick");
    window.set_app_id(APP_ID);
    // one size only, which has tiling compositors float it
    window.set_min_size(Some(size));
    window.set_max_size(Some(size));
    window.commit();

    let can_follow = globals.contents().with_list(|l| {
        ["zwlr_layer_shell_v1", "zwlr_screencopy_manager_v1", "ext_image_copy_capture_manager_v1"]
            .iter()
            .all(|name| l.iter().any(|g| g.interface == *name))
    });
    let (theme, fonts) = crate::theme_and_fonts(args);
    let mut recent = Watch::default();
    let kept: Recent = recent.changed().unwrap_or_default();
    let mut app = App {
        registry: RegistryState::new(&globals),
        compositor,
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        pool: SlotPool::new((size.0 * size.1 * 8) as usize, &shm).map_err(|e| e.to_string())?,
        shm,
        window,
        keyboard: None,
        pointer: None,
        modifiers: Modifiers::default(),
        repeat: None,
        held: None,
        last_press: None,
        panel: Panel::new(theme, fonts, args.options(), kept),
        recent,
        size,
        scale: 1,
        configured: false,
        frame_pending: false,
        redraw: true,
        away: None,
        companion: None,
        can_follow,
        looked: Instant::now(),
        forward: crate::forwarded("window"),
        exit: false,
    };
    app.look();
    while !app.exit {
        let wait = app.wait();
        super::events::wait(&mut queue, &mut app, Some(wait))?;
        app.turn(&qh);
    }
    Ok(())
}

impl App {
    /// How long there is nothing to do unless the compositor speaks.
    fn wait(&self) -> Duration {
        let now = Instant::now();
        let mut wait = LOOK.saturating_sub(self.looked.elapsed());
        if let Some((_, at)) = &self.held {
            wait = wait.min(at.saturating_duration_since(now));
        }
        if let Some(w) = self.panel.wake() {
            wait = wait.min(w);
        }
        if self.away.is_some() {
            wait = wait.min(Duration::from_millis(20));
        }
        wait
    }

    /// Everything that is due, then the picture if it changed.
    fn turn(&mut self, qh: &QueueHandle<Self>) {
        self.panel.tick();
        if self.looked.elapsed() >= LOOK {
            self.look();
        }
        if let Some((event, at)) = self.held.clone() {
            if at <= Instant::now() {
                let pace = self.repeat.map_or(TWICE, |r| r.1);
                self.held = Some((event.clone(), Instant::now() + pace));
                self.type_key(&event);
            }
        }
        match &mut self.away {
            Some(Away::Going { frames, since }) if *frames >= FRAMES || since.elapsed() >= GONE => self.start_pick(),
            Some(Away::Picking(child)) => match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    // 1 is a pick that was cancelled
                    if !matches!(status.code(), Some(0 | 1)) {
                        let said = child.stderr.take().map(|mut e| std::io::read_to_string(&mut e).unwrap_or_default());
                        self.panel.tell(crate::last_line(&said.unwrap_or_default()));
                    }
                    self.back();
                }
                Err(e) => {
                    self.panel.tell(&e.to_string());
                    self.back();
                }
            },
            _ => {}
        }
        self.redraw |= self.panel.take_dirty();
        self.draw(qh);
    }

    /// Looks whether the companion runs, and for a pick made with a keybind.
    fn look(&mut self) {
        self.looked = Instant::now();
        if let Some(Ok(Some(status))) = self.companion.as_mut().map(|c| c.try_wait()) {
            let said = self.companion.take().and_then(|mut c| c.stderr.take()).map(|mut e| std::io::read_to_string(&mut e).unwrap_or_default());
            if status.code().is_some_and(|c| c == 2) {
                self.panel.tell(crate::last_line(&said.unwrap_or_default()));
            }
        }
        self.panel.set_companion(self.can_follow.then(|| super::running("companion").is_some()));
        if let Some(recent) = self.recent.changed() {
            self.panel.adopt(recent);
        }
    }

    fn spawn(&self, what: &[&str]) -> std::io::Result<Child> {
        Command::new(std::env::current_exe()?)
            .args(what)
            .args(&self.forward)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
    }

    fn start_pick(&mut self) {
        match self.spawn(&["pick", "--autocopy"]) {
            Ok(child) => self.away = Some(Away::Picking(child)),
            Err(e) => {
                self.panel.tell(&e.to_string());
                self.back();
            }
        }
    }

    fn back(&mut self) {
        self.away = None;
        self.look();
        self.window.wl_surface().set_input_region(None);
        self.redraw = true;
    }

    fn follow(&mut self, actions: Vec<Action>, press: Option<u32>) {
        for action in actions {
            match action {
                Action::Copy(text) => {
                    if let Err(e) = super::copy(&text) {
                        self.panel.tell(&e);
                    }
                }
                Action::Paste => {
                    if let Some(text) = clip::read() {
                        let then = self.panel.paste(&text);
                        self.follow(then, None);
                    }
                }
                Action::Pick if self.away.is_none() => {
                    if let Ok(nothing) = Region::new(&self.compositor) {
                        self.window.wl_surface().set_input_region(Some(nothing.wl_region()));
                    }
                    self.held = None;
                    self.away = Some(Away::Going { frames: 0, since: Instant::now() });
                    self.redraw = true;
                }
                Action::Pick => {}
                Action::Companion => {
                    // the one started before is on its way out, if it is there at all
                    match self.spawn(&["companion"]) {
                        Ok(child) => self.companion = Some(child),
                        Err(e) => self.panel.tell(&e.to_string()),
                    }
                    self.looked = Instant::now() - LOOK + Duration::from_millis(120);
                }
                Action::Save => self.panel.recent.save(),
                Action::Move => {
                    if let (Some((seat, _)), Some(serial)) = (&self.pointer, press) {
                        self.window.move_(seat, serial);
                    }
                }
                Action::Close => self.exit = true,
            }
        }
    }

    /// Where the panel is in the window, and its size in logical pixels to
    /// one of its own: a compositor may insist on another size than asked for.
    fn fit(&self) -> (f32, f32, f32) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let k = (w / SIZE.0).min(h / SIZE.1).min(1.0);
        (((w - SIZE.0 * k) / 2.0).floor(), ((h - SIZE.1 * k) / 2.0).floor(), k)
    }

    fn on_panel(&self, (x, y): (f64, f64)) -> (f32, f32) {
        let (left, top, k) = self.fit();
        ((x as f32 - left) / k, (y as f32 - top) / k)
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let going = matches!(self.away, Some(Away::Going { .. }));
        if !self.configured || self.frame_pending || !(self.redraw || going) {
            return;
        }
        let s = self.scale;
        let (w, h) = (self.size.0 as i32 * s, self.size.1 as i32 * s);
        let (left, top, k) = self.fit();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas.fill(0);
        if self.away.is_none() {
            let u = k * s as f32;
            let Some(mut pm) = Pixmap::new((SIZE.0 * u).round().max(1.0) as u32, (SIZE.1 * u).round().max(1.0) as u32) else { return };
            self.panel.draw(&mut pm, u);
            let ground = self.panel.ground();
            if (left, top) != (0.0, 0.0) {
                canvas.as_chunks_mut::<4>().0.fill([ground[2], ground[1], ground[0], 255]);
            }
            let (left, top) = (left as usize * s as usize, top as usize * s as usize);
            let across = (pm.width() as usize).min(w as usize - left) * 4;
            for (row, from) in canvas.chunks_exact_mut(w as usize * 4).skip(top).zip(pm.data().chunks_exact(pm.width() as usize * 4)) {
                for (d, p) in row[left * 4..left * 4 + across].as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                    // the corners are clear, or show the ground beside the panel
                    let back = [d[0], d[1], d[2], d[3]].map(|b| b as u32 * (255 - p[3] as u32) / 255);
                    *d = [p[2] as u32 + back[0], p[1] as u32 + back[1], p[0] as u32 + back[2], p[3] as u32 + back[3]].map(|v| v.min(255) as u8);
                }
            }
        }
        let surface = self.window.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        surface.frame(qh, FrameCallbackData(surface.clone()));
        if buffer.attach_to(surface).is_ok() {
            self.frame_pending = true;
            self.redraw = false;
            self.window.commit();
        }
    }

    fn type_key(&mut self, event: &KeyEvent) {
        let ctrl = self.modifiers.ctrl;
        let key = match event.keysym {
            Keysym::Left | Keysym::KP_Left => Key::Left,
            Keysym::Right | Keysym::KP_Right => Key::Right,
            Keysym::Up | Keysym::KP_Up => Key::Up,
            Keysym::Down | Keysym::KP_Down => Key::Down,
            Keysym::Home | Keysym::KP_Home => Key::Home,
            Keysym::End | Keysym::KP_End => Key::End,
            Keysym::BackSpace => Key::Backspace,
            Keysym::Delete | Keysym::KP_Delete => Key::Delete,
            Keysym::Return | Keysym::KP_Enter => Key::Enter,
            Keysym::Escape => Key::Escape,
            Keysym::Tab | Keysym::ISO_Left_Tab => Key::Tab,
            Keysym::a | Keysym::A if ctrl => Key::SelectAll,
            Keysym::c | Keysym::C if ctrl => Key::Copy,
            Keysym::x | Keysym::X if ctrl => Key::Cut,
            Keysym::v | Keysym::V if ctrl => Key::Paste,
            _ => {
                if let (Some(text), false) = (&event.utf8, ctrl || self.modifiers.alt || self.modifiers.logo) {
                    let then = self.panel.typed(text);
                    self.follow(then, None);
                }
                return;
            }
        };
        let then = self.panel.key(key, self.modifiers.shift);
        self.follow(then, None);
    }

    fn point(&self, conn: &Connection) {
        if let Some((_, pointer)) = &self.pointer {
            let _ = pointer.set_cursor(
                conn,
                match self.panel.cursor() {
                    Cursor::Arrow => CursorIcon::Default,
                    Cursor::Hand => CursorIcon::Pointer,
                    Cursor::Text => CursorIcon::Text,
                    Cursor::Cross => CursorIcon::Crosshair,
                },
            );
        }
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, to: WindowConfigure, _: u32) {
        let size = (to.new_size.0.map_or(SIZE.0 as u32, |v| v.get()), to.new_size.1.map_or(SIZE.1 as u32, |v| v.get()));
        self.redraw |= size != self.size || !self.configured;
        self.size = size;
        self.configured = true;
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, factor: i32) {
        self.redraw |= factor.max(1) != self.scale;
        self.scale = factor.max(1);
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
        if let Some(Away::Going { frames, .. }) = &mut self.away {
            *frames += 1;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard(qh, &seat, None).ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            let pointer = self.seats.get_pointer_with_theme::<_, ()>(qh, &seat, self.shm.wl_shm(), surface, ThemeSpec::System);
            self.pointer = pointer.ok().map(|p| (seat, p));
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        // a keyboard or mouse that is plugged in again is a new one
        if cap == Capability::Keyboard {
            self.held = None;
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if cap == Capability::Pointer {
            self.pointer = None;
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.held = None;
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        if self.away.is_some() {
            return;
        }
        // a held Enter or Escape says nothing new
        let again = !matches!(event.keysym, Keysym::Return | Keysym::KP_Enter | Keysym::Escape | Keysym::space);
        self.held = self.repeat.filter(|_| again).map(|(delay, _)| (event.clone(), Instant::now() + delay));
        self.type_key(&event);
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        self.type_key(&event);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        self.held.take_if(|(h, _)| h.raw_code == event.raw_code);
    }
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, modifiers: Modifiers, _: RawModifiers, _: u32) {
        self.modifiers = modifiers;
    }
    fn update_repeat_info(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, info: RepeatInfo) {
        self.repeat = match info {
            RepeatInfo::Repeat { rate, delay } => Some((Duration::from_millis(delay as u64), Duration::from_secs(1) / rate.get())),
            RepeatInfo::Disable => None,
        };
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events.iter().filter(|e| &e.surface == self.window.wl_surface()).cloned().collect::<Vec<_>>() {
            let (x, y) = self.on_panel(e.position);
            match e.kind {
                PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                    let near = |(a, b): (f64, f64)| (a - e.position.0).abs() < 4.0 && (b - e.position.1).abs() < 4.0;
                    let twice = self.last_press.take_if(|(at, _)| at.elapsed() > TWICE).is_none() && self.last_press.is_some_and(|(_, p)| near(p));
                    self.last_press = if twice { None } else { Some((Instant::now(), e.position)) };
                    let then = self.panel.pressed(x, y, twice);
                    self.follow(then, Some(serial));
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } => {
                    let then = self.panel.released(x, y);
                    self.follow(then, None);
                }
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => self.panel.moved(x, y),
                PointerEventKind::Leave { .. } => {
                    self.panel.left();
                    continue;
                }
                _ => continue,
            }
            self.point(conn);
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(App);
