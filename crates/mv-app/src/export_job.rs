//! MP4 export on a background thread, with a progress dialog.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use eframe::egui;
use mv_core::Project;
use mv_export::{ExportOptions, Progress};

pub struct ExportJob {
    output: PathBuf,
    progress: Arc<Mutex<Option<Progress>>>,
    cancel: Arc<AtomicBool>,
    done: Receiver<Result<String, String>>,
}

impl ExportJob {
    pub fn output(&self) -> &std::path::Path {
        &self.output
    }

    pub fn start(
        project: Project,
        output: PathBuf,
        ffmpeg: PathBuf,
        quality: mv_export::ExportQuality,
        size: Option<(u32, u32)>,
        fps: Option<u32>,
    ) -> Self {
        let progress = Arc::new(Mutex::new(None));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = channel();
        let (p, c, out) = (progress.clone(), cancel.clone(), output.clone());
        std::thread::spawn(move || {
            let opts = ExportOptions { output: out.clone(), ffmpeg: Some(ffmpeg), quality, size, fps };
            let result = mv_export::export(&project, &opts, &c, |pr| *p.lock().unwrap() = Some(pr))
                .map(|enc| format!("{}\n(H.264: {enc})", out.display()))
                .map_err(|e| e.to_string());
            tx.send(result).ok();
        });
        ExportJob { output, progress, cancel, done }
    }

    /// Shows the progress window. Returns the result once finished.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Result<String, String>> {
        if let Ok(r) = self.done.try_recv() {
            return Some(r);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let p = *self.progress.lock().unwrap();
        egui::Modal::new(egui::Id::new("export")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("MP4 내보내는 중");
            ui.label(self.output.display().to_string());
            let (frac, text) = match p {
                Some(p) => {
                    let f = p.frame as f32 / p.total.max(1) as f32;
                    let remain = if f > 0.02 { p.elapsed_s / f - p.elapsed_s } else { 0.0 };
                    (f, format!("{} / {} 프레임 · 남은 시간 약 {:.0}초", p.frame, p.total, remain))
                }
                None => (0.0, "사진을 준비하는 중…".into()),
            };
            ui.add(egui::ProgressBar::new(frac).show_percentage());
            ui.label(text);
            if self.cancel.load(Ordering::Relaxed) {
                ui.label("취소하는 중…");
            } else if ui.button("취소").clicked() {
                self.cancel.store(true, Ordering::Relaxed);
            }
        });
        None
    }
}
