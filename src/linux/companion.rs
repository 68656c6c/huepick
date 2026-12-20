//! Companion mode: a small chip that follows the pointer and names the colour
//! under it, without taking input. The pointer position comes from an
//! ext-image-copy-capture cursor session, the pixel from a 1×1 wlr-screencopy
//! region, so nothing larger than a pixel is copied per update.

use std::{
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, Dispatch, QueueHandle, WEnum,
        globals::registry_queue_init,
        protocol::{wl_buffer, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{PointerEvent, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
    shm::{Shm, ShmHandler, raw::RawPool, slot::SlotPool},
};
use wayland_protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_cursor_session_v1::{self, ExtImageCopyCaptureCursorSessionV1},
        ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
        ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
        ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1,
    },
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use huepick_core::{
    Pixmap,
    render::{self, CHIP, Options},
    theme::{Fonts, Theme},
};

use super::find_font;
use crate::Args;

/// Gap between the pointer and the chip, in logical pixels.
const OFFSET: i32 = 20;
/// While the pointer rests, the colour under it is read again this often, for
/// content that changes on its own.
const REFRESH: Duration = Duration::from_millis(750);
/// Give up when no pointer position has arrived by then.
const NO_POINTER: Duration = Duration::from_secs(5);
/// The compositor reports the pointer as it draws a frame, so the chip lands a
/// frame behind the hardware cursor. While the pointer moves the chip is put
/// one step ahead, and back on the pointer once no step came for this long.
const SETTLE: Duration = Duration::from_millis(40);

struct Out {
    output: wl_output::WlOutput,
    /// buffer pixels per logical pixel
    ratio: f64,
    logical: (i32, i32),
    scale: i32,
    layer: LayerSurface,
    pool: SlotPool,
    configured: bool,
    frame_pending: bool,
    dirty: bool,
    /// the colour on the buffer now, None when the chip is hidden
    drawn: Option<[u8; 3]>,
    /// the margins last set, as (left, top)
    at: Option<(i32, i32)>,
    _source: ExtImageCaptureSourceV1,
    _cursor: ExtImageCopyCaptureCursorSessionV1,
    /// Captures of the cursor image. Some compositors only report the
    /// cursor position while its image is being captured.
    cur: CursorCapture,
}

#[derive(Default)]
struct Shot {
    format: Option<wl_shm::Format>,
    size: (i32, i32, i32),
}

/// Pixel copies run at once. Umbriel takes about three frames to answer one,
/// so with only one the colour changed some 20 times a second.
const READS: usize = 3;

/// One 1×1 pixel copy and its buffer.
struct Read {
    pool: RawPool,
    buf: Option<(wl_buffer::WlBuffer, (i32, i32, i32, wl_shm::Format))>,
    shot: Shot,
    /// the request number while it runs
    busy: Option<u64>,
}

struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    screencopy: ZwlrScreencopyManagerV1,
    outs: Vec<Out>,
    pointer: Option<wl_pointer::WlPointer>,
    theme: Theme,
    fonts: Fonts,
    opt: Options,
    /// output index and pointer hotspot, in that output's buffer pixels
    pos: Option<(usize, i32, i32)>,
    colour: Option<[u8; 3]>,
    reads: Vec<Read>,
    /// the position last asked for, and the newest request numbers sent and shown
    asked: Option<(usize, i32, i32)>,
    sent: u64,
    shown: u64,
    last_read: Instant,
    exit: bool,
    warned: bool,
    /// the last reported position and when it came
    last: Option<(usize, i32, i32, Instant)>,
    /// the step the chip is put ahead by, in buffer pixels
    lead: (i32, i32),
    settle: Option<Instant>,
}

/// Starts companion mode, or stops it when it already runs, so one keybind
/// toggles it.
pub fn toggle(args: &Args) -> Result<(), String> {
    if super::stop("companion") {
        eprintln!("huepick: companion stopped");
        return Ok(());
    }
    let claim = super::Claim::take("companion");
    let res = run(args);
    drop(claim);
    if let Err(e) = &res {
        super::notify(e);
    }
    res
}

