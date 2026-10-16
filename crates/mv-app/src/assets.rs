//! Background loading of pictures (thumbnails + preview-size pixmaps) and music.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use mv_core::{MediaId, MediaKind, Project};
use mv_media::AudioData;
use mv_render::ImageCache;

/// Longest side of pictures kept for the preview.
const PREVIEW_SIDE: u32 = 1600;
const THUMB_SIDE: u32 = 240;
/// Preview-size pictures kept in memory at most (about 10 MB each).
const PREVIEW_KEEP: usize = 24;

enum Loaded {
    Image { id: MediaId, thumb: Option<(egui::ColorImage, f32)>, pixmap: tiny_skia::Pixmap },
    Audio { id: MediaId, data: AudioData },
    Failed { id: MediaId, error: String },
}

pub struct Assets {
    pub images: Arc<ImageCache>,
    thumbs: HashMap<MediaId, (egui::TextureHandle, f32)>,
    pub audio: HashMap<MediaId, Arc<AudioData>>,
    pub peaks: HashMap<MediaId, Vec<f32>>,
    pub failed: HashMap<MediaId, String>,
    pending: HashSet<MediaId>,
    /// Pictures being decoded at preview size.
    preview_pending: HashSet<MediaId>,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    pub ffmpeg: Option<PathBuf>,
}

/// Waveform resolution: one peak per this many milliseconds.
pub const PEAK_MS: u64 = 20;

pub struct Update {
    pub durations: Vec<(MediaId, u64)>,
    pub errors: Vec<String>,
    pub changed: bool,
}

impl Assets {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Assets {
            images: Arc::new(ImageCache::new(PREVIEW_SIDE)),
            thumbs: HashMap::new(),
            audio: HashMap::new(),
            peaks: HashMap::new(),
            failed: HashMap::new(),
            pending: HashSet::new(),
            preview_pending: HashSet::new(),
            tx,
            rx,
            ffmpeg: mv_media::find_ffmpeg().ok(),
        }
    }

    pub fn thumb(&self, id: MediaId) -> Option<&(egui::TextureHandle, f32)> {
        self.thumbs.get(&id)
    }

    /// Drops what is known about a media file so it loads again (after relinking).
    pub fn forget(&mut self, id: MediaId) {
        self.failed.remove(&id);
        self.thumbs.remove(&id);
        self.audio.remove(&id);
    }

    pub fn is_loading(&self) -> bool {
        !self.pending.is_empty() || !self.preview_pending.is_empty()
    }

    /// Makes sure the pictures around the playhead are decoded at preview size
    /// and lets go of others, so memory stays bounded with hundreds of photos.
    pub fn keep_preview(&mut self, ctx: &egui::Context, project: &Project, needed: &HashSet<MediaId>) {
        for m in project.media.iter().filter(|m| m.kind == MediaKind::Image && needed.contains(&m.id)) {
            let busy = self.pending.contains(&m.id) || self.preview_pending.contains(&m.id);
            if busy || self.failed.contains_key(&m.id) || self.images.contains(m.id) || !self.thumbs.contains_key(&m.id) {
                continue;
            }
            self.preview_pending.insert(m.id);
            let (tx, ctx, id, path) = (self.tx.clone(), ctx.clone(), m.id, PathBuf::from(&m.path));
            rayon::spawn(move || {
                let msg = match mv_render::load_image(&path, PREVIEW_SIDE) {
                    Ok(pixmap) => Loaded::Image { id, thumb: None, pixmap },
                    Err(error) => Loaded::Failed { id, error },
                };
                tx.send(msg).ok();
                ctx.request_repaint();
            });
        }
        if self.images.len() > PREVIEW_KEEP {
            self.images.retain(needed);
        }
    }

    /// Starts loading anything new in the project and collects finished work.
    pub fn update(&mut self, ctx: &egui::Context, project: &Project) -> Update {
        for m in &project.media {
            let known = self.thumbs.contains_key(&m.id) || self.audio.contains_key(&m.id) || self.failed.contains_key(&m.id);
            if known || !self.pending.insert(m.id) {
                continue;
            }
            let (tx, ctx, id, path) = (self.tx.clone(), ctx.clone(), m.id, PathBuf::from(&m.path));
            match m.kind {
                MediaKind::Image => rayon::spawn(move || {
                    let msg = match mv_render::load_image(&path, PREVIEW_SIDE) {
                        Ok(pixmap) => {
                            let thumb = thumbnail(&pixmap);
                            Loaded::Image { id, thumb: Some((thumb, pixmap.width() as f32 / pixmap.height() as f32)), pixmap }
                        }
                        Err(error) => Loaded::Failed { id, error },
                    };
                    tx.send(msg).ok();
                    ctx.request_repaint();
                }),
                MediaKind::Audio => {
                    let ffmpeg = self.ffmpeg.clone();
                    std::thread::spawn(move || {
                        let msg = match ffmpeg.ok_or(mv_media::MediaError::FfmpegMissing).and_then(|f| mv_media::decode_audio(&f, &path)) {
                            Ok(data) => Loaded::Audio { id, data },
                            Err(e) => Loaded::Failed { id, error: e.to_string() },
                        };
                        tx.send(msg).ok();
                        ctx.request_repaint();
                    });
                }
            }
        }

        let mut update = Update { durations: Vec::new(), errors: Vec::new(), changed: false };
        while let Ok(msg) = self.rx.try_recv() {
            update.changed = true;
            match msg {
                Loaded::Image { id, thumb, pixmap } => {
                    self.pending.remove(&id);
                    self.preview_pending.remove(&id);
                    if let Some((thumb, aspect)) = thumb {
                        let tex = ctx.load_texture(format!("thumb{id}"), thumb, egui::TextureOptions::LINEAR);
                        self.thumbs.insert(id, (tex, aspect));
                    }
                    self.images.insert(id, Arc::new(pixmap));
                }
                Loaded::Audio { id, data } => {
                    self.pending.remove(&id);
                    update.durations.push((id, data.duration_ms()));
                    self.peaks.insert(id, data.peaks(PEAK_MS));
                    self.audio.insert(id, Arc::new(data));
                }
                Loaded::Failed { id, error } => {
                    self.pending.remove(&id);
                    self.preview_pending.remove(&id);
                    update.errors.push(error.clone());
                    self.failed.insert(id, error);
                }
            }
        }
        update
    }
}

fn thumbnail(p: &tiny_skia::Pixmap) -> egui::ColorImage {
    let s = (THUMB_SIDE as f32 / p.width().max(p.height()) as f32).min(1.0);
    let (w, h) = (((p.width() as f32 * s) as u32).max(1), ((p.height() as f32 * s) as u32).max(1));
    let img = image::RgbaImage::from_raw(p.width(), p.height(), p.data().to_vec()).expect("pixmap size");
    let small = image::imageops::thumbnail(&img, w, h);
    egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], small.as_raw())
}
