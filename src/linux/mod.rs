mod clip;
mod companion;
mod events;
mod keys;
mod pick;
mod shot;
mod window;

use std::{
    ffi::CString,
    io::{Read, Write},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, process::CommandExt},
    },
    path::PathBuf,
    process::{Command, Stdio},
    sync::OnceLock,
};

pub use companion::toggle as companion;
pub use keys::run as keys;
pub use keys::GLOBAL as KEYS;
pub use pick::run as pick;
pub use window::run as window;

pub fn find_font(family: &str, bold: bool) -> Option<PathBuf> {
    let pattern = if bold { format!("{family}:weight=200") } else { family.to_string() };
    let out = Command::new("fc-match").args(["-f", "%{file}", &pattern]).output().ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    (!path.trim().is_empty()).then(|| PathBuf::from(path.trim()))
}

pub fn copy(text: &str) {
    if let Err(e) = try_copy(text) {
        eprintln!("huepick: {e}");
    }
}

/// What is copied is there only as long as a program hands it out, so another
/// huepick stays behind for that. Where that cannot be, wl-copy is tried.
fn try_copy(text: &str) -> Result<(), String> {
    if let Ok(true) = leave_behind(text) {
        return Ok(());
    }
    match Command::new("wl-copy").arg("--").arg(text).status() {
        Ok(s) if s.success() => Ok(()),
        _ => Err("the compositor does not let huepick copy, and there is no wl-copy".into()),
    }
}

/// True once the other huepick has the text on the clipboard.
fn leave_behind(text: &str) -> std::io::Result<bool> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg("clip").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // out of the terminal's reach, so it outlives what started this
    unsafe { c.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }) };
    let mut child = c.spawn()?;
    child.stdin.take().expect("piped").write_all(text.as_bytes())?;
    let mut said = String::new();
    child.stdout.take().expect("piped").read_to_string(&mut said)?;
    std::thread::spawn(move || child.wait());
    Ok(!said.is_empty())
}

/// `huepick clip`: puts what it reads on the clipboard, says so, and stays
/// until something else is copied.
/// `huepick clip read` prints what is there.
pub fn clip(read: bool) -> Result<(), String> {
    if read {
        print!("{}", clip::read().ok_or("no text on the clipboard")?);
        return Ok(());
    }
    let text = std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?;
    clip::serve(&text, || {
        println!("copied");
        // whoever waits for the end of this has it
        if let Ok(null) = std::fs::File::options().write(true).open("/dev/null") {
            unsafe { libc::dup2(null.as_raw_fd(), 1) };
        }
    })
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
