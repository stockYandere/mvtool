//! Frame templates: how a scene's frame is divided into picture cells.

use serde::{Deserialize, Serialize};

/// A rectangle in normalized frame coordinates (0.0 ..= 1.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Template {
    #[default]
    Single,
    /// Two cells side by side.
    Columns2,
    /// Two cells stacked.
    Rows2,
    Columns3,
    Rows3,
    /// One large cell on the left, two stacked on the right.
    BigLeft3,
    /// One large cell on top, two side by side below.
    BigTop3,
    Grid4,
    /// Three columns by two rows.
    Grid6,
}

impl Template {
    pub const ALL: [Template; 9] = [
        Template::Single,
        Template::Columns2,
        Template::Rows2,
        Template::Columns3,
        Template::Rows3,
        Template::BigLeft3,
        Template::BigTop3,
        Template::Grid4,
        Template::Grid6,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Template::Single => "1칸",
            Template::Columns2 => "2칸 좌우",
            Template::Rows2 => "2칸 위아래",
            Template::Columns3 => "3칸 좌우",
            Template::Rows3 => "3칸 위아래",
            Template::BigLeft3 => "3칸 왼쪽 크게",
            Template::BigTop3 => "3칸 위 크게",
            Template::Grid4 => "4칸 격자",
            Template::Grid6 => "6칸 격자",
        }
    }

    pub fn cell_count(self) -> usize {
        self.rects(0.5).len()
    }

    /// Whether `ratio` moves a divider in this template.
    pub fn uses_ratio(self) -> bool {
        matches!(
            self,
            Template::Columns2 | Template::Rows2 | Template::BigLeft3 | Template::BigTop3 | Template::Grid4
        )
    }

    /// Cell rectangles in normalized coordinates. `ratio` is the main divider position.
    pub fn rects(self, ratio: f32) -> Vec<Rect> {
        let r = ratio.clamp(0.1, 0.9);
        let third = 1.0 / 3.0;
        match self {
            Template::Single => vec![Rect::new(0.0, 0.0, 1.0, 1.0)],
            Template::Columns2 => vec![Rect::new(0.0, 0.0, r, 1.0), Rect::new(r, 0.0, 1.0 - r, 1.0)],
            Template::Rows2 => vec![Rect::new(0.0, 0.0, 1.0, r), Rect::new(0.0, r, 1.0, 1.0 - r)],
            Template::Columns3 => (0..3).map(|i| Rect::new(i as f32 * third, 0.0, third, 1.0)).collect(),
            Template::Rows3 => (0..3).map(|i| Rect::new(0.0, i as f32 * third, 1.0, third)).collect(),
            Template::BigLeft3 => vec![
                Rect::new(0.0, 0.0, r, 1.0),
                Rect::new(r, 0.0, 1.0 - r, 0.5),
                Rect::new(r, 0.5, 1.0 - r, 0.5),
            ],
            Template::BigTop3 => vec![
                Rect::new(0.0, 0.0, 1.0, r),
                Rect::new(0.0, r, 0.5, 1.0 - r),
                Rect::new(0.5, r, 0.5, 1.0 - r),
            ],
            Template::Grid4 => vec![
                Rect::new(0.0, 0.0, r, 0.5),
                Rect::new(r, 0.0, 1.0 - r, 0.5),
                Rect::new(0.0, 0.5, r, 0.5),
                Rect::new(r, 0.5, 1.0 - r, 0.5),
            ],
            Template::Grid6 => (0..6)
                .map(|i| Rect::new((i % 3) as f32 * third, (i / 3) as f32 * 0.5, third, 0.5))
                .collect(),
        }
    }

    /// Default divider position for a template.
    pub fn default_ratio(self) -> f32 {
        match self {
            Template::BigLeft3 | Template::BigTop3 => 0.6,
            _ => 0.5,
        }
    }
}

/// Cell rectangles in pixels with `gap` pixels between neighbouring cells
/// (no gap at the outer frame edge).
pub fn pixel_rects(template: Template, ratio: f32, width: f32, height: f32, gap: f32) -> Vec<Rect> {
    let half = gap / 2.0;
    template
        .rects(ratio)
        .into_iter()
        .map(|r| {
            let (mut x0, mut y0) = (r.x * width, r.y * height);
            let (mut x1, mut y1) = ((r.x + r.w) * width, (r.y + r.h) * height);
            if r.x > 0.001 {
                x0 += half;
            }
            if r.y > 0.001 {
                y0 += half;
            }
            if r.x + r.w < 0.999 {
                x1 -= half;
            }
            if r.y + r.h < 0.999 {
                y1 -= half;
            }
            Rect::new(x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_covers_the_frame_exactly() {
        for t in Template::ALL {
            for ratio in [0.3, 0.5, 0.7] {
                let area: f32 = t.rects(ratio).iter().map(|r| r.w * r.h).sum();
                assert!((area - 1.0).abs() < 1e-4, "{t:?} covers {area}");
            }
        }
    }

    #[test]
    fn gaps_shrink_inner_edges_only() {
        let rects = pixel_rects(Template::Columns2, 0.5, 1000.0, 500.0, 10.0);
        assert_eq!(rects[0], Rect::new(0.0, 0.0, 495.0, 500.0));
        assert_eq!(rects[1], Rect::new(505.0, 0.0, 495.0, 500.0));
    }
}
