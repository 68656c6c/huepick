//! The calls the app makes, as `Native.kt` declares them. Nothing is decided
//! here: each one reads its arguments, asks `Picker`, and hands the answer
//! back. A panic must not cross into Java, so each is caught and answered
//! with nothing.

use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, OnceLock},
};

use huepick_core::{PixmapMut, PixmapRef, colour::CopyFormat, render::Selection, theme};
use jni::{
    JNIEnv,
    objects::{JByteBuffer, JClass, JIntArray, JObject, JObjectArray},
    sys::{jboolean, jfloat, jint},
};

use crate::{Picker, card_extent, card_margin, filtered, unpacked};

fn picker() -> &'static Mutex<Picker> {
    static PICKER: OnceLock<Mutex<Picker>> = OnceLock::new();
    PICKER.get_or_init(|| Mutex::new(Picker::new()))
}

#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    width: u32,
    height: u32,
    stride: u32,
    format: i32,
    flags: u32,
}

const RGBA_8888: i32 = 1;

#[link(name = "jnigraphics")]
unsafe extern "C" {
    fn AndroidBitmap_getInfo(env: *mut c_void, bitmap: *mut c_void, info: *mut BitmapInfo) -> i32;
    fn AndroidBitmap_lockPixels(env: *mut c_void, bitmap: *mut c_void, pixels: *mut *mut c_void) -> i32;
    fn AndroidBitmap_unlockPixels(env: *mut c_void, bitmap: *mut c_void) -> i32;
}

/// An Android bitmap's pixels, held still until this is dropped. Only
/// `ARGB_8888` without padding between rows is taken: in memory that is the
/// premultiplied RGBA the core draws in.
struct Locked {
    env: *mut c_void,
    bitmap: *mut c_void,
    pixels: *mut u8,
    width: u32,
    height: u32,
}

impl Locked {
    fn new(env: &JNIEnv, bitmap: &JObject) -> Option<Locked> {
        let (env, bitmap) = (env.get_raw() as *mut c_void, bitmap.as_raw() as *mut c_void);
        if bitmap.is_null() {
            return None;
        }
        let mut info = BitmapInfo::default();
        // SAFETY: `env` and `bitmap` are the live JNI handles of this call.
        if unsafe { AndroidBitmap_getInfo(env, bitmap, &mut info) } != 0 {
            return None;
        }
        if info.format != RGBA_8888 || info.width == 0 || info.height == 0 || info.stride != info.width * 4 {
            return None;
        }
        let mut pixels = std::ptr::null_mut();
        // SAFETY: as above; on success the pixels stay put until unlocked.
        if unsafe { AndroidBitmap_lockPixels(env, bitmap, &mut pixels) } != 0 || pixels.is_null() {
            return None;
        }
        Some(Locked { env, bitmap, pixels: pixels as *mut u8, width: info.width, height: info.height })
    }

    fn len(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    fn pixmap(&self) -> Option<PixmapRef<'_>> {
        // SAFETY: the lock holds `len` bytes at `pixels` for our lifetime.
        PixmapRef::from_bytes(unsafe { std::slice::from_raw_parts(self.pixels, self.len()) }, self.width, self.height)
    }

    fn pixmap_mut(&mut self) -> Option<PixmapMut<'_>> {
        // SAFETY: as above, and `&mut self` makes this the only view.
        PixmapMut::from_bytes(unsafe { std::slice::from_raw_parts_mut(self.pixels, self.len()) }, self.width, self.height)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: locked in `new` with these same handles.
        unsafe { AndroidBitmap_unlockPixels(self.env, self.bitmap) };
    }
}

fn ints<'l>(env: &mut JNIEnv<'l>, values: &[jint]) -> JIntArray<'l> {
    let made = env.new_int_array(values.len() as i32).and_then(|a| env.set_int_array_region(&a, 0, values).map(|_| a));
    made.unwrap_or_else(|_| JIntArray::from(JObject::null()))
}

/// `Native.describe(rgb)`: the flat list `Picker::describe` gives.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_x68656c6c_huepick_Native_describe<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, rgb: jint) -> JObjectArray<'l> {
    let none = || JObjectArray::from(JObject::null());
    let Ok(words) = catch_unwind(|| picker().lock().unwrap_or_else(|e| e.into_inner()).describe(unpacked(rgb))) else {
        return none();
    };
    let Ok(out) = env.new_object_array(words.len() as i32, "java/lang/String", JObject::null()) else {
        return none();
    };
    for (i, w) in words.iter().enumerate() {
        let Ok(s) = env.new_string(w) else { return none() };
        if env.set_object_array_element(&out, i as i32, &s).is_err() {
            return none();
        }
        let _ = env.delete_local_ref(s);
    }
    out
}

