//! `huepick keys`: the key reference on its own, centred on the monitor
//! with the pointer, until a key, a click or a click elsewhere.

use std::{
    mem::zeroed,
    ptr::{null, null_mut},
};

use huepick_core::{Pixmap, render};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, GetDC,
        MONITOR_DEFAULTTONEAREST, MonitorFromPoint, SelectObject,
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, MSG, PostQuitMessage, SW_SHOW,
        SetForegroundWindow, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WM_ACTIVATE, WM_CLOSE,
        WM_KEYDOWN, WM_LBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    },
};

use super::{bitmap_info, capture, instance, register_class, to_bgra, tray, wide};
use crate::Args;

const CLASS: &str = "huepick-keys";
const WA_INACTIVE: usize = 0;

pub fn run(args: &Args) -> Result<(), String> {
    super::dpi_aware();
    let (theme, fonts) = crate::theme_and_fonts(args);
    let global = tray::hotkeys();
    let rows: Vec<(&str, &str)> = global.iter().map(|(k, d)| (*k, *d)).collect();

    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
    let r = capture::rect_of(mon).ok_or("no monitor")?;
    let u = capture::scale_of(mon);
    let (lw, lh) = render::keys_size(&rows);
    let (w, h) = ((lw * u).ceil() as u32, (lh * u).ceil() as u32);
    let mut pm = Pixmap::new(w, h).ok_or("empty card")?;
    render::keys(&mut pm, 0.0, 0.0, "Anywhere, with the tray running", &rows, &theme, &fonts, &args.options(), u);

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
        let mem = CreateCompatibleDC(screen);
        let bmi = bitmap_info(w, h);
        let mut bits = null_mut();
        let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            return Err("cannot allocate the keys card".into());
        }
        SelectObject(mem, dib);
        to_bgra(pm.data(), std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize));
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
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            0
        }
        WM_ACTIVATE if wp & 0xffff == WA_INACTIVE => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
