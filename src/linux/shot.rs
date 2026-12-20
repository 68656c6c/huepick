//! What each output shows, asked of the compositor itself: wlr-screencopy
//! where it is offered, ext-image-copy-capture otherwise. A compositor hands
//! over the output's own buffer, which a turned or mirrored screen holds
//! turned or mirrored, so it is set upright here.

use smithay_client_toolkit::{
    reexports::client::{
        Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_buffer::WlBuffer,
            wl_output::{Transform, WlOutput},
            wl_registry::{self, WlRegistry},
            wl_shm::Format,
        },
    },
    shm::{Shm, raw::RawPool},
};
use wayland_protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
        ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
    },
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use huepick_core::Pixmap;

/// The bytes of one pixel in `format`, and its colour from them; None for a
/// format that is not read here.
fn reader(format: Format) -> Option<(usize, fn(&[u8]) -> [u8; 3])> {
    // ten bits a channel, of which the top eight are kept
    fn deep(p: &[u8]) -> [u8; 3] {
        let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        [(v >> 22) as u8, (v >> 12) as u8, (v >> 2) as u8]
    }
    Some(match format {
        Format::Xrgb8888 | Format::Argb8888 => (4, |p| [p[2], p[1], p[0]]),
        Format::Xbgr8888 | Format::Abgr8888 => (4, |p| [p[0], p[1], p[2]]),
        Format::Xrgb2101010 | Format::Argb2101010 => (4, deep),
        Format::Xbgr2101010 | Format::Abgr2101010 => (4, |p| {
            let [b, g, r] = deep(p);
            [r, g, b]
        }),
        Format::Rgb888 => (3, |p| [p[2], p[1], p[0]]),
        Format::Bgr888 => (3, |p| [p[0], p[1], p[2]]),
        _ => return None,
    })
}

/// A buffer as the compositor filled it, as a picture. None when the format
/// is not read here or the data is shorter than its size says.
fn pixels(format: Format, w: u32, h: u32, stride: u32, data: &[u8]) -> Option<Pixmap> {
    let (bytes, colour) = reader(format)?;
    let (width, stride) = (w as usize, stride as usize);
    let row = width.checked_mul(bytes)?;
    if stride < row || data.len() < stride.checked_mul((h as usize).checked_sub(1)?)?.checked_add(row)? {
        return None;
    }
    let mut out = Pixmap::new(w, h)?;
    for (to, from) in out.data_mut().chunks_exact_mut(width * 4).zip(data.chunks(stride)) {
        for (px, p) in to.chunks_exact_mut(4).zip(from[..row].chunks_exact(bytes)) {
            let [r, g, b] = colour(p);
            px.copy_from_slice(&[r, g, b, 255]);
        }
    }
    Some(out)
}

/// An output's buffer set the way the output shows it: `flipped` says its
/// rows run from the bottom up, `transform` how the output is turned.
fn upright(raw: Pixmap, transform: Transform, flipped: bool) -> Pixmap {
    if transform == Transform::Normal && !flipped {
        return raw;
    }
    let (w, h) = (raw.width() as usize, raw.height() as usize);
    let (right, bottom) = (w - 1, h - 1);
    // where in the buffer the pixel shown at (x, y) is
    let from: fn(usize, usize, usize, usize) -> (usize, usize) = match transform {
        Transform::_90 => |x, y, _, b| (y, b - x),
        Transform::_180 => |x, y, r, b| (r - x, b - y),
        Transform::_270 => |x, y, r, _| (r - y, x),
        Transform::Flipped => |x, y, r, _| (r - x, y),
        Transform::Flipped90 => |x, y, _, _| (y, x),
        Transform::Flipped180 => |x, y, _, b| (x, b - y),
        Transform::Flipped270 => |x, y, r, b| (r - y, b - x),
        _ => |x, y, _, _| (x, y),
    };
    let side = matches!(transform, Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270);
    let (ow, oh) = if side { (h, w) } else { (w, h) };
    let mut out = Pixmap::new(ow as u32, oh as u32).expect("the size of a picture that exists");
    let src = raw.data();
    for (y, row) in out.data_mut().chunks_exact_mut(ow * 4).enumerate() {
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let (sx, sy) = from(x, y, right, bottom);
            let sy = if flipped { bottom - sy } else { sy };
            let at = (sy * w + sx) * 4;
            px.copy_from_slice(&src[at..at + 4]);
        }
    }
    out
}

