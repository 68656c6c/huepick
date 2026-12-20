//! Companion mode: a click-through layered window by the pointer naming the
//! colour under it. The pointer comes from GetCursorPos and the colour from one
//! screen pixel, polled on a timer; the window is kept out of screen captures
//! so it never reads itself.

use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use huepick_core::{
    Pixmap,
    render::{self, CHIP, Options},
    theme::{Fonts, Theme},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
        GetDC, GetPixel, HBITMAP, HDC, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, SelectObject,
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, MSG, PostMessageW,
        PostQuitMessage, SW_SHOWNOACTIVATE, SetTimer, SetWindowDisplayAffinity, ShowWindow, TranslateMessage,
        ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WM_CLOSE, WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    },
};

use super::{bitmap_info, capture, instance, register_class, to_bgra, wide};
use crate::Args;

/// The tray and a second run find the running companion by this class.
pub const CLASS: &str = "huepick-companion";
/// Gap between the pointer and the chip, in logical pixels.
const OFFSET: f32 = 20.0;
const TICK_MS: u32 = 30;
/// While the pointer rests, the colour under it is read again this often, for
/// content that changes on its own.
const REFRESH: Duration = Duration::from_millis(750);
const CLR_INVALID: u32 = 0xffff_ffff;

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
    pos: Option<(i32, i32)>,
    last_read: Instant,
    colour: Option<[u8; 3]>,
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
    unsafe {
        // Windows 10 2004 and later; older ones still work, the chip is never under the pointer
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        SetTimer(hwnd, 1, TICK_MS, None);
    }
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
        pos: None,
        last_read: Instant::now() - REFRESH,
        colour: None,
        drawn: None,
        shown: false,
    };
    CHIP_STATE.with(|s| *s.borrow_mut() = Some(chip));
    eprintln!("huepick: companion on; run it again to stop");
    unsafe {
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    CHIP_STATE.with(|s| s.borrow_mut().take());
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            CHIP_STATE.with(|s| {
                if let Ok(mut g) = s.try_borrow_mut() {
                    if let Some(c) = g.as_mut() {
                        c.tick();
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

impl Chip {
    fn tick(&mut self) {
        let mut p = POINT { x: 0, y: 0 };
        // fails on the secure desktop (UAC, lock screen)
        if unsafe { GetCursorPos(&mut p) } == 0 {
            return;
        }
        let moved = self.pos != Some((p.x, p.y));
        if moved || self.last_read.elapsed() >= REFRESH {
            let c = unsafe { GetPixel(self.screen, p.x, p.y) };
            if c != CLR_INVALID {
                // 0x00BBGGRR
                self.colour = Some([c as u8, (c >> 8) as u8, (c >> 16) as u8]);
            }
            self.last_read = Instant::now();
        }
        let Some(colour) = self.colour else { return };
        let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
        let u = capture::scale_of(mon);
        let key = (colour, (u * 100.0) as u32);
        if !moved && self.drawn == Some(key) {
            return;
        }
        self.pos = Some((p.x, p.y));
        let (w, h) = ((CHIP.0 * u).round() as u32, (CHIP.1 * u).round() as u32);
        if self.drawn != Some(key) {
            if !self.ensure_bitmap(w, h) {
                return;
            }
            let mut pm = Pixmap::new(w, h).unwrap();
            render::chip(&mut pm, colour, &self.theme, &self.fonts, &self.opt, u);
            let dst = unsafe { std::slice::from_raw_parts_mut(self.bits, (w * h * 4) as usize) };
            to_bgra(pm.data(), dst);
            self.drawn = Some(key);
        }
        let Some(r) = capture::rect_of(mon) else { return };
        let off = (OFFSET * u) as i32;
        let (w, h) = (w as i32, h as i32);
        let mut left = p.x + off;
        if left + w > r.right {
            left = p.x - off - w;
        }
        let mut top = p.y + off;
        if top + h > r.bottom {
            top = p.y - off - h;
        }
        let dst = POINT { x: left.max(r.left), y: top.max(r.top) };
        let size = SIZE { cx: w, cy: h };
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
