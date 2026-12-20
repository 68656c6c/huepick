//! `huepick keys`: the key reference on its own, centred on the monitor
//! with the pointer. Dragged by any part of the card; Esc, Q or its close
//! button closes it.

use std::{
    cell::Cell,
    mem::zeroed,
    ptr::{null, null_mut},
};

use huepick_core::{
    Pixmap,
    render::{self, Region},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, GetDC,
        HDC, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, SelectObject,
    },
    UI::{
        Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE},
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowRect, HTCAPTION, HTCLIENT,
            MSG, PostMessageW, PostQuitMessage, SW_SHOW, SetForegroundWindow, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
            WM_CLOSE, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST, WS_POPUP,
        },
    },
};

use super::{bitmap_info, capture, instance, register_class, to_bgra, tray, wide};
use crate::Args;

const CLASS: &str = "huepick-keys";
const VK_Q: u16 = 0x51;
// in UI::Controls, a feature this needs nothing else from
const WM_MOUSELEAVE: u32 = 0x2a3;

thread_local! {
    /// The close button, in window pixels.
    static CLOSE: Cell<Region> = const { Cell::new((0, 0, 0, 0)) };
    /// Memory DCs of the plain and the lit card, and their size.
    static CARDS: Cell<([HDC; 2], SIZE)> = const { Cell::new(([null_mut(); 2], SIZE { cx: 0, cy: 0 })) };
    static HOVER: Cell<bool> = const { Cell::new(false) };
}

pub fn run(args: &Args) -> Result<(), String> {
    if let Some(open) = super::find(CLASS) {
        unsafe { PostMessageW(open, WM_CLOSE, 0, 0) };
        return Ok(());
    }
    super::dpi_aware();
    let (theme, fonts) = crate::theme_and_fonts(args);

    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
    let r = capture::rect_of(mon).ok_or("no monitor")?;
    let u = capture::scale_of(mon);
    let (lw, lh) = render::keys_size(Some(tray::HOTKEYS));
    let (w, h) = ((lw * u).ceil() as u32, (lh * u).ceil() as u32);
    let opt = args.options();
    // drawn once plain and once with the close button lit; hovering swaps them
    let mut cards = Vec::new();
    for hover in [false, true] {
        let mut pm = Pixmap::new(w, h).ok_or("empty card")?;
        let layout = render::keys(&mut pm, 0.0, 0.0, Some(tray::HOTKEYS), hover, &theme, &fonts, &opt, u);
        CLOSE.set(layout.close);
        cards.push(pm);
    }

    let class = wide(CLASS);
    register_class(&class, Some(wndproc));
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("huepick keys").as_ptr(),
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
        return Err("cannot create the keys window".into());
    }
    unsafe {
        let screen = GetDC(null_mut());
        let bmi = bitmap_info(w, h);
        let mut mems = [null_mut(); 2];
        for (mem, pm) in mems.iter_mut().zip(&cards) {
            *mem = CreateCompatibleDC(screen);
            let mut bits = null_mut();
            let dib = CreateDIBSection(*mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                return Err("cannot allocate the keys card".into());
            }
            SelectObject(*mem, dib);
            to_bgra(pm.data(), std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize));
        }
        CARDS.set((mems, SIZE { cx: w as i32, cy: h as i32 }));
        let mem = mems[0];
        let dst = POINT { x: r.left + (r.right - r.left - w as i32) / 2, y: r.top + (r.bottom - r.top - h as i32) / 2 };
        let size = SIZE { cx: w as i32, cy: h as i32 };
        let src = POINT { x: 0, y: 0 };
        let blend =
            BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        UpdateLayeredWindow(hwnd, screen, &dst, &size, mem, &src, 0, &blend, ULW_ALPHA);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // the whole card is a title bar, so Windows moves it; the close button is not
        WM_NCHITTEST => {
            let mut r: RECT = unsafe { zeroed() };
            unsafe { GetWindowRect(hwnd, &mut r) };
            let (x, y) = ((lp & 0xffff) as i16 as i32 - r.left, ((lp >> 16) & 0xffff) as i16 as i32 - r.top);
            let c = CLOSE.get();
            let on_close = x >= c.0 && y >= c.1 && x < c.0 + c.2 && y < c.1 + c.3;
            (if on_close { HTCLIENT } else { HTCAPTION }) as LRESULT
        }
        WM_NCLBUTTONDBLCLK => 0,
        // only the close button is client area
        WM_MOUSEMOVE => {
            if !HOVER.get() {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                unsafe { TrackMouseEvent(&mut t) };
                show(hwnd, true);
            }
            0
        }
        WM_MOUSELEAVE => {
            show(hwnd, false);
            0
        }
        WM_LBUTTONUP | WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            0
        }
        WM_KEYDOWN if matches!(wp as u16, VK_ESCAPE | VK_Q) => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Puts up the plain or the lit card where the window is now.
fn show(hwnd: HWND, hover: bool) {
    HOVER.set(hover);
    let (mems, size) = CARDS.get();
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    unsafe { UpdateLayeredWindow(hwnd, null_mut(), null(), &size, mems[hover as usize], &src, 0, &blend, ULW_ALPHA) };
}
