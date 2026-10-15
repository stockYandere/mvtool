//! Subtitle drawing: glyph outlines turned into vector paths, so the outline
//! stroke and fill stay crisp at any output size.

use ab_glyph::{Font, FontArc, GlyphId, OutlineCurve, PxScale, ScaleFont};
use mv_core::{Rgba, SubtitleStyle};
use tiny_skia::{FillRule, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

pub struct TextRenderer {
    regular: FontArc,
    bold: FontArc,
}

static REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NanumGothic-Regular.ttf");
static BOLD: &[u8] = include_bytes!("../../../assets/fonts/NanumGothic-Bold.ttf");

pub(crate) fn paint(c: Rgba, alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, (c.3 as f32 * alpha.clamp(0.0, 1.0)).round() as u8);
    p.anti_alias = true;
    p
}

impl Default for TextRenderer {
    fn default() -> Self {
        TextRenderer {
            regular: FontArc::try_from_slice(REGULAR).expect("bundled font"),
            bold: FontArc::try_from_slice(BOLD).expect("bundled font"),
        }
    }
}

impl TextRenderer {
    fn font(&self, bold: bool) -> &FontArc {
        if bold { &self.bold } else { &self.regular }
    }

    fn width(&self, font: &FontArc, scale: PxScale, text: &str) -> f32 {
        let sf = font.as_scaled(scale);
        let mut prev: Option<GlyphId> = None;
        let mut w = 0.0;
        for c in text.chars() {
            let id = sf.glyph_id(c);
            if let Some(p) = prev {
                w += sf.kern(p, id);
            }
            w += sf.h_advance(id);
            prev = Some(id);
        }
        w
    }

    /// Breaks text into lines no wider than `max`, preferring spaces, else any character.
    fn wrap(&self, font: &FontArc, scale: PxScale, text: &str, max: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for para in text.lines() {
            let mut line = String::new();
            for word in para.split_inclusive(' ') {
                let candidate = format!("{line}{word}");
                if self.width(font, scale, candidate.trim_end()) <= max || line.is_empty() {
                    line = candidate;
                } else {
                    lines.push(line.trim_end().to_string());
                    line = word.to_string();
                }
                // A single word wider than the line: break it by characters.
                while self.width(font, scale, line.trim_end()) > max && line.chars().count() > 1 {
                    let mut cut = String::new();
                    for c in line.chars() {
                        if self.width(font, scale, &format!("{cut}{c}")) > max && !cut.is_empty() {
                            break;
                        }
                        cut.push(c);
                    }
                    let rest = line[cut.len()..].to_string();
                    lines.push(cut);
                    line = rest;
                }
            }
            lines.push(line.trim_end().to_string());
        }
        lines.retain(|l| !l.is_empty());
        lines
    }

    fn line_path(&self, font: &FontArc, scale: PxScale, text: &str, x: f32, baseline: f32) -> Option<tiny_skia::Path> {
        let sf = font.as_scaled(scale);
        let (sx, sy) = (sf.h_scale_factor(), sf.v_scale_factor());
        let mut pb = PathBuilder::new();
        let mut pen = x;
        let mut prev: Option<GlyphId> = None;
        for c in text.chars() {
            let id = sf.glyph_id(c);
            if let Some(p) = prev {
                pen += sf.kern(p, id);
            }
            if let Some(outline) = font.outline(id) {
                let map = |p: ab_glyph::Point| (pen + p.x * sx, baseline - p.y * sy);
                let mut start: Option<(f32, f32)> = None;
                let mut last: Option<(f32, f32)> = None;
                for curve in &outline.curves {
                    let (p0, end) = match curve {
                        OutlineCurve::Line(a, b) => (map(*a), map(*b)),
                        OutlineCurve::Quad(a, _, c) => (map(*a), map(*c)),
                        OutlineCurve::Cubic(a, _, _, d) => (map(*a), map(*d)),
                    };
                    if last != Some(p0) {
                        pb.move_to(p0.0, p0.1);
                        start = Some(p0);
                    }
                    match curve {
                        OutlineCurve::Line(_, _) => pb.line_to(end.0, end.1),
                        OutlineCurve::Quad(_, b, _) => {
                            let b = map(*b);
                            pb.quad_to(b.0, b.1, end.0, end.1)
                        }
                        OutlineCurve::Cubic(_, b, c, _) => {
                            let (b, c) = (map(*b), map(*c));
                            pb.cubic_to(b.0, b.1, c.0, c.1, end.0, end.1)
                        }
                    }
                    if Some(end) == start {
                        pb.close();
                        last = None;
                    } else {
                        last = Some(end);
                    }
                }
            }
            pen += sf.h_advance(id);
            prev = Some(id);
        }
        pb.finish()
    }

    /// Draws subtitle text centred near the bottom of the frame.
    pub fn draw_subtitle(&self, pixmap: &mut Pixmap, text: &str, style: &SubtitleStyle, alpha: f32) {
        let (w, h) = (pixmap.width() as f32, pixmap.height() as f32);
        let size = (style.size * h).max(4.0);
        let scale = PxScale::from(size);
        let font = self.font(style.bold);
        let lines = self.wrap(font, scale, text, w * 0.9);
        if lines.is_empty() {
            return;
        }
        let line_h = size * 1.3;
        let last_baseline = h * (1.0 - style.bottom);
        let stroke_w = style.outline_width * size * 2.0;

        if let Some(bg) = style.box_color {
            let widest = lines.iter().map(|l| self.width(font, scale, l)).fold(0.0, f32::max);
            let pad = size * 0.35;
            let top = last_baseline - (lines.len() - 1) as f32 * line_h - size * 0.95 - pad;
            let bottom = last_baseline + size * 0.3 + pad;
            if let Some(r) = Rect::from_ltrb((w - widest) / 2.0 - pad, top, (w + widest) / 2.0 + pad, bottom) {
                pixmap.fill_rect(r, &paint(bg, alpha), Transform::identity(), None);
            }
        }

        for (i, line) in lines.iter().enumerate() {
            let baseline = last_baseline - (lines.len() - 1 - i) as f32 * line_h;
            let x = (w - self.width(font, scale, line)) / 2.0;
            let Some(path) = self.line_path(font, scale, line, x, baseline) else { continue };
            if stroke_w > 0.0 && style.outline.3 > 0 {
                let stroke = Stroke { width: stroke_w, line_join: LineJoin::Round, ..Stroke::default() };
                pixmap.stroke_path(&path, &paint(style.outline, alpha), &stroke, Transform::identity(), None);
            }
            pixmap.fill_path(&path, &paint(style.color, alpha), FillRule::Winding, Transform::identity(), None);
        }
    }
}