/// How one output's picture is asked for.
enum Ask {
    Wlr {
        frame: ZwlrScreencopyFrameV1,
        /// The compositor has named every kind of buffer it takes. Before
        /// version 3 it names one and says no more.
        named: bool,
    },
    Ext {
        session: ExtImageCopyCaptureSessionV1,
        source: ExtImageCaptureSourceV1,
        frame: Option<ExtImageCopyCaptureFrameV1>,
        size: (u32, u32),
        formats: Vec<Format>,
        named: bool,
    },
}

struct Take {
    ask: Ask,
    transform: Transform,
    flipped: bool,
    /// The buffer's format, width, height and stride.
    layout: Option<(Format, u32, u32, u32)>,
    held: Option<(RawPool, WlBuffer)>,
    /// The compositor has filled the buffer, or said why it will not.
    end: Option<Result<(), String>>,
}

struct Takes(Vec<Take>);

impl Take {
    fn new(ask: Ask, transform: Transform) -> Take {
        Take { ask, transform, flipped: false, layout: None, held: None, end: None }
    }

    /// Hands the compositor a buffer to fill, once it has said what it takes.
    fn offer(&mut self, i: usize, shm: &Shm, qh: &QueueHandle<Takes>) -> Result<(), String> {
        if self.held.is_some() || self.end.is_some() {
            return Ok(());
        }
        if let Ask::Ext { size, formats, named: true, .. } = &self.ask {
            let format = formats.iter().copied().find(|f| reader(*f).is_some());
            let (format, bytes) = format.and_then(|f| Some((f, reader(f)?.0))).ok_or_else(|| unread(formats))?;
            self.layout = Some((format, size.0, size.1, size.0 * bytes as u32));
        }
        let named = match &self.ask {
            Ask::Wlr { named, .. } | Ask::Ext { named, .. } => *named,
        };
        let (Some((format, w, h, stride)), true) = (self.layout, named) else { return Ok(()) };
        if reader(format).is_none() {
            return Err(unread(&[format]));
        }
        let len = (stride as usize).checked_mul(h as usize).filter(|l| *l > 0).ok_or("the screen has no size")?;
        let mut pool = RawPool::new(len, shm).map_err(|e| format!("no memory for the screen: {e}"))?;
        let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, format, (), qh);
        match &mut self.ask {
            Ask::Wlr { frame, .. } => frame.copy(&buffer),
            Ask::Ext { session, frame, .. } => {
                let f = session.create_frame(qh, i);
                f.attach_buffer(&buffer);
                f.damage_buffer(0, 0, w as i32, h as i32);
                f.capture();
                *frame = Some(f);
            }
        }
        self.held = Some((pool, buffer));
        Ok(())
    }

    fn picture(&mut self) -> Result<Pixmap, String> {
        let ((format, w, h, stride), Some((mut pool, buffer))) = (self.layout.ok_or("the screen was not copied")?, self.held.take()) else {
            return Err("the screen was not copied".into());
        };
        let raw = pixels(format, w, h, stride, pool.mmap());
        buffer.destroy();
        Ok(upright(raw.ok_or("the screen's copy is cut short")?, self.transform, self.flipped))
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        match &self.ask {
            Ask::Wlr { frame, .. } => frame.destroy(),
            Ask::Ext { session, source, frame, .. } => {
                if let Some(f) = frame {
                    f.destroy();
                }
                session.destroy();
                source.destroy();
            }
        }
    }
}

fn unread(formats: &[Format]) -> String {
    format!("the screen comes in a format huepick does not read: {formats:?}")
}

