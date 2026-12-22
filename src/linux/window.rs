//! `huepick window`: the panel, on a layer of its own at an edge of the screen,
//! or in a window where the compositor has no layers. Run again, it closes.

use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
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
        relative_pointer::{RelativeMotionEvent, RelativePointerHandler, RelativePointerState},
        pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::ZwpRelativePointerV1;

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
/// From closing the window to the picture of the screen without it, in which
/// compositors fade it out.
const GONE: Duration = Duration::from_millis(350);

/// Between the panel and the edge of the screen, or the bar there.
const GAP: i32 = 8;

/// Where the panel opens.
#[derive(Clone, Copy, PartialEq)]
pub enum At {
    Bottom,
    Top,
    Center,
}

/// A layer being dragged. Compositors do not agree on where a pointer is on a
/// surface that moves under it, so what counts is how far it went.
struct Grab {
    from: (f64, f64),
    now: (f64, f64),
    /// All screens: left, top, right, bottom. The pointer ends there.
    desk: (f64, f64, f64, f64),
    /// `App::moved` as the drag began.
    place: (i32, i32),
    /// How far the panel can go on its screen.
    free: (i32, i32),
}

enum Shown {
    Layer(LayerSurface),
    Window(Window),
}

impl Shown {
    fn surface(&self) -> &wl_surface::WlSurface {
        match self {
            Shown::Layer(l) => l.wl_surface(),
            Shown::Window(w) => w.wl_surface(),
        }
    }
}

/// While a pick runs there is no window. One that was only made invisible would
/// stay in its place, but a compositor may blur what is behind it, and the pick
/// would be of that.
enum Away {
    Going(Instant),
    Picking(Child),
}

struct App {
    registry: RegistryState,
    compositor: CompositorState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    shell: Option<XdgShell>,
    layers: Option<LayerShell>,
    window: Option<Shown>,
    at: At,
    /// Where it was dragged: from the left, and from the edge it is at.
    moved: Option<(i32, i32)>,
    /// The screen it is on, where it comes back after a pick.
    output: Option<wl_output::WlOutput>,
    motions: RelativePointerState,
    /// Tells how far the pointer goes; listened to from the start, so a drag
    /// misses nothing. Without it the panel stays where it is.
    motion: Option<ZwpRelativePointerV1>,
    grab: Option<Grab>,
    /// `moved` is not on screen yet.
    shift: bool,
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
    companions: Vec<Child>,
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
    let layers = LayerShell::bind(&globals, &qh).ok();
    let shell = XdgShell::bind(&globals, &qh).ok();
    if layers.is_none() && shell.is_none() {
        return Err("compositor has no windows".into());
    }
    let shm = Shm::bind(&globals, &qh).map_err(|_| "no wl_shm")?;

    let size = (SIZE.0 as u32, SIZE.1 as u32);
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
        shell,
        layers,
        window: None,
        at: args.at,
        moved: None,
        output: None,
        motions: RelativePointerState::bind(&globals, &qh),
        motion: None,
        grab: None,
        shift: false,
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
        companions: Vec::new(),
        can_follow,
        looked: Instant::now(),
        forward: crate::forwarded("window"),
        exit: false,
    };
    app.look();
    app.open(&qh);
    while !app.exit {
        let wait = app.wait();
        super::events::wait(&mut queue, &mut app, Some(wait))?;
        app.turn(&qh);
    }
    Ok(())
}

impl App {
    fn open(&mut self, qh: &QueueHandle<Self>) {
        let surface = self.compositor.create_surface(qh);
        if let Some(layers) = &self.layers {
            let output = self.output.clone().filter(|o| self.outputs.outputs().any(|have| have == *o));
            if output.is_none() {
                self.moved = None;
            }
            let layer = layers.create_layer_surface(qh, surface, Layer::Top, Some("huepick-window"), output.as_ref());
            layer.set_size(SIZE.0 as u32, SIZE.1 as u32);
            layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
            // clear of a bar at that edge
            layer.set_exclusive_zone(if self.at == At::Center { -1 } else { 0 });
            self.put(&layer);
            layer.commit();
            self.window = Some(Shown::Layer(layer));
            return;
        }
        let Some(shell) = &self.shell else { return };
        let window = shell.create_window(surface, WindowDecorations::ClientOnly, qh);
        let size = (SIZE.0 as u32, SIZE.1 as u32);
        window.set_title("huepick");
        window.set_app_id(APP_ID);
        // one size only, which has tiling compositors float it
        window.set_min_size(Some(size));
        window.set_max_size(Some(size));
        window.commit();
        self.window = Some(Shown::Window(window));
    }

