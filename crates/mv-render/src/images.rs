//! Decoding pictures into premultiplied pixmaps, downscaled once to the size we need.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use image::{DynamicImage, ImageDecoder, ImageReader};
use mv_core::{MediaId, MediaKind, Project};
use rayon::prelude::*;
use tiny_skia::{IntSize, Pixmap};

/// Where the renderer gets decoded pictures from.
pub trait ImageSource: Sync {
    fn image(&self, id: MediaId) -> Option<Arc<Pixmap>>;
}

/// Decodes a picture, applies its EXIF rotation and shrinks it so the longer side
/// is at most `max_side` pixels.
pub fn load_image(path: &Path, max_side: u32) -> Result<Pixmap, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut decoder =
        ImageReader::open(path).map_err(|e| err(&e))?.with_guessed_format().map_err(|e| err(&e))?.into_decoder().map_err(|e| err(&e))?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| err(&e))?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(to_pixmap(shrink(img, max_side)))
}

pub fn shrink(img: DynamicImage, max_side: u32) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w.max(h) <= max_side || max_side == 0 {
        return img;
    }
    let s = max_side as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1));
    img.resize_exact(nw, nh, image::imageops::FilterType::Triangle)
}

pub fn to_pixmap(img: DynamicImage) -> Pixmap {
    let rgba = img.into_rgba8();
    let size = IntSize::from_wh(rgba.width(), rgba.height()).expect("non-empty image");
    let mut data = rgba.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, size).expect("valid pixmap")
}

/// A simple in-memory cache of decoded pictures, all capped at one size.
pub struct ImageCache {
    max_side: u32,
    map: RwLock<HashMap<MediaId, Arc<Pixmap>>>,
}

impl ImageCache {
    pub fn new(max_side: u32) -> Self {
        ImageCache { max_side, map: RwLock::default() }
    }

    /// A cap that keeps pictures sharp for a given output size, with room for zoom.
    pub fn side_for_output(width: u32, height: u32) -> u32 {
        (width.max(height) as f32 * 1.25) as u32
    }

    pub fn insert(&self, id: MediaId, pixmap: Arc<Pixmap>) {
        self.map.write().unwrap().insert(id, pixmap);
    }

    pub fn contains(&self, id: MediaId) -> bool {
        self.map.read().unwrap().contains_key(&id)
    }

    /// Decodes every picture used by the project, in parallel. Returns the failures.
    pub fn preload(&self, project: &Project) -> Vec<String> {
        let used: Vec<_> = project
            .media
            .iter()
            .filter(|m| m.kind == MediaKind::Image && !self.contains(m.id))
            .filter(|m| {
                project.scenes.iter().any(|s| s.cells.iter().any(|c| c.media == Some(m.id)))
                    || project.overlays.iter().any(|o| o.media == m.id)
            })
            .collect();
        used.par_iter()
            .filter_map(|m| match load_image(Path::new(&m.path), self.max_side) {
                Ok(p) => {
                    self.insert(m.id, Arc::new(p));
                    None
                }
                Err(e) => Some(e),
            })
            .collect()
    }
}

impl ImageSource for ImageCache {
    fn image(&self, id: MediaId) -> Option<Arc<Pixmap>> {
        self.map.read().unwrap().get(&id).cloned()
    }
}
