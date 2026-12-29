// Mips of a see-through bundle: colour weighted by alpha, the cut's coverage
// held at every level, height sunk under the holes.
// See: context/lib/build_pipeline.md §Baked texture mips · resource_management.md §4.8

pub(crate) use postretro_level_format::mip_coverage::HOLE_ALPHA_MAX;
use postretro_level_format::mip_coverage::{Coverage, CutTexels};
use postretro_level_format::prm::{PrmFormat, PrmSlot, expected_level_count};

use super::{downsample_2x_f32, linear_to_srgb_u8, linear_to_unorm_u8};

/// How far a remapped alpha stays from the cut, in stored steps to either
/// side. Tied texels part here: a wider step keeps the edge a filtered sample
/// finds between them halfway, clear of the sampler's rounding.
const CUT_MARGIN: u8 = 16;

/// The least filtered weight a value is read back from. Under it the filter's
/// negative lobes can cancel most of the weight, and the quotient is noise.
const MIN_WEIGHT: f32 = 1.0 / 32.0;

/// A height stored as sunk the material's full depth: the bake inverts an
/// authored 0.
const FULL_SINK_STORED: u8 = 255;

/// One mip of interleaved linear samples.
struct Level {
    texels: Vec<f32>,
    width: u32,
    height: u32,
}

/// `base` and every mip under it, each filtered from the last as the opaque
/// chains are.
fn filter_levels(base: Vec<f32>, channels: usize, width: u32, height: u32) -> Vec<Level> {
    let mut levels = vec![Level {
        texels: base,
        width,
        height,
    }];
    for _ in 1..expected_level_count(width as u16, height as u16) {
        let last = &levels[levels.len() - 1];
        let (texels, width, height) =
            downsample_2x_f32(&last.texels, last.width, last.height, channels);
        levels.push(Level {
            texels,
            width,
            height,
        });
    }
    levels
}

/// Every level's values, from levels of `N` values times their weight, then
/// the weight (`STRIDE` = N + 1). A texel of too little weight takes the value
/// of the texel over it in the next coarser level, so what it lends a filtered
/// neighbour is that neighbour's own surroundings, never a hole's paint.
fn unweighted<const N: usize, const STRIDE: usize>(levels: &[Level]) -> Vec<Vec<[f32; N]>> {
    const { assert!(STRIDE == N + 1) };
    let texels = |level: &Level| -> Vec<[f32; STRIDE]> { level.texels.as_chunks().0.to_vec() };

    // Over the coarsest level sits the whole texture's weighted mean.
    let mut sums = [0.0f64; STRIDE];
    for texel in texels(&levels[0]) {
        for (sum, value) in sums.iter_mut().zip(texel) {
            *sum += f64::from(value);
        }
    }
    let mean = std::array::from_fn(|channel| {
        if sums[N] > 0.0 {
            (sums[channel] / sums[N]) as f32
        } else {
            0.0
        }
    });

    let mut coarser: Vec<[f32; N]> = vec![mean];
    let mut coarser_width = 1;
    let mut found = Vec::with_capacity(levels.len());
    for level in levels.iter().rev() {
        let width = level.width as usize;
        let last_row = coarser.len() / coarser_width - 1;
        let values: Vec<[f32; N]> = texels(level)
            .iter()
            .enumerate()
            .map(|(index, texel)| {
                let weight = texel[N];
                if weight >= MIN_WEIGHT {
                    return std::array::from_fn(|channel| texel[channel] / weight);
                }
                let column = (index % width / 2).min(coarser_width - 1);
                let row = (index / width / 2).min(last_row);
                coarser[row * coarser_width + column]
            })
            .collect();
        coarser_width = width;
        found.push(std::mem::replace(&mut coarser, values));
    }
    found.push(coarser);
    found.reverse();
    // The mean stood in for a level over the coarsest.
    found.pop();
    found
}

/// Stored alphas for one mip, exactly `passing` of them over the cut: the
/// highest `alphas`, equal ones scattered evenly.
///
/// The level picks its own cut, midway between the last alpha that passes and
/// the first that fails, and stretches each side of it onto its side of one
/// half. The order of the alphas holds, so the edge a filtered sample finds
/// still runs between the texels it ran between.
fn alphas_at_coverage(alphas: &[f32], width: u32, passing: usize) -> Vec<u8> {
    let texels = CutTexels::new(alphas, width, passing);
    let cut = (texels.lowest_passing + texels.highest_failing) * 0.5;
    texels
        .texels()
        .map(|(alpha, passes)| {
            // Neither quotient divides by zero: `alpha` lies in [0, 1].
            let stretched = if alpha < cut {
                alpha / cut * 0.5
            } else if alpha > cut {
                0.5 + (alpha - cut) / (1.0 - cut) * 0.5
            } else {
                0.5
            };
            let stored = linear_to_unorm_u8(stretched);
            if passes {
                stored.max(HOLE_ALPHA_MAX + 1 + CUT_MARGIN)
            } else {
                stored.min(HOLE_ALPHA_MAX - CUT_MARGIN)
            }
        })
        .collect()
}

