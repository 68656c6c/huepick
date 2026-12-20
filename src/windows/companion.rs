//! Companion mode: a click-through layered window by the pointer naming the
//! colour under it. A low-level mouse hook has the window moved as the pointer
//! moves, so it keeps up at any refresh rate; a worker thread reads the pixel
//! under the pointer, since a screen read can stall for a frame, and the chip
//! is drawn again only when that colour changes. The window is kept out of
//! screen captures so it never reads itself.

use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    time::Duration,
};

use huepick_core::{
    Pixmap,
    render::{self, CHIP, Options},
    theme::{Fonts, Theme},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
        GetDC, GetPixel, HBITMAP, HDC, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, ReleaseDC, SelectObject,
    },
    UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
        MSG, MSLLHOOKSTRUCT, PostMessageW, PostQuitMessage, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowDisplayAffinity, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
        ULW_ALPHA, UnhookWindowsHookEx, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WH_MOUSE_LL, WM_APP, WM_CLOSE,
        WM_MOUSEMOVE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    },
};

use super::{bitmap_info, capture, instance, register_class, to_bgra, wide};
use crate::Args;

/// The tray and a second run find the running companion by this class.
pub const CLASS: &str = "huepick-companion";
/// Gap between the pointer and the chip, in logical pixels.
const OFFSET: f32 = 20.0;
/// Pixel reads while the pointer moves, and while it rests (for content that
/// changes on its own).
const READ_MOVING: Duration = Duration::from_millis(16);
const READ_RESTING: Duration = Duration::from_millis(250);
const CLR_INVALID: u32 = 0xffff_ffff;
/// From the reader: the colour under the pointer, as a COLORREF in wparam.
const WM_COLOUR: u32 = WM_APP + 1;

static STOP: AtomicBool = AtomicBool::new(false);
/// From the hook: the pointer moved; the newest position is in `POINTER`.
const WM_MOVED: u32 = WM_APP + 2;
static POINTER: AtomicU64 = AtomicU64::new(0);
static MOVE_POSTED: AtomicBool = AtomicBool::new(false);
static CHIP_HWND: AtomicUsize = AtomicUsize::new(0);

struct Chip {
    hwnd: HWND,
    screen: HDC,
    mem: HDC,
    dib: HBITMAP,
    bits: *mut u8,
    size: (u32, u32),
    theme: Theme,
    fonts: Fonts,
    opt: Options,
    colour: Option<[u8; 3]>,
    /// Colour and scale of what the bitmap holds.
    drawn: Option<([u8; 3], u32)>,
    shown: bool,
}

thread_local! {
    static CHIP_STATE: RefCell<Option<Chip>> = const { RefCell::new(None) };
}

pub fn running() -> bool {
    !unsafe { FindWindowW(wide(CLASS).as_ptr(), null()) }.is_null()
}

/// Starts companion mode, or stops it when it already runs, so one hotkey or
/// command toggles it.
pub fn toggle(args: &Args) -> Result<(), String> {
    let other = unsafe { FindWindowW(wide(CLASS).as_ptr(), null()) };
    if !other.is_null() {
        unsafe { PostMessageW(other, WM_CLOSE, 0, 0) };
        eprintln!("huepick: companion stopped");
        return Ok(());
    }
    run(args)
}

fn run(args: &Args) -> Result<(), String> {
    super::dpi_aware();
    let (theme, fonts) = crate::theme_and_fonts(args);
    let class = wide(CLASS);
    register_class(&class, Some(wndproc));
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            wide("huepick companion").as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        )
    };
    if hwnd.is_null() {
        return Err("cannot create the companion window".into());
    }
    // Windows 10 2004 and later; older ones still work, the chip is never under the pointer
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
    let screen = unsafe { GetDC(null_mut()) };
    let chip = Chip {
        hwnd,
        screen,
        mem: unsafe { CreateCompatibleDC(screen) },
        dib: null_mut(),
        bits: null_mut(),
        size: (0, 0),
        theme,
        fonts,
        opt: args.options(),
        colour: None,
        drawn: None,
        shown: false,
    };
    CHIP_STATE.with(|s| *s.borrow_mut() = Some(chip));

    CHIP_HWND.store(hwnd as usize, Ordering::Relaxed);
    let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), instance(), 0) };
    if hook.is_null() {
        return Err("cannot watch the pointer".into());
    }
    let target = hwnd as usize;
    let reader = std::thread::spawn(move || read_loop(target as HWND));
    eprintln!("huepick: companion on; run it again to stop");
    super::debug_objects("companion up");
    unsafe {
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UnhookWindowsHookEx(hook);
    }
    STOP.store(true, Ordering::Relaxed);
    let _ = reader.join();
    super::debug_objects("companion done");
    CHIP_STATE.with(|s| s.borrow_mut().take());
    Ok(())
}

