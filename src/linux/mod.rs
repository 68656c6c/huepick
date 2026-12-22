mod companion;
mod events;
mod keys;
mod pick;
mod shot;

use std::{ffi::CString, os::unix::ffi::OsStrExt, path::PathBuf, process::Command, sync::OnceLock};

pub use companion::toggle as companion;
pub use keys::run as keys;
pub use keys::GLOBAL as KEYS;
pub use pick::run as pick;

pub fn find_font(family: &str, bold: bool) -> Option<PathBuf> {
    let pattern = if bold { format!("{family}:weight=200") } else { family.to_string() };
    let out = Command::new("fc-match").args(["-f", "%{file}", &pattern]).output().ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    (!path.trim().is_empty()).then(|| PathBuf::from(path.trim()))
}

pub fn copy(text: &str) {
    let _ = Command::new("wl-copy").arg(text).status();
}

/// For errors in modes started from a keybind, where stderr goes nowhere the
/// user sees.
pub fn notify(msg: &str) {
    let _ = Command::new("notify-send").args(["huepick", msg]).status();
}

/// Until noctalia's template has written a theme file.
pub fn base_theme() -> huepick_core::theme::Theme {
    huepick_core::theme::Theme::default()
}

/// The pid file of `role`, in the runtime directory.
fn pid_file(role: &str) -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join(format!("huepick-{role}.pid"))
}

/// The pid of a running huepick in `role`.
fn running(role: &str) -> Option<i32> {
    let pid = std::fs::read_to_string(pid_file(role)).ok()?.trim().parse::<i32>().ok()?;
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    // the Nix wrapper runs the binary as .huepick-wrapped
    (pid != std::process::id() as i32 && comm.trim().trim_start_matches('.').starts_with("huepick")).then_some(pid)
}

/// Stops a running huepick in `role`. True when there was one.
fn stop(role: &str) -> bool {
    let stopped = running(role).is_some_and(|pid| unsafe { libc::kill(pid, libc::SIGTERM) == 0 });
    if stopped {
        let _ = std::fs::remove_file(pid_file(role));
    }
    stopped
}

/// Marks this process as the one in `role` until it is dropped.
struct Claim(&'static str);

/// The pid file to take away when a signal ends this process, which runs
/// nothing that is dropped.
static MARK: OnceLock<CString> = OnceLock::new();

/// Only what may be called from a signal handler: unlink and _exit.
extern "C" fn stopped(signal: libc::c_int) {
    unsafe {
        if let Some(mark) = MARK.get() {
            libc::unlink(mark.as_ptr());
        }
        libc::_exit(128 + signal);
    }
}

impl Claim {
    fn take(role: &'static str) -> Claim {
        let file = pid_file(role);
        let _ = std::fs::write(&file, std::process::id().to_string());
        if let Ok(mark) = CString::new(file.as_os_str().as_bytes()) {
            if MARK.set(mark).is_ok() {
                for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                    unsafe { libc::signal(signal, stopped as extern "C" fn(libc::c_int) as libc::sighandler_t) };
                }
            }
        }
        Claim(role)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(pid_file(self.0));
    }
}
