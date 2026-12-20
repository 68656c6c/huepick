//! `huepick keys`: the key reference on its own, centred on the focused
//! output. Dragged by any part of the card; Esc, q or its close button
//! closes it.

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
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
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};

use huepick_core::{
    Pixmap,
    render::{self, KeyGroup, Options, Region},
    theme::{Fonts, Theme},
};

use crate::Args;

const BTN_LEFT: u32 = 0x110;

pub const GLOBAL: KeyGroup<'static> = KeyGroup {
    title: "Commands",
    note: "From a terminal, or a compositor keybind.",
    rows: &[
        ("huepick", "pick a colour, print and copy it"),
        ("huepick companion", "companion on or off"),
        ("huepick keys", "this card"),
    ],
};

struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    layer: LayerSurface,
    pool: SlotPool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    theme: Theme,
    fonts: Fonts,
    opt: Options,
    scale: i32,
    configured: bool,
    /// Logical size of the output the card is on.
    output: Option<(i32, i32)>,
    /// Left and top margins once dragged; until then the compositor centres it.
    at: Option<(i32, i32)>,
    /// Where the pointer went down on the card, while dragging.
    grab: Option<(f64, f64)>,
    close: Region,
    hover: bool,
    exit: bool,
}

pub fn run(args: &Args) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "no wl_compositor")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "compositor has no layer shell")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "no wl_shm")?;
    let (theme, fonts) = crate::theme_and_fonts(args);

    let (w, h) = render::keys_size(Some(&GLOBAL));
    let surface = compositor.create_surface(&qh);
    // no output given: the compositor puts it on the focused one, centred
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("huepick-keys"), None);
    layer.set_size(w.ceil() as u32, h.ceil() as u32);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.commit();
    let pool = SlotPool::new((w * h * 4.0 * 4.0) as usize, &shm).map_err(|e| e.to_string())?;

    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        shm,
        layer,
        pool,
        keyboard: None,
        pointer: None,
        theme,
        fonts,
        opt: args.options(),
        scale: 1,
        configured: false,
        output: None,
        at: None,
        grab: None,
        close: (0, 0, 0, 0),
        hover: false,
        exit: false,
    };
    while !app.exit {
        queue.blocking_dispatch(&mut app).map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl App {
    fn draw(&mut self) {
        if !self.configured {
            return;
        }
        let (lw, lh) = render::keys_size(Some(&GLOBAL));
        let s = self.scale;
        let (w, h) = ((lw.ceil() as i32) * s, (lh.ceil() as i32) * s);
        let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
        self.close = render::keys(&mut pm, 0.0, 0.0, Some(&GLOBAL), self.hover, &self.theme, &self.fonts, &self.opt, s as f32).close;
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        for (d, src) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d[0] = src[2];
            d[1] = src[1];
            d[2] = src[0];
            d[3] = src[3];
        }
        let surface = self.layer.wl_surface();
        surface.set_buffer_scale(s);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
        }
    }

    fn on_close(&self, (x, y): (f64, f64)) -> bool {
        let s = self.scale as f64;
        let (x, y, c) = ((x * s) as i32, (y * s) as i32, self.close);
        x >= c.0 && y >= c.1 && x < c.0 + c.2 && y < c.1 + c.3
    }

    fn set_hover(&mut self, hover: bool) {
        if hover != self.hover {
            self.hover = hover;
            self.draw();
        }
    }

    /// Moves the card by (dx, dy). The pointer stays where it went down on
    /// the card, so its position relative to the grab is the step.
    fn drag(&mut self, dx: f64, dy: f64) {
        let Some((ow, oh)) = self.output else { return };
        let (w, h) = render::keys_size(Some(&GLOBAL));
        let (w, h) = (w.ceil() as i32, h.ceil() as i32);
        let (x, y) = self.at.unwrap_or(((ow - w) / 2, (oh - h) / 2));
        let next = ((x + dx.round() as i32).clamp(0, (ow - w).max(0)), (y + dy.round() as i32).clamp(0, (oh - h).max(0)));
        if self.at == Some(next) {
            return;
        }
        if self.at.is_none() {
            self.layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        }
        self.at = Some(next);
        self.layer.set_margin(next.1, 0, 0, next.0);
        self.layer.commit();
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, factor: i32) {
        if factor != self.scale {
            self.scale = factor.max(1);
            self.draw();
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, output: &wl_output::WlOutput) {
        self.output = self.outputs.info(output).and_then(|i| {
            i.logical_size.or_else(|| {
                let m = i.modes.iter().find(|m| m.current)?;
                Some((m.dimensions.0 / i.scale_factor.max(1), m.dimensions.1 / i.scale_factor.max(1)))
            })
        });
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

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }

    // moving the card reconfigures it; only the first needs a buffer
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        if !self.configured {
            self.configured = true;
            self.draw();
        }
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
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        if matches!(ev.keysym, Keysym::Escape | Keysym::q) {
            self.exit = true;
        }
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: RawModifiers, _: u32) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events {
            match e.kind {
                PointerEventKind::Press { button: BTN_LEFT, .. } => {
                    if self.on_close(e.position) {
                        self.exit = true;
                        return;
                    }
                    self.grab = Some(e.position);
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } => self.grab = None,
                PointerEventKind::Motion { .. } => {
                    if let Some(g) = self.grab {
                        self.drag(e.position.0 - g.0, e.position.1 - g.1);
                    } else {
                        self.set_hover(self.on_close(e.position));
                    }
                }
                PointerEventKind::Enter { .. } => self.set_hover(self.on_close(e.position)),
                PointerEventKind::Leave { .. } => self.set_hover(false),
                _ => {}
            }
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
