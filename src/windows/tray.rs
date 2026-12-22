//! `huepick tray`: stays in the notification area with two global hotkeys,
//! standing in for the compositor keybinds huepick has on Linux. Picks and the
//! companion run as child processes, so a crash in one leaves the tray up.

use std::{
    mem::{size_of, zeroed},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::Mutex,
};
use huepick_core::{
    colour::{self, NameList},
    render::KeyGroup,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{CreateBitmap, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject},
    System::{
        Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW},
        Threading::CREATE_NO_WINDOW,
    },
    UI::{
        Input::KeyboardAndMouse::{MOD_ALT, MOD_NOREPEAT, MOD_WIN, RegisterHotKey, UnregisterHotKey},
        Shell::{
            NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
            NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
            DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, HICON, ICONINFO,
            MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterWindowMessageW,
            SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
            WM_APP, WM_CONTEXTMENU, WM_HOTKEY, WM_NULL,
        },
    },
};

use super::{bitmap_info, companion, instance, reg_string, register_class, wide};
use crate::Args;

const CLASS: &str = "huepick-tray";
const WM_TRAY: u32 = WM_APP + 1;
const WM_DONE: u32 = WM_APP + 2;
/// Another launch found this tray running.
const WM_AGAIN: u32 = WM_APP + 3;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

const HK_PICK: i32 = 1;
const HK_COMPANION: i32 = 2;
const PICK_KEY: (u32, &str) = (b'C' as u32, "win+alt+c");
const COMPANION_KEY: (u32, &str) = (b'N' as u32, "win+alt+n");

const ID_PICK: usize = 1;
const ID_COMPANION: usize = 2;
const ID_STARTUP: usize = 3;
const ID_QUIT: usize = 4;
const ID_KEYS: usize = 5;
const ID_WINDOW: usize = 6;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

enum Outcome {
    Picked(String),
    PickFailed(String),
    Failed(String),
}

/// Results of child processes, handed from their waiting threads to the tray's.
static DONE: Mutex<Vec<Outcome>> = Mutex::new(Vec::new());

struct Tray {
    hwnd: HWND,
    icon: HICON,
    list: NameList,
    /// The tray's own options, passed on to every pick and companion.
    forward: Vec<String>,
    taskbar_created: u32,
    picking: bool,
}

static TRAY: Mutex<Option<usize>> = Mutex::new(None);

