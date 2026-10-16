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

fn main() -> eframe::Result {
    mv_render::set_fallback_decoder(mv_media::decode_image_with_ffmpeg);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("MV Tool")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    // Files given on the command line (or via "Open with"): a project, or media to import.
    let open: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    eframe::run_native(
        "MV Tool",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(app::MvApp::new(cc, open)))
        }),
    )
}
