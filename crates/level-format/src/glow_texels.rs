// Glow texels of an `_e` map: which texels glow, and the mean colour that
// stands in for them in the photosensitivity limiter.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

/// 256-entry sRGB to linear lookup. Decodes through `libm`, so every OS bakes
/// the same bytes (development_guide.md §3.7).
pub fn build_srgb_to_linear_lut() -> [f32; 256] {
    let mut lut = [0.0f32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let c = (i as f32) / 255.0;
        *slot = if c <= 0.04045 {
            c / 12.92
        } else {
            libm::powf((c + 0.055) / 1.055, 2.4)
        };
    }
    lut
}

/// The IEC 61966-2-1 sRGB byte nearest a linear value, clamped to `[0, 1]`.
/// Encodes through `libm`, as the lookup decodes.
pub fn linear_to_srgb_u8(linear: f32) -> u8 {
    let linear = linear.clamp(0.0, 1.0);
    let encoded = if linear < 0.0031308 {
        12.92 * linear
    } else {
        1.055 * libm::powf(linear, 1.0 / 2.4) - 0.055
    };
    // The encode can leave a value just past the range at its seam.
    (encoded.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A glow texel: any non-zero `_e` RGB channel. Black is zero glow.
pub fn is_glow_texel(rgba: &[u8]) -> bool {
    rgba[..3].iter().any(|&channel| channel != 0)
}

/// Linear mean of the glow texels among `texels`, an `_e` map's sRGB RGBA8
/// mip 0; black when none glows. The one mean the level compiler bakes for
/// world textures and the model loader takes for models. `lut` is
/// [`build_srgb_to_linear_lut`]'s.
pub fn mean_glow_color(texels: &[u8], lut: &[f32; 256]) -> [f32; 3] {
    let mut sum = [0.0_f64; 3];
    let mut count = 0_u64;
    for texel in texels.as_chunks::<4>().0 {
        if !is_glow_texel(texel) {
            continue;
        }
        for channel in 0..3 {
            sum[channel] += f64::from(lut[usize::from(texel[channel])]);
        }
        count += 1;
    }
    if count == 0 {
        return [0.0; 3];
    }
    // A mean of values in [0, 1] stays there; the clamp only absorbs
    // f64 → f32 rounding, which the loader's range check would refuse.
    sum.map(|value| ((value / count as f64) as f32).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mean_glow_color_leaves_out_black_texels_whatever_their_alpha() {
        let lut = build_srgb_to_linear_lut();
        let texels = [255, 0, 0, 255, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0, 0, 0];
        assert_eq!(mean_glow_color(&texels, &lut), [0.5, 0.5, 0.0]);
        assert_eq!(mean_glow_color(&[0, 0, 0, 255], &lut), [0.0; 3]);
        assert_eq!(mean_glow_color(&[], &lut), [0.0; 3]);
    }
}