fn run(args: &Args) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "no wl_compositor")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "compositor has no layer shell")?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "no wl_shm")?;
    let screencopy: ZwlrScreencopyManagerV1 =
        globals.bind(&qh, 3..=3, ()).map_err(|_| "compositor has no wlr-screencopy v3")?;
    let sources: ExtOutputImageCaptureSourceManagerV1 =
        globals.bind(&qh, 1..=1, ()).map_err(|_| "compositor has no ext-image-capture-source")?;
    let copy: ExtImageCopyCaptureManagerV1 =
        globals.bind(&qh, 1..=1, ()).map_err(|_| "compositor has no ext-image-copy-capture")?;

    let theme = Theme::load(args.theme.clone(), args.font.clone());
    let fonts = Fonts::load(theme.font_family.as_deref(), find_font);
    let reads = (0..READS)
        .map(|_| RawPool::new(4096, &shm).map(|pool| Read { pool, buf: None, shot: Shot::default(), busy: None }))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        shm,
        screencopy,
        outs: Vec::new(),
        pointer: None,
        theme,
        fonts,
        opt: args.options(),
        pos: None,
        colour: None,
        reads,
        asked: None,
        sent: 0,
        shown: 0,
        last_read: Instant::now(),
        exit: false,
        warned: false,
        last: None,
        lead: (0, 0),
        settle: None,
    };
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    let pointer = app.pointer.clone().ok_or("no pointer")?;

    for o in app.outputs.outputs() {
        let Some(info) = app.outputs.info(&o) else { continue };
        let logical = info.logical_size.unwrap_or((0, 0));
        let mode = info.modes.iter().find(|m| m.current).map(|m| m.dimensions).unwrap_or(logical);
        let ratio = if logical.0 > 0 { mode.0 as f64 / logical.0 as f64 } else { 1.0 };
        let scale = info.scale_factor.max(1);
        let i = app.outs.len();

        let surface = compositor.create_surface(&qh);
        let empty = smithay_client_toolkit::compositor::Region::new(&compositor).map_err(|_| "no wl_region")?;
        surface.set_input_region(Some(empty.wl_region()));
        surface.set_buffer_scale(scale);
        let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("huepick-companion"), Some(&o));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_size(CHIP.0 as u32, CHIP.1 as u32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(-1);
        layer.commit();

        let source = sources.create_source(&o, &qh, ());
        let cursor = copy.create_pointer_cursor_session(&source, &pointer, &qh, i);
        let session = cursor.get_capture_session(&qh, i);
        let px = (CHIP.0 as i32 * scale) * (CHIP.1 as i32 * scale) * 4;
        app.outs.push(Out {
            output: o,
            ratio,
            logical,
            scale,
            layer,
            pool: SlotPool::new(px as usize * 2, &app.shm).map_err(|e| e.to_string())?,
            configured: false,
            frame_pending: false,
            dirty: true,
            drawn: None,
            at: None,
            _source: source,
            _cursor: cursor,
            cur: CursorCapture { session, pool: RawPool::new(64 * 64 * 4, &app.shm).map_err(|e| e.to_string())?, size: (0, 0), format: None, buf: None, busy: false, due: None },
        });
    }
    if app.outs.is_empty() {
        return Err("no outputs".into());
    }
    eprintln!("huepick: companion on {} output(s); run it again to stop", app.outs.len());
    let started = Instant::now();

    while !app.exit {
        queue.flush().map_err(|e| e.to_string())?;
        queue.dispatch_pending(&mut app).map_err(|e| e.to_string())?;
        let Some(guard) = queue.prepare_read() else { continue };
        let mut wait = REFRESH.saturating_sub(app.last_read.elapsed());
        if let Some(s) = app.settle {
            wait = wait.min(s.saturating_duration_since(Instant::now()));
        }
        for o in &app.outs {
            if let Some(d) = o.cur.due {
                wait = wait.min(d.saturating_duration_since(Instant::now()));
            }
        }
        let mut pfd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let n = unsafe { libc::poll(&mut pfd, 1, wait.as_millis() as i32) };
        if n > 0 {
            guard.read().map_err(|e| e.to_string())?;
        } else {
            drop(guard);
        }
        if app.last_read.elapsed() >= REFRESH {
            app.capture(&qh, true);
        }
        if app.settle.is_some_and(|s| s <= Instant::now()) {
            app.settle = None;
            app.lead = (0, 0);
            app.moved(&qh);
        }
        if app.pos.is_none() && app.colour.is_none() && started.elapsed() >= NO_POINTER {
            return Err("the compositor never reported where the pointer is, so companion mode cannot work here".into());
        }
        for i in 0..app.outs.len() {
            if app.outs[i].cur.due.is_none_or(|d| d <= Instant::now()) {
                app.outs[i].cur.due = None;
                app.capture_cursor(i, &qh);
            }
        }
    }
    Ok(())
}

