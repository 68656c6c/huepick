//! A virtual pointer driven from stdin, to try the picker on a headless
//! compositor (sway with WLR_BACKENDS=headless) where there is no mouse:
//! `m x y` moves on a 1920 by 1080 output, `b code 1|0` presses or releases a
//! button (272 left, 273 right), `a n` scrolls, `w ms` waits, `g file` takes
//! a screenshot with grim, `k text` types with wlrctl.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    linux::run();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{io::BufRead, process::Command, time::Duration};

    use smithay_client_toolkit::reexports::client::{
        Connection, Dispatch, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{wl_pointer::ButtonState, wl_registry},
    };
    use wayland_protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
    };

    struct S;
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for S {
        fn event(_: &mut S, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<S>) {}
    }
    delegate_noop!(S: ignore ZwlrVirtualPointerManagerV1);
    delegate_noop!(S: ignore ZwlrVirtualPointerV1);

    pub fn run() {
        let conn = Connection::connect_to_env().unwrap();
        let (globals, mut q) = registry_queue_init::<S>(&conn).unwrap();
        let qh = q.handle();
        let mgr: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=2, ()).unwrap();
        let p = mgr.create_virtual_pointer(None, &qh, ());
        let mut t = 0u32;
        for line in std::io::stdin().lock().lines() {
            let line = line.unwrap();
            let f: Vec<&str> = line.split_whitespace().collect();
            t += 10;
            match f.as_slice() {
                ["m", x, y] => {
                    p.motion_absolute(t, x.parse().unwrap(), y.parse().unwrap(), 1920, 1080);
                    p.frame();
                }
                ["b", code, down] => {
                    p.button(t, code.parse().unwrap(), if *down == "1" { ButtonState::Pressed } else { ButtonState::Released });
                    p.frame();
                }
                ["a", v] => {
                    p.axis(t, smithay_client_toolkit::reexports::client::protocol::wl_pointer::Axis::VerticalScroll, v.parse().unwrap());
                    p.frame();
                }
                ["w", ms] => std::thread::sleep(Duration::from_millis(ms.parse().unwrap())),
                ["g", path] => {
                    q.roundtrip(&mut S).unwrap();
                    std::thread::sleep(Duration::from_millis(250));
                    Command::new("grim").arg(path).status().unwrap();
                }
                ["k", text] => {
                    q.roundtrip(&mut S).unwrap();
                    Command::new("wlrctl").args(["keyboard", "type", text]).status().unwrap();
                }
                _ => {}
            }
            q.roundtrip(&mut S).unwrap();
        }
    }
}