/// A cutout's diffuse chain. Colour filters weighted by alpha, and each mip's
/// alpha keeps the base level's share of texels over the cut, to the nearest
/// texel. The base level is the source, but for the colour under wholly clear
/// texels: nothing shows it, yet a filtered sample at a bar's edge reads it.
pub(super) fn build_cutout_chain(
    rgba: &[u8],
    width: u32,
    height: u32,
    lut: &[f32; 256],
) -> Vec<u8> {
    let source = rgba.as_chunks::<4>().0;
    let weighted = source
        .iter()
        .flat_map(|&texel| weighted_colour(texel, lut))
        .collect();
    let levels = filter_levels(weighted, 4, width, height);
    let colours = unweighted::<3, 4>(&levels);
    let coverage = Coverage::of_base(rgba);

    let mut payload = Vec::with_capacity(rgba.len() * 3 / 2);
    for (&texel, &colour) in source.iter().zip(&colours[0]) {
        match texel {
            [_, _, _, 0] => push_texel(&mut payload, colour, 0),
            authored => payload.extend_from_slice(&authored),
        }
    }
    for (level, colours) in levels.iter().zip(&colours).skip(1) {
        // The filtered alpha carries to the next mip; the remap is stored only.
        let alphas: Vec<f32> = level
            .texels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|t| t[3])
            .collect();
        let passing = coverage.passing_of(alphas.len());
        let stored = alphas_at_coverage(&alphas, level.width, passing);
        for (&colour, alpha) in colours.iter().zip(stored) {
            push_texel(&mut payload, colour, alpha);
        }
    }
    payload
}

/// A translucent diffuse chain: the source, then mips whose colour filters
/// weighted by alpha and whose alpha is the opaque chain's. A texel of too
/// little weight takes the plainly filtered colour instead: a highlight on
/// clear glass still multiplies it.
pub(super) fn build_translucent_chain(
    rgba: &[u8],
    width: u32,
    height: u32,
    lut: &[f32; 256],
) -> Vec<u8> {
    let both = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&texel| {
            let [r, g, b, alpha] = weighted_colour(texel, lut);
            let [plain_r, plain_g, plain_b] = [0, 1, 2].map(|channel| lut[texel[channel] as usize]);
            [r, g, b, alpha, plain_r, plain_g, plain_b]
        })
        .collect();
    let mut payload = Vec::with_capacity(rgba.len() * 3 / 2);
    payload.extend_from_slice(rgba);
    for level in filter_levels(both, 7, width, height).iter().skip(1) {
        for &[r, g, b, alpha, plain_r, plain_g, plain_b] in level.texels.as_chunks::<7>().0 {
            let colour = if alpha >= MIN_WEIGHT {
                [r / alpha, g / alpha, b / alpha]
            } else {
                [plain_r, plain_g, plain_b]
            };
            push_texel(&mut payload, colour, linear_to_unorm_u8(alpha));
        }
    }
    payload
}

/// A source texel's linear colour times its alpha, then the alpha.
fn weighted_colour([r, g, b, a]: [u8; 4], lut: &[f32; 256]) -> [f32; 4] {
    let alpha = f32::from(a) / 255.0;
    [
        lut[r as usize] * alpha,
        lut[g as usize] * alpha,
        lut[b as usize] * alpha,
        alpha,
    ]
}

/// The encode clamps, so the filter's overshoot stays in range.
fn push_texel(payload: &mut Vec<u8>, colour: [f32; 3], alpha: u8) {
    payload.extend(colour.map(linear_to_srgb_u8));
    payload.push(alpha);
}

/// Store full sink in `surface`'s height channel at each texel `diffuse` cuts,
/// at every mip. Solid texels keep the authored height, and in the mips filter
/// it from solid texels alone, so a hole's sink never drags a bar's edge down.
///
/// `surface` is a slot with a height channel on the diffuse's lattice.
pub(super) fn sink_height_under_holes(surface: &mut PrmSlot, diffuse: &PrmSlot) {
    let channels = match surface.format {
        PrmFormat::Rg8Unorm => 2,
        PrmFormat::Rgba8Unorm => 4,
        other => unreachable!("a specular slot with a height map is {other:?}"),
    };
    assert_eq!(
        (surface.width, surface.height),
        (diffuse.width, diffuse.height),
        "a height map's dimensions were checked against the diffuse's"
    );
    let (width, height) = (u32::from(surface.width), u32::from(surface.height));
    let solid = |texel: &[u8; 4]| texel[3] > HOLE_ALPHA_MAX;
    let cut = diffuse.payload.as_chunks::<4>().0;

    let base = width as usize * height as usize;
    let weighted = surface
        .payload
        .chunks_exact(channels)
        .zip(&cut[..base])
        .flat_map(|(texel, cut)| {
            if solid(cut) {
                [f32::from(texel[1]) / 255.0, 1.0]
            } else {
                [0.0, 0.0]
            }
        })
        .collect();
    let heights = unweighted::<1, 2>(&filter_levels(weighted, 2, width, height));
    // Both chains hold the same levels back to back, one texel for one.
    for ((texel, cut), [height]) in surface
        .payload
        .chunks_exact_mut(channels)
        .zip(cut)
        .zip(heights.into_iter().flatten())
    {
        texel[1] = if solid(cut) {
            linear_to_unorm_u8(height)
        } else {
            FULL_SINK_STORED
        };
    }
}

#[cfg(test)]
#[path = "see_through_tests.rs"]
mod tests;