    /// Says where the layer goes. Left alone, it is in the middle of its edge.
    fn put(&self, layer: &LayerSurface) {
        let (left, off) = self.moved.unwrap_or((0, GAP));
        let side = if self.moved.is_some() { Anchor::LEFT } else { Anchor::empty() };
        match self.at {
            At::Bottom => {
                layer.set_anchor(Anchor::BOTTOM | side);
                layer.set_margin(0, 0, off, left);
            }
            At::Center if self.moved.is_none() => layer.set_anchor(Anchor::empty()),
            At::Top | At::Center => {
                layer.set_anchor(Anchor::TOP | side);
                layer.set_margin(off, 0, 0, left);
            }
        }
    }

    /// Takes hold of the layer at `on`, a point of its surface.
    fn grab(&mut self, on: (f64, f64)) {
        let screen = |o: &wl_output::WlOutput| self.outputs.info(o).and_then(|i| Some((i.logical_position?, i.logical_size?)));
        let (Some(_), Some((at, room))) = (&self.motion, self.output.as_ref().and_then(screen)) else { return };
        let free = ((room.0 - SIZE.0 as i32).max(0), (room.1 - SIZE.1 as i32).max(0));
        let place = self.moved.unwrap_or((free.0 / 2, if self.at == At::Center { free.1 / 2 } else { GAP }));
        let top = if self.at == At::Bottom { free.1 - place.1 } else { place.1 };
        let from = ((at.0 + place.0) as f64 + on.0, (at.1 + top) as f64 + on.1);
        let desk = self.outputs.outputs().filter_map(|o| screen(&o)).fold(
            (from.0, from.1, from.0, from.1),
            |d, (at, size)| (d.0.min(at.0 as f64), d.1.min(at.1 as f64), d.2.max((at.0 + size.0) as f64), d.3.max((at.1 + size.1) as f64)),
        );
        self.grab = Some(Grab { from, now: from, desk, place, free });
    }

