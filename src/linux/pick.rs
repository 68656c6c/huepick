use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        client::{
            Connection, Dispatch, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
        },
        protocols::wp::viewporter::client::{
            wp_viewport::{self, WpViewport},
            wp_viewporter::WpViewporter,
        },
    },
    registry::{ProvidesRegistryState, RegistryState, SimpleGlobal},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
};

use huepick_core::{
    Pixmap, PixmapMut, SCROLL_NOTCH,
    colour::{CopyFormat, Vision},
    render::{self, Frame, Options, Region, Selection},
    resize,
    theme::{Fonts, Theme},
};

use super::find_font;
use crate::Args;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// What a frame was drawn over, the view and whether it was dimmed around a
/// sample, and the regions it drew there.
type Drawn = ((Vision, bool), Vec<Region>);

/// A buffer the compositor shows, drawn on directly.
struct Back {
    buffer: Buffer,
    /// What it holds, which is the frame before last when two take turns.
    held: Option<Drawn>,
}

struct Surf {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    viewport: WpViewport,
    pool: SlotPool,
    shot: Pixmap,
    view: Pixmap,
    dimmed: Pixmap,
    view_mode: Vision,
    backs: Vec<Back>,
    /// The frame on screen.
    shown: Option<Drawn>,
    /// Frames are drawn here first where the compositor takes no buffer in
    /// the renderer's own byte order.
    out: Option<Pixmap>,
    logical: (u32, u32),
    configured: bool,
    frame_pending: bool,
    dirty: bool,
    sel: Option<Selection>,
}

impl Surf {
    fn u(&self) -> f32 {
        if self.logical.0 == 0 { 1.0 } else { self.shot.width() as f32 / self.logical.0 as f32 }
    }
}

struct App {
    registry: RegistryState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    seats: SeatState,
    outputs: OutputState,
    /// Outputs that came up while picking, yet to be covered.
    fresh: Vec<wl_output::WlOutput>,
    shm: Shm,
    viewporter: SimpleGlobal<WpViewporter, 1>,
    surfs: Vec<Surf>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    theme: Theme,
    fonts: Fonts,
    opt: Options,
    /// The compositor takes buffers in the byte order the renderer draws in,
    /// so a frame is drawn on the buffer itself and only where it changed.
    direct: bool,
    hover_size: u32,
    scroll_acc: f64,
    /// The left press closed the key card or a right press dropped the drag;
    /// the left release then picks nothing.
    skip_release: bool,
    /// A right press with no drag: leave on its release, so the release does
    /// not reach the window underneath.
    cancel_on_release: bool,
    exit: bool,
    picked: Option<[u8; 3]>,
}

pub fn run(args: &Args) -> Result<Option<([u8; 3], CopyFormat)>, String> {
    if super::running("pick") {
        return Ok(None);
    }
    let _claim = super::Claim::take("pick");
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "no wl_compositor")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| super::missing("layer shell"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "no wl_shm")?;
    let viewporter = SimpleGlobal::<WpViewporter, 1>::bind(&globals, &qh).map_err(|_| "no wp_viewporter")?;

    let theme = Theme::load(args.theme.clone(), args.font.clone());
    let fonts = Fonts::load(theme.font_family.as_deref(), find_font);
    let mut app = App {
        registry: RegistryState::new(&globals),
        compositor,
        layer_shell,
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        fresh: Vec::new(),
        shm,
        viewporter,
        surfs: Vec::new(),
        pointer: None,
        keyboard: None,
        theme,
        fonts,
        opt: Options { keys: huepick_core::first_time("seen-keys"), ..args.options() },
        direct: false,
        hover_size: 1,
        scroll_acc: 0.0,
        skip_release: false,
        cancel_on_release: false,
        exit: false,
        picked: None,
    };
    // what the outputs say of themselves arrives over a couple of roundtrips
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    app.direct = app.shm.formats().contains(&wl_shm::Format::Xbgr8888);

    // capture every output before anything of ours is on screen
    let outputs: Vec<_> = app.outputs.outputs().collect();
    if outputs.is_empty() {
        return Err("no outputs".into());
    }
    app.fresh.clear();
    app.cover(&conn, &qh, outputs)?;

    while !app.exit {
        super::events::wait(&mut queue, &mut app, None)?;
        if !app.fresh.is_empty() {
            // a screen plugged in meanwhile; the pick goes on without it
            // where it cannot be seen
            let fresh = std::mem::take(&mut app.fresh);
            if let Err(e) = app.cover(&conn, &qh, fresh) {
                eprintln!("huepick: {e}");
            }
        }
    }
    Ok(app.picked.map(|c| (c, app.opt.copy)))
}

