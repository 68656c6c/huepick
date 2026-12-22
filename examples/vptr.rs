//! A virtual pointer driven from stdin, to try the picker on a headless
//! compositor (sway with WLR_BACKENDS=headless) where there is no mouse:
//! `m x y` moves on a 1920 by 1080 output, `r x y` by that much,
//! `b code 1|0` presses or releases a button (272 left, 273 right), `a n` scrolls, `w ms` waits, `g file` takes
//! a screenshot with grim, `k text` types with wlrctl. The end-to-end tests
//! use the same pointer.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    linux::run();
}

#[cfg(target_os = "linux")]
pub mod linux {
    use std::{io::BufRead, os::unix::net::UnixStream, path::Path, process::Command, time::Duration};

    use smithay_client_toolkit::reexports::client::{
        Connection, Dispatch, EventQueue, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_pointer::{Axis, ButtonState},
            wl_registry,
        },
    };
    use wayland_protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
    };

    pub const LEFT: u32 = 0x110;
    pub const RIGHT: u32 = 0x111;

    struct S;
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for S {
        fn event(_: &mut S, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<S>) {}
    }
    delegate_noop!(S: ignore ZwlrVirtualPointerManagerV1);
    delegate_noop!(S: ignore ZwlrVirtualPointerV1);

    /// A pointer the compositor takes for a mouse, for as long as this lives.
    pub struct Pointer {
        queue: EventQueue<S>,
        pointer: ZwlrVirtualPointerV1,
        /// The output's size, which positions are given on.
        extent: (u32, u32),
        time: u32,
    }

    impl Pointer {
        /// On the compositor at `socket`, or the one the environment names.
        pub fn connect(socket: Option<&Path>, extent: (u32, u32)) -> Result<Pointer, String> {
            let conn = match socket {
                Some(path) => Connection::from_socket(UnixStream::connect(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?,
                None => Connection::connect_to_env().map_err(|e| e.to_string())?,
            };
            let (globals, queue) = registry_queue_init::<S>(&conn).map_err(|e| e.to_string())?;
            let qh = queue.handle();
            let manager: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=2, ()).map_err(|_| "compositor has no virtual pointer")?;
            let pointer = manager.create_virtual_pointer(None, &qh, ());
            let mut p = Pointer { queue, pointer, extent, time: 0 };
            p.sync();
            Ok(p)
        }

        /// Waits until the compositor has taken everything sent so far.
        pub fn sync(&mut self) {
            self.queue.roundtrip(&mut S).expect("the compositor went away");
        }

        fn sent(&mut self) {
            self.pointer.frame();
            self.time += 10;
            self.sync();
        }

        pub fn move_to(&mut self, x: u32, y: u32) {
            self.pointer.motion_absolute(self.time, x, y, self.extent.0, self.extent.1);
            self.sent();
        }

        /// As a mouse does, which knows no positions.
        pub fn move_by(&mut self, x: f64, y: f64) {
            self.pointer.motion(self.time, x, y);
            self.sent();
        }

        pub fn button(&mut self, code: u32, down: bool) {
            self.pointer.button(self.time, code, if down { ButtonState::Pressed } else { ButtonState::Released });
            self.sent();
        }

        pub fn scroll(&mut self, by: f64) {
            self.pointer.axis(self.time, Axis::VerticalScroll, by);
            self.sent();
        }
    }

    pub fn run() {
        let mut p = Pointer::connect(None, (1920, 1080)).unwrap();
        for line in std::io::stdin().lock().lines() {
            let line = line.unwrap();
            let f: Vec<&str> = line.split_whitespace().collect();
            match f.as_slice() {
                ["m", x, y] => p.move_to(x.parse().unwrap(), y.parse().unwrap()),
                ["r", x, y] => p.move_by(x.parse().unwrap(), y.parse().unwrap()),
                ["b", code, down] => p.button(code.parse().unwrap(), *down == "1"),
                ["a", v] => p.scroll(v.parse().unwrap()),
                ["w", ms] => std::thread::sleep(Duration::from_millis(ms.parse().unwrap())),
                ["g", path] => {
                    std::thread::sleep(Duration::from_millis(250));
                    Command::new("grim").arg(path).status().unwrap();
                }
                ["k", text] => {
                    Command::new("wlrctl").args(["keyboard", "type", text]).status().unwrap();
                }
                _ => {}
            }
        }
    }
}