impl App {
    /// Reads the pixel under the pointer when it moved since the last read
    /// was asked for, or always with `again`, while a read slot is free.
    fn capture(&mut self, qh: &QueueHandle<Self>, again: bool) {
        let Some((i, bx, by)) = self.pos else {
            self.last_read = Instant::now();
            return;
        };
        if !again && self.asked == self.pos {
            return;
        }
        let Some(r) = self.reads.iter().position(|r| r.busy.is_none()) else { return };
        let o = &self.outs[i];
        let lx = ((bx as f64 / o.ratio).floor() as i32).clamp(0, (o.logical.0 - 1).max(0));
        let ly = ((by as f64 / o.ratio).floor() as i32).clamp(0, (o.logical.1 - 1).max(0));
        self.sent += 1;
        self.reads[r].shot = Shot::default();
        self.reads[r].busy = Some(self.sent);
        self.screencopy.capture_output_region(0, &o.output, lx, ly, 1, 1, qh, r);
        self.asked = self.pos;
        self.last_read = Instant::now();
    }

    /// Where the chip goes for the pointer at logical (x, y): below right,
    /// flipped away from the edges.
    fn place(o: &Out, x: i32, y: i32) -> (i32, i32) {
        let (w, h) = (CHIP.0 as i32, CHIP.1 as i32);
        let mut left = x + OFFSET;
        if left + w > o.logical.0 {
            left = x - OFFSET - w;
        }
        let mut top = y + OFFSET;
        if top + h > o.logical.1 {
            top = y - OFFSET - h;
        }
        (left.max(0), top.max(0))
    }

    /// A move only shifts the margins and commits at once; the chip is drawn
    /// again only when its colour changes, so a moving pointer never waits
    /// for a frame callback.
    fn moved(&mut self, qh: &QueueHandle<Self>) {
        for i in 0..self.outs.len() {
            let here = matches!(self.pos, Some((p, _, _)) if p == i) && self.colour.is_some();
            let o = &mut self.outs[i];
            let mut shifted = false;
            if here {
                let (_, bx, by) = self.pos.unwrap();
                let (bx, by) = (bx + self.lead.0, by + self.lead.1);
                let at = Self::place(o, (bx as f64 / o.ratio) as i32, (by as f64 / o.ratio) as i32);
                if o.at != Some(at) {
                    o.layer.set_margin(at.1, 0, 0, at.0);
                    o.at = Some(at);
                    shifted = true;
                }
            }
            if !self.draw(i, qh) && shifted && self.outs[i].configured {
                self.outs[i].layer.commit();
            }
        }
    }

