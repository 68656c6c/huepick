//! `huepick tray`: an icon in the bar for whoever has no keybinds, as on
//! Windows. Picks, the window and the companion run as processes of their own,
//! so a crash in one leaves the icon up.

use std::{
    io::Write,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant},
};

use huepick_core::{
    colour::{self, NameList},
    render,
};
use ksni::{
    Icon, MenuItem, ToolTip,
    blocking::TrayMethods,
    menu::{CheckmarkItem, StandardItem},
};

use crate::Args;

/// How often it is looked whether the companion runs, which others start too.
const LOOK: Duration = Duration::from_secs(1);
/// From a press in the menu to the picture of the screen without that menu.
const GONE: Duration = Duration::from_millis(350);
/// A bar that starts with the session may come up after this does.
const PATIENCE: Duration = Duration::from_secs(20);
/// Presses on the icon closer together than this are one: Waybar may pass one on
/// twice, and a double click is not to open the window and close it again.
const TWICE: Duration = Duration::from_millis(400);
/// The name of the desktop entry, for the file that starts this with the session.
const ENTRY: &str = "io.github._68656c6c.huepick.desktop";

#[derive(Clone, Copy)]
enum Ask {
    Window,
    Pick,
    Companion,
    Keys,
    Startup,
    Quit,
    /// There is, or is no longer, a bar that shows the icon.
    Bar(bool),
}

struct Item {
    ask: Sender<Ask>,
    companion: bool,
    /// None where huepick cannot see to it.
    startup: Option<bool>,
}

impl Item {
    fn ask(&self, what: Ask) {
        let _ = self.ask.send(what);
    }
}

fn entry(label: &str, what: Ask) -> MenuItem<Item> {
    StandardItem { label: label.into(), activate: Box::new(move |t: &mut Item, _| t.ask(what)), ..Default::default() }.into()
}

fn check(label: &str, checked: bool, what: Ask) -> MenuItem<Item> {
    CheckmarkItem { label: label.into(), checked, activate: Box::new(move |t: &mut Item, _| t.ask(what)), ..Default::default() }.into()
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "huepick".into()
    }

    fn title(&self) -> String {
        "huepick".into()
    }

    /// Drawn, not named: an AppImage has no icon where a bar looks for one.
    fn icon_pixmap(&self) -> Vec<Icon> {
        [22, 32, 48, 64].map(icon).into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: "huepick".into(), ..Default::default() }
    }

    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        self.ask(Ask::Window);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut all = vec![
            entry("open huepick", Ask::Window),
            entry("pick a colour", Ask::Pick),
            check("companion", self.companion, Ask::Companion),
            MenuItem::Separator,
        ];
        all.extend(self.startup.map(|on| check("start at login", on, Ask::Startup)));
        all.extend([entry("keys", Ask::Keys), entry("quit", Ask::Quit)]);
        all
    }

    fn tray_available(&self) {
        self.ask(Ask::Bar(true));
    }

    fn tray_unavailable(&self, _: ksni::Error) -> bool {
        self.ask(Ask::Bar(false));
        true
    }
}

/// The app's icon, as the protocol wants it: alpha first, not premultiplied.
fn icon(size: u32) -> Icon {
    let pm = render::icon(size);
    let data = pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.alpha(), c.red(), c.green(), c.blue()]
    });
    Icon { width: size as i32, height: size as i32, data: data.collect() }
}

pub fn run(args: &Args) -> Result<(), String> {
    let forward = crate::forwarded("tray");
    if super::running("tray") {
        return spawn(&["window"], &forward).map(drop).map_err(|e| e.to_string());
    }
    let claim = super::Claim::take("tray");
    let res = stay(args.list, &forward);
    drop(claim);
    if let Err(e) = &res {
        super::notify(e);
    }
    res
}

fn stay(list: NameList, forward: &[String]) -> Result<(), String> {
    let (ask, asked) = channel();
    let item = Item { ask, companion: super::running("companion"), startup: autostart().map(|f| f.exists()) };
    let tray = item
        // a Flatpak may not own a name of its own choosing
        .disable_dbus_name(super::sandbox().is_some())
        .assume_sni_available(true)
        .spawn()
        .map_err(|e| format!("cannot put an icon in the bar: {e}"))?;
    serve(&asked, list, forward, |companion, startup| {
        tray.update(|t| (t.companion, t.startup) = (companion, startup));
    });
    tray.shutdown().wait();
    Ok(())
}

