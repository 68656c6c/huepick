//! `huepick window`: the panel as a window of its own. Run again, it brings
//! the open one to the front.

use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use huepick_core::{
    Pixmap,
    panel::{
        Action, Cursor, Key, Panel, SIZE,
        recent::Watch,
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::DwmFlush,
        Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP, HDC,
            MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MonitorFromWindow, SelectObject,
        },
    },
    System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Threading::CREATE_NO_WINDOW,
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_BACK, VK_CONTROL,
            VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
        },
        WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowRect,
            HTCAPTION, HTCLIENT, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IsIconic, IsWindowVisible, LoadCursorW, MSG,
            PostQuitMessage, SW_HIDE, SW_RESTORE, SW_SHOW, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, ShowWindow,
            TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_KEYDOWN,
            WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_SETCURSOR, WM_SETICON, WM_TIMER, WS_EX_APPWINDOW, WS_EX_LAYERED,
            WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
        },
    },
};

use super::{CF_UNICODETEXT, bitmap_info, capture, companion, instance, register_class, to_bgra, tray, wide};
use crate::Args;

const CLASS: &str = "huepick-window";
// in UI::Controls, a feature this needs nothing else from
const WM_MOUSELEAVE: u32 = 0x2a3;
const TIMER: usize = 1;
/// Often enough for a pick to begin and end without a wait that is noticed.
const TICK: u32 = 30;
/// How often the companion and the picks made elsewhere are looked for.
const LOOK: Duration = Duration::from_millis(500);
/// From hiding the window to the picture of the screen without it.
const GONE: Duration = Duration::from_millis(80);

enum Away {
    Going(Instant),
    Picking(Child),
}