/// What each of `outputs` shows now, in their order, without the pointer.
/// The transform is the one the output reports of itself.
pub fn capture(conn: &Connection, shm: &Shm, outputs: &[(WlOutput, Transform)]) -> Result<Vec<Pixmap>, String> {
    // a queue of its own, so nothing of the caller's is handled meanwhile
    let (globals, mut queue): (_, EventQueue<Takes>) = registry_queue_init(conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let mut takes = Takes(Vec::new());
    if let Ok(wlr) = globals.bind::<ZwlrScreencopyManagerV1, _, _>(&qh, 1..=3, ()) {
        for (i, (output, transform)) in outputs.iter().enumerate() {
            let frame = wlr.capture_output(0, output, &qh, i);
            takes.0.push(Take::new(Ask::Wlr { frame, named: false }, *transform));
        }
    } else if let (Ok(sources), Ok(copy)) = (
        globals.bind::<ExtOutputImageCaptureSourceManagerV1, _, _>(&qh, 1..=1, ()),
        globals.bind::<ExtImageCopyCaptureManagerV1, _, _>(&qh, 1..=1, ()),
    ) {
        for (i, (output, transform)) in outputs.iter().enumerate() {
            let source = sources.create_source(output, &qh, ());
            let session = copy.create_session(&source, Options::empty(), &qh, i);
            let ask = Ask::Ext { session, source, frame: None, size: (0, 0), formats: Vec::new(), named: false };
            takes.0.push(Take::new(ask, *transform));
        }
    } else {
        return Err("the compositor has no way to copy the screen (wlr-screencopy or ext-image-copy-capture)".into());
    }
    while takes.0.iter().any(|t| t.end.is_none()) {
        queue.blocking_dispatch(&mut takes).map_err(|e| e.to_string())?;
        for (i, take) in takes.0.iter_mut().enumerate() {
            take.offer(i, shm, &qh)?;
        }
    }
    let shots = takes.0.iter_mut().map(|t| t.end.take().unwrap_or(Ok(())).and_then(|()| t.picture())).collect();
    drop(takes);
    // the compositor hears that everything asked for is given up
    let _ = conn.flush();
    shots
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for Takes {
    fn event(takes: &mut Takes, frame: &ZwlrScreencopyFrameV1, ev: zwlr_screencopy_frame_v1::Event, i: &usize, _: &Connection, _: &QueueHandle<Takes>) {
        use zwlr_screencopy_frame_v1::Event;
        let take = &mut takes.0[*i];
        match ev {
            Event::Buffer { format: WEnum::Value(format), width, height, stride } => {
                take.layout = Some((format, width, height, stride));
                if let (Ask::Wlr { named, .. }, true) = (&mut take.ask, frame.version() < 3) {
                    *named = true;
                }
            }
            Event::BufferDone => {
                if let Ask::Wlr { named, .. } = &mut take.ask {
                    *named = true;
                }
                if take.layout.is_none() {
                    take.end = Some(Err("the compositor copies the screen to no memory huepick can read".into()));
                }
            }
            Event::Flags { flags: WEnum::Value(flags) } => take.flipped = flags.contains(Flags::YInvert),
            Event::Ready { .. } => take.end = Some(Ok(())),
            Event::Failed => take.end = Some(Err("the compositor refused to copy the screen".into())),
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for Takes {
    fn event(takes: &mut Takes, _: &ExtImageCopyCaptureSessionV1, ev: ext_image_copy_capture_session_v1::Event, i: &usize, _: &Connection, _: &QueueHandle<Takes>) {
        use ext_image_copy_capture_session_v1::Event;
        let take = &mut takes.0[*i];
        let Ask::Ext { size, formats, named, .. } = &mut take.ask else { return };
        match ev {
            Event::BufferSize { width, height } => *size = (width, height),
            Event::ShmFormat { format: WEnum::Value(f) } => formats.push(f),
            Event::Done => *named = true,
            Event::Stopped => take.end = Some(Err("the compositor stopped copying the screen".into())),
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, usize> for Takes {
    fn event(takes: &mut Takes, _: &ExtImageCopyCaptureFrameV1, ev: ext_image_copy_capture_frame_v1::Event, i: &usize, _: &Connection, _: &QueueHandle<Takes>) {
        use ext_image_copy_capture_frame_v1::Event;
        let take = &mut takes.0[*i];
        match ev {
            Event::Transform { transform: WEnum::Value(t) } => take.transform = t,
            Event::Ready => take.end = Some(Ok(())),
            Event::Failed { reason } => take.end = Some(Err(format!("the compositor refused to copy the screen: {reason:?}"))),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Takes {
    fn event(_: &mut Takes, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Takes>) {}
}

delegate_noop!(Takes: ignore WlBuffer);
delegate_noop!(Takes: ignore ZwlrScreencopyManagerV1);
delegate_noop!(Takes: ignore ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Takes: ignore ExtImageCaptureSourceV1);
delegate_noop!(Takes: ignore ExtImageCopyCaptureManagerV1);

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(pm: &Pixmap) -> Vec<[u8; 3]> {
        pm.data().chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect()
    }

    #[test]
    fn a_buffer_is_read_in_the_order_its_format_names() {
        let one = |format, data: &[u8]| rgb(&pixels(format, 1, 1, data.len() as u32, data).unwrap())[0];
        assert_eq!(one(Format::Xrgb8888, &[3, 2, 1, 0]), [1, 2, 3]);
        assert_eq!(one(Format::Argb8888, &[3, 2, 1, 9]), [1, 2, 3]);
        assert_eq!(one(Format::Xbgr8888, &[1, 2, 3, 0]), [1, 2, 3]);
        assert_eq!(one(Format::Rgb888, &[3, 2, 1]), [1, 2, 3]);
        assert_eq!(one(Format::Bgr888, &[1, 2, 3]), [1, 2, 3]);
        // ten bits a channel: red 1020, green 512, blue 4 of 1023
        let deep = |r: u32, g: u32, b: u32| (r << 20 | g << 10 | b).to_le_bytes();
        assert_eq!(one(Format::Xrgb2101010, &deep(1020, 512, 4)), [255, 128, 1]);
        assert_eq!(one(Format::Xbgr2101010, &deep(4, 512, 1020)), [255, 128, 1]);
        assert!(pixels(Format::Nv12, 1, 1, 4, &[0; 4]).is_none());
    }

    #[test]
    fn rows_are_as_far_apart_as_the_stride_says() {
        // two rows of one pixel, each followed by four bytes that are no pixel
        let data = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0];
        let pm = pixels(Format::Xbgr8888, 1, 2, 8, &data).unwrap();
        assert_eq!(rgb(&pm), [[1, 2, 3], [4, 5, 6]]);
        assert_eq!(pm.data()[3], 255);
    }

    #[test]
    fn a_buffer_shorter_than_its_size_is_no_picture() {
        assert!(pixels(Format::Xbgr8888, 2, 2, 8, &[0; 15]).is_none());
        assert!(pixels(Format::Xbgr8888, 2, 2, 4, &[0; 16]).is_none());
        assert!(pixels(Format::Xbgr8888, 0, 0, 0, &[]).is_none());
        assert!(pixels(Format::Xbgr8888, u32::MAX, u32::MAX, u32::MAX, &[0; 16]).is_none());
    }

    /// A buffer three wide and two high, each pixel numbered along its rows.
    fn numbered() -> Pixmap {
        let data: Vec<u8> = (1..=6).flat_map(|n| [n, 0, 0, 0]).collect();
        pixels(Format::Xbgr8888, 3, 2, 12, &data).unwrap()
    }

    fn reds(pm: &Pixmap) -> Vec<u8> {
        pm.data().chunks_exact(4).map(|p| p[0]).collect()
    }

    #[test]
    fn a_turned_buffer_is_set_upright() {
        let shown = |t| upright(numbered(), t, false);
        assert_eq!(reds(&shown(Transform::Normal)), [1, 2, 3, 4, 5, 6]);
        assert_eq!(reds(&shown(Transform::_180)), [6, 5, 4, 3, 2, 1]);
        assert_eq!(reds(&shown(Transform::Flipped)), [3, 2, 1, 6, 5, 4]);
        assert_eq!(reds(&shown(Transform::Flipped180)), [4, 5, 6, 1, 2, 3]);
        // on its side it is two wide and three high
        let side = shown(Transform::_90);
        assert_eq!((side.width(), side.height()), (2, 3));
        assert_eq!(reds(&side), [4, 1, 5, 2, 6, 3]);
        assert_eq!(reds(&shown(Transform::_270)), [3, 6, 2, 5, 1, 4]);
        assert_eq!(reds(&shown(Transform::Flipped90)), [1, 4, 2, 5, 3, 6]);
        assert_eq!(reds(&shown(Transform::Flipped270)), [6, 3, 5, 2, 4, 1]);
    }

    #[test]
    fn rows_that_run_from_the_bottom_are_put_the_right_way_up() {
        assert_eq!(reds(&upright(numbered(), Transform::Normal, true)), [4, 5, 6, 1, 2, 3]);
        assert_eq!(reds(&upright(numbered(), Transform::_180, true)), [3, 2, 1, 6, 5, 4]);
    }
}