pub fn run(args: &Args) -> Result<(), String> {
    if let Some(running) = super::find(CLASS) {
        unsafe {
            // this start came from the user and may put a window in front; the tray may not by itself
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(running, WM_AGAIN, 0, 0)
        };
        return Ok(());
    }
    super::dpi_aware();
    let class = wide(CLASS);
    register_class(&class, Some(wndproc));
    let hwnd = unsafe {
        CreateWindowExW(0, class.as_ptr(), wide("huepick").as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), instance(), null())
    };
    if hwnd.is_null() {
        return Err("cannot create the tray window".into());
    }
    let tray = Box::new(Tray {
        hwnd,
        icon: make_icon(),
        list: args.list,
        forward: crate::forwarded("tray"),
        taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        picking: false,
    });
    tray.add_icon();
    let mut taken = Vec::new();
    for (id, (vk, name)) in [(HK_PICK, PICK_KEY), (HK_COMPANION, COMPANION_KEY)] {
        if unsafe { RegisterHotKey(hwnd, id, MOD_WIN | MOD_ALT | MOD_NOREPEAT, vk) } == 0 {
            taken.push(name);
        }
    }
    if !taken.is_empty() {
        tray.balloon("huepick", &format!("{} is taken by another program; use the tray menu", taken.join(" and ")), true);
    }
    let ptr = Box::into_raw(tray);
    *TRAY.lock().unwrap() = Some(ptr as usize);
    // a double click wants to see something; the start with Windows says "tray"
    if args.positional.is_empty() {
        unsafe { (*ptr).window() };
    }

    unsafe {
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        *TRAY.lock().unwrap() = None;
        let tray = Box::from_raw(ptr);
        UnregisterHotKey(hwnd, HK_PICK);
        UnregisterHotKey(hwnd, HK_COMPANION);
        tray.remove_icon();
        DestroyIcon(tray.icon);
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(ptr) = *TRAY.lock().unwrap() else {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };
    // Only this thread touches the tray, and nothing below sends a message
    // back to this window before returning except TrackPopupMenu, whose
    // messages are not ones handled here.
    let tray = unsafe { &mut *(ptr as *mut Tray) };
    match msg {
        WM_HOTKEY => {
            match wp as i32 {
                HK_PICK => tray.pick(),
                HK_COMPANION => tray.companion(),
                _ => {}
            }
            0
        }
        WM_TRAY => {
            match (lp & 0xffff) as u32 {
                NIN_SELECT | NIN_KEYSELECT => tray.window(),
                WM_CONTEXTMENU => tray.menu(),
                _ => {}
            }
            0
        }
        WM_AGAIN => {
            tray.window();
            0
        }
        WM_DONE => {
            let done: Vec<Outcome> = std::mem::take(&mut *DONE.lock().unwrap());
            for o in done {
                match o {
                    Outcome::Picked(hex) => {
                        tray.picking = false;
                        tray.picked(&hex);
                    }
                    Outcome::PickFailed(e) => {
                        tray.picking = false;
                        tray.balloon("huepick", &e, true);
                    }
                    Outcome::Failed(e) => tray.balloon("huepick", &e, true),
                }
            }
            0
        }
        m if m == tray.taskbar_created && m != 0 => {
            // Explorer restarted and forgot the icon
            tray.add_icon();
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

impl Tray {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..unsafe { zeroed() }
        }
    }

    fn add_icon(&self) {
        let mut d = self.data();
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = self.icon;
        fill(&mut d.szTip, &format!("huepick: {} picks, {} companion", PICK_KEY.1, COMPANION_KEY.1));
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &d);
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
    }

    fn remove_icon(&self) {
        let d = self.data();
        unsafe { Shell_NotifyIconW(NIM_DELETE, &d) };
    }

    fn balloon(&self, title: &str, text: &str, warn: bool) {
        let mut d = self.data();
        d.uFlags = NIF_INFO;
        fill(&mut d.szInfoTitle, title);
        fill(&mut d.szInfo, text);
        d.dwInfoFlags = if warn { NIIF_WARNING } else { NIIF_INFO };
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    fn spawn(&self, extra: &[&str]) -> std::io::Result<std::process::Child> {
        let exe = std::env::current_exe()?;
        // lets the child's overlay take the foreground, which the hotkey gave us
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        Command::new(exe)
            .args(extra)
            .args(&self.forward)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }

    fn pick(&mut self) {
        if self.picking {
            return;
        }
        let child = match self.spawn(&["pick", "--autocopy"]) {
            Ok(c) => c,
            Err(e) => return self.balloon("huepick", &format!("cannot start a pick: {e}"), true),
        };
        self.picking = true;
        let hwnd = self.hwnd as usize;
        std::thread::spawn(move || {
            let outcome = match child.wait_with_output() {
                Ok(o) if o.status.success() => Outcome::Picked(String::from_utf8_lossy(&o.stdout).trim().to_string()),
                // cancelled
                Ok(o) if o.status.code() == Some(1) => Outcome::Picked(String::new()),
                Ok(o) => Outcome::PickFailed(last_line(&o.stderr)),
                Err(e) => Outcome::PickFailed(e.to_string()),
            };
            DONE.lock().unwrap().push(outcome);
            unsafe { PostMessageW(hwnd as HWND, WM_DONE, 0, 0) };
        });
    }

    fn picked(&self, hex: &str) {
        // the pick copied it, in the format its card marked
        let Some(c) = colour::parse_hex(hex) else { return };
        let named = colour::nearest(c, self.list);
        let text = format!("{}, {}. copied as {}", hex.to_uppercase(), colour::plain_description(c), colour::CopyFormat::load().value(c));
        self.balloon(named.name, &text, false);
    }

    fn window(&self) {
        self.show("window");
    }

    fn companion(&self) {
        self.show("companion");
    }

    /// Starts another part of huepick, and says so when it fails.
    fn show(&self, what: &'static str) {
        let child = match self.spawn(&[what]) {
            Ok(c) => c,
            Err(e) => return self.balloon("huepick", &format!("cannot start the {what}: {e}"), true),
        };
        let hwnd = self.hwnd as usize;
        std::thread::spawn(move || {
            if let Ok(o) = child.wait_with_output() {
                if !o.status.success() {
                    DONE.lock().unwrap().push(Outcome::Failed(last_line(&o.stderr)));
                    unsafe { PostMessageW(hwnd as HWND, WM_DONE, 0, 0) };
                }
            }
        });
    }

    fn menu(&mut self) {
        let startup = startup_command();
        let on_startup = reg_string(HKEY_CURRENT_USER, RUN_KEY, "huepick").is_some();
        let cmd = unsafe {
            let m = CreatePopupMenu();
            AppendMenuW(m, MF_STRING, ID_WINDOW, wide("open huepick").as_ptr());
            AppendMenuW(m, MF_STRING, ID_PICK, wide(&format!("pick a colour\t{}", PICK_KEY.1)).as_ptr());
            let check = if companion::running() { MF_CHECKED } else { 0 };
            AppendMenuW(m, MF_STRING | check, ID_COMPANION, wide(&format!("companion\t{}", COMPANION_KEY.1)).as_ptr());
            AppendMenuW(m, MF_SEPARATOR, 0, null());
            let check = if on_startup { MF_CHECKED } else { 0 };
            AppendMenuW(m, MF_STRING | check, ID_STARTUP, wide("start with windows").as_ptr());
            AppendMenuW(m, MF_STRING, ID_KEYS, wide("keys").as_ptr());
            AppendMenuW(m, MF_STRING, ID_QUIT, wide("quit").as_ptr());
            let mut p = POINT { x: 0, y: 0 };
            GetCursorPos(&mut p);
            // without this the menu stays open after a click elsewhere
            SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD, p.x, p.y, 0, self.hwnd, null());
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(m);
            cmd as usize
        };
        match cmd {
            ID_WINDOW => self.window(),
            ID_PICK => self.pick(),
            ID_COMPANION => self.companion(),
            ID_STARTUP => unsafe {
                let (key, name) = (wide(RUN_KEY), wide("huepick"));
                if on_startup {
                    RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
                } else if let Some(c) = startup {
                    let v = wide(&c);
                    RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32);
                }
            },
            ID_KEYS => self.show("keys"),
            ID_QUIT => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }
}

