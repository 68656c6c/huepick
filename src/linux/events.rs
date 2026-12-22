//! Waiting for the compositor.

use std::{
    io::ErrorKind,
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

use smithay_client_toolkit::reexports::client::{EventQueue, backend::WaylandError};

/// The compositor cannot take or give anything just now, which is no error: a
/// busy one leaves the socket full, and an event may arrive in two halves.
fn again(e: &WaylandError) -> bool {
    matches!(e, WaylandError::Io(e) if e.kind() == ErrorKind::WouldBlock)
}

/// Sends what is waiting to be sent and handles what the compositor says, or
/// returns once `timeout` has passed without a word from it. The library's own
/// blocking_dispatch gives up when the socket is full.
pub fn wait<S>(queue: &mut EventQueue<S>, state: &mut S, timeout: Option<Duration>) -> Result<(), String> {
    let until = timeout.map(|t| Instant::now() + t);
    loop {
        let full = match queue.flush() {
            Ok(()) => false,
            Err(e) if again(&e) => true,
            Err(e) => return Err(e.to_string()),
        };
        if queue.dispatch_pending(state).map_err(|e| e.to_string())? > 0 {
            return Ok(());
        }
        let Some(guard) = queue.prepare_read() else { continue };
        // rounded up, so the last millisecond is slept through and not spun through
        let ms = until.map_or(-1, |u| u.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(i32::MAX as u128) as i32);
        let events = if full { libc::POLLIN | libc::POLLOUT } else { libc::POLLIN };
        let mut pfd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events, revents: 0 };
        let n = unsafe { libc::poll(&mut pfd, 1, ms) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(e.to_string());
        }
        if n == 0 {
            return Ok(());
        }
        if pfd.revents & !libc::POLLOUT == 0 {
            // room to send the rest
            continue;
        }
        match guard.read() {
            Ok(_) => {}
            Err(e) if again(&e) => {}
            Err(e) => return Err(e.to_string()),
        }
        queue.dispatch_pending(state).map_err(|e| e.to_string())?;
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
    };

    use smithay_client_toolkit::reexports::client::{
        Connection, Dispatch, QueueHandle,
        protocol::{
            wl_callback::{self, WlCallback},
            wl_registry::{self, WlRegistry},
        },
    };

    use super::*;

    #[derive(Default)]
    struct Heard(u32);

    impl Dispatch<WlCallback, ()> for Heard {
        fn event(heard: &mut Heard, _: &WlCallback, ev: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {
            if let wl_callback::Event::Done { .. } = ev {
                heard.0 += 1;
            }
        }
    }

    impl Dispatch<WlRegistry, ()> for Heard {
        fn event(_: &mut Heard, _: &WlRegistry, _: wl_registry::Event, _: &(), _: &Connection, _: &QueueHandle<Heard>) {}
    }

    /// A connection to a compositor that says only what a test has it say.
    fn connect() -> (UnixStream, Connection) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (theirs, Connection::from_socket(ours).unwrap())
    }

    /// wl_callback.done on the first object a client makes, as it is sent.
    fn done() -> [u8; 12] {
        let mut m = [0; 12];
        m[..4].copy_from_slice(&2u32.to_ne_bytes());
        m[4..8].copy_from_slice(&(12u32 << 16).to_ne_bytes());
        m
    }

    #[test]
    fn half_an_event_is_waited_out() {
        let (mut compositor, conn) = connect();
        let mut queue = conn.new_event_queue();
        conn.display().sync(&queue.handle(), ());
        let mut heard = Heard::default();
        compositor.write_all(&done()[..6]).unwrap();
        wait(&mut queue, &mut heard, Some(Duration::from_millis(50))).expect("half an event is no error");
        assert_eq!(heard.0, 0);
        compositor.write_all(&done()[6..]).unwrap();
        let start = Instant::now();
        while heard.0 == 0 && start.elapsed() < Duration::from_secs(5) {
            wait(&mut queue, &mut heard, Some(Duration::from_millis(50))).unwrap();
        }
        assert_eq!(heard.0, 1);
    }

    #[test]
    fn a_compositor_too_busy_to_read_is_waited_for() {
        let (mut compositor, conn) = connect();
        let mut queue = conn.new_event_queue();
        let mut heard = Heard::default();
        // more than a socket holds, sent bit by bit as the picker does
        const ASKED: usize = 60_000;
        for i in 0..ASKED {
            conn.display().sync(&queue.handle(), ());
            if i % 100 == 0 {
                wait(&mut queue, &mut heard, Some(Duration::ZERO)).expect("a full socket is no error");
            }
        }
        // each of them is a message of 12 bytes, and all arrive in the end
        let reader = std::thread::spawn(move || {
            let mut all = vec![0; ASKED * 12];
            compositor.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            compositor.read_exact(&mut all).map(|()| compositor)
        });
        let start = Instant::now();
        while !reader.is_finished() && start.elapsed() < Duration::from_secs(10) {
            wait(&mut queue, &mut heard, Some(Duration::from_millis(20))).unwrap();
        }
        reader.join().unwrap().expect("everything asked for is sent");
    }

    #[test]
    fn a_compositor_that_is_gone_is_an_error() {
        let (compositor, conn) = connect();
        let mut queue = conn.new_event_queue();
        drop(compositor);
        let mut heard = Heard::default();
        assert!((0..3).any(|_| wait(&mut queue, &mut heard, Some(Duration::from_millis(50))).is_err()));
    }
}
