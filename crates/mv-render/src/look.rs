//! Colour looks (filters and adjustments) as one 3×4 colour matrix per scene.

use mv_core::{Filter, Look};
use tiny_skia::Pixmap;

/// Maps `[r, g, b, 1]` to new `r, g, b` (values in 0–1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorMatrix([[f32; 4]; 3]);

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

impl ColorMatrix {
    pub const IDENTITY: ColorMatrix = ColorMatrix([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);

    /// `self` first, then `next`.
    fn then(self, next: ColorMatrix) -> ColorMatrix {
        let (a, b) = (self.0, next.0);
        let mut out = [[0.0; 4]; 3];
        for (r, row) in out.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = (0..3).map(|k| b[r][k] * a[k][c]).sum::<f32>() + if c == 3 { b[r][3] } else { 0.0 };
            }
        }
        ColorMatrix(out)
    }

    fn mix(self, other: ColorMatrix, t: f32) -> ColorMatrix {
        let mut out = self.0;
        for (r, row) in out.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v += (other.0[r][c] - *v) * t;
            }
        }
        ColorMatrix(out)
    }

    fn saturation(s: f32) -> ColorMatrix {
        let mut m = [[0.0; 4]; 3];
        for (r, row) in m.iter_mut().enumerate() {
            for c in 0..3 {
                row[c] = (1.0 - s) * LUMA[c] + if r == c { s } else { 0.0 };
            }
        }
        ColorMatrix(m)
    }

    fn contrast(k: f32) -> ColorMatrix {
        let o = 0.5 * (1.0 - k);
        ColorMatrix([[k, 0.0, 0.0, o], [0.0, k, 0.0, o], [0.0, 0.0, k, o]])
    }

    fn channels(r: f32, g: f32, b: f32, lift: f32) -> ColorMatrix {
        ColorMatrix([[r, 0.0, 0.0, lift], [0.0, g, 0.0, lift], [0.0, 0.0, b, lift]])
    }

    fn filter(f: Filter) -> ColorMatrix {
        let id = ColorMatrix::IDENTITY;
        match f {
            Filter::None => id,
            Filter::Mono => ColorMatrix::saturation(0.0).then(ColorMatrix::contrast(1.1)),
            Filter::Vintage => ColorMatrix([
                [0.393 * 0.85, 0.769 * 0.85, 0.189 * 0.85, 0.06],
                [0.349 * 0.85, 0.686 * 0.85, 0.168 * 0.85, 0.05],
                [0.272 * 0.85, 0.534 * 0.85, 0.131 * 0.85, 0.04],
            ]),
            Filter::Warm => ColorMatrix::channels(1.08, 1.0, 0.86, 0.015),
            Filter::Cool => ColorMatrix::channels(0.9, 1.0, 1.12, 0.01),
            Filter::Vivid => ColorMatrix::saturation(1.4).then(ColorMatrix::contrast(1.12)),
            Filter::Faded => {
                ColorMatrix::saturation(0.75).then(ColorMatrix::contrast(0.8)).then(ColorMatrix::channels(1.0, 1.0, 1.0, 0.06))
            }
            Filter::Film => {
                ColorMatrix::saturation(0.88).then(ColorMatrix::contrast(1.1)).then(ColorMatrix::channels(1.04, 1.0, 0.94, 0.03))
            }
        }
    }

    pub fn from_look(look: &Look) -> ColorMatrix {
        let base = ColorMatrix::IDENTITY.mix(ColorMatrix::filter(look.filter), look.strength.clamp(0.0, 1.0));
        let w = look.warmth.clamp(-1.0, 1.0);
        base.then(ColorMatrix::saturation(1.0 + look.saturation.clamp(-1.0, 1.0)))
            .then(ColorMatrix::contrast(1.0 + look.contrast.clamp(-1.0, 1.0) * 0.6))
            .then(ColorMatrix::channels(1.0 + 0.12 * w, 1.0, 1.0 - 0.12 * w, look.brightness.clamp(-1.0, 1.0) * 0.25))
    }
}

/// Applies a look to every pixel (premultiplied RGBA).
pub fn apply_look(pixmap: &mut Pixmap, look: &Look) {
    let m = ColorMatrix::from_look(look).0;
    for px in pixmap.data_mut().chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            continue;
        }
        let af = a as f32 / 255.0;
        let (r, g, b) = (px[0] as f32 / 255.0 / af, px[1] as f32 / 255.0 / af, px[2] as f32 / 255.0 / af);
        for (c, row) in m.iter().enumerate() {
            let v = (row[0] * r + row[1] * g + row[2] * b + row[3]).clamp(0.0, 1.0);
            px[c] = (v * af * 255.0 + 0.5) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(look: Look, rgb: (u8, u8, u8)) -> (u8, u8, u8) {
        let mut p = Pixmap::new(1, 1).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(rgb.0, rgb.1, rgb.2, 255));
        apply_look(&mut p, &look);
        let c = p.pixel(0, 0).unwrap();
        (c.red(), c.green(), c.blue())
    }

    #[test]
    fn neutral_look_changes_nothing() {
        assert_eq!(ColorMatrix::from_look(&Look::default()), ColorMatrix::IDENTITY);
        assert_eq!(apply(Look::default(), (10, 128, 250)), (10, 128, 250));
    }

    #[test]
    fn filters_and_adjustments_do_what_they_say() {
        let (r, g, b) = apply(Look { filter: Filter::Mono, ..Look::default() }, (200, 50, 50));
        assert!(r == g && g == b, "mono: {r} {g} {b}");
        let half = apply(Look { filter: Filter::Mono, strength: 0.5, ..Look::default() }, (200, 50, 50));
        assert!(half.0 > half.1, "half strength keeps some colour");
        let bright = apply(Look { brightness: 0.5, ..Look::default() }, (100, 100, 100));
        assert!(bright.0 > 120);
        let warm = apply(Look { warmth: 1.0, ..Look::default() }, (128, 128, 128));
        assert!(warm.0 > warm.2);
    }
}