/// `Native.card(...)`: samples `picture` and draws the card into `out`.
/// An empty array when either bitmap cannot be used.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_github_x68656c6c_huepick_Native_card<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    picture: JObject<'l>,
    out: JObject<'l>,
    cx: jfloat,
    cy: jfloat,
    ax: jfloat,
    ay: jfloat,
    area: jboolean,
    u: jfloat,
    copy: jint,
    view: jint,
    dark: jboolean,
) -> JIntArray<'l> {
    let drawn = (|| {
        let picture = Locked::new(&env, &picture)?;
        let mut out = Locked::new(&env, &out)?;
        let (need_w, need_h) = card_extent(u);
        if !(u.is_finite() && u > 0.0 && cx.is_finite() && cy.is_finite() && ax.is_finite() && ay.is_finite()) || out.width < need_w || out.height < need_h {
            return None;
        }
        let sel = Selection { cursor: (cx, cy), anchor: (area != 0).then_some((ax, ay)), hover_size: 1 };
        let copy = CopyFormat::ALL[(copy.max(0) as usize) % CopyFormat::ALL.len()];
        let view = usize::try_from(view).unwrap_or(0);
        let src = picture.pixmap()?;
        let mut dst = out.pixmap_mut()?;
        catch_unwind(AssertUnwindSafe(|| picker().lock().unwrap_or_else(|e| e.into_inner()).card(src, &mut dst, &sel, u, copy, view, dark != 0))).ok()
    })();
    ints(&mut env, &drawn.unwrap_or_default())
}

/// `Native.filtered(picture, out, view)`: `picture` as a kind of colour
/// vision sees it, into `out`, which must be its size. False when it could not.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_x68656c6c_huepick_Native_filtered<'l>(env: JNIEnv<'l>, _: JClass<'l>, picture: JObject<'l>, out: JObject<'l>, view: jint) -> jboolean {
    let done = (|| {
        let picture = Locked::new(&env, &picture)?;
        let mut out = Locked::new(&env, &out)?;
        let src = picture.pixmap()?;
        let mut dst = out.pixmap_mut()?;
        catch_unwind(AssertUnwindSafe(|| filtered(src, &mut dst, usize::try_from(view).unwrap_or(usize::MAX)))).ok()
    })();
    jboolean::from(done == Some(true))
}

/// `Native.cardExtent(u)`: the width and height `out` must have for `card`,
/// and the margin within it that holds only the card's shadow.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_x68656c6c_huepick_Native_cardExtent<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, u: jfloat) -> JIntArray<'l> {
    let (w, h) = card_extent(u);
    ints(&mut env, &[w as jint, h as jint, card_margin(u) as jint])
}

/// `Native.theme(dark)`: the seven colours `Picker::theme_colours` gives.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_x68656c6c_huepick_Native_theme<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, dark: jboolean) -> JIntArray<'l> {
    let colours = picker().lock().unwrap_or_else(|e| e.into_inner()).theme_colours(dark != 0);
    ints(&mut env, &colours)
}

/// `Native.setTheme(dark, colours)`: the phone's own colours, in `theme`'s order.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_x68656c6c_huepick_Native_setTheme<'l>(env: JNIEnv<'l>, _: JClass<'l>, dark: jboolean, colours: JIntArray<'l>) {
    let mut c = [0; 7];
    if !colours.as_raw().is_null() && env.get_array_length(&colours).ok() == Some(7) && env.get_int_array_region(&colours, 0, &mut c).is_ok() {
        picker().lock().unwrap_or_else(|e| e.into_inner()).set_theme(dark != 0, c);
    }
}

/// `Native.font()`: the card's font file, in place, for the app's own text.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_x68656c6c_huepick_Native_font<'l>(mut env: JNIEnv<'l>, _: JClass<'l>) -> JByteBuffer<'l> {
    let font = theme::body_font();
    // SAFETY: the bytes are part of the program and never go away. Kotlin
    // only hands the buffer to the system's font reader, which does not write.
    unsafe { env.new_direct_byte_buffer(font.as_ptr() as *mut u8, font.len()) }.unwrap_or_else(|_| JByteBuffer::from(JObject::null()))
}
