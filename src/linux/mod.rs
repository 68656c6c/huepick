mod clip;
mod companion;
mod events;
mod keys;
mod pick;
mod shot;
mod tray;
mod window;

use std::{
    ffi::{CString, OsString},
    fs::File,
    io::{Read, Write},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::MetadataExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub use companion::toggle as companion;
pub use keys::run as keys;
pub use keys::GLOBAL as KEYS;
pub use pick::run as pick;
pub use tray::run as tray;
pub use window::{At, run as window};

pub fn find_font(family: &str, bold: bool) -> Option<PathBuf> {
    let pattern = if bold { format!("{family}:weight=200") } else { family.to_string() };
    let out = Command::new("fc-match").args(["-f", "%{file}", &pattern]).output().ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    (!path.trim().is_empty()).then(|| PathBuf::from(path.trim()))
}

/// What is copied is there only as long as a program hands it out, so another
/// huepick stays behind for that. Where that cannot be, wl-copy is tried.
pub fn copy(text: &str) -> Result<(), String> {
    if let Ok(true) = leave_behind(text) {
        return Ok(());
    }
    if sandbox().is_some() {
        return Err(missing("clipboard control"));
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
        if let Ok(null) = File::options().write(true).open("/dev/null") {
            unsafe { libc::dup2(null.as_raw_fd(), 1) };
        }
    })
}

/// For errors in modes started from a keybind, where stderr goes nowhere the
/// user sees.
pub fn notify(msg: &str) {
    if zbus::block_on(tell(msg)).is_err() {
        // from a Flatpak this one goes through the portal
        let _ = Command::new("notify-send").args(["huepick", msg]).status();
    }
}

/// Shows `msg` as notify-send does, which not everyone has.
async fn tell(msg: &str) -> zbus::Result<()> {
    let hints = std::collections::HashMap::<&str, zbus::Variant>::new();
    let body = ("huepick", 0u32, "io.github._68656c6c.huepick", "huepick", msg, Vec::<&str>::new(), hints, -1i32);
    let name = "org.freedesktop.Notifications";
    zbus::Connection::session().await?.call_method(Some(name), "/org/freedesktop/Notifications", Some(name), "Notify", &body).await?;
    Ok(())
}

/// Until noctalia's template has written a theme file.
pub fn base_theme() -> huepick_core::theme::Theme {
    huepick_core::theme::Theme::default()
}

/// Set in a Flatpak, where each start has process numbers of its own: a number
/// from another one says nothing there.
fn sandbox() -> Option<OsString> {
    std::env::var_os("FLATPAK_ID")
}

/// The pid file of `role`, in the runtime directory. Its process holds a lock
/// on it for as long as it runs.
fn pid_file(role: &str) -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    // the part of it that every start of a Flatpak shares
    let dir = sandbox().map_or(dir.clone(), |id| dir.join("app").join(id));
    dir.join(format!("huepick-{role}.pid"))
}

/// `how` is LOCK_EX to hold it, LOCK_SH to look whether it is held.
fn lock(file: &File, how: libc::c_int) -> bool {
    unsafe { libc::flock(file.as_raw_fd(), how) == 0 }
}

/// Whether a huepick runs in `role`.
fn running(role: &str) -> bool {
    File::open(pid_file(role)).is_ok_and(|f| !lock(&f, libc::LOCK_SH | libc::LOCK_NB))
}

/// Stops a running huepick in `role`. True when there was one.
fn stop(role: &str) -> bool {
    if !running(role) {
        return false;
    }
    let file = pid_file(role);
    let pid = std::fs::read_to_string(&file).ok().and_then(|p| p.trim().parse::<i32>().ok());
    // one in a sandbox sees that its file is gone
    let _ = std::fs::remove_file(&file);
    sandbox().is_some() || pid.is_some_and(|pid| unsafe { libc::kill(pid, libc::SIGTERM) == 0 })
}

/// Marks this process as the one in `role` until it is dropped.
struct Claim {
    file: PathBuf,
    /// Held open for its lock.
    mark: Option<File>,
    /// The file goes because this process is done, not because another stops it.
    done: Arc<AtomicBool>,
}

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

/// The file at `path` is still the one that `mark` is.
fn same(path: &Path, mark: &File) -> bool {
    let id = |m: std::fs::Metadata| (m.dev(), m.ino());
    std::fs::metadata(path).map(id).ok() == mark.metadata().map(id).ok()
}

impl Claim {
    fn take(role: &'static str) -> Claim {
        let file = pid_file(role);
        // a new file each time: the last one may still be held by a process on its way out
        let _ = std::fs::remove_file(&file);
        let mark = File::create(&file).ok();
        if let Some(mut m) = mark.as_ref() {
            // waits for whoever is just looking
            lock(m, libc::LOCK_EX);
            let _ = m.write_all(std::process::id().to_string().as_bytes());
        }
        if let Ok(path) = CString::new(file.as_os_str().as_bytes()) {
            if MARK.set(path).is_ok() {
                for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                    unsafe { libc::signal(signal, stopped as extern "C" fn(libc::c_int) as libc::sighandler_t) };
                }
            }
        }
        let done = Arc::new(AtomicBool::new(false));
        if let (Some(_), Some(Ok(mark))) = (sandbox(), mark.as_ref().map(File::try_clone)) {
            let (file, done) = (file.clone(), done.clone());
            std::thread::spawn(move || {
                while same(&file, &mark) {
                    std::thread::sleep(Duration::from_millis(300));
                }
                if !done.load(Ordering::SeqCst) {
                    std::process::exit(0);
                }
            });
        }
        Claim { file, mark, done }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if self.mark.as_ref().is_some_and(|m| same(&self.file, m)) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// For something the compositor has not got, or keeps from a Flatpak.
fn missing(what: &str) -> String {
    match sandbox() {
        Some(_) => format!("this desktop keeps the screen from a Flatpak ({what}); the README says what to do"),
        None => format!("the compositor has no {what}"),
    }
}