/// Does what is asked until that is to quit; `show` puts what changed in the menu.
fn serve(asked: &Receiver<Ask>, list: NameList, forward: &[String], show: impl Fn(bool, Option<bool>)) {
    let now = || (super::running("companion"), autostart().map(|f| f.exists()));
    let mut shown = now();
    // until when a bar may take to come up before that is said
    let mut hidden: Option<Instant> = None;
    let mut pressed: Option<Instant> = None;
    loop {
        match asked.recv_timeout(LOOK) {
            Ok(Ask::Window) => {
                if pressed.replace(Instant::now()).is_none_or(|p| p.elapsed() > TWICE) {
                    start("window", forward);
                }
            }
            Ok(Ask::Companion) => start("companion", forward),
            Ok(Ask::Keys) => start("keys", forward),
            Ok(Ask::Pick) => pick(list, forward),
            Ok(Ask::Startup) => {
                if let Err(e) = toggle_autostart() {
                    super::notify(&format!("cannot change what starts at login: {e}"));
                }
            }
            Ok(Ask::Bar(there)) => hidden = (!there).then(|| Instant::now() + PATIENCE),
            Ok(Ask::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if hidden.is_some_and(|until| until <= Instant::now()) {
            hidden = None;
            super::notify("no bar here shows tray icons; huepick waits for one");
        }
        if now() != shown {
            shown = now();
            show(shown.0, shown.1);
        }
    }
}

fn spawn(what: &[&str], forward: &[String]) -> std::io::Result<std::process::Child> {
    Command::new(std::env::current_exe()?)
        .args(what)
        .args(forward)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // they say what went wrong themselves, and outlive the pipe to this
        .stderr(Stdio::null())
        // Ctrl+C on the tray is not for them
        .process_group(0)
        .spawn()
}

fn start(what: &'static str, forward: &[String]) {
    match spawn(&[what], forward) {
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => super::notify(&format!("cannot start the {what}: {e}")),
    }
}

fn pick(list: NameList, forward: &[String]) {
    let forward = forward.to_vec();
    std::thread::spawn(move || {
        std::thread::sleep(GONE);
        let done = Command::new(std::env::current_exe().unwrap_or_default())
            .args(["pick", "--autocopy"])
            .args(&forward)
            .stdin(Stdio::null())
            .process_group(0)
            .output();
        match done {
            Ok(o) if o.status.success() => {
                let Some(c) = colour::parse_hex(String::from_utf8_lossy(&o.stdout).trim()) else { return };
                let copied = colour::CopyFormat::load().value(c);
                super::notify(&format!("{}, {}. copied as {copied}", colour::nearest(c, list).name, colour::plain_description(c)));
            }
            // cancelled
            Ok(o) if o.status.code() == Some(1) => {}
            Ok(o) => super::notify(crate::last_line(&String::from_utf8_lossy(&o.stderr))),
            Err(e) => super::notify(&format!("cannot start a pick: {e}")),
        }
    });
}

/// The file that starts the tray with the session. A Flatpak cannot write one
/// that the session sees.
fn autostart() -> Option<PathBuf> {
    if super::sandbox().is_some() {
        return None;
    }
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    Some(config.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?.join("autostart").join(ENTRY))
}

fn toggle_autostart() -> std::io::Result<()> {
    let Some(file) = autostart() else { return Ok(()) };
    if file.exists() {
        return std::fs::remove_file(file);
    }
    std::fs::create_dir_all(file.parent().expect("it is in a folder"))?;
    let mut f = std::fs::File::create(file)?;
    write!(f, "[Desktop Entry]\nType=Application\nName=huepick\nIcon=io.github._68656c6c.huepick\nExec={} tray\n", quoted(&program()?))
}

/// What starts huepick next time. The path of this process is that only where
/// nothing better is known: an AppImage is mounted somewhere new each time, and
/// a package's own folder may go with its next version.
fn program() -> std::io::Result<String> {
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Ok(image.to_string_lossy().into_owned());
    }
    let found = |d: PathBuf| d.join("huepick").is_file();
    if std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(found)) {
        return Ok("huepick".into());
    }
    let exe = std::env::current_exe()?;
    // Nix: the wrapper beside it knows where fonts are found
    let wrapper = exe.with_file_name("huepick");
    Ok(if wrapper.is_file() { wrapper } else { exe }.to_string_lossy().into_owned())
}

/// As the desktop entry specification has it for a word of Exec.
fn quoted(word: &str) -> String {
    if word.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c)) {
        return word.into();
    }
    let mut out = String::from("\"");
    for c in word.chars() {
        match c {
            // a backslash is read twice: as a string, then as an argument
            '\\' => out.push_str("\\\\\\\\"),
            '"' | '`' | '$' => out.extend(["\\\\", &c.to_string()]),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_quoted_for_a_desktop_entry() {
        assert_eq!(quoted("/usr/bin/huepick"), "/usr/bin/huepick");
        assert_eq!(quoted("/home/a b/100%.AppImage"), "\"/home/a b/100%%.AppImage\"");
        assert_eq!(quoted("/a$b"), "\"/a\\\\$b\"");
    }

    #[test]
    fn the_icon_has_its_colours_in_the_order_a_bar_reads() {
        let i = icon(32);
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&i.data[(y * 32 + x) * 4..][..4]).unwrap();
        assert_eq!(i.data.len(), 32 * 32 * 4);
        assert_eq!(at(0, 0), [0; 4]);
        assert_eq!([at(10, 10), at(22, 10), at(10, 22), at(22, 22)], [[255, 0x3f, 0x7f, 0xd9], [255, 0xe5, 0x4b, 0x4b], [255, 0xf2, 0xc1, 0x4e], [255, 0x4c, 0xaf, 0x50]]);
    }
}
