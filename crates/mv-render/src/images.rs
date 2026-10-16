//! Decoding pictures into premultiplied pixmaps, downscaled once to the size we need.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use image::{DynamicImage, ImageDecoder, ImageReader};
use mv_core::{MediaId, MediaKind, Project};
use rayon::prelude::*;
use tiny_skia::{IntSize, Pixmap};

/// Where the renderer gets decoded pictures from.
pub trait ImageSource: Sync {
    fn image(&self, id: MediaId) -> Option<Arc<Pixmap>>;
}

/// Turns a file the built-in decoders can't read (HEIC, AVIF, TIFF…) into
/// encoded image bytes they can, e.g. by asking ffmpeg for a PNG.
pub type FallbackDecoder = fn(&Path) -> Option<Vec<u8>>;

static FALLBACK: OnceLock<FallbackDecoder> = OnceLock::new();

/// Registers the decoder used when a picture can't be opened directly.
pub fn set_fallback_decoder(f: FallbackDecoder) {
    FALLBACK.set(f).ok();
}

/// Decodes a picture, applies its EXIF rotation and shrinks it so the longer side
/// is at most `max_side` pixels.
pub fn load_image(path: &Path, max_side: u32) -> Result<Pixmap, String> {
    match decode(path) {
        Ok(img) => Ok(to_pixmap(shrink(img, max_side))),
        Err(e) => {
            let bytes = FALLBACK.get().and_then(|f| f(path)).ok_or(e)?;
            let img = image::load_from_memory(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(to_pixmap(shrink(img, max_side)))
        }
    }
}

fn decode(path: &Path) -> Result<DynamicImage, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut decoder =
        ImageReader::open(path).map_err(|e| err(&e))?.with_guessed_format().map_err(|e| err(&e))?.into_decoder().map_err(|e| err(&e))?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| err(&e))?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(img)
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

    pub fn len(&self) -> usize {
        self.map.read().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets every picture not in `keep`, to bound memory.
    pub fn retain(&self, keep: &HashSet<MediaId>) {
        self.map.write().unwrap().retain(|id, _| keep.contains(id));
    }

    /// Decodes the given pictures that aren't cached yet, in parallel. Returns the failures.
    pub fn load(&self, project: &Project, ids: &HashSet<MediaId>) -> Vec<String> {
        let todo: Vec<_> =
            project.media.iter().filter(|m| m.kind == MediaKind::Image && ids.contains(&m.id) && !self.contains(m.id)).collect();
        todo.par_iter()
            .filter_map(|m| match load_image(Path::new(&m.path), self.max_side) {
                Ok(p) => {
                    self.insert(m.id, Arc::new(p));
                    None
                }
                Err(e) => Some(e),
            })
            .collect()
    }

    /// Decodes every picture used by the project. Returns the failures.
    pub fn preload(&self, project: &Project) -> Vec<String> {
        self.load(project, &project.media_between(0, u64::MAX))
    }
}

impl ImageSource for ImageCache {
    fn image(&self, id: MediaId) -> Option<Arc<Pixmap>> {
        self.map.read().unwrap().get(&id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(_: &Path) -> Option<Vec<u8>> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 255, 0, 255])).write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(out.into_inner())
    }

    #[test]
    fn unreadable_pictures_go_through_the_fallback() {
        let path = std::env::temp_dir().join(format!("mvrender-fallback-{}.heic", std::process::id()));
        std::fs::write(&path, b"not an image the image crate knows").unwrap();
        set_fallback_decoder(png_bytes);
        let p = load_image(&path, 100).unwrap();
        assert_eq!((p.width(), p.height()), (4, 2));
        std::fs::remove_file(path).ok();
    }
}
