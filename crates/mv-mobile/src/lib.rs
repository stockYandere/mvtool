//! MV Tool engine for the Android app. Dart calls it through dart:ffi (editing
//! commands as JSON, preview frames) and the Kotlin exporter through JNI.

pub mod audio;
pub mod engine;
pub mod export;

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;

use jni::JNIEnv;
use jni::objects::{JByteBuffer, JClass};
use jni::sys::{jint, jlong};
use serde_json::{Value, json};

pub use engine::Engine;
use export::{Export, Plane};

/// Creates an editing session. Free it with [`mv_engine_free`].
#[unsafe(no_mangle)]
pub extern "C" fn mv_engine_new() -> *mut Engine {
    Box::into_raw(Box::default())
}

/// # Safety
/// `engine` must come from [`mv_engine_new`] and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mv_engine_free(engine: *mut Engine) {
    if !engine.is_null() {
        drop(unsafe { Box::from_raw(engine) });
    }
}

/// Runs a JSON command and returns a JSON reply (free it with [`mv_string_free`]).
///
/// # Safety
/// `engine` must be live and `cmd` a NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mv_call(engine: *const Engine, cmd: *const c_char) -> *mut c_char {
    let reply = catch_unwind(AssertUnwindSafe(|| {
        let engine = unsafe { &*engine };
        let text = unsafe { CStr::from_ptr(cmd) }.to_string_lossy();
        match serde_json::from_str::<Value>(&text) {
            Ok(cmd) => engine.call(&cmd),
            Err(e) => json!({ "error": format!("bad command: {e}") }),
        }
    }))
    .unwrap_or_else(|_| json!({ "error": "내부 오류가 났습니다" }));
    CString::new(reply.to_string()).unwrap_or_default().into_raw()
}

/// # Safety
/// `s` must come from [`mv_call`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mv_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Renders the preview frame at `t_ms` into `out` (`w * h * 4` bytes of RGBA). Returns 0 on success.
///
/// # Safety
/// `engine` must be live and `out` point to `w * h * 4` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mv_render(engine: *const Engine, t_ms: u64, w: u32, h: u32, out: *mut u8) -> i32 {
    let ok = catch_unwind(AssertUnwindSafe(|| {
        let engine = unsafe { &*engine };
        let frame = engine.render(t_ms, w, h);
        let out = unsafe { std::slice::from_raw_parts_mut(out, w as usize * h as usize * 4) };
        out.copy_from_slice(frame.data());
    }));
    if ok.is_ok() { 0 } else { -1 }
}

// ---- JNI: the exporter in Kotlin (class io.github.stockyandere.mvtool.Native) ----

type Job = Mutex<Export>;

fn throw(env: &mut JNIEnv, msg: &str) {
    env.throw_new("java/lang/RuntimeException", msg).ok();
}

fn job<'a>(handle: jlong) -> &'a Job {
    unsafe { &*(handle as *const Job) }
}

/// Starts an export of the engine's current project; returns a handle for the calls below.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_stockyandere_mvtool_Native_exportBegin(
    mut env: JNIEnv,
    _: JClass,
    engine: jlong,
    w: jint,
    h: jint,
    fps: jint,
) -> jlong {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let engine = unsafe { &*(engine as *const Engine) };
        let song = engine.song()?;
        Export::new(engine.project(), song, w.max(2) as u32, h.max(2) as u32, fps as u32)
    }));
    match result {
        Ok(Ok(export)) => Box::into_raw(Box::new(Mutex::new(export))) as jlong,
        Ok(Err(e)) => {
            throw(&mut env, &e);
            0
        }
        Err(_) => {
            throw(&mut env, "내부 오류가 났습니다");
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_stockyandere_mvtool_Native_exportEnd(_: JNIEnv, _: JClass, handle: jlong) {
    if handle != 0 {
        drop(unsafe { Box::from_raw(handle as *mut Job) });
    }
}

/// `[width, height, fps, frames]` after rounding to even sizes.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_stockyandere_mvtool_Native_exportInfo(_: JNIEnv, _: JClass, handle: jlong, what: jint) -> jlong {
    let e = job(handle).lock().unwrap_or_else(|e| e.into_inner());
    match what {
        0 => e.width as jlong,
        1 => e.height as jlong,
        2 => e.fps as jlong,
        3 => e.frames as jlong,
        // Soundtrack: sample rate (0 = none) and length in frames.
        4 => e.mixdown().map_or(0, |m| m.sample_rate() as jlong),
        5 => e.mixdown().map_or(0, |m| m.frames() as jlong),
        _ => 0,
    }
}

fn plane<'a>(env: &mut JNIEnv, buf: &JByteBuffer, row: jint, pixel: jint) -> Option<Plane<'a>> {
    let ptr = env.get_direct_buffer_address(buf).ok()?;
    let len = env.get_direct_buffer_capacity(buf).ok()?;
    Some(Plane { data: unsafe { std::slice::from_raw_parts_mut(ptr, len) }, row_stride: row as usize, pixel_stride: pixel as usize })
}

/// Writes the next frame into the encoder's YUV planes; returns its time in µs, or -1 at the end.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_github_stockyandere_mvtool_Native_exportFrame(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    y: JByteBuffer,
    y_row: jint,
    y_pixel: jint,
    u: JByteBuffer,
    u_row: jint,
    u_pixel: jint,
    v: JByteBuffer,
    v_row: jint,
    v_pixel: jint,
) -> jlong {
    let mut e = job(handle).lock().unwrap_or_else(|e| e.into_inner());
    let (index, frame) = match catch_unwind(AssertUnwindSafe(|| e.next_frame())) {
        Ok(Ok(Some(f))) => f,
        Ok(Ok(None)) => return -1,
        Ok(Err(msg)) => {
            throw(&mut env, &msg);
            return -1;
        }
        Err(_) => {
            throw(&mut env, "내부 오류가 났습니다");
            return -1;
        }
    };
    let (Some(py), Some(pu), Some(pv)) =
        (plane(&mut env, &y, y_row, y_pixel), plane(&mut env, &u, u_row, u_pixel), plane(&mut env, &v, v_row, v_pixel))
    else {
        throw(&mut env, "encoder buffer is not direct");
        return -1;
    };
    export::to_yuv(&frame, py, pu, pv);
    e.time_us(index) as jlong
}

/// Fills `buf` with soundtrack PCM (16-bit stereo) from frame `first`; returns frames written.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_stockyandere_mvtool_Native_exportAudio(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    first: jlong,
    buf: JByteBuffer,
) -> jint {
    let e = job(handle).lock().unwrap_or_else(|e| e.into_inner());
    let Some(mix) = e.mixdown() else { return 0 };
    let Some(out) = plane(&mut env, &buf, 0, 0) else {
        throw(&mut env, "audio buffer is not direct");
        return 0;
    };
    mix.fill(first.max(0) as usize, out.data) as jint
}
