//! The picker: a borderless topmost window on each monitor showing that
//! monitor's frozen copy, drawn by the shared renderer.

use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
};

use huepick_core::{
    Pixmap,
    colour::{CopyFormat, Vision},
    render::{self, Frame, Options, Region, Selection},
    resize,
    theme::{Fonts, Theme},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, EndPaint, HDC, InvalidateRect, PAINTSTRUCT,
        SRCCOPY, SelectObject,
    },
    UI::{
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SPACE, VK_TAB},
        WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, MSG,
            PostQuitMessage, SW_SHOW, SetCursor, SetForegroundWindow, ShowWindow, TranslateMessage, WM_CLOSE,
            WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
            WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_CHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        },
    },
};

use super::{bitmap_info, capture, instance, register_class, to_bgra, wide};
use crate::Args;

const CLASS: &str = "huepick-overlay";
const WHEEL_NOTCH: i32 = 120;
const VK_Q: u16 = 0x51;

struct Win {
    hwnd: HWND,
    /// Top left of the monitor on the virtual desktop.
    origin: (i32, i32),
    shot: Pixmap,
    view: Pixmap,
    dimmed: Pixmap,
    view_mode: Vision,
    out: Pixmap,
    /// The frame as BGRA in a DIB section, so a region can be blitted on its own.
    mem: HDC,
    bits: *mut u8,
    /// Regions converted but not yet on screen.
    pending: Vec<RECT>,
    u: f32,
    sel: Option<Selection>,
    dirty: bool,
    /// Regions the last frame drew over the background; None until a full frame.
    drawn: Option<Vec<Region>>,
    had_sel: bool,
}

struct State {
    wins: Vec<Win>,
    theme: Theme,
    fonts: Fonts,
    opt: Options,
    hover_size: u32,
    wheel: i32,
    active: Option<usize>,
    dragging: bool,
    /// The left press closed the key card or a right press dropped the drag;
    /// the left release then picks nothing.
    skip_release: bool,
    /// A right press with no drag: leave on its release, so the release does
    /// not reach the window underneath.
    cancel_on_release: bool,
    picked: Option<[u8; 3]>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub fn run(args: &Args) -> Result<Option<([u8; 3], CopyFormat)>, String> {
    if !super::first_of("pick") {
        return Ok(None);
    }
    super::dpi_aware();
    let (theme, fonts) = crate::theme_and_fonts(args);
    let monitors = capture::monitors();
    if monitors.is_empty() {
        return Err("no monitors".into());
    }
    // every monitor before anything of ours is on screen
    let shots = monitors.iter().map(|m| capture::grab(m.rect)).collect::<Result<Vec<_>, _>>()?;

    let class = wide(CLASS);
    register_class(&class, Some(wndproc));
    let mut opt = args.options();
    // the first pick ever opens with the keys up
    opt.keys = huepick_core::first_time("seen-keys");
    let mut wins = Vec::new();
    for (m, shot) in monitors.iter().zip(shots) {
        let r = m.rect;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                wide("huepick").as_ptr(),
                WS_POPUP,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                null_mut(),
                null_mut(),
                instance(),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err("cannot create the overlay window".into());
        }
        let (w, h) = (shot.width(), shot.height());
        let view = render::filter_frame(&shot, opt.vision, opt.severity);
        let (mem, bits) = unsafe {
            let mem = CreateCompatibleDC(null_mut());
            let bmi = bitmap_info(w, h);
            let mut bits = null_mut();
            let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                return Err("cannot allocate the overlay".into());
            }
            SelectObject(mem, dib);
            (mem, bits as *mut u8)
        };
        wins.push(Win {
            hwnd,
            origin: (r.left, r.top),
            dimmed: render::dim_frame(&view, &theme),
            view,
            view_mode: opt.vision,
            out: Pixmap::new(w, h).unwrap(),
            mem,
            bits,
            pending: Vec::new(),
            u: m.scale,
            sel: None,
            dirty: true,
            drawn: None,
            had_sel: false,
            shot,
        });
    }

    let mut st = State { wins, theme, fonts, opt, hover_size: 1, wheel: 0, active: None, dragging: false, skip_release: false, cancel_on_release: false, picked: None };
    // no motion arrives until the pointer moves, so start where it is
    let mut p = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut p) } != 0 {
        if let Some(i) = st.wins.iter().position(|w| {
            let (x, y) = (p.x - w.origin.0, p.y - w.origin.1);
            x >= 0 && y >= 0 && (x as u32) < w.shot.width() && (y as u32) < w.shot.height()
        }) {
            let w = &mut st.wins[i];
            w.sel = Some(Selection { cursor: ((p.x - w.origin.0) as f32, (p.y - w.origin.1) as f32), anchor: None, hover_size: 1 });
            st.active = Some(i);
        }
    }
    for i in 0..st.wins.len() {
        st.flush(i);
    }
    let hwnds: Vec<HWND> = st.wins.iter().map(|w| w.hwnd).collect();
    let focus = hwnds[st.active.unwrap_or(0)];
    super::debug_objects("picker up");
    STATE.with(|s| *s.borrow_mut() = Some(st));

    unsafe {
        for &h in &hwnds {
            ShowWindow(h, SW_SHOW);
        }
        SetForegroundWindow(focus);
        SetFocus(focus);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let st = STATE.with(|s| s.borrow_mut().take());
    super::debug_objects("picker done");
    // to the window that started this pick
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    for h in hwnds {
        unsafe { DestroyWindow(h) };
    }
    Ok(st.and_then(|s| s.picked.map(|c| (c, s.opt.copy))))
}

