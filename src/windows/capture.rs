//! The frozen screen: one GDI copy per monitor, taken before the overlay is
//! up. GDI sees the desktop as DWM composed it, in SDR; on an HDR monitor the
//! colours are Windows' SDR mapping of it, not the values the display shows.

use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
};

use huepick_core::Pixmap;
use windows_sys::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
            EnumDisplayMonitors, GetDC, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
        },
        UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    },
    core::BOOL,
};

use super::bitmap_info;

pub struct Monitor {
    /// Physical pixels, on the virtual desktop.
    pub rect: RECT,
    /// From `scale_of`.
    pub scale: f32,
}

/// The scale huepick draws at on a monitor: its DPI over 96, times the text
/// size from Windows' accessibility settings.
pub fn scale_of(m: HMONITOR) -> f32 {
    let (mut x, mut y) = (96u32, 96u32);
    let hr = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    let dpi = if hr < 0 { 1.0 } else { x as f32 / 96.0 };
    dpi * super::text_scale()
}

pub fn rect_of(m: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..unsafe { zeroed() } };
    (unsafe { GetMonitorInfoW(m, &mut info) } != 0).then_some(info.rcMonitor)
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        unsafe { (*(data as *mut Vec<HMONITOR>)).push(m) };
        1
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe { EnumDisplayMonitors(null_mut(), std::ptr::null(), Some(each), &mut handles as *mut _ as LPARAM) };
    handles
        .into_iter()
        .filter_map(|m| Some(Monitor { rect: rect_of(m)?, scale: scale_of(m) }))
        .collect()
}

pub fn grab(r: RECT) -> Result<Pixmap, String> {
    let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
    let mut pm = Pixmap::new(w, h).ok_or("empty monitor")?;
    unsafe {
        let screen = GetDC(null_mut());
        let mem = CreateCompatibleDC(screen);
        let bmi = bitmap_info(w, h);
        let mut bits = null_mut();
        let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(mem);
            ReleaseDC(null_mut(), screen);
            return Err("cannot allocate a screen copy".into());
        }
        let old = SelectObject(mem, dib);
        // CAPTUREBLT takes in layered windows: tooltips, menus, some app chrome
        let ok = BitBlt(mem, 0, 0, w as i32, h as i32, screen, r.left, r.top, SRCCOPY | CAPTUREBLT);
        let src = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
        for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }
        SelectObject(mem, old);
        DeleteObject(dib);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        if ok == 0 {
            return Err("cannot copy the screen".into());
        }
    }
    Ok(pm)
}
