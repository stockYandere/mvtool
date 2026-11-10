//! Draws one frame of a project at a given time. The same code renders the
//! editor preview (small) and the exported video (full size), so what you see is
//! what you get.

mod images;
mod look;
mod text;

use mv_core::template::pixel_rects;
use mv_core::{Fit, Motion, Project, Scene, TextAnim, TransitionKind};
use tiny_skia::{FilterQuality, Paint, Pattern, Pixmap, PixmapPaint, Rect, SpreadMode, Transform};

pub use images::{FallbackDecoder, ImageCache, ImageSource, load_image, set_fallback_decoder, shrink, to_pixmap};
pub use look::{ColorMatrix, apply_look};
pub use text::{TextFx, TextRenderer, korean_font_name, korean_system_fonts, load_font};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// Bilinear sampling, for interactive preview.
    Fast,
    /// Bicubic sampling when enlarging, for export.
    High,
}

#[derive(Default)]
pub struct Renderer {
    text: TextRenderer,
}

/// Where a picture lands inside its cell, in output pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// Displayed size (after rotation and scaling).
    pub w: f32,
    pub h: f32,
}

/// Maps image pixels to output pixels for a placed (and possibly rotated) picture.
pub fn cell_transform(pl: &Placement, rotate: u8, iw: f32, ih: f32) -> Transform {
    Transform::from_translate(pl.x + pl.w / 2.0, pl.y + pl.h / 2.0)
        .pre_rotate(90.0 * (rotate % 4) as f32)
        .pre_scale(pl.scale, pl.scale)
        .pre_translate(-iw / 2.0, -ih / 2.0)
}

/// Computes how a `iw`×`ih` picture is placed in a cell `rect` at motion progress `m` (0–1).
pub fn place(cell: &mv_core::Cell, motion: Motion, amount: f32, m: f32, rect: mv_core::Rect, iw: f32, ih: f32) -> Placement {
    let (iw, ih) = if cell.rotate % 2 == 1 { (ih, iw) } else { (iw, ih) };
    let base = match cell.fit {
        Fit::Cover => (rect.w / iw).max(rect.h / ih),
        Fit::Contain => (rect.w / iw).min(rect.h / ih),
    };
    let m = m.clamp(0.0, 1.0);
    let amount = amount.clamp(0.0, 0.5);
    let (mut px, mut py) = (cell.pan_x.clamp(-1.0, 1.0), cell.pan_y.clamp(-1.0, 1.0));
    let mut zoom = cell.zoom;
    if motion == Motion::Custom {
        let (a, b, t) = (cell.start_view, cell.end_view, ease(m));
        zoom = a.zoom + (b.zoom - a.zoom) * t;
        px = (a.pan_x + (b.pan_x - a.pan_x) * t).clamp(-1.0, 1.0);
        py = (a.pan_y + (b.pan_y - a.pan_y) * t).clamp(-1.0, 1.0);
    }
    let motion_zoom = match motion {
        Motion::None | Motion::Auto | Motion::Custom => 1.0,
        Motion::ZoomIn => 1.0 + amount * m,
        Motion::ZoomOut => 1.0 + amount * (1.0 - m),
        Motion::PanLeft | Motion::PanRight | Motion::PanUp | Motion::PanDown => 1.0 + amount,
    };
    let sweep = -1.0 + 2.0 * m;
    match motion {
        Motion::PanLeft => px = sweep,
        Motion::PanRight => px = -sweep,
        Motion::PanUp => py = sweep,
        Motion::PanDown => py = -sweep,
        _ => {}
    }
    let scale = base * zoom.max(0.1) * motion_zoom;
    let (dw, dh) = (iw * scale, ih * scale);
    let (ox, oy) = ((dw - rect.w).max(0.0), (dh - rect.h).max(0.0));
    Placement { x: rect.x + (rect.w - dw) / 2.0 - px * ox / 2.0, y: rect.y + (rect.h - dh) / 2.0 - py * oy / 2.0, scale, w: dw, h: dh }
}