impl App {
    /// Takes a picture of each of `outputs` and lays a surface over it.
    fn cover(&mut self, conn: &Connection, qh: &QueueHandle<Self>, outputs: Vec<wl_output::WlOutput>) -> Result<(), String> {
        let outputs: Vec<_> = outputs
            .into_iter()
            .map(|o| {
                let transform = self.outputs.info(&o).map_or(wl_output::Transform::Normal, |i| i.transform);
                (o, transform)
            })
            .collect();
        let shots = super::shot::capture(conn, &self.shm, &outputs)?;
        for ((o, _), shot) in outputs.into_iter().zip(shots) {
            let surface = self.compositor.create_surface(qh);
            let viewport = self.viewporter.get().map_err(|_| "no wp_viewporter")?.get_viewport(&surface, qh, ());
            let layer = self.layer_shell.create_layer_surface(qh, surface, Layer::Overlay, Some("huepick"), Some(&o));
            layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
            layer.commit();
            let (w, h) = (shot.width(), shot.height());
            // room for the two buffers that take turns
            let pool = SlotPool::new((w * h * 4) as usize * 2, &self.shm).map_err(|e| e.to_string())?;
            let view = render::filter_frame(&shot, self.opt.vision, self.opt.severity);
            let dimmed = render::dim_frame(&view, &self.theme);
            self.surfs.push(Surf {
                output: o,
                layer,
                viewport,
                pool,
                view,
                dimmed,
                view_mode: self.opt.vision,
                backs: Vec::new(),
                shown: None,
                out: None,
                shot,
                logical: (0, 0),
                configured: false,
                frame_pending: false,
                dirty: true,
                sel: None,
            });
        }
        Ok(())
    }

