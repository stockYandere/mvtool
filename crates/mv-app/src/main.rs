//! MV Tool editor: put pictures into frames, time them to music and lyrics, export MP4.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assets;
mod bin;
mod export_job;
mod inspector;
mod lyrics_tool;
mod playback;
mod preview;
mod theme;
mod timeline;

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set while trying a graphics backend that may fail: a crash then only gets logged,
/// because we retry with the other backend instead of showing an error.
static QUIET_CRASH: AtomicBool = AtomicBool::new(false);

const RENDERER_ENV: &str = "MVTOOL_RENDERER";

fn data_file(name: &str) -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "MVTool")?;
    std::fs::create_dir_all(dirs.data_dir()).ok()?;
    Some(dirs.data_dir().join(name))
}

/// Appends a line to the log file and returns the file's path.
fn log(line: &str) -> Option<PathBuf> {
    let path = data_file("mvtool-log.txt")?;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).ok()?;
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    writeln!(f, "[{secs}] {line}").ok()?;
    Some(path)
}

/// Shows an error box; with a windowless (GUI) exe there's no console to print to.
fn show_error(text: &str) {
    rfd::MessageDialog::new().set_title("MV Tool").set_description(text).set_level(rfd::MessageLevel::Error).show();
}

fn install_crash_report() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map(|l| format!(" ({}:{})", l.file(), l.line())).unwrap_or_default();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "알 수 없는 오류".into());
        let path = log(&format!("crash: {msg}{place}"));
        if !QUIET_CRASH.load(Ordering::Relaxed) {
            let where_ = path.map(|p| format!("\n\n기록: {}", p.display())).unwrap_or_default();
            show_error(&format!("프로그램에 문제가 생겨 종료합니다.\n\n{msg}{where_}\n\n자동 저장된 작업은 다시 켜면 복구할 수 있습니다."));
        }
        default(info);
    }));
}

/// Which graphics backend to use: forced by the environment, remembered from an
/// earlier failure, or the default (wgpu: DirectX 12 / Vulkan / Metal).
fn chosen_renderer() -> eframe::Renderer {
    let forced = std::env::var(RENDERER_ENV).ok();
    let remembered = data_file("renderer.txt").and_then(|p| std::fs::read_to_string(p).ok());
    match forced.or(remembered).as_deref().map(str::trim) {
        Some("glow") => eframe::Renderer::Glow,
        _ => eframe::Renderer::Wgpu,
    }
}

fn run(renderer: eframe::Renderer, open: Vec<PathBuf>) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("MV Tool")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0])
            .with_drag_and_drop(true),
        renderer,
        ..Default::default()
    };
    eframe::run_native(
        "MV Tool",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(app::MvApp::new(cc, open)))
        }),
    )
}

fn main() {
    install_crash_report();
    mv_render::set_fallback_decoder(mv_media::decode_image_with_ffmpeg);
    // Files given on the command line (or via "Open with"): a project, or media to import.
    let open: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();

    let renderer = chosen_renderer();
    let first_try = renderer == eframe::Renderer::Wgpu;
    QUIET_CRASH.store(first_try, Ordering::Relaxed);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(renderer, open.clone())));
    QUIET_CRASH.store(false, Ordering::Relaxed);

    let error = match result {
        Ok(Ok(())) => return,
        Ok(Err(e)) => e.to_string(),
        Err(_) => "그래픽 초기화 중 오류".to_string(),
    };
    log(&format!("{renderer:?} failed: {error}"));

    if first_try {
        // A window system allows one event loop per process, so retry in a new process
        // with OpenGL, and remember the choice for next time.
        if let Some(p) = data_file("renderer.txt") {
            std::fs::write(p, "glow").ok();
        }
        if let Ok(exe) = std::env::current_exe()
            && std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(RENDERER_ENV, "glow").spawn().is_ok()
        {
            return;
        }
    }
    let where_ = log("giving up").map(|p| format!("\n\n기록: {}", p.display())).unwrap_or_default();
    show_error(&format!("화면을 열 수 없습니다.\n\n{error}\n\n그래픽 드라이버를 최신으로 업데이트한 뒤 다시 실행해 보세요.{where_}"));
    std::process::exit(1);
}