/// Reads the pixel under the pointer and hands it over when it changes. Off
/// the window's thread: GetPixel on the screen waits for the compositor.
fn read_loop(hwnd: HWND) {
    let screen = unsafe { GetDC(null_mut()) };
    let mut last_pos = None;
    let mut last = CLR_INVALID;
    while !STOP.load(Ordering::Relaxed) {
        let mut p = POINT { x: 0, y: 0 };
        // fails on the secure desktop (UAC, lock screen)
        let moving = if unsafe { GetCursorPos(&mut p) } != 0 {
            let c = unsafe { GetPixel(screen, p.x, p.y) };
            if c != CLR_INVALID && c != last {
                last = c;
                unsafe { PostMessageW(hwnd, WM_COLOUR, c as usize, 0) };
            }
            let moved = last_pos != Some((p.x, p.y));
            last_pos = Some((p.x, p.y));
            moved
        } else {
            false
        };
        std::thread::sleep(if moving { READ_MOVING } else { READ_RESTING });
    }
    unsafe { ReleaseDC(null_mut(), screen) };
}

/// Input for the whole desktop waits while a low-level hook runs, so it only
/// notes the position and posts one message; the window moves after.
unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && wp as u32 == WM_MOUSEMOVE {
        let p = unsafe { (*(lp as *const MSLLHOOKSTRUCT)).pt };
        POINTER.store(((p.x as u32 as u64) << 32) | p.y as u32 as u64, Ordering::Relaxed);
        if !MOVE_POSTED.swap(true, Ordering::Relaxed) {
            unsafe { PostMessageW(CHIP_HWND.load(Ordering::Relaxed) as HWND, WM_MOVED, 0, 0) };
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOVED => {
            MOVE_POSTED.store(false, Ordering::Relaxed);
            let v = POINTER.load(Ordering::Relaxed);
            let p = POINT { x: (v >> 32) as u32 as i32, y: v as u32 as i32 };
            CHIP_STATE.with(|s| {
                if let Ok(mut g) = s.try_borrow_mut() {
                    if let Some(chip) = g.as_mut() {
                        chip.follow(p);
                    }
                }
            });
            0
        }
        WM_COLOUR => {
            let c = wp as u32;
            CHIP_STATE.with(|s| {
                if let Ok(mut g) = s.try_borrow_mut() {
                    if let Some(chip) = g.as_mut() {
                        // 0x00BBGGRR
                        chip.colour = Some([c as u8, (c >> 8) as u8, (c >> 16) as u8]);
                        let mut p = POINT { x: 0, y: 0 };
                        if unsafe { GetCursorPos(&mut p) } != 0 {
                            chip.follow(p);
                        }
                    }
                }
            });
            0
        }
        WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Where the chip of `w` × `h` goes for the pointer at `p`: below right,
/// flipped away from the monitor's edges.
fn place(p: POINT, w: i32, h: i32, off: i32, r: RECT) -> POINT {
    let mut left = p.x + off;
    if left + w > r.right {
        left = p.x - off - w;
    }
    let mut top = p.y + off;
    if top + h > r.bottom {
        top = p.y - off - h;
    }
    POINT { x: left.max(r.left), y: top.max(r.top) }
}

impl Chip {
    /// Moves the chip to the pointer, drawing it again only when the colour
    /// or the monitor's scale changed.
    fn follow(&mut self, p: POINT) {
        let Some(colour) = self.colour else { return };
        let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
        let Some(r) = capture::rect_of(mon) else { return };
        let u = capture::scale_of(mon);
        let (w, h) = ((CHIP.0 * u).round() as u32, (CHIP.1 * u).round() as u32);
        let dst = place(p, w as i32, h as i32, (OFFSET * u) as i32, r);
        let key = (colour, (u * 100.0) as u32);
        if self.drawn == Some(key) {
            unsafe { SetWindowPos(self.hwnd, null_mut(), dst.x, dst.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            return;
        }
        if !self.ensure_bitmap(w, h) {
            return;
        }
        let mut pm = Pixmap::new(w, h).unwrap();
        render::chip(&mut pm, colour, &self.theme, &self.fonts, &self.opt, u);
        let bits = unsafe { std::slice::from_raw_parts_mut(self.bits, (w * h * 4) as usize) };
        to_bgra(pm.data(), bits);
        self.drawn = Some(key);
        let size = SIZE { cx: w as i32, cy: h as i32 };
        let src = POINT { x: 0, y: 0 };
        let blend =
            BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe {
            UpdateLayeredWindow(self.hwnd, self.screen, &dst, &size, self.mem, &src, 0, &blend, ULW_ALPHA);
            if !self.shown {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.shown = true;
            }
        }
    }

    fn ensure_bitmap(&mut self, w: u32, h: u32) -> bool {
        if self.size == (w, h) && !self.dib.is_null() {
            return true;
        }
        let bmi = bitmap_info(w, h);
        let mut bits = null_mut();
        let dib = unsafe { CreateDIBSection(self.mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
        if dib.is_null() || bits.is_null() {
            return false;
        }
        unsafe {
            SelectObject(self.mem, dib);
            if !self.dib.is_null() {
                DeleteObject(self.dib);
            }
        }
        self.dib = dib;
        self.bits = bits.cast();
        self.size = (w, h);
        true
    }
}