fn point(lp: LPARAM) -> (f32, f32) {
    ((lp & 0xffff) as u16 as i16 as f32, ((lp >> 16) & 0xffff) as u16 as i16 as f32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // A call made while handling a message can send another one straight
    // back (ReleaseCapture does); that one gets the default handling.
    let handled = STATE.with(|s| {
        let mut g = s.try_borrow_mut().ok()?;
        g.as_mut()?.handle(hwnd, msg, wp, lp)
    });
    match handled {
        Some(r) => r,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

impl State {
    fn handle(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let i = self.wins.iter().position(|w| w.hwnd == hwnd)?;
        match msg {
            WM_SETCURSOR => {
                // our own reticle marks the pixel; the arrow would hide it
                unsafe { SetCursor(null_mut()) };
                Some(1)
            }
            WM_ERASEBKGND => Some(1),
            // keep the size it was made with: it already is the monitor's, in physical pixels
            WM_DPICHANGED => Some(0),
            WM_PAINT => {
                self.paint(i);
                Some(0)
            }
            WM_MOUSEMOVE => {
                let p = point(lp);
                let hover = self.opt.keys && render::overlay_keys_layout(self.wins[i].out.width(), self.wins[i].u).on_close(p.0, p.1);
                if hover != self.opt.keys_hover {
                    self.opt.keys_hover = hover;
                    for j in 0..self.wins.len() {
                        self.invalidate(j);
                    }
                }
                self.hover(i, p);
                Some(0)
            }
            WM_LBUTTONDOWN => {
                let p = point(lp);
                if self.opt.keys && render::overlay_keys_layout(self.wins[i].out.width(), self.wins[i].u).on_close(p.0, p.1) {
                    self.opt.keys = false;
                    self.opt.keys_hover = false;
                    self.skip_release = true;
                    for j in 0..self.wins.len() {
                        self.invalidate(j);
                    }
                    return Some(0);
                }
                self.hover(i, p);
                if let Some(sel) = &mut self.wins[i].sel {
                    sel.anchor = Some(p);
                    self.dragging = true;
                    unsafe { SetCapture(hwnd) };
                }
                Some(0)
            }
            WM_LBUTTONUP => {
                self.dragging = false;
                unsafe { ReleaseCapture() };
                if std::mem::take(&mut self.skip_release) {
                    return Some(0);
                }
                // of a press made before the picker was up, on the button that started it
                if self.wins[i].sel.as_ref().is_none_or(|s| s.anchor.is_none()) {
                    return Some(0);
                }
                let p = point(lp);
                if let Some(sel) = &mut self.wins[i].sel {
                    sel.cursor = p;
                }
                self.finish(i);
                Some(0)
            }
            WM_RBUTTONDOWN => {
                // drop a drag in progress, or leave when there is none
                match &mut self.wins[i].sel {
                    Some(sel) if sel.anchor.is_some() => {
                        sel.anchor = None;
                        self.dragging = false;
                        self.skip_release = true;
                        self.invalidate(i);
                    }
                    _ => self.cancel_on_release = true,
                }
                Some(0)
            }
            WM_RBUTTONUP => {
                if self.cancel_on_release {
                    unsafe { PostQuitMessage(0) };
                }
                Some(0)
            }
            WM_MOUSEWHEEL => {
                // touchpads send fractions of a notch; collect them
                self.wheel += ((wp >> 16) & 0xffff) as u16 as i16 as i32;
                let steps = self.wheel / WHEEL_NOTCH;
                self.wheel -= steps * WHEEL_NOTCH;
                if steps != 0 {
                    for _ in 0..steps.unsigned_abs() {
                        self.hover_size = resize(self.hover_size, steps > 0);
                    }
                    if let Some(a) = self.active {
                        if let Some(sel) = &mut self.wins[a].sel {
                            sel.hover_size = self.hover_size;
                        }
                        self.invalidate(a);
                    }
                }
                Some(0)
            }
            WM_KEYDOWN => {
                match wp as u16 {
                    VK_ESCAPE if self.opt.keys => {
                        self.opt.keys = false;
                        for j in 0..self.wins.len() {
                            self.invalidate(j);
                        }
                    }
                    VK_ESCAPE | VK_Q => unsafe { PostQuitMessage(0) },
                    // bit 30 marks a held key repeating
                    VK_TAB if lp & (1 << 30) == 0 => {
                        self.opt.copy = self.opt.copy.next();
                        self.opt.copy.save();
                        for j in 0..self.wins.len() {
                            self.invalidate(j);
                        }
                    }
                    // not one held since before the picker was up
                    VK_RETURN | VK_SPACE if lp & (1 << 30) == 0 => {
                        if let Some(j) = self.wins.iter().position(|w| w.sel.is_some()) {
                            self.finish(j);
                        }
                    }
                    _ => {}
                }
                Some(0)
            }
            // Alt changes the view; handled here so it does not open the
            // window menu.
            WM_SYSKEYDOWN if wp as u16 == VK_MENU => {
                if lp & (1 << 30) == 0 {
                    self.opt.vision = self.opt.vision.next();
                    for j in 0..self.wins.len() {
                        self.invalidate(j);
                    }
                }
                Some(0)
            }
            WM_SYSKEYUP if wp as u16 == VK_MENU => Some(0),
            WM_CHAR if wp == b'?' as usize => {
                self.opt.keys = !self.opt.keys;
                for j in 0..self.wins.len() {
                    self.invalidate(j);
                }
                Some(0)
            }
            WM_CLOSE => {
                unsafe { PostQuitMessage(0) };
                Some(0)
            }
            _ => None,
        }
    }

    fn hover(&mut self, i: usize, p: (f32, f32)) {
        if !self.dragging && self.active != Some(i) {
            if let Some(j) = self.active {
                self.wins[j].sel = None;
                self.invalidate(j);
            }
            self.active = Some(i);
        }
        let hs = self.hover_size;
        let sel = self.wins[i].sel.get_or_insert(Selection { cursor: p, anchor: None, hover_size: hs });
        sel.cursor = p;
        self.invalidate(i);
    }

    /// Marks a window for redrawing. The drawing waits for WM_PAINT, which
    /// Windows sends only once input is drained, so a fast mouse costs one
    /// frame per paint instead of one per event.
    fn invalidate(&mut self, i: usize) {
        let w = &mut self.wins[i];
        w.dirty = true;
        let r = RECT { left: 0, top: 0, right: 1, bottom: 1 };
        unsafe { InvalidateRect(w.hwnd, &r, 0) };
    }

    /// Draws a window that changed. Only the regions the old and new frame drew
    /// over are converted and blitted, not the whole monitor.
    fn flush(&mut self, i: usize) {
        let w = &mut self.wins[i];
        if !w.dirty {
            return;
        }
        w.dirty = false;
        if w.view_mode != self.opt.vision {
            w.view = render::filter_frame(&w.shot, self.opt.vision, self.opt.severity);
            w.dimmed = render::dim_frame(&w.view, &self.theme);
            w.view_mode = self.opt.vision;
            w.drawn = None;
        }
        let fr = Frame { base: &w.view, dimmed: &w.dimmed, truth: &w.shot, sel: w.sel, u: w.u };
        let prev = w.drawn.take().filter(|_| w.had_sel == w.sel.is_some());
        let (width, height) = (w.out.width() as i32, w.out.height() as i32);
        let drawn = match &prev {
            Some(p) => render::render_over(&mut w.out, p, &fr, &self.theme, &self.fonts, &self.opt),
            None => render::render(&mut w.out, &fr, &self.theme, &self.fonts, &self.opt),
        };
        let damage: Vec<Region> = match prev {
            Some(p) => p.into_iter().chain(drawn.iter().copied()).collect(),
            None => vec![(0, 0, width, height)],
        };
        for (x, y, rw, rh) in damage {
            let (x0, y0) = (x.clamp(0, width), y.clamp(0, height));
            let (x1, y1) = ((x + rw).clamp(0, width), (y + rh).clamp(0, height));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let stride = width as usize * 4;
            let bgra = unsafe { std::slice::from_raw_parts_mut(w.bits, stride * height as usize) };
            for row in y0 as usize..y1 as usize {
                let span = row * stride + x0 as usize * 4..row * stride + x1 as usize * 4;
                to_bgra(&w.out.data()[span.clone()], &mut bgra[span]);
            }
            let r = RECT { left: x0, top: y0, right: x1, bottom: y1 };
            unsafe { InvalidateRect(w.hwnd, &r, 0) };
            w.pending.push(r);
        }
        w.drawn = Some(drawn);
        w.had_sel = w.sel.is_some();
    }

    fn paint(&mut self, i: usize) {
        self.flush(i);
        let w = &mut self.wins[i];
        unsafe {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(w.hwnd, &mut ps);
            let mut regions = std::mem::take(&mut w.pending);
            if regions.is_empty() {
                // uncovered or first shown: Windows asks for what it lost
                regions.push(ps.rcPaint);
            }
            for r in regions {
                BitBlt(hdc, r.left, r.top, r.right - r.left, r.bottom - r.top, w.mem, r.left, r.top, SRCCOPY);
            }
            EndPaint(w.hwnd, &ps);
        }
    }

    fn finish(&mut self, i: usize) {
        if let Some(sel) = self.wins[i].sel {
            self.picked = Some(render::sample(&self.wins[i].shot, &sel).colour);
        }
        unsafe { PostQuitMessage(0) };
    }
}
