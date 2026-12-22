//! The clipboard, without a window that has the focus: through
//! ext-data-control or its older wlr twin, as clipboard managers use it.

use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsFd, AsRawFd, OwnedFd},
    time::{Duration, Instant},
};

use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
};

/// What text is offered as, the best first.
const TEXT: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
/// Far more than any colour.
const MOST: u64 = 4096;
/// How long another program may take to hand over what it copied.
const PATIENCE: Duration = Duration::from_millis(500);

struct Clip<O> {
    /// What this process put on the clipboard.
    text: String,
    /// It is still there.
    ours: bool,
    /// What is there: the offer and the kinds it comes in.
    offers: Vec<(O, Vec<String>)>,
    current: Option<O>,
}

impl<O: Clone + PartialEq> Clip<O> {
    fn new(text: &str) -> Clip<O> {
        Clip { text: text.into(), ours: true, offers: Vec::new(), current: None }
    }

    fn best(&self) -> Option<(O, String)> {
        let current = self.current.as_ref()?;
        let kinds = &self.offers.iter().find(|(o, _)| o == current)?.1;
        TEXT.iter().find(|t| kinds.iter().any(|k| k == *t)).map(|t| (current.clone(), t.to_string()))
    }
}

/// The two protocols differ only in their names.
macro_rules! control {
    ($name:ident, $($path:ident)::+, $manager:ident in $manager_mod:ident, $device:ident in $device_mod:ident, $offer:ident in $offer_mod:ident, $source:ident in $source_mod:ident) => {
        mod $name {
            use super::*;
            use $($path)::+::{$manager_mod::$manager, $device_mod::{self, $device}, $offer_mod::{self, $offer}, $source_mod::{self, $source}};

            type State = Clip<$offer>;

            fn bind(conn: &Connection) -> Option<(EventQueue<State>, $manager, $device)> {
                let (globals, queue) = registry_queue_init::<State>(conn).ok()?;
                let qh = queue.handle();
                let manager: $manager = globals.bind(&qh, 1..=1, ()).ok()?;
                let seat: WlSeat = globals.bind(&qh, 1..=1, ()).ok()?;
                let device = manager.get_data_device(&seat, &qh, ());
                Some((queue, manager, device))
            }

            /// None where the compositor does not have this protocol.
            pub fn serve(conn: &Connection, text: &str, ready: impl FnOnce()) -> Option<Result<(), String>> {
                let (mut queue, manager, device) = bind(conn)?;
                let mut state = Clip::new(text);
                let source = manager.create_data_source(&queue.handle(), ());
                TEXT.iter().for_each(|t| source.offer(t.to_string()));
                device.set_selection(Some(&source));
                if let Err(e) = queue.roundtrip(&mut state) {
                    return Some(Err(e.to_string()));
                }
                ready();
                while state.ours {
                    if let Err(e) = crate::platform::events::wait(&mut queue, &mut state, None) {
                        return Some(Err(e));
                    }
                }
                Some(Ok(()))
            }

            pub fn read(conn: &Connection) -> Option<String> {
                let (mut queue, _manager, _device) = bind(conn)?;
                let mut state = Clip::new("");
                queue.roundtrip(&mut state).ok()?;
                queue.roundtrip(&mut state).ok()?;
                let (offer, kind) = state.best()?;
                let (from, to) = std::io::pipe().ok()?;
                offer.receive(kind, to.as_fd());
                conn.flush().ok()?;
                drop(to);
                drain(from.into())
            }

            impl Dispatch<$device, ()> for State {
                fn event(state: &mut State, _: &$device, ev: $device_mod::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
                    match ev {
                        $device_mod::Event::DataOffer { id } => state.offers.push((id, Vec::new())),
                        $device_mod::Event::Selection { id } => {
                            // offers stay alive until they are said to be over
                            for (o, _) in state.offers.extract_if(.., |(o, _)| Some(&*o) != id.as_ref()) {
                                o.destroy();
                            }
                            state.current = id;
                        }
                        $device_mod::Event::Finished => state.ours = false,
                        _ => {}
                    }
                }

                event_created_child!(State, $device, [$device_mod::EVT_DATA_OFFER_OPCODE => ($offer, ())]);
            }

            impl Dispatch<$offer, ()> for State {
                fn event(state: &mut State, offer: &$offer, ev: $offer_mod::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
                    if let $offer_mod::Event::Offer { mime_type } = ev {
                        if let Some((_, kinds)) = state.offers.iter_mut().find(|(o, _)| o.id() == offer.id()) {
                            kinds.push(mime_type);
                        }
                    }
                }
            }

            impl Dispatch<$source, ()> for State {
                fn event(state: &mut State, _: &$source, ev: $source_mod::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
                    match ev {
                        $source_mod::Event::Send { fd, .. } => {
                            let _ = File::from(fd).write_all(state.text.as_bytes());
                        }
                        $source_mod::Event::Cancelled => state.ours = false,
                        _ => {}
                    }
                }
            }

            impl Dispatch<WlRegistry, GlobalListContents> for State {
                fn event(_: &mut State, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<State>) {}
            }

            delegate_noop!(State: ignore WlSeat);
            delegate_noop!(State: $manager);
        }
    };
}

control!(
    ext,
    wayland_protocols::ext::data_control::v1::client,
    ExtDataControlManagerV1 in ext_data_control_manager_v1,
    ExtDataControlDeviceV1 in ext_data_control_device_v1,
    ExtDataControlOfferV1 in ext_data_control_offer_v1,
    ExtDataControlSourceV1 in ext_data_control_source_v1
);
control!(
    wlr,
    wayland_protocols_wlr::data_control::v1::client,
    ZwlrDataControlManagerV1 in zwlr_data_control_manager_v1,
    ZwlrDataControlDeviceV1 in zwlr_data_control_device_v1,
    ZwlrDataControlOfferV1 in zwlr_data_control_offer_v1,
    ZwlrDataControlSourceV1 in zwlr_data_control_source_v1
);

/// Reads to the end, but waits no longer than `PATIENCE` for a program that hangs.
fn drain(from: OwnedFd) -> Option<String> {
    let mut from = File::from(from);
    let (start, mut all) = (Instant::now(), Vec::new());
    loop {
        let left = PATIENCE.checked_sub(start.elapsed())?;
        let mut pfd = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut pfd, 1, left.as_millis() as i32) } <= 0 {
            return None;
        }
        let mut some = [0; 1024];
        let n = from.read(&mut some).ok()?;
        all.extend_from_slice(&some[..n]);
        if n == 0 || all.len() as u64 >= MOST {
            return Some(String::from_utf8_lossy(&all).into_owned());
        }
    }
}

/// Puts `text` on the clipboard and stays to hand it out until something else
/// is copied. `ready` is called once it is there.
pub fn serve(text: &str, ready: impl Fn()) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    ext::serve(&conn, text, &ready)
        .or_else(|| wlr::serve(&conn, text, &ready))
        .unwrap_or_else(|| Err("the compositor lets no program without a window copy".into()))
}

/// The text on the clipboard.
pub fn read() -> Option<String> {
    let conn = Connection::connect_to_env().ok()?;
    ext::read(&conn).or_else(|| wlr::read(&conn))
}