struct App {
    hwnd: HWND,
    mem: HDC,
    dib: HBITMAP,
    bits: *mut u8,
    /// Physical size of the bitmap.
    size: (u32, u32),
    /// Physical pixels to one of the panel's.
    u: f32,
    panel: Panel,
    recent: Watch,
    /// WM_MOUSELEAVE has been asked for.
    tracking: bool,
    last_press: Option<(Instant, (f32, f32))>,
    away: Option<Away>,
    companions: Vec<Child>,
    looked: Instant,
    /// The options this was started with, for the picks it starts.
    forward: Vec<String>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// The scale to draw at on the monitor of `m`: as the card, but never larger
/// than fits there.
fn scale_on(m: windows_sys::Win32::Graphics::Gdi::HMONITOR) -> f32 {
    let u = capture::scale_of(m);
    let Some(r) = capture::rect_of(m) else { return u };
    let room = ((r.right - r.left) as f32 / SIZE.0).min((r.bottom - r.top) as f32 / SIZE.1);
    u.min(room * 0.94)
}

pub fn run(args: &Args) -> Result<(), String> {
    if let Some(open) = super::find(CLASS) {
        unsafe {
            // one that is hidden has a pick going, and comes back by itself
            if IsWindowVisible(open) != 0 {
                if IsIconic(open) != 0 {
                    ShowWindow(open, SW_RESTORE);
                }
                SetForegroundWindow(open);
            }
        }
        return Ok(());
    }
    // another one is just starting
    if !super::first_of("window") {
        return Ok(());
    }
    super::dpi_aware();
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    let monitor = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
    let r = capture::rect_of(monitor).ok_or("no monitor")?;
    let u = scale_on(monitor);
    let (w, h) = ((SIZE.0 * u) as i32, (SIZE.1 * u) as i32);

    let class = wide(CLASS);
    register_class(&class, Some(wndproc));
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            class.as_ptr(),
            wide("huepick").as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            r.left + (r.right - r.left - w) / 2,
            r.top + (r.bottom - r.top - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        )
    };
    if hwnd.is_null() {
        return Err("cannot create the window".into());
    }
    let (theme, fonts) = crate::theme_and_fonts(args);
    let mut recent = Watch::default();
    let kept = recent.changed().unwrap_or_default();
    let mut app = App {
        hwnd,
        mem: unsafe { CreateCompatibleDC(null_mut()) },
        dib: null_mut(),
        bits: null_mut(),
        size: (0, 0),
        u,
        panel: Panel::new(theme, fonts, args.options(), kept),
        recent,
        tracking: false,
        last_press: None,
        away: None,
        companions: Vec::new(),
        looked: Instant::now(),
        forward: crate::forwarded("window"),
    };
    app.look();
    app.panel.take_dirty();
    app.draw()?;
    APP.with(|a| *a.borrow_mut() = Some(app));
    let icon = tray::make_icon();
    unsafe {
        for size in [ICON_SMALL, ICON_BIG] {
            SendMessageW(hwnd, WM_SETICON, size as WPARAM, icon as LPARAM);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, TIMER, TICK, None);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
        DestroyWindow(hwnd);
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // A call made while handling a message can send another one straight
    // back; that one gets the default handling.
    let handled = APP.with(|a| a.try_borrow_mut().ok()?.as_mut()?.handle(msg, wp, lp));
    match handled {
        Some(r) => r,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn down(key: u16) -> bool {
    unsafe { GetKeyState(key as i32) < 0 }
}

/// The text on the clipboard, as much of it as a colour could take.
fn clipboard(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let mem = GetClipboardData(CF_UNICODETEXT);
        let p = if mem.is_null() { null_mut() } else { GlobalLock(mem) as *const u16 as *mut u16 };
        let text = (!p.is_null()).then(|| {
            let all = std::slice::from_raw_parts(p, (GlobalSize(mem) / 2).min(4096));
            let end = all.iter().position(|c| *c == 0).unwrap_or(all.len());
            String::from_utf16_lossy(&all[..end])
        });
        if !p.is_null() {
            GlobalUnlock(mem);
        }
        CloseClipboard();
        text
    }
}

impl App {
    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let point = || {
            let (x, y) = ((lp & 0xffff) as i16 as f32, ((lp >> 16) & 0xffff) as i16 as f32);
            ((x + 0.5) / self.u, (y + 0.5) / self.u)
        };
        match msg {
            WM_MOUSEMOVE => {
                let (x, y) = point();
                if !self.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    self.tracking = unsafe { TrackMouseEvent(&mut t) } != 0;
                }
                self.panel.moved(x, y);
                self.point();
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                self.panel.left();
            }
            WM_LBUTTONDOWN => {
                let (x, y) = point();
                unsafe { SetCapture(self.hwnd) };
                let again = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                let twice = self.last_press.is_some_and(|(at, (a, b))| at.elapsed() < again && (a - x).abs() < 4.0 && (b - y).abs() < 4.0);
                self.last_press = (!twice).then(|| (Instant::now(), (x, y)));
                let then = self.panel.pressed(x, y, twice);
                self.follow(then);
            }
            WM_LBUTTONUP => {
                let (x, y) = point();
                unsafe { ReleaseCapture() };
                let then = self.panel.released(x, y);
                self.follow(then);
                self.point();
            }
            // bare ground is a title bar, by which Windows moves the window
            WM_NCHITTEST => {
                let mut r: RECT = unsafe { zeroed() };
                unsafe { GetWindowRect(self.hwnd, &mut r) };
                let (x, y) = ((lp & 0xffff) as i16 as i32 - r.left, ((lp >> 16) & 0xffff) as i16 as i32 - r.top);
                let bare = self.panel.bare((x as f32 + 0.5) / self.u, (y as f32 + 0.5) / self.u);
                return Some((if bare { HTCAPTION } else { HTCLIENT }) as LRESULT);
            }
            // off every button, which takes the focus from a field
            WM_NCLBUTTONDOWN => {
                let then = self.panel.pressed(-1.0, -1.0, false);
                self.follow(then);
                self.panel.left();
                if self.panel.take_dirty() {
                    let _ = self.draw();
                }
                return None;
            }
            WM_NCLBUTTONDBLCLK => {}
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT => self.point(),
            WM_KEYDOWN => {
                let ctrl = down(VK_CONTROL) && !down(VK_MENU);
                let key = match wp as u16 {
                    VK_LEFT => Key::Left,
                    VK_RIGHT => Key::Right,
                    VK_UP => Key::Up,
                    VK_DOWN => Key::Down,
                    VK_HOME => Key::Home,
                    VK_END => Key::End,
                    VK_BACK => Key::Backspace,
                    VK_DELETE => Key::Delete,
                    VK_RETURN => Key::Enter,
                    VK_ESCAPE => Key::Escape,
                    VK_TAB => Key::Tab,
                    k if ctrl && k == b'A' as u16 => Key::SelectAll,
                    k if ctrl && k == b'C' as u16 => Key::Copy,
                    k if ctrl && k == b'X' as u16 => Key::Cut,
                    k if ctrl && k == b'V' as u16 => Key::Paste,
                    _ => return None,
                };
                let held = lp & (1 << 30) != 0;
                // a held Enter or Escape says nothing new
                if !(held && matches!(key, Key::Enter | Key::Escape)) {
                    let then = self.panel.key(key, down(VK_SHIFT));
                    self.follow(then);
                }
            }
            WM_CHAR => {
                // what the keys above gave comes here too, as control characters
                let held = lp & (1 << 30) != 0;
                // a held space types spaces, but presses a button once
                if let Some(c) = char::from_u32(wp as u32).filter(|c| !c.is_control() && !(held && *c == ' ' && !self.panel.typing())) {
                    let then = self.panel.typed(c.encode_utf8(&mut [0; 4]));
                    self.follow(then);
                }
            }
            WM_ACTIVATE if (wp & 0xffff) as u32 != WA_INACTIVE => {
                self.looked = Instant::now() - LOOK;
                return None;
            }
            WM_TIMER => self.turn(),
            WM_DPICHANGED => {
                self.u = scale_on(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) });
                let _ = self.draw();
            }
            WM_CLOSE => unsafe { PostQuitMessage(0) },
            _ => return None,
        }
        // hidden there is nothing to show, and a drawing could bring it up again
        if self.away.is_none() && self.panel.take_dirty() {
            let _ = self.draw();
        }
        Some(if msg == WM_SETCURSOR { 1 } else { 0 })
    }

    fn turn(&mut self) {
        self.panel.tick();
        if self.looked.elapsed() >= LOOK {
            self.look();
        }
        match &mut self.away {
            Some(Away::Going(since)) if since.elapsed() >= GONE => self.start_pick(),
            Some(Away::Picking(child)) => match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    // 1 is a pick that was cancelled
                    if !matches!(status.code(), Some(0 | 1)) {
                        let said = child.stderr.take().map(|mut e| std::io::read_to_string(&mut e).unwrap_or_default());
                        self.panel.tell(crate::last_line(&said.unwrap_or_default()));
                    }
                    self.back();
                }
                Err(e) => {
                    self.panel.tell(&e.to_string());
                    self.back();
                }
            },
            _ => {}
        }
    }

    /// Looks whether the companion runs, and for a pick made with the hotkey.
    fn look(&mut self) {
        self.looked = Instant::now();
        let mut failed = false;
        self.companions.retain_mut(|c| match c.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                failed |= status.code() == Some(2);
                false
            }
            Err(_) => false,
        });
        if failed {
            self.panel.tell("the companion could not run here");
        }
        self.panel.set_companion(Some(companion::running()));
        if !self.panel.dragging()
            && let Some(recent) = self.recent.changed()
        {
            self.panel.adopt(recent);
        }
    }

    /// A companion outlives the window, and may not be left with a pipe to it.
    fn spawn(&self, what: &[&str], stderr: Stdio) -> std::io::Result<Child> {
        // lets the overlay take the foreground, which this window has
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        Command::new(std::env::current_exe()?)
            .args(what)
            .args(&self.forward)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
    }

    fn start_pick(&mut self) {
        match self.spawn(&["pick", "--autocopy"], Stdio::piped()) {
            Ok(child) => self.away = Some(Away::Picking(child)),
            Err(e) => {
                self.panel.tell(&e.to_string());
                self.back();
            }
        }
    }

    fn back(&mut self) {
        self.away = None;
        self.look();
        self.panel.take_dirty();
        let _ = self.draw();
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }

    fn follow(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Copy(text) => {
                    if let Err(e) = super::copy(&text) {
                        self.panel.tell(&e);
                    }
                }
                Action::Paste => {
                    if let Some(text) = clipboard(self.hwnd) {
                        let then = self.panel.paste(&text);
                        self.follow(then);
                    }
                }
                Action::Pick if self.away.is_none() => {
                    unsafe {
                        ReleaseCapture();
                        // while this window still has the foreground to give away
                        AllowSetForegroundWindow(ASFW_ANY);
                        ShowWindow(self.hwnd, SW_HIDE);
                        // the desktop as it is without the window
                        DwmFlush();
                    }
                    self.away = Some(Away::Going(Instant::now()));
                }
                Action::Pick => {}
                Action::Companion => {
                    match self.spawn(&["companion"], Stdio::null()) {
                        Ok(child) => self.companions.push(child),
                        Err(e) => self.panel.tell(&e.to_string()),
                    }
                    self.looked = Instant::now() - LOOK + Duration::from_millis(150);
                }
                Action::Save => self.panel.recent.save(),
                // Windows moves it itself, from what WM_NCHITTEST says
                Action::Move => {}
                Action::Close => unsafe { PostQuitMessage(0) },
            }
        }
    }

    fn point(&self) {
        let cursor = match self.panel.cursor() {
            Cursor::Arrow => IDC_ARROW,
            Cursor::Hand => IDC_HAND,
            Cursor::Text => IDC_IBEAM,
            Cursor::Cross => IDC_CROSS,
        };
        unsafe { SetCursor(LoadCursorW(null_mut(), cursor)) };
    }

    fn draw(&mut self) -> Result<(), String> {
        let (w, h) = ((SIZE.0 * self.u) as u32, (SIZE.1 * self.u) as u32);
        let mut pm = Pixmap::new(w, h).ok_or("empty window")?;
        self.panel.draw(&mut pm, self.u);
        unsafe {
            if self.size != (w, h) {
                let bmi = bitmap_info(w, h);
                let mut bits = null_mut();
                let dib = CreateDIBSection(self.mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if dib.is_null() || bits.is_null() {
                    return Err("cannot allocate the window".into());
                }
                SelectObject(self.mem, dib);
                if !self.dib.is_null() {
                    DeleteObject(self.dib);
                }
                (self.dib, self.bits, self.size) = (dib, bits as *mut u8, (w, h));
            }
            to_bgra(pm.data(), std::slice::from_raw_parts_mut(self.bits, (w * h * 4) as usize));
            let size = windows_sys::Win32::Foundation::SIZE { cx: w as i32, cy: h as i32 };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(self.hwnd, null_mut(), null(), &size, self.mem, &src, 0, &blend, ULW_ALPHA);
        }
        Ok(())
    }
}