fn startup_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" tray", exe.display()))
}

fn last_line(stderr: &[u8]) -> String {
    crate::last_line(&String::from_utf8_lossy(stderr)).to_string()
}

fn fill(dst: &mut [u16], s: &str) {
    let mut n = 0;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16()) {
        *d = c;
        n += 1;
    }
    dst[n.min(dst.len() - 1)] = 0;
}

/// Four colour quadrants in a circle, drawn here so the binary needs no
/// resource file.
pub fn make_icon() -> HICON {
    const S: u32 = 32;
    let quads = [[0x3f, 0x7f, 0xd9], [0xe5, 0x4b, 0x4b], [0xf2, 0xc1, 0x4e], [0x4c, 0xaf, 0x50]];
    unsafe {
        let mem = CreateCompatibleDC(null_mut());
        let bmi = bitmap_info(S, S);
        let mut bits = null_mut();
        let color = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let px = std::slice::from_raw_parts_mut(bits as *mut u8, (S * S * 4) as usize);
        let c = S as f32 / 2.0;
        for y in 0..S {
            for x in 0..S {
                let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                let a = (c - 1.0 - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
                let q = quads[(usize::from(dx >= 0.0)) | (usize::from(dy >= 0.0) << 1)];
                let i = ((y * S + x) * 4) as usize;
                px[i] = (q[2] as f32 * a) as u8;
                px[i + 1] = (q[1] as f32 * a) as u8;
                px[i + 2] = (q[0] as f32 * a) as u8;
                px[i + 3] = (a * 255.0) as u8;
            }
        }
        let mask = CreateBitmap(S as i32, S as i32, 1, 1, null());
        let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        DeleteObject(mask);
        DeleteObject(color);
        DeleteDC(mem);
        icon
    }
}

/// The tray's hotkeys, for the key reference.
pub const HOTKEYS: KeyGroup<'static> = &[("pick from anywhere", &[PICK_KEY.1]), ("companion on or off", &[COMPANION_KEY.1])];