    fn draw(&mut self, i: usize, qh: &QueueHandle<Self>) -> bool {
        let here = matches!(self.pos, Some((p, _, _)) if p == i);
        let colour = self.colour.filter(|_| here);
        let o = &mut self.outs[i];
        if !o.configured || o.frame_pending || !(o.dirty || o.drawn != colour) {
            return false;
        }
        o.dirty = false;
        let s = o.scale;
        let (w, h) = (CHIP.0 as i32 * s, CHIP.1 as i32 * s);
        let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
        if let Some(c) = colour {
            render::chip(&mut pm, c, &self.theme, &self.fonts, &self.opt, s as f32);
        }
        let Ok((buffer, canvas)) = o.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return false };
        for (d, src) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d[0] = src[2];
            d[1] = src[1];
            d[2] = src[0];
            d[3] = src[3];
        }
        let surface = o.layer.wl_surface();
        surface.damage_buffer(0, 0, w, h);
        surface.frame(qh, FrameCallbackData(surface.clone()));
        if buffer.attach_to(surface).is_err() {
            return false;
        }
        o.drawn = colour;
        o.frame_pending = true;
        o.layer.commit();
        true
    }

    fn buffer_for(&mut self, r: usize, qh: &QueueHandle<Self>) -> Option<wl_buffer::WlBuffer> {
        let read = &mut self.reads[r];
        let format = read.shot.format?;
        let (w, h, stride) = read.shot.size;
        let key = (w, h, stride, format);
        if let Some((b, k)) = &read.buf {
            if *k == key {
                return Some(b.clone());
            }
        }
        if let Some((b, _)) = read.buf.take() {
            b.destroy();
        }
        let len = (stride * h) as usize;
        if read.pool.len() < len {
            read.pool.resize(len).ok()?;
        }
        let b = read.pool.create_buffer(0, w, h, stride, format, (), qh);
        read.buf = Some((b.clone(), key));
        Some(b)
    }

    fn read_pixel(&mut self, r: usize) -> Option<[u8; 3]> {
        let read = &mut self.reads[r];
        let format = read.shot.format?;
        let (w, h, stride) = read.shot.size;
        let at = ((h / 2) * stride + (w / 2) * 4) as usize;
        let px = read.pool.mmap().get(at..at + 4)?.to_vec();
        match format {
            wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888 => Some([px[2], px[1], px[0]]),
            wl_shm::Format::Xbgr8888 | wl_shm::Format::Abgr8888 => Some([px[0], px[1], px[2]]),
            _ => None,
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for App {
    fn event(app: &mut App, frame: &ZwlrScreencopyFrameV1, ev: zwlr_screencopy_frame_v1::Event, r: &usize, _: &Connection, qh: &QueueHandle<App>) {
        use zwlr_screencopy_frame_v1::Event;
        let r = *r;
        match ev {
            Event::Buffer { format, width, height, stride } => {
                let shot = &mut app.reads[r].shot;
                if let WEnum::Value(f) = format {
                    if matches!(f, wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888 | wl_shm::Format::Xbgr8888 | wl_shm::Format::Abgr8888)
                        && shot.format.is_none()
                    {
                        shot.format = Some(f);
                        shot.size = (width as i32, height as i32, stride as i32);
                    }
                }
            }
            Event::BufferDone => match app.buffer_for(r, qh) {
                Some(b) => frame.copy(&b),
                None => {
                    frame.destroy();
                    app.reads[r].busy = None;
                    if !app.warned {
                        eprintln!("huepick: no usable buffer format for the pixel copy");
                        app.warned = true;
                    }
                }
            },
            Event::Ready { .. } => {
                frame.destroy();
                let sent = app.reads[r].busy.take();
                // Reads can finish out of order; an older one never replaces a newer colour.
                if let (Some(n), Some(c)) = (sent, app.read_pixel(r)) {
                    if n > app.shown {
                        if app.colour.is_none() {
                            eprintln!("huepick: first colour {}", huepick_core::colour::hex(c));
                        }
                        app.shown = n;
                        app.colour = Some(c);
                    }
                }
                app.moved(qh);
                app.capture(qh, false);
            }
            Event::Failed => {
                if !app.warned {
                    eprintln!("huepick: the compositor refused to copy the pixel under the pointer");
                    app.warned = true;
                }
                frame.destroy();
                app.reads[r].busy = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, usize> for App {
    fn event(
        app: &mut App,
        _: &ExtImageCopyCaptureCursorSessionV1,
        ev: ext_image_copy_capture_cursor_session_v1::Event,
        i: &usize,
        _: &Connection,
        qh: &QueueHandle<App>,
    ) {
        use ext_image_copy_capture_cursor_session_v1::Event;
        match ev {
            Event::Position { x, y } => {
                if app.pos.is_none() {
                    eprintln!("huepick: pointer on output {i} at {x},{y}");
                }
                let now = Instant::now();
                app.lead = match app.last {
                    Some((p, lx, ly, t)) if p == *i && now - t < SETTLE => (x - lx, y - ly),
                    _ => (0, 0),
                };
                app.last = Some((*i, x, y, now));
                app.settle = (app.lead != (0, 0)).then(|| now + SETTLE);
                app.pos = Some((*i, x, y));
                app.capture(qh, false);
                app.moved(qh);
            }
            Event::Leave => {
                if matches!(app.pos, Some((p, _, _)) if p == *i) {
                    app.pos = None;
                    app.lead = (0, 0);
                    app.settle = None;
                    app.moved(qh);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for App {
    fn event(_: &mut App, _: &wl_buffer::WlBuffer, _: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<App>) {}
}

smithay_client_toolkit::reexports::client::delegate_noop!(App: ignore ZwlrScreencopyManagerV1);
smithay_client_toolkit::reexports::client::delegate_noop!(App: ignore ExtOutputImageCaptureSourceManagerV1);
smithay_client_toolkit::reexports::client::delegate_noop!(App: ignore ExtImageCaptureSourceV1);
smithay_client_toolkit::reexports::client::delegate_noop!(App: ignore ExtImageCopyCaptureManagerV1);

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(i) = self.outs.iter().position(|o| o.layer.wl_surface() == surface) {
            self.outs[i].frame_pending = false;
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
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }

    fn configure(&mut self, _: &Connection, qh: &QueueHandle<Self>, layer: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        let Some(i) = self.outs.iter().position(|o| &o.layer == layer) else { return };
        // Each margin change brings a new configure; only the first needs a draw.
        if !self.outs[i].configured {
            self.outs[i].configured = true;
            self.draw(i, qh);
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, _: &[PointerEvent]) {}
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

/// Cursor frames are only taken to keep position events coming, at most this often.
const CURSOR_EVERY: Duration = Duration::from_millis(16);

struct CursorCapture {
    session: ExtImageCopyCaptureSessionV1,
    pool: RawPool,
    size: (u32, u32),
    format: Option<wl_shm::Format>,
    buf: Option<(wl_buffer::WlBuffer, (u32, u32, wl_shm::Format))>,
    busy: bool,
    due: Option<Instant>,
}

impl App {
    fn capture_cursor(&mut self, i: usize, qh: &QueueHandle<Self>) {
        let c = &mut self.outs[i].cur;
        let Some(format) = c.format else { return };
        let (w, h) = c.size;
        if c.busy || w == 0 || h == 0 {
            return;
        }
        let key = (w, h, format);
        if c.buf.as_ref().is_none_or(|(_, k)| *k != key) {
            if let Some((b, _)) = c.buf.take() {
                b.destroy();
            }
            let len = (w * h * 4) as usize;
            if c.pool.len() < len && c.pool.resize(len).is_err() {
                return;
            }
            let b = c.pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, format, (), qh);
            c.buf = Some((b, key));
        }
        let Some((b, _)) = &c.buf else { return };
        let frame = c.session.create_frame(qh, i);
        frame.attach_buffer(b);
        frame.damage_buffer(0, 0, w as i32, h as i32);
        frame.capture();
        c.busy = true;
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for App {
    fn event(app: &mut App, _: &ExtImageCopyCaptureSessionV1, ev: ext_image_copy_capture_session_v1::Event, i: &usize, _: &Connection, qh: &QueueHandle<App>) {
        use ext_image_copy_capture_session_v1::Event;
        let c = &mut app.outs[*i].cur;
        match ev {
            Event::BufferSize { width, height } => c.size = (width, height),
            Event::ShmFormat { format: WEnum::Value(f) } => {
                if c.format.is_none() || f == wl_shm::Format::Argb8888 {
                    c.format = Some(f);
                }
            }
            Event::Done => app.capture_cursor(*i, qh),
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, usize> for App {
    fn event(app: &mut App, frame: &ExtImageCopyCaptureFrameV1, ev: ext_image_copy_capture_frame_v1::Event, i: &usize, _: &Connection, _: &QueueHandle<App>) {
        use ext_image_copy_capture_frame_v1::Event;
        match ev {
            Event::Ready => {
                frame.destroy();
                let c = &mut app.outs[*i].cur;
                c.busy = false;
                c.due = Some(Instant::now() + CURSOR_EVERY);
            }
            // retried later; changed constraints also send a new Done
            Event::Failed { .. } => {
                frame.destroy();
                let c = &mut app.outs[*i].cur;
                c.busy = false;
                c.due = Some(Instant::now() + Duration::from_millis(250));
            }
            _ => {}
        }
    }
}
