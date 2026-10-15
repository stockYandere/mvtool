//! Renders frames of a project without encoding: `cargo run --release --example bench -- p.mvproj`
use mv_render::{ImageCache, Quality, Renderer};
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("project path");
    let p = mv_core::io::load(std::path::Path::new(&path)).unwrap();
    let (w, h) = (p.settings.width, p.settings.height);
    let cache = ImageCache::new(ImageCache::side_for_output(w, h));
    let t = Instant::now();
    cache.preload(&p);
    println!("preload {:?}", t.elapsed());
    let r = Renderer::new();
    for q in [Quality::High, Quality::Fast] {
        let t = Instant::now();
        let mut px = tiny_skia::Pixmap::new(w, h).unwrap();
        for f in 0..60 {
            r.render(&p, &cache, f * 1000 / 30 + 1000, &mut px, q);
        }
        println!("{q:?}: {:.1} ms/frame at {w}x{h}", t.elapsed().as_secs_f64() * 1000.0 / 60.0);
        let t = Instant::now();
        let mut small = tiny_skia::Pixmap::new(640, 360).unwrap();
        for f in 0..60 {
            r.render(&p, &cache, f * 1000 / 30 + 1000, &mut small, q);
        }
        println!("{q:?}: {:.1} ms/frame at 640x360", t.elapsed().as_secs_f64() * 1000.0 / 60.0);
    }
}
