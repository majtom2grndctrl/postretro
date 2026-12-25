// One letter's shadow-mask coverage: rasterized by cosmic-text, then averaged
// down to its mask's resolution. CPU only.
// See: context/lib/ui.md §5

use glyphon::cosmic_text::FontSystem;
use glyphon::{SwashCache, SwashContent, SwashImage};

use super::atlas::{LetterBox, MaskKey};
use super::mask_plan::Channel;

/// The mask format's two channels: outline first, blur second.
pub(super) const BYTES_PER_TEXEL: usize = 2;

/// What a letter gives its mask.
pub(super) enum LetterRaster {
    /// Nothing to cast, as for a space.
    Inkless,
    Inked(Coverage),
}

pub(super) struct Coverage {
    pub(super) letter: LetterBox,
    /// The whole tile, margins included, as tightly packed rows of
    /// `BYTES_PER_TEXEL` texels.
    pub(super) texels: Vec<u8>,
}

/// Draw one letter. Which thread calls it changes nothing in the result.
/// `None` when the rasterizer has no image, as when `fonts` lacks the letter's
/// face.
pub(super) fn rasterize(
    fonts: &mut FontSystem,
    swash_cache: &mut SwashCache,
    key: &MaskKey,
) -> Option<LetterRaster> {
    let image = swash_cache.get_image_uncached(fonts, key.letter())?;
    let size = [image.placement.width, image.placement.height];
    if size.contains(&0) {
        return Some(LetterRaster::Inkless);
    }
    let plan = key.plan();
    let [width, height] = plan.tile_size(size).map(|n| n as usize);
    let row_bytes = width * BYTES_PER_TEXEL;
    let mut texels = vec![0; row_bytes * height];
    for (byte, channel) in [plan.outline, Some(plan.blur)].into_iter().enumerate() {
        let Some(channel) = channel else { continue };
        let margin = channel.margin() as usize;
        let first = margin * row_bytes + margin * BYTES_PER_TEXEL + byte;
        write_coverage(&image, channel, &mut texels[first..], row_bytes);
    }
    Some(LetterRaster::Inked(Coverage {
        letter: LetterBox {
            offset: [image.placement.left, -image.placement.top],
            size,
        },
        texels,
    }))
}

/// Box-average a letter's coverage down to `channel`'s resolution, into every
/// `BYTES_PER_TEXEL`th byte of `out` from its first.
fn write_coverage(image: &SwashImage, channel: Channel, out: &mut [u8], row_bytes: usize) {
    // A color bitmap casts its alpha.
    let (stride, alpha) = match image.content {
        SwashContent::Mask => (1, 0),
        SwashContent::Color | SwashContent::SubpixelMask => (4, 3),
    };
    let width = image.placement.width as usize;
    let height = image.placement.height as usize;
    let factor = channel.px_per_texel as usize;
    let ink = |x: usize, y: usize| image.data[(y * width + x) * stride + alpha];
    let area = (factor * factor) as u32;
    for (y, row) in (0..height).step_by(factor).zip(out.chunks_mut(row_bytes)) {
        for (x, texel) in (0..width)
            .step_by(factor)
            .zip(row.iter_mut().step_by(BYTES_PER_TEXEL))
        {
            *texel = if factor == 1 {
                ink(x, y)
            } else {
                let sum: u32 = (y..(y + factor).min(height))
                    .flat_map(|y| (x..(x + factor).min(width)).map(move |x| (x, y)))
                    .map(|(x, y)| u32::from(ink(x, y)))
                    .sum();
                ((sum + area / 2) / area) as u8
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(content: SwashContent, size: [u32; 2], data: Vec<u8>) -> SwashImage {
        let mut image = SwashImage::new();
        image.content = content;
        image.placement.width = size[0];
        image.placement.height = size[1];
        image.data = data;
        image
    }

    fn averaged(image: &SwashImage, px_per_texel: u32) -> Vec<u8> {
        let channel = Channel {
            px_per_texel,
            radius: 0,
        };
        // Two rows of four texels, only the second byte of each written.
        let mut out = vec![0; 16];
        write_coverage(image, channel, &mut out[1..], 8);
        assert!(out.iter().step_by(2).all(|&byte| byte == 0));
        out.into_iter().skip(1).step_by(2).collect()
    }

    #[test]
    fn coverage_averages_down_and_counts_past_the_edge_as_empty() {
        let mask = image(SwashContent::Mask, [3, 2], vec![255, 255, 255, 255, 0, 255]);
        assert_eq!(averaged(&mask, 1), [255, 255, 255, 0, 255, 0, 255, 0]);
        assert_eq!(averaged(&mask, 2), [191, 128, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_color_bitmap_casts_its_alpha() {
        let color = image(SwashContent::Color, [2, 1], vec![9, 9, 9, 200, 7, 7, 7, 0]);
        assert_eq!(averaged(&color, 1), [200, 0, 0, 0, 0, 0, 0, 0]);
    }
}