    /// Gives up the surfaces that `gone` says are no longer shown. With none
    /// left there is nothing to pick from.
    fn uncover(&mut self, gone: impl Fn(&Surf) -> bool) {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.surfs).into_iter().partition(gone);
        self.surfs = kept;
        for s in gone {
            s.viewport.destroy();
        }
        if self.surfs.is_empty() {
            self.exit = true;
        }
    }

    fn surf_index(&self, s: &wl_surface::WlSurface) -> Option<usize> {
        self.surfs.iter().position(|x| x.layer.wl_surface() == s)
    }

    fn redraw_all(&mut self, qh: &QueueHandle<Self>) {
        for i in 0..self.surfs.len() {
            self.surfs[i].dirty = true;
            self.draw(i, qh);
        }
    }

    fn draw(&mut self, i: usize, qh: &QueueHandle<Self>) {
        let s = &mut self.surfs[i];
        if !s.configured || s.frame_pending || !s.dirty {
            return;
        }
        s.dirty = false;
        if s.view_mode != self.opt.vision {
            s.view = render::filter_frame(&s.shot, self.opt.vision, self.opt.severity);
            s.dimmed = render::dim_frame(&s.view, &self.theme);
            s.view_mode = self.opt.vision;
        }
        let u = s.u();
        let fr = Frame { base: &s.view, dimmed: &s.dimmed, truth: &s.shot, sel: s.sel, u };
        let (w, h) = (s.shot.width() as i32, s.shot.height() as i32);
        let surface = s.layer.wl_surface();

        let attached = if self.direct {
            // a buffer the compositor has let go of, or one more
            let free = s.backs.iter().position(|b| b.buffer.canvas(&mut s.pool).is_some());
            let b = match free {
                Some(b) => b,
                None => {
                    let Ok((buffer, _)) = s.pool.create_buffer(w, h, w * 4, wl_shm::Format::Xbgr8888) else { return };
                    s.backs.push(Back { buffer, held: None });
                    s.backs.len() - 1
                }
            };
            let back = &mut s.backs[b];
            let Some(mut pm) = back.buffer.canvas(&mut s.pool).and_then(|c| PixmapMut::from_bytes(c, w as u32, h as u32)) else {
                return;
            };
            let over = (self.opt.vision, s.sel.is_some());
            let drawn = match back.held.take() {
                Some((was, prev)) if was == over => render::render_over_on(&mut pm, &prev, &fr, &self.theme, &self.fonts, &self.opt),
                _ => render::render_on(&mut pm, &fr, &self.theme, &self.fonts, &self.opt),
            };
            // what changed on screen is what the frame there drew and what this one did
            match &s.shown {
                Some((was, prev)) if *was == over => {
                    for r in prev.iter().chain(&drawn) {
                        if let Some((x0, y0, x1, y1)) = render::clip(*r, w, h) {
                            surface.damage_buffer(x0, y0, x1 - x0, y1 - y0);
                        }
                    }
                }
                _ => surface.damage_buffer(0, 0, w, h),
            }
            back.held = Some((over, drawn.clone()));
            s.shown = Some((over, drawn));
            back.buffer.attach_to(surface).is_ok()
        } else {
            let out = s.out.get_or_insert_with(|| Pixmap::new(w as u32, h as u32).unwrap());
            render::render(out, &fr, &self.theme, &self.fonts, &self.opt);
            let Ok((buffer, canvas)) = s.pool.create_buffer(w, h, w * 4, wl_shm::Format::Xrgb8888) else {
                return;
            };
            render::to_bgrx(out.data(), canvas);
            surface.damage_buffer(0, 0, w, h);
            buffer.attach_to(surface).is_ok()
        };
        if attached {
            s.viewport.set_source(0.0, 0.0, w as f64, h as f64);
            surface.frame(qh, FrameCallbackData(surface.clone()));
            s.frame_pending = true;
            s.layer.commit();
        }
    }

    fn finish(&mut self, i: usize) {
        let s = &self.surfs[i];
        if let Some(sel) = s.sel {
            self.picked = Some(render::sample(&s.shot, &sel).colour);
        }
        self.exit = true;
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(i) = self.surf_index(surface) {
            self.surfs[i].frame_pending = false;
            self.draw(i, qh);
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        // covered once this event is dealt with: its picture is asked for
        // on a queue of its own
        self.fresh.push(output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.fresh.retain(|o| *o != output);
        self.uncover(|s| s.output == output);
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.uncover(|s| &s.layer == layer);
    }

    fn configure(&mut self, _: &Connection, qh: &QueueHandle<Self>, layer: &LayerSurface, cfg: LayerSurfaceConfigure, _: u32) {
        let Some(i) = self.surfs.iter().position(|s| &s.layer == layer) else { return };
        let s = &mut self.surfs[i];
        let (w, h) = cfg.new_size;
        s.logical = if w == 0 || h == 0 { (s.shot.width(), s.shot.height()) } else { (w, h) };
        s.viewport.set_destination(s.logical.0 as i32, s.logical.1 as i32);
        s.configured = true;
        s.dirty = true;
        self.draw(i, qh);
    }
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
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}

    fn press_key(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        match ev.keysym {
            Keysym::Escape if self.opt.keys => {
                self.opt.keys = false;
                self.redraw_all(qh);
            }
            Keysym::Escape | Keysym::q => self.exit = true,
            Keysym::question => {
                self.opt.keys = !self.opt.keys;
                self.redraw_all(qh);
            }
            Keysym::Alt_L | Keysym::Alt_R => {
                self.opt.vision = self.opt.vision.next();
                self.redraw_all(qh);
            }
            Keysym::Tab => {
                self.opt.copy = self.opt.copy.next();
                self.opt.copy.save();
                self.redraw_all(qh);
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                if let Some(i) = self.surfs.iter().position(|s| s.sel.is_some()) {
                    self.finish(i);
                }
            }
            _ => {}
        }
    }

    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: RawModifiers, _: u32) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, pointer: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let Some(i) = self.surf_index(&ev.surface) else { continue };
            let u = self.surfs[i].u();
            let pos = ((ev.position.0 as f32 * u).floor(), (ev.position.1 as f32 * u).floor());
            match ev.kind {
                PointerEventKind::Enter { serial } => {
                    // our own reticle marks the pixel; the arrow would hide it
                    pointer.set_cursor(serial, None, 0, 0);
                    for s in &mut self.surfs {
                        if s.sel.take().is_some() {
                            s.dirty = true;
                        }
                    }
                    self.surfs[i].sel = Some(Selection { cursor: pos, anchor: None, hover_size: self.hover_size });
                }
                PointerEventKind::Leave { .. } => {
                    self.surfs[i].sel = None;
                }
                PointerEventKind::Motion { .. } => {
                    let hover = self.opt.keys && render::overlay_keys_layout(self.surfs[i].shot.width(), u).on_close(pos.0, pos.1);
                    if hover != self.opt.keys_hover {
                        self.opt.keys_hover = hover;
                        self.redraw_all(qh);
                    }
                    let hs = self.hover_size;
                    let sel = self.surfs[i].sel.get_or_insert(Selection { cursor: pos, anchor: None, hover_size: hs });
                    sel.cursor = pos;
                }
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    if self.opt.keys && render::overlay_keys_layout(self.surfs[i].shot.width(), u).on_close(pos.0, pos.1) {
                        self.opt.keys = false;
                        self.opt.keys_hover = false;
                        self.skip_release = true;
                        self.redraw_all(qh);
                        continue;
                    }
                    if let Some(sel) = &mut self.surfs[i].sel {
                        sel.anchor = Some(pos);
                    }
                }
                PointerEventKind::Release { button, .. } if button == BTN_LEFT => {
                    if std::mem::take(&mut self.skip_release) {
                        continue;
                    }
                    // of a press made before the picker was up, on the button that started it
                    if self.surfs[i].sel.as_ref().is_none_or(|s| s.anchor.is_none()) {
                        continue;
                    }
                    if let Some(sel) = &mut self.surfs[i].sel {
                        sel.cursor = pos;
                    }
                    self.finish(i);
                    return;
                }
                PointerEventKind::Press { button, .. } if button == BTN_RIGHT => {
                    // drop a drag in progress, or leave when there is none
                    match &mut self.surfs[i].sel {
                        Some(sel) if sel.anchor.is_some() => {
                            sel.anchor = None;
                            self.skip_release = true;
                        }
                        _ => self.cancel_on_release = true,
                    }
                }
                PointerEventKind::Release { button, .. } if button == BTN_RIGHT => {
                    if self.cancel_on_release {
                        self.exit = true;
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    // A touchpad sends many small absolute deltas; collect them so one
                    // flick moves the size a few notches instead of dozens.
                    let steps = if vertical.discrete != 0 {
                        vertical.discrete
                    } else {
                        self.scroll_acc += vertical.absolute;
                        let n = (self.scroll_acc / SCROLL_NOTCH).trunc();
                        self.scroll_acc -= n * SCROLL_NOTCH;
                        n as i32
                    };
                    if steps != 0 {
                        for _ in 0..steps.unsigned_abs() {
                            self.hover_size = resize(self.hover_size, steps < 0);
                        }
                        if let Some(sel) = &mut self.surfs[i].sel {
                            sel.hover_size = self.hover_size;
                        }
                    }
                }
                _ => {}
            }
            self.surfs[i].dirty = true;
        }
        for i in 0..self.surfs.len() {
            self.draw(i, qh);
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl AsMut<SimpleGlobal<WpViewporter, 1>> for App {
    fn as_mut(&mut self) -> &mut SimpleGlobal<WpViewporter, 1> {
        &mut self.viewporter
    }
}

impl Dispatch<WpViewport, ()> for App {
    fn event(_: &mut App, _: &WpViewport, _: wp_viewport::Event, _: &(), _: &Connection, _: &QueueHandle<App>) {}
}

smithay_client_toolkit::reexports::client::delegate_noop!(App: WpViewporter);
delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(App);