/// Hop and squash of a bouncing overlay at `t_ms`: `(lift, scale_x, scale_y)`, where
/// lift is a fraction of the overlay height. One short squash on the beat, then a hop.
pub fn bounce(project: &Project, t_ms: u64, strength: f32) -> (f32, f32, f32) {
    // Without a detected beat the overlay hops at 120 BPM.
    let phase = match project.beat {
        Some(_) => project.beat_phase(t_ms),
        None => Some((t_ms as f64 / 500.0).fract()),
    };
    let Some(phase) = phase.map(|p| p as f32) else { return (0.0, 1.0, 1.0) };
    let pi = std::f32::consts::PI;
    let squash = if phase < 0.12 { (pi * phase / 0.12).sin() } else { 0.0 };
    let hop = if (0.12..0.82).contains(&phase) { (pi * (phase - 0.12) / 0.70).sin() } else { 0.0 };
    (hop * strength, 1.0 + strength * (squash * 0.6 - hop * 0.25), 1.0 + strength * (hop * 0.5 - squash * 0.8))
}

/// Where an overlay sits (ignoring bounce), in pixels of a `w`×`h` frame.
pub fn overlay_rect(o: &mv_core::Overlay, img_w: f32, img_h: f32, w: f32, h: f32) -> mv_core::Rect {
    let height = o.size.max(0.01) * h;
    let width = height * img_w / img_h.max(1.0);
    mv_core::Rect::new(o.x * w - width / 2.0, o.y * h - height, width, height)
}

fn fade(start: u64, end: u64, fade_ms: u64, t_ms: u64) -> f32 {
    if fade_ms == 0 {
        return 1.0;
    }
    let f = fade_ms as f32;
    (t_ms.saturating_sub(start) as f32 / f).min(end.saturating_sub(t_ms) as f32 / f).clamp(0.0, 1.0)
}

/// How something with an entrance animation looks at `t_ms`: `(alpha, effect)`.
/// `chars` is the text length, used by the typewriter.
pub fn animate(anim: TextAnim, start: u64, end: u64, fade_ms: u64, chars: usize, t_ms: u64) -> (f32, TextFx) {
    let since = t_ms.saturating_sub(start) as f32;
    let span = end.saturating_sub(start) as f32;
    let intro = (span * 0.3).clamp(1.0, 350.0);
    let p = (since / intro).clamp(0.0, 1.0);
    let out = fade(start, end, fade_ms.min(250), t_ms);
    let fx = TextFx::default();
    match anim {
        TextAnim::None => (1.0, fx),
        TextAnim::Fade => (fade(start, end, fade_ms, t_ms), fx),
        TextAnim::Pop => {
            // Ease-out with a little overshoot.
            let c = 1.7;
            let q = p - 1.0;
            let scale = 0.4 + 0.6 * (1.0 + (c + 1.0) * q * q * q + c * q * q);
            ((p * 3.0).min(1.0) * out, TextFx { scale, ..fx })
        }
        TextAnim::Rise => (ease(p) * out, TextFx { dy: (1.0 - ease(p)) * 0.06, ..fx }),
        TextAnim::Typewriter => {
            let total = (chars as f32 * 70.0).min(span * 0.6).max(1.0);
            (out, TextFx { reveal: (since / total).clamp(0.0, 1.0), ..fx })
        }
    }
}

fn draw_overlay(project: &Project, o: &mv_core::Overlay, img: &Pixmap, t_ms: u64, target: &mut Pixmap) {
    let (w, h) = (target.width() as f32, target.height() as f32);
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let r = overlay_rect(o, iw, ih, w, h);
    let anim = if o.anim == TextAnim::Typewriter { TextAnim::Fade } else { o.anim };
    let (alpha, fx) = animate(anim, o.start_ms, o.end_ms, o.fade_ms, 0, t_ms);
    let (lift, sx, sy) = if o.bounce { bounce(project, t_ms, o.bounce_strength) } else { (0.0, 1.0, 1.0) };
    let scale = r.h / ih * fx.scale;
    // Local space: image pixels with the feet (bottom centre) at the origin.
    let flip = if o.flip { -1.0 } else { 1.0 };
    let transform = Transform::from_translate(o.x * w, o.y * h - lift * r.h + fx.dy * h)
        .pre_rotate_at(o.rotation, 0.0, -r.h / 2.0)
        .pre_scale(sx * scale * flip, sy * scale)
        .pre_translate(-iw / 2.0, -ih);
    let pattern = Pattern::new(img.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, alpha, Transform::identity());
    let paint = Paint { shader: pattern, anti_alias: true, ..Paint::default() };
    if let Some(local) = Rect::from_xywh(0.0, 0.0, iw, ih) {
        target.fill_rect(local, &paint, transform, None);
    }
}

