//! Export frames for the phone's hardware encoder: the project is rendered in
//! parallel batches and handed over one YUV 4:2:0 frame at a time.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use mv_core::Project;
use mv_render::{ImageCache, Quality, Renderer};
use rayon::prelude::*;
use tiny_skia::Pixmap;

use crate::audio::Mixdown;
use crate::engine::Song;

/// One encoder input plane: where to write and how it is laid out.
pub struct Plane<'a> {
    pub data: &'a mut [u8],
    pub row_stride: usize,
    pub pixel_stride: usize,
}

pub struct Export {
    project: Arc<Project>,
    song: Option<Arc<Song>>,
    renderer: Renderer,
    images: ImageCache,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: u64,
    next: u64,
    ready: VecDeque<(u64, Pixmap)>,
}

impl Export {
    /// Fails with the list of pictures that are gone.
    pub fn new(project: Arc<Project>, song: Option<Arc<Song>>, width: u32, height: u32, fps: u32) -> Result<Export, String> {
        let missing: Vec<String> = project
            .media_between(0, u64::MAX)
            .iter()
            .filter_map(|id| project.media(*id))
            .filter(|m| !Path::new(&m.path).exists())
            .map(|m| m.name.clone())
            .collect();
        if !missing.is_empty() {
            return Err(format!("사진을 찾을 수 없습니다: {}", missing.join(", ")));
        }
        if project.scenes.is_empty() {
            return Err("장면이 없습니다".into());
        }
        // 4:2:0 needs even sizes; encoders like multiples of 16 but accept even ones.
        let (width, height) = (width.max(2) & !1, height.max(2) & !1);
        let fps = fps.clamp(1, 60);
        let frames = (project.total_ms() * fps as u64).div_ceil(1000);
        Ok(Export {
            images: ImageCache::new(ImageCache::side_for_output(width, height)),
            renderer: Renderer::new(),
            project,
            song,
            width,
            height,
            fps,
            frames,
            next: 0,
            ready: VecDeque::new(),
        })
    }

    pub fn time_us(&self, frame: u64) -> u64 {
        frame * 1_000_000 / self.fps as u64
    }

    pub fn mixdown(&self) -> Option<Mixdown<'_>> {
        Mixdown::new(&self.project, &self.song.as_ref()?.data)
    }

    /// The next frame and its number, or `None` at the end. Renders a batch in
    /// parallel when the queue is empty.
    pub fn next_frame(&mut self) -> Result<Option<(u64, Pixmap)>, String> {
        if self.ready.is_empty() && self.next < self.frames {
            // Rendered frames wait in memory (8 MB each at 1080p), so keep batches small.
            let batch = (rayon::current_num_threads() as u64).clamp(4, 8);
            let end = (self.next + batch).min(self.frames);
            let fps = self.fps as u64;
            let need = self.project.media_between(self.next * 1000 / fps, end * 1000 / fps);
            self.images.retain(&need);
            let failed = self.images.load(&self.project, &need);
            if !failed.is_empty() {
                return Err(format!("사진을 읽지 못했습니다: {}", failed.join(", ")));
            }
            let (project, images, renderer) = (&self.project, &self.images, &self.renderer);
            let (w, h) = (self.width, self.height);
            let frames: Vec<(u64, Pixmap)> = (self.next..end)
                .into_par_iter()
                .map(|f| (f, renderer.frame(project, images, f * 1000 / fps, w, h, Quality::High)))
                .collect();
            self.ready.extend(frames);
            self.next = end;
        }
        Ok(self.ready.pop_front())
    }
}

/// Converts premultiplied RGBA to BT.709 limited-range YUV 4:2:0 (what phones
/// tag HD H.264 as) into the encoder's planes.
pub fn to_yuv(frame: &Pixmap, y: Plane, u: Plane, v: Plane) {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let px = frame.data();
    let rgb = |i: usize| (px[i * 4] as f32, px[i * 4 + 1] as f32, px[i * 4 + 2] as f32);
    for row in 0..h {
        let line = &mut y.data[row * y.row_stride..];
        for col in 0..w {
            let (r, g, b) = rgb(row * w + col);
            let luma = 16.0 + (0.1826 * r + 0.6142 * g + 0.0620 * b);
            if let Some(d) = line.get_mut(col * y.pixel_stride) {
                *d = luma.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    for row in 0..h / 2 {
        for col in 0..w / 2 {
            let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let (pr, pg, pb) = rgb((row * 2 + dy) * w + col * 2 + dx);
                r += pr / 4.0;
                g += pg / 4.0;
                b += pb / 4.0;
            }
            let cb = 128.0 + (-0.1006 * r - 0.3386 * g + 0.4392 * b);
            let cr = 128.0 + (0.4392 * r - 0.3989 * g - 0.0403 * b);
            if let Some(d) = u.data.get_mut(row * u.row_stride + col * u.pixel_stride) {
                *d = cb.round().clamp(0.0, 255.0) as u8;
            }
            if let Some(d) = v.data.get_mut(row * v.row_stride + col * v.pixel_stride) {
                *d = cr.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mv_core::{MediaKind, Template};

    #[test]
    fn yuv_of_known_colours() {
        let mut p = Pixmap::new(4, 2).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(255, 255, 255, 255));
        let (mut y, mut ub, mut vb) = (vec![0u8; 8], vec![0u8; 2], vec![0u8; 2]);
        to_yuv(
            &p,
            Plane { data: &mut y, row_stride: 4, pixel_stride: 1 },
            Plane { data: &mut ub, row_stride: 2, pixel_stride: 1 },
            Plane { data: &mut vb, row_stride: 2, pixel_stride: 1 },
        );
        assert!(y.iter().all(|&l| l == 235), "white is 235: {y:?}");
        assert!(ub.iter().chain(&vb).all(|&c| c == 128), "no chroma: {ub:?} {vb:?}");

        // NV12-style interleaved chroma: pixel stride 2.
        p.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let mut uv = vec![0u8; 4];
        to_yuv(
            &p,
            Plane { data: &mut y, row_stride: 4, pixel_stride: 1 },
            Plane { data: &mut uv, row_stride: 4, pixel_stride: 2 },
            Plane { data: &mut [0u8; 4], row_stride: 4, pixel_stride: 2 },
        );
        assert_eq!(y[0], 63);
        assert_eq!(uv[0], 102);
        assert_eq!(uv[2], 102);
    }

    #[test]
    fn renders_every_frame_once() {
        let dir = std::env::temp_dir().join("mv-mobile-export-test");
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("a.png");
        Pixmap::new(8, 8).unwrap().save_png(&img).unwrap();
        let mut p = Project::new(64, 36);
        let id = p.add_media("a", &img.to_string_lossy(), MediaKind::Image, None);
        p.insert_images(0, &[id], Template::Single);
        p.set_scene_duration(0, 1000);
        let mut e = Export::new(Arc::new(p), None, 64, 36, 24).unwrap();
        assert_eq!(e.frames, 24);
        let mut n = 0;
        while let Some((i, f)) = e.next_frame().unwrap() {
            assert_eq!((i, f.width(), f.height()), (n, 64, 36));
            n += 1;
        }
        assert_eq!(n, 24);
        assert_eq!(e.time_us(12), 500_000);

        let mut gone = Project::new(64, 36);
        let id = gone.add_media("없는.jpg", "/nope/없는.jpg", MediaKind::Image, None);
        gone.insert_images(0, &[id], Template::Single);
        assert!(Export::new(Arc::new(gone), None, 64, 36, 24).err().unwrap().contains("없는.jpg"));
    }
}