    /// Puts the layer where it was dragged, once a frame.
    fn shift(&mut self, qh: &QueueHandle<Self>) {
        if !self.shift || self.frame_pending || !self.configured {
            return;
        }
        let Some(Shown::Layer(layer)) = &self.window else { return };
        self.put(layer);
        let surface = layer.wl_surface();
        surface.frame(qh, FrameCallbackData(surface.clone()));
        layer.commit();
        self.frame_pending = true;
        self.shift = false;
    }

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
            Some(Away::Going(since)) if since.elapsed() >= GONE => self.start_pick(qh),
            Some(Away::Picking(child)) => match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    // 1 is a pick that was cancelled
                    if !matches!(status.code(), Some(0 | 1)) {
                        let said = child.stderr.take().map(|mut e| std::io::read_to_string(&mut e).unwrap_or_default());
                        self.panel.tell(crate::last_line(&said.unwrap_or_default()));
                    }
                    self.back(qh);
                }
                Err(e) => {
                    self.panel.tell(&e.to_string());
                    self.back(qh);
                }
            },
            _ => {}
        }
        self.shift(qh);
        self.redraw |= self.panel.take_dirty();
        self.draw(qh);
    }

    /// Looks whether the companion runs, and for a pick made with a keybind.
    fn look(&mut self) {
        self.looked = Instant::now();
        let mut failed = false;
        self.companions.retain_mut(|c| match c.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                failed |= status.code() == Some(2);
                false
            }
            Err(_) => false,
        });
        if failed {
            self.panel.tell("the companion could not run here");
        }
        self.panel.set_companion(self.can_follow.then(|| super::running("companion")));
        if !self.panel.dragging()
            && let Some(recent) = self.recent.changed()
        {
            self.panel.adopt(recent);
        }
    }

    /// A companion outlives the window, and may not be left with a pipe to it.
    fn spawn(&self, what: &[&str], stderr: Stdio) -> std::io::Result<Child> {
        Command::new(std::env::current_exe()?)
            .args(what)
            .args(&self.forward)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
    }

    fn start_pick(&mut self, qh: &QueueHandle<Self>) {
        match self.spawn(&["pick", "--autocopy"], Stdio::piped()) {
            Ok(child) => self.away = Some(Away::Picking(child)),
            Err(e) => {
                self.panel.tell(&e.to_string());
                self.back(qh);
            }
        }
    }

    fn back(&mut self, qh: &QueueHandle<Self>) {
        self.away = None;
        self.look();
        self.open(qh);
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
                    self.window = None;
                    self.grab = None;
                    self.configured = false;
                    self.frame_pending = false;
                    self.held = None;
                    self.away = Some(Away::Going(Instant::now()));
                }
                Action::Pick => {}
                Action::Companion => {
                    match self.spawn(&["companion"], Stdio::null()) {
                        Ok(child) => self.companions.push(child),
                        Err(e) => self.panel.tell(&e.to_string()),
                    }
                    self.looked = Instant::now() - LOOK + Duration::from_millis(120);
                }
                Action::Save => self.panel.recent.save(),
                Action::Move => {
                    match (&self.window, &self.pointer, press) {
                        (Some(Shown::Window(window)), Some((seat, _)), Some(serial)) => window.move_(seat, serial),
                        _ => {}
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
        if !self.configured || self.frame_pending || !self.redraw {
            return;
        }
        let s = self.scale;
        let (w, h) = (self.size.0 as i32 * s, self.size.1 as i32 * s);
        let (left, top, k) = self.fit();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        canvas.fill(0);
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
        let Some(window) = &self.window else { return };
        let surface = window.surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        surface.frame(qh, FrameCallbackData(surface.clone()));
        if buffer.attach_to(surface).is_ok() {
            self.frame_pending = true;
            self.redraw = false;
            surface.commit();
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

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        // its screen is gone, or the compositor wants it so
        if matches!(&self.window, Some(Shown::Layer(l)) if l == layer) {
            self.exit = true;
        }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, to: LayerSurfaceConfigure, _: u32) {
        let or = |v: u32, own: f32| if v == 0 { own as u32 } else { v };
        let size = (or(to.new_size.0, SIZE.0), or(to.new_size.1, SIZE.1));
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
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, output: &wl_output::WlOutput) {
        if self.window.as_ref().is_some_and(|w| w.surface() == surface) {
            self.output = Some(output.clone());
        }
    }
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
            self.motion = pointer.as_ref().ok().and_then(|p| self.motions.get_relative_pointer(p.pointer(), qh).ok());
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
            self.grab = None;
            if let Some(m) = self.motion.take() {
                m.destroy();
            }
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
        for e in events.iter().filter(|e| self.window.as_ref().is_some_and(|w| &e.surface == w.surface())).cloned().collect::<Vec<_>>() {
            let (x, y) = self.on_panel(e.position);
            if self.grab.is_some() {
                match e.kind {
                    PointerEventKind::Motion { .. } => continue,
                    PointerEventKind::Release { button: BTN_LEFT, .. } | PointerEventKind::Leave { .. } => self.grab = None,
                    _ => {}
                }
            }
            match e.kind {
                PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                    let near = |(a, b): (f64, f64)| (a - e.position.0).abs() < 4.0 && (b - e.position.1).abs() < 4.0;
                    let twice = self.last_press.take_if(|(at, _)| at.elapsed() > TWICE).is_none() && self.last_press.is_some_and(|(_, p)| near(p));
                    self.last_press = if twice { None } else { Some((Instant::now(), e.position)) };
                    let then = self.panel.pressed(x, y, twice);
                    if matches!(self.window, Some(Shown::Layer(_))) && then.contains(&Action::Move) {
                        self.grab(e.position);
                    }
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

impl RelativePointerHandler for App {
    fn relative_pointer_motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &ZwpRelativePointerV1, _: &wl_pointer::WlPointer, by: RelativeMotionEvent) {
        let Some(g) = &mut self.grab else { return };
        g.now = ((g.now.0 + by.delta.0).clamp(g.desk.0, g.desk.2), (g.now.1 + by.delta.1).clamp(g.desk.1, g.desk.3));
        let (across, down) = ((g.now.0 - g.from.0).round() as i32, (g.now.1 - g.from.1).round() as i32);
        let off = g.place.1 + if self.at == At::Bottom { -down } else { down };
        self.moved = Some(((g.place.0 + across).clamp(0, g.free.0), off.clamp(0, g.free.1)));
        self.shift = true;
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