fn rounded_rect(r: Rect, radius: f32) -> Option<tiny_skia::Path> {
    let k = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    // Cubic approximation of a quarter circle.
    let c = k * (1.0 - 0.552_284_8);
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(l + k, t);
    pb.line_to(rt - k, t);
    pb.cubic_to(rt - c, t, rt, t + c, rt, t + k);
    pb.line_to(rt, b - k);
    pb.cubic_to(rt, b - c, rt - c, b, rt - k, b);
    pb.line_to(l + k, b);
    pb.cubic_to(l + c, b, l, b - c, l, b - k);
    pb.line_to(l, t + k);
    pb.cubic_to(l, t + c, l + c, t, l + k, t);
    pb.close();
    pb.finish()
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cell rectangles of a scene for a target of `w`×`h` pixels.
    pub fn cell_rects(project: &Project, scene: &Scene, w: f32, h: f32) -> Vec<mv_core::Rect> {
        let gap = project.settings.cell_gap * w.min(h);
        pixel_rects(scene.template, scene.ratio, w, h, gap)
    }

    /// Renders the frame at `t_ms` into `target`. The target may be any size with
    /// the project's aspect ratio; everything scales with it.
    pub fn render(&self, project: &Project, images: &dyn ImageSource, t_ms: u64, target: &mut Pixmap, quality: Quality) {
        let bg = project.settings.background;
        target.fill(tiny_skia::Color::from_rgba8(bg.0, bg.1, bg.2, 255));
        let (w, h) = (target.width() as f32, target.height() as f32);

        if let Some((i, local)) = project.scene_at(t_ms) {
            let scene = &project.scenes[i];
            let tr = scene.transition;
            let in_transition = i > 0 && tr.kind != TransitionKind::None && tr.duration_ms > 0 && local < tr.duration_ms;
            if in_transition {
                let prev = &project.scenes[i - 1];
                // The previous scene keeps moving through the transition.
                let prev_local = prev.duration_ms + local;
                let p = ease(local as f32 / tr.duration_ms as f32);
                let mut draw = |s: &Scene, idx: usize, at: u64, alpha: f32, dx: f32, dy: f32| {
                    self.draw_scene(project, images, s, idx, at, target, alpha, dx, dy, quality)
                };
                match tr.kind {
                    TransitionKind::Crossfade => {
                        draw(prev, i - 1, prev_local, 1.0, 0.0, 0.0);
                        draw(scene, i, local, p, 0.0, 0.0);
                    }
                    TransitionKind::FadeBlack => {
                        target.fill(tiny_skia::Color::BLACK);
                        if p < 0.5 {
                            self.draw_scene(project, images, prev, i - 1, prev_local, target, 1.0 - 2.0 * p, 0.0, 0.0, quality);
                        } else {
                            self.draw_scene(project, images, scene, i, local, target, 2.0 * p - 1.0, 0.0, 0.0, quality);
                        }
                    }
                    TransitionKind::SlideLeft => {
                        draw(prev, i - 1, prev_local, 1.0, -p * w, 0.0);
                        draw(scene, i, local, 1.0, (1.0 - p) * w, 0.0);
                    }
                    TransitionKind::SlideUp => {
                        draw(prev, i - 1, prev_local, 1.0, 0.0, -p * h);
                        draw(scene, i, local, 1.0, 0.0, (1.0 - p) * h);
                    }
                    TransitionKind::None => unreachable!(),
                }
            } else {
                self.draw_scene(project, images, scene, i, local, target, 1.0, 0.0, 0.0, quality);
            }
        }

        for o in project.overlays.iter().filter(|o| o.start_ms <= t_ms && t_ms < o.end_ms) {
            if let Some(text) = &o.text {
                self.draw_text_overlay(project, o, text, t_ms, target);
            } else if let Some(img) = images.image(o.media) {
                draw_overlay(project, o, &img, t_ms, target);
            }
        }

        if project.subtitle.enabled {
            let active: Vec<&mv_core::Lyric> = project.lyrics_at(t_ms).collect();
            if let Some(first) = active.first() {
                let text = active.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
                let st = &project.subtitle;
                let (alpha, fx) = animate(st.anim, first.start_ms, first.end_ms, 200, text.chars().count(), t_ms);
                self.text.draw_subtitle(target, &text, st, alpha, fx);
            }
        }
    }

    /// The style a text overlay is drawn with: the subtitle look, its own size and colour.
    fn text_style(project: &Project, o: &mv_core::Overlay) -> mv_core::SubtitleStyle {
        mv_core::SubtitleStyle { size: o.size.clamp(0.01, 0.5), color: o.color, box_color: None, ..project.subtitle.clone() }
    }

    fn draw_text_overlay(&self, project: &Project, o: &mv_core::Overlay, text: &str, t_ms: u64, target: &mut Pixmap) {
        let (w, h) = (target.width() as f32, target.height() as f32);
        let style = Self::text_style(project, o);
        let lift = if o.bounce { bounce(project, t_ms, o.bounce_strength).0 * style.size * h * 2.0 } else { 0.0 };
        let (alpha, mut fx) = animate(o.anim, o.start_ms, o.end_ms, o.fade_ms, text.chars().count(), t_ms);
        fx.rotation = o.rotation;
        self.text.draw_block(target, text, &style, o.x * w, o.y * h - lift, alpha, fx);
    }

    /// Where a subtitle line `text` sits in a `w`×`h` frame, box included.
    pub fn subtitle_bounds(&self, project: &Project, text: &str, w: f32, h: f32) -> mv_core::Rect {
        let style = &project.subtitle;
        let (bw, bh) = self.text.block_size(text, style, w, h);
        let pad = style.size * h * 0.2;
        let (cx, base) = (style.center_x.clamp(0.0, 1.0) * w, h * (1.0 - style.bottom));
        mv_core::Rect::new(cx - bw / 2.0 - pad, base - bh - pad, bw + pad * 2.0, bh + pad * 2.0)
    }

    /// Where an overlay sits in a `w`×`h` frame (ignoring bounce). `None` for a picture
    /// overlay whose picture isn't loaded.
    pub fn overlay_bounds(
        &self,
        project: &Project,
        images: &dyn ImageSource,
        o: &mv_core::Overlay,
        w: f32,
        h: f32,
    ) -> Option<mv_core::Rect> {
        match &o.text {
            Some(text) => {
                let style = Self::text_style(project, o);
                let (bw, bh) = self.text.block_size(text, &style, w, h);
                let pad = style.size * h * 0.2;
                Some(mv_core::Rect::new(o.x * w - bw / 2.0 - pad, o.y * h - bh - pad, bw + pad * 2.0, bh + pad * 2.0))
            }
            None => {
                let img = images.image(o.media)?;
                Some(overlay_rect(o, img.width() as f32, img.height() as f32, w, h))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_scene(
        &self,
        project: &Project,
        images: &dyn ImageSource,
        scene: &Scene,
        scene_index: usize,
        local_ms: u64,
        target: &mut Pixmap,
        alpha: f32,
        dx: f32,
        dy: f32,
        quality: Quality,
    ) {
        if alpha <= 0.0 {
            return;
        }
        let look = scene.look.unwrap_or(project.settings.look);
        if alpha < 1.0 || !look.is_neutral() {
            // Draw as one layer: fades don't darken what's below, and the look
            // colours only this scene (also during transitions).
            let mut layer = Pixmap::new(target.width(), target.height()).expect("same size");
            self.draw_scene_raw(project, images, scene, scene_index, local_ms, &mut layer, dx, dy, quality);
            if !look.is_neutral() {
                apply_look(&mut layer, &look);
            }
            let paint = PixmapPaint { opacity: alpha, ..PixmapPaint::default() };
            target.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
        } else {
            self.draw_scene_raw(project, images, scene, scene_index, local_ms, target, dx, dy, quality);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_scene_raw(
        &self,
        project: &Project,
        images: &dyn ImageSource,
        scene: &Scene,
        scene_index: usize,
        local_ms: u64,
        target: &mut Pixmap,
        dx: f32,
        dy: f32,
        quality: Quality,
    ) {
        let (w, h) = (target.width() as f32, target.height() as f32);
        let bg = project.settings.background;
        if let Some(r) = Rect::from_xywh(dx, dy, w, h) {
            target.fill_rect(r, &text::paint(bg, 1.0), Transform::identity(), None);
        }
        let m = local_ms as f32 / scene.duration_ms.max(1) as f32;
        for (ci, rect) in Self::cell_rects(project, scene, w, h).into_iter().enumerate() {
            let Some(cell) = scene.cells.get(ci) else { continue };
            let Some(img) = cell.media.and_then(|id| images.image(id)) else { continue };
            let motion = cell.motion.resolve(scene_index, ci);
            let pl = place(cell, motion, project.settings.motion_amount, m, rect, img.width() as f32, img.height() as f32);
            // Bicubic only pays off when enlarging; pictures are pre-shrunk close to output size.
            let filter = match quality {
                Quality::High if pl.scale > 1.0 => FilterQuality::Bicubic,
                _ => FilterQuality::Bilinear,
            };
            let transform = cell_transform(&pl, cell.rotate, img.width() as f32, img.height() as f32).post_translate(dx, dy);
            let pattern = Pattern::new(img.as_ref().as_ref(), SpreadMode::Pad, filter, 1.0, transform);
            let paint = Paint { shader: pattern, anti_alias: false, ..Paint::default() };
            // Only the part of the picture inside the cell is drawn.
            let visible = Rect::from_xywh(rect.x + dx, rect.y + dy, rect.w, rect.h);
            let radius = project.settings.cell_radius.clamp(0.0, 0.5) * rect.w.min(rect.h);
            match visible {
                Some(r) if radius >= 0.5 => {
                    if let Some(path) = rounded_rect(r, radius) {
                        let paint = Paint { anti_alias: true, ..paint };
                        target.fill_path(&path, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
                    }
                }
                Some(r) => target.fill_rect(r, &paint, Transform::identity(), None),
                None => {}
            }
        }
    }

    /// Convenience: renders a new `width`×`height` frame.
    pub fn frame(&self, project: &Project, images: &dyn ImageSource, t_ms: u64, width: u32, height: u32, quality: Quality) -> Pixmap {
        let mut p = Pixmap::new(width.max(1), height.max(1)).expect("non-zero size");
        self.render(project, images, t_ms, &mut p, quality);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mv_core::{Cell, MediaKind, Template};
    use std::sync::Arc;

    fn solid(w: u32, h: u32, rgb: (u8, u8, u8)) -> Arc<Pixmap> {
        let mut p = Pixmap::new(w, h).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(rgb.0, rgb.1, rgb.2, 255));
        Arc::new(p)
    }

    fn px(p: &Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
        let c = p.pixel(x, y).unwrap();
        (c.red(), c.green(), c.blue())
    }

    #[test]
    fn cover_fills_the_frame_and_contain_letterboxes() {
        let cell = Cell::default();
        let rect = mv_core::Rect::new(0.0, 0.0, 160.0, 90.0);
        let pl = place(&cell, Motion::None, 0.0, 0.0, rect, 100.0, 100.0);
        assert_eq!(pl.scale, 1.6);
        assert_eq!((pl.x, pl.y), (0.0, -35.0));
        let contain = Cell { fit: Fit::Contain, ..Cell::default() };
        let pl = place(&contain, Motion::None, 0.0, 0.0, rect, 100.0, 100.0);
        assert_eq!((pl.x, pl.scale), (35.0, 0.9));
    }

    #[test]
    fn keyframes_and_quarter_turns() {
        let rect = mv_core::Rect::new(0.0, 0.0, 100.0, 100.0);
        let cell = Cell {
            start_view: mv_core::View { zoom: 1.0, pan_x: 0.0, pan_y: 0.0 },
            end_view: mv_core::View { zoom: 2.0, pan_x: 1.0, pan_y: 0.0 },
            ..Cell::default()
        };
        assert_eq!(place(&cell, Motion::Custom, 0.0, 0.0, rect, 100.0, 100.0).scale, 1.0);
        let end = place(&cell, Motion::Custom, 0.0, 1.0, rect, 100.0, 100.0);
        assert_eq!((end.scale, end.x), (2.0, -100.0));

        // A tall picture turned a quarter fills a wide cell like a wide picture would.
        let turned = Cell { rotate: 1, fit: Fit::Contain, ..Cell::default() };
        let pl = place(&turned, Motion::None, 0.0, 0.0, mv_core::Rect::new(0.0, 0.0, 200.0, 100.0), 50.0, 100.0);
        assert_eq!((pl.w, pl.h), (200.0, 100.0));
        let t = cell_transform(&pl, 1, 50.0, 100.0);
        let mut corner = tiny_skia::Point::from_xy(0.0, 0.0);
        t.map_point(&mut corner);
        assert!((corner.x - 200.0).abs() < 1e-3 && corner.y.abs() < 1e-3, "{corner:?}");
    }

    #[test]
    fn entrance_animations() {
        let (a, fx) = animate(TextAnim::Typewriter, 1000, 5000, 0, 10, 1350);
        assert!(a > 0.9 && (fx.reveal - 0.5).abs() < 1e-3);
        let (a0, fx0) = animate(TextAnim::Pop, 1000, 5000, 0, 0, 1000);
        assert!(a0 == 0.0 && fx0.scale < 0.5);
        let (a1, fx1) = animate(TextAnim::Pop, 1000, 5000, 0, 0, 2000);
        assert!(a1 == 1.0 && (fx1.scale - 1.0).abs() < 1e-3);
        assert_eq!(animate(TextAnim::None, 1000, 5000, 300, 0, 1000).0, 1.0);
    }

    #[test]
    fn scene_looks_colour_only_their_scene() {
        let mut p = Project::new(40, 20);
        p.settings.motion_amount = 0.0;
        let a = p.add_media("a", "a", MediaKind::Image, None);
        p.insert_images(0, &[a, a], Template::Single);
        p.scenes[0].look = Some(mv_core::Look { filter: mv_core::Filter::Mono, ..Default::default() });
        let cache = ImageCache::new(100);
        cache.insert(a, solid(4, 2, (220, 30, 30)));
        let r = Renderer::new();
        let (r0, g0, _) = px(&r.frame(&p, &cache, 100, 40, 20, Quality::High), 20, 10);
        assert_eq!(r0, g0);
        let (r1, g1, _) = px(&r.frame(&p, &cache, 3900, 40, 20, Quality::High), 20, 10);
        assert!(r1 > g1 + 100);
    }

    #[test]
    fn pans_sweep_across_the_overflow() {
        let rect = mv_core::Rect::new(0.0, 0.0, 100.0, 100.0);
        let a = place(&Cell::default(), Motion::PanLeft, 0.2, 0.0, rect, 100.0, 100.0);
        let b = place(&Cell::default(), Motion::PanLeft, 0.2, 1.0, rect, 100.0, 100.0);
        assert!((a.x - 0.0).abs() < 1e-4 && (b.x + 20.0).abs() < 1e-4, "{a:?} {b:?}");
    }

    #[test]
    fn renders_two_cells_and_crossfades() {
        let mut p = Project::new(160, 90);
        p.settings.motion_amount = 0.0;
        let a = p.add_media("a", "a", MediaKind::Image, None);
        let b = p.add_media("b", "b", MediaKind::Image, None);
        p.insert_images(0, &[a, b], Template::Columns2);
        p.insert_images(1, &[b], Template::Single);
        p.scenes[1].transition = mv_core::Transition { kind: TransitionKind::Crossfade, duration_ms: 1000 };
        let cache = ImageCache::new(1000);
        cache.insert(a, solid(10, 10, (255, 0, 0)));
        cache.insert(b, solid(10, 10, (0, 0, 255)));
        let r = Renderer::new();

        let f = r.frame(&p, &cache, 0, 160, 90, Quality::High);
        assert_eq!(px(&f, 10, 45), (255, 0, 0));
        assert_eq!(px(&f, 150, 45), (0, 0, 255));

        // Halfway through the crossfade the left half is a red/blue mix.
        let f = r.frame(&p, &cache, 3500, 160, 90, Quality::High);
        let (red, _, blue) = px(&f, 10, 45);
        assert!(red > 100 && blue > 100, "{red} {blue}");
    }

    #[test]
    fn overlays_draw_over_scenes_and_hop_on_the_beat() {
        let mut p = Project::new(200, 100);
        p.settings.motion_amount = 0.0;
        let bg = p.add_media("bg", "bg", MediaKind::Image, None);
        let ch = p.add_media("ch", "ch", MediaKind::Image, None);
        p.insert_images(0, &[bg], Template::Single);
        let id = p.add_overlay(ch, 0, 3000);
        let i = p.overlay_index(id).unwrap();
        let o = &mut p.overlays[i];
        (o.x, o.y, o.size, o.fade_ms, o.bounce) = (0.5, 1.0, 0.5, 0, false);
        let cache = ImageCache::new(1000);
        cache.insert(bg, solid(10, 10, (0, 0, 255)));
        cache.insert(ch, solid(10, 10, (255, 0, 0)));
        let f = Renderer::new().frame(&p, &cache, 100, 200, 100, Quality::High);
        // 50 px tall square, feet at the bottom centre.
        assert_eq!(px(&f, 100, 90), (255, 0, 0));
        assert_eq!(px(&f, 100, 40), (0, 0, 255));
        assert_eq!(px(&f, 60, 90), (0, 0, 255));

        p.beat = Some(mv_core::Beat { bpm: 60.0, offset_ms: 0, in_file: false });
        assert_eq!(bounce(&p, 0, 0.1).0, 0.0);
        let mid = bounce(&p, 470, 0.1);
        assert!(mid.0 > 0.09 && mid.2 > 1.0, "{mid:?}");
    }

    #[test]
    fn rounded_cells_leave_corners_to_the_background() {
        let mut p = Project::new(100, 100);
        p.settings.motion_amount = 0.0;
        p.settings.cell_radius = 0.3;
        let a = p.add_media("a", "a", MediaKind::Image, None);
        p.insert_images(0, &[a], Template::Single);
        let cache = ImageCache::new(100);
        cache.insert(a, solid(10, 10, (255, 0, 0)));
        let f = Renderer::new().frame(&p, &cache, 0, 100, 100, Quality::High);
        assert_eq!(px(&f, 1, 1), (0, 0, 0));
        assert_eq!(px(&f, 50, 50), (255, 0, 0));
    }

    #[test]
    fn text_overlays_draw_where_their_bounds_say() {
        let mut p = Project::new(400, 200);
        p.subtitle.enabled = false;
        let id = p.add_text_overlay("제목", 0, 2000);
        let i = p.overlay_index(id).unwrap();
        p.overlays[i].fade_ms = 0;
        let r = Renderer::new();
        let cache = ImageCache::new(10);
        let b = r.overlay_bounds(&p, &cache, &p.overlays[i], 400.0, 200.0).unwrap();
        let f = r.frame(&p, &cache, 500, 400, 200, Quality::High);
        let lit: Vec<(u32, u32)> = (0..400).flat_map(|x| (0..200).map(move |y| (x, y))).filter(|&(x, y)| px(&f, x, y).0 > 200).collect();
        assert!(!lit.is_empty());
        assert!(lit.iter().all(|&(x, y)| b.contains(x as f32, y as f32)), "text outside {b:?}");
    }

    #[test]
    fn draws_korean_subtitles() {
        let mut p = Project::new(640, 360);
        p.lyrics = vec![mv_core::Lyric { start_ms: 0, end_ms: 1000, text: "안녕하세요 가사".into() }];
        let f = Renderer::new().frame(&p, &ImageCache::new(10), 500, 640, 360, Quality::High);
        let white = (0..640).flat_map(|x| (240..360).map(move |y| (x, y))).filter(|&(x, y)| px(&f, x, y).0 > 220).count();
        assert!(white > 100, "subtitle pixels: {white}");
    }
}
