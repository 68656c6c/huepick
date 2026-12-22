mod capture;
mod companion;
mod keys;
mod pick;
mod tray;
mod window;

use std::{
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::OnceLock,
};

use huepick_core::theme::Theme;
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, GlobalFree, HINSTANCE, HWND},
    Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER},
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        LibraryLoader::GetModuleHandleW,
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
        Threading::CreateMutexW,
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, FindWindowW, HWND_MESSAGE, IDC_ARROW, LoadCursorW, RegisterClassW, WNDCLASSW,
            WNDPROC,
        },
    },
};

pub use companion::toggle as companion;
pub use keys::run as keys;
pub use tray::HOTKEYS as KEYS;
pub use pick::run as pick;
pub use tray::run as tray;
pub use window::run as window;

const CF_UNICODETEXT: u32 = 13;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(null()) }
}

fn register_class(name: &[u16], proc: WNDPROC) {
    let wc = WNDCLASSW {
        lpfnWndProc: proc,
        hInstance: instance(),
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        lpszClassName: name.as_ptr(),
        ..unsafe { zeroed() }
    };
    unsafe { RegisterClassW(&wc) };
}

/// Window and capture coordinates in physical pixels on every monitor, so a
/// mixed-DPI desktop needs no conversion between them.
fn dpi_aware() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// A top-down 32-bit BGRA bitmap header.
fn bitmap_info(w: u32, h: u32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB as _,
            ..unsafe { zeroed() }
        },
        ..unsafe { zeroed() }
    }
}

/// tiny-skia's premultiplied RGBA to GDI's premultiplied BGRA.
fn to_bgra(src: &[u8], dst: &mut [u8]) {
    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
}

fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
    let (key, value) = (wide(key), wide(value));
    let mut buf = [0u16; 520];
    let mut len = (buf.len() * 2) as u32;
    let err = unsafe {
        RegGetValueW(root, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut len)
    };
    if err != 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn reg_dword(root: HKEY, key: &str, value: &str) -> Option<u32> {
    let (key, value) = (wide(key), wide(value));
    let mut v = 0u32;
    let mut len = 4u32;
    let err = unsafe {
        RegGetValueW(root, key.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&mut v as *mut u32).cast(), &mut len)
    };
    (err == 0).then_some(v)
}

const FONTS_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts";

/// Looks the family up in the registry's font list: per-user installs give a
/// full path, system ones a file in %WINDIR%\Fonts. A variable font has one
/// entry for every weight, which `Fonts::load` then sets.
pub fn find_font(family: &str, bold: bool) -> Option<PathBuf> {
    let styles: &[&str] = if bold { &[" Semibold", " Bold", "", " Regular"] } else { &["", " Regular"] };
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    for style in styles {
        for kind in ["TrueType", "OpenType"] {
            let name = format!("{family}{style} ({kind})");
            for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
                if let Some(file) = reg_string(root, FONTS_KEY, &name) {
                    let p = PathBuf::from(&file);
                    let p = if p.is_absolute() { p } else { dir.join(p) };
                    if p.exists() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// The built-in palette for the system's light or dark app mode, with the
/// Windows accent colour as primary. A theme file still overrides it.
pub fn base_theme() -> Theme {
    let personalize = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let light = reg_dword(HKEY_CURRENT_USER, personalize, "AppsUseLightTheme") == Some(1);
    let mut t = if light { Theme::light() } else { Theme::default() };
    // 0xAABBGGRR
    if let Some(abgr) = reg_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\DWM", "AccentColor") {
        let c = [abgr as u8, (abgr >> 8) as u8, (abgr >> 16) as u8];
        t.primary = c;
        let l = huepick_core::oklab::rgb_to_oklab(c)[0];
        t.on_primary = if l > 0.6 { [0, 0, 0] } else { [0xff, 0xff, 0xff] };
    }
    t
}

pub fn copy(text: &str) -> Result<(), String> {
    let w = wide(text);
    unsafe {
        // SetClipboardData fails while the clipboard has no owner window
        let owner: HWND = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            instance(),
            null(),
        );
        // another program may be looking at it just now
        let open = (0..10).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            OpenClipboard(owner) != 0
        });
        if !open {
            DestroyWindow(owner);
            return Err("another program holds the clipboard".into());
        }
        EmptyClipboard();
        let mut copied = false;
        let mem = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let p = GlobalLock(mem) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            GlobalUnlock(mem);
            copied = !SetClipboardData(CF_UNICODETEXT, mem).is_null();
            if !copied {
                GlobalFree(mem);
            }
        }
        CloseClipboard();
        DestroyWindow(owner);
        if copied { Ok(()) } else { Err("Windows did not take the copy".into()) }
    }
}

/// The binary is a GUI program, so a double click opens no console; run from
/// a terminal it borrows that terminal's console for its output. False when
/// there is no parent console. Output that is redirected keeps its handle.
pub fn attach_console() -> bool {
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle},
    };
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return false;
    }
    for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        let h = unsafe { GetStdHandle(which) };
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            let con = unsafe {
                CreateFileW(
                    wide("CONOUT$").as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    0,
                    null_mut(),
                )
            };
            if con != INVALID_HANDLE_VALUE {
                unsafe { SetStdHandle(which, con) };
            }
        }
    }
    true
}

/// GDI and USER objects this process holds. With HUEPICK_DEBUG set, the
/// picker and the companion print them at the start and the end, so a
/// leak per frame shows as a growing count.
fn gui_objects() -> (u32, u32) {
    use windows_sys::Win32::System::Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources};
    unsafe { (GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS), GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS)) }
}

fn debug_objects(when: &str) {
    if std::env::var_os("HUEPICK_DEBUG").is_some() {
        let (gdi, user) = gui_objects();
        eprintln!("huepick: {when}: {gdi} GDI objects, {user} USER objects");
    }
}

/// Windows' "Text size" (100 to 225 %), times 1.2: at 100 % scale the card
/// otherwise reads smaller than the rest of Windows.
pub fn text_scale() -> f32 {
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(|| {
        let text = reg_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Accessibility", "TextScaleFactor").unwrap_or(100);
        1.2 * text.clamp(100, 225) as f32 / 100.0
    })
}

/// True for the first process of `role` in this session; the mutex lives as
/// long as the process does.
fn first_of(role: &str) -> bool {
    let name = wide(&format!(r"Local\huepick-{role}"));
    let h = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    !h.is_null() && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS
}

/// The window of another huepick process, by its class.
fn find(class: &str) -> Option<HWND> {
    let h = unsafe { FindWindowW(wide(class).as_ptr(), null()) };
    (!h.is_null()).then_some(h)
}
