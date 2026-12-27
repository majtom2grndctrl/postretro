// Scaling a frame to a tile's size.
// See: context/lib/rendering_pipeline.md §7.8

use std::iter::zip;

use postretro_level_format::glow_texels::build_srgb_to_linear_lut;

/// The linear light of one pixel, or a sum of several.
type Light = [f32; 3];

/// Brings frames of one size to another: each new pixel is the mean linear light
/// of the part of the frame it covers. A flat colour then stays the colour it
/// is, and a thin bright line keeps its light where skipping pixels loses it.
pub(super) struct Scaler {
    from: [u32; 2],
    to: [u32; 2],
    linear: [f32; 256],
}

impl Scaler {
    pub(super) fn new(from: [u32; 2], to: [u32; 2]) -> Self {
        Self {
            from,
            to,
            linear: build_srgb_to_linear_lut(),
        }
    }

    /// Hands `write` each new row in turn, as opaque RGBA8. `rgba` is a whole
    /// frame, tightly packed.
    pub(super) fn scale(&self, rgba: &[u8], mut write: impl FnMut(u32, &[u8])) {
        let [columns, rows] = [0, 1].map(|axis| covered(self.from[axis], self.to[axis]));
        let mut old_rows = rgba.chunks_exact(self.from[0] as usize * 4);
        // One old row, narrowed. Two new rows may share it.
        let mut narrowed = vec![Light::default(); self.to[0] as usize];
        let mut narrowed_row = None;
        let mut encoded = vec![u8::MAX; self.to[0] as usize * 4];
        for (y, parts) in (0..).zip(rows) {
            let mut sums = vec![Light::default(); self.to[0] as usize];
            for (row, weight) in parts {
                if narrowed_row != Some(row) {
                    let old = old_rows.next().expect("the frame has the row");
                    self.narrow(old, &columns, &mut narrowed);
                    narrowed_row = Some(row);
                }
                for (sum, light) in zip(&mut sums, &narrowed) {
                    add(sum, *light, weight);
                }
            }
            for (pixel, sum) in zip(encoded.as_chunks_mut::<4>().0, &sums) {
                for (channel, light) in zip(pixel, sum) {
                    *channel = encode(light / self.from[1] as f32);
                }
            }
            write(y, &encoded);
        }
    }

    fn narrow(&self, old: &[u8], columns: &[Vec<(u32, f32)>], narrowed: &mut [Light]) {
        for (light, parts) in zip(narrowed, columns) {
            let mut sum = Light::default();
            for &(column, weight) in parts {
                let at = column as usize * 4;
                let pixel = [0, 1, 2].map(|channel| self.linear[usize::from(old[at + channel])]);
                add(&mut sum, pixel, weight);
            }
            *light = sum.map(|channel| channel / self.from[0] as f32);
        }
    }
}

/// For each of `new` pixels along a side, the ones of `old` it covers, in order,
/// each with how much of it. A new pixel's weights add up to `old`.
fn covered(old: u32, new: u32) -> Vec<Vec<(u32, f32)>> {
    // Counted in parts of which an old pixel has `new` and a new one `old`.
    let [old, new] = [old, new].map(u64::from);
    (0..new)
        .map(|pixel| {
            let [start, end] = [pixel * old, (pixel + 1) * old];
            (start / new..end.div_ceil(new))
                .map(|part| {
                    let covered = end.min((part + 1) * new) - start.max(part * new);
                    (part as u32, covered as f32)
                })
                .collect()
        })
        .collect()
}

fn add(sum: &mut Light, light: Light, weight: f32) {
    for (sum, light) in zip(sum, light) {
        *sum += light * weight;
    }
}

/// The sRGB byte of a linear channel.
fn encode(linear: f32) -> u8 {
    let encoded = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    // Saturates, so a rounding past white stays white.
    (encoded * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scaled(from: [u32; 2], to: [u32; 2], rgba: &[u8]) -> Vec<u8> {
        let mut rows = Vec::new();
        Scaler::new(from, to).scale(rgba, |y, row| {
            assert_eq!(rows.len(), (y * to[0] * 4) as usize);
            rows.extend_from_slice(row);
        });
        assert_eq!(rows.len(), (to[0] * to[1] * 4) as usize);
        rows
    }

    #[test]
    fn a_flat_colour_keeps_its_every_value_at_any_scale() {
        for (from, to) in [([37, 11], [16, 5]), ([5, 3], [16, 10]), ([4, 4], [2, 2])] {
            for value in 0..=u8::MAX {
                let pixel = [value, u8::MAX - value, value / 2, 0];
                let frame = pixel.repeat((from[0] * from[1]) as usize);
                for scaled in scaled(from, to, &frame).as_chunks::<4>().0 {
                    assert_eq!(scaled, &[pixel[0], pixel[1], pixel[2], u8::MAX]);
                }
            }
        }
    }

    #[test]
    fn a_line_one_pixel_wide_shows_at_a_quarter_size() {
        let mut frame = [0, 0, 0, 255].repeat(16 * 4);
        for row in 0..4 {
            frame[(row * 16 + 5) * 4..][..3].fill(255);
        }
        let small = scaled([16, 4], [4, 1], &frame);
        let line: Vec<u8> = small
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0])
            .collect();
        // A quarter of white's light, which is far more than a quarter of its byte.
        assert_eq!(line, [0, 137, 0, 0]);
    }

    #[test]
    fn a_frame_of_a_tiles_size_is_copied_and_a_smaller_one_repeats_its_pixels() {
        let frame: Vec<u8> = (0..4 * 3)
            .flat_map(|pixel| [pixel * 20, 255 - pixel * 9, pixel, 255])
            .collect();
        assert_eq!(scaled([4, 3], [4, 3], &frame), frame);
        let large = scaled([4, 3], [8, 6], &frame);
        for (x, y) in (0..6).flat_map(|y| (0..8).map(move |x| (x, y))) {
            let [new, old] = [(y * 8 + x) * 4, (y / 2 * 4 + x / 2) * 4];
            assert_eq!(large[new..new + 4], frame[old..old + 4], "{x}, {y}");
        }
    }
}
