//! A pixel buffer and what a drawing paints on it: convex polygon fills by
//! pixel centre, one-pixel lines, and the bitmap font. No anti-aliasing, so
//! a fill's pixels hold exactly its colour.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::colour::{BACKGROUND, Rgb};
use super::font;
use super::{Drawing, Shape};

pub(crate) struct Canvas {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// RGB, row by row from the top.
    pub(crate) pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        let mut pixels = Vec::with_capacity(width * height * 3);
        for _ in 0..width * height {
            pixels.extend_from_slice(&[BACKGROUND.0, BACKGROUND.1, BACKGROUND.2]);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Paint every shape in order.
    pub(crate) fn of(drawing: &Drawing) -> Self {
        let mut canvas = Self::new(drawing.width as usize, drawing.height as usize);
        for shape in &drawing.shapes {
            match shape {
                Shape::Polygon {
                    points,
                    fill,
                    stroke,
                } => {
                    if let Some(fill) = fill {
                        canvas.fill(points, *fill);
                    }
                    canvas.stroke(points, *stroke);
                }
                Shape::Text { at, text, colour } => canvas.text(*at, text, *colour),
            }
        }
        canvas
    }

    fn set(&mut self, x: i64, y: i64, colour: Rgb) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }
        let at = (y as usize * self.width + x as usize) * 3;
        self.pixels[at..at + 3].copy_from_slice(&[colour.0, colour.1, colour.2]);
    }

    fn fill(&mut self, points: &[[f64; 2]], colour: Rgb) {
        for [row, start, end] in spans(points, self.width as i64, self.height as i64) {
            for column in start..end {
                self.set(column, row, colour);
            }
        }
    }

    fn stroke(&mut self, points: &[[f64; 2]], colour: Rgb) {
        for index in 0..points.len() {
            let (a, b) = (points[index], points[(index + 1) % points.len()]);
            let steps = line_steps(a, b);
            for step in 0..=steps {
                let [x, y] = line_pixel(a, b, steps, step);
                self.set(x, y, colour);
            }
        }
    }

    /// Text with its top-left corner at `at`.
    fn text(&mut self, at: [f64; 2], text: &str, colour: Rgb) {
        let left = at[0].round() as i64;
        let top = at[1].round() as i64;
        let scale = font::SCALE as i64;
        for (place, character) in text.chars().enumerate() {
            let origin = left + place as i64 * font::ADVANCE as i64;
            for (row, bits) in font::glyph(character).iter().enumerate() {
                for column in 0..font::COLUMNS {
                    if bits & (0x10 >> column) == 0 {
                        continue;
                    }
                    for dy in 0..scale {
                        for dx in 0..scale {
                            self.set(
                                origin + column as i64 * scale + dx,
                                top + row as i64 * scale + dy,
                                colour,
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Whether a polygon paints at least one pixel of a `width` by `height`
/// image, by the rules the canvas paints with: when `filled`, a pixel centre
/// inside it; and a sample of its one-pixel outline. An outline around the
/// whole image paints nothing of it.
pub(super) fn shows(points: &[[f64; 2]], filled: bool, width: u32, height: u32) -> bool {
    let (width, height) = (i64::from(width), i64::from(height));
    if filled && !spans(points, width, height).is_empty() {
        return true;
    }
    (0..points.len()).any(|index| {
        let (a, b) = (points[index], points[(index + 1) % points.len()]);
        line_shows(a, b, width, height)
    })
}

/// Each image row's span of pixels whose centres lie inside the polygon,
/// left edge inclusive, clipped to the image: `[row, start, end)`. Empty
/// spans are left out.
fn spans(points: &[[f64; 2]], width: i64, height: i64) -> Vec<[i64; 3]> {
    let low = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let high = points
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let first = (low - 0.5).ceil().max(0.0) as i64;
    let last = ((high - 0.5).ceil() as i64).min(height);
    let mut spans = Vec::new();
    for row in first..last {
        let centre = row as f64 + 0.5;
        let mut crossings: Vec<f64> = Vec::new();
        for index in 0..points.len() {
            let [ax, ay] = points[index];
            let [bx, by] = points[(index + 1) % points.len()];
            if (ay <= centre && centre < by) || (by <= centre && centre < ay) {
                crossings.push(ax + (centre - ay) * (bx - ax) / (by - ay));
            }
        }
        crossings.sort_by(f64::total_cmp);
        for [left, right] in crossings.as_chunks::<2>().0 {
            let start = (left - 0.5).ceil().max(0.0) as i64;
            let end = ((right - 0.5).ceil() as i64).min(width);
            if start < end {
                spans.push([row, start, end]);
            }
        }
    }
    spans
}

/// How many steps a one-pixel line from `a` to `b` takes; it samples
/// `steps + 1` points, ends included.
fn line_steps(a: [f64; 2], b: [f64; 2]) -> i64 {
    (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.0) as i64
}

/// The pixel the line's `step`th sample falls in.
fn line_pixel(a: [f64; 2], b: [f64; 2], steps: i64, step: i64) -> [i64; 2] {
    let along = step as f64 / steps as f64;
    let x = a[0] + (b[0] - a[0]) * along;
    let y = a[1] + (b[1] - a[1]) * along;
    [x.floor() as i64, y.floor() as i64]
}

/// Whether a sample of the line from `a` to `b` lands in the image. Only
/// the steps near the image are tried, so a long edge far outside it
/// costs nothing.
fn line_shows(a: [f64; 2], b: [f64; 2], width: i64, height: i64) -> bool {
    // The part of the line within a pixel of the image, as a range of `t`
    // from 0 at `a` to 1 at `b` (Liang–Barsky).
    let (mut low, mut high) = (0.0_f64, 1.0_f64);
    for (axis, limit) in [(0, width as f64), (1, height as f64)] {
        let delta = b[axis] - a[axis];
        let (near, far) = (-1.0 - a[axis], limit + 1.0 - a[axis]);
        if delta == 0.0 {
            if near > 0.0 || far < 0.0 {
                return false;
            }
            continue;
        }
        let (t0, t1) = (near / delta, far / delta);
        low = low.max(t0.min(t1));
        high = high.min(t0.max(t1));
    }
    if low > high {
        return false;
    }
    let steps = line_steps(a, b);
    let first = ((low * steps as f64).floor() as i64).max(0);
    let last = ((high * steps as f64).ceil() as i64).min(steps);
    (first..=last).any(|step| {
        let [x, y] = line_pixel(a, b, steps, step);
        (0..width).contains(&x) && (0..height).contains(&y)
    })
}
