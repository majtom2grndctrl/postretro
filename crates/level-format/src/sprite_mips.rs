// A sprite frame's diffuse mips, built alike by the level compiler and by the
// runtime when it decodes a sheet's PNGs itself.
// See: context/lib/rendering_pipeline.md §7.4 · build_pipeline.md §Baked texture mips
//
// One RGBA chain serves both blends, so a sheet drawn on both holds one array:
//
// - Colour filters weighted by alpha and is stored unweighted, so alpha times
//   colour, what an additive sprite adds, averages the full-size art's.
// - Alpha is the filtered alpha, moved over or under one half only where the
//   level would otherwise not hold the base level's share of texels at or over
//   it. What that adds or takes is taken back from the level's other texels, so
//   the additive light holds too.
//
// A cutout therefore cuts one texel at a time, never between filtered ones: the
// texels that pass are scattered where the art is thin, and a filtered cut would
// lose them. A second alpha channel would spare additive art the moved texels,
// at a quarter more memory for every sheet.

use crate::glow_texels::linear_to_srgb_u8;
use crate::mip_coverage::{Coverage, CutTexels, HOLE_ALPHA_MAX};

/// Levels of a sprite's chain that draw: through the last with 4 texels on its
/// short side, since fewer hold no shape. Art smaller than that draws its one
/// full-size level.
pub fn sprite_level_count(width: u32, height: u32) -> u32 {
    width.min(height).max(4).ilog2() - 1
}

/// One level of a sprite frame: sRGB colour, linear alpha.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpriteMip {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// `rgba`'s whole chain, full size first, down to one texel. Level 0 is the
/// source, but for the colour under wholly clear texels: nothing shows it, yet a
/// filtered sample at the art's edge reads it. `lut` is
/// [`crate::glow_texels::build_srgb_to_linear_lut`]'s.
pub fn sprite_diffuse_mips(
    rgba: &[u8],
    width: u32,
    height: u32,
    lut: &[f32; 256],
) -> Vec<SpriteMip> {
    let source = rgba.as_chunks::<4>().0;
    let coverage = Coverage::of_base(rgba);
    let mut levels = vec![Weighted {
        texels: source.iter().map(|&texel| weighted(texel, lut)).collect(),
        width,
        height,
    }];
    while let Some(last) = levels.last().filter(|last| last.texels.len() > 1) {
        let halved = last.halved();
        levels.push(halved);
    }

    let mut mips = Vec::with_capacity(levels.len());
    let mut coarser = Colours {
        texels: vec![[0.0; 3]],
        width: 1,
        height: 1,
    };
    for (index, level) in levels.iter().enumerate().rev() {
        let colours = level.colours(&coarser);
        let rgba = if index == 0 {
            source
                .iter()
                .zip(&colours.texels)
                .flat_map(|(&texel, &colour)| match texel {
                    [_, _, _, 0] => encoded(colour, 0),
                    authored => authored,
                })
                .collect()
        } else {
            colours
                .texels
                .iter()
                .zip(level.stored_alphas(coverage))
                .flat_map(|(&colour, alpha)| encoded(colour, alpha))
                .collect()
        };
        mips.push(SpriteMip {
            width: level.width,
            height: level.height,
            rgba,
        });
        coarser = colours;
    }
    mips.reverse();
    mips
}

fn weighted([r, g, b, a]: [u8; 4], lut: &[f32; 256]) -> [f32; 4] {
    let alpha = f32::from(a) / 255.0;
    let [r, g, b] = [r, g, b].map(|channel| lut[usize::from(channel)] * alpha);
    [r, g, b, alpha]
}

fn encoded(colour: [f32; 3], alpha: u8) -> [u8; 4] {
    let [r, g, b] = colour.map(linear_to_srgb_u8);
    [r, g, b, alpha]
}

/// Each texel's sources along one axis of `len` as it halves, with the share of
/// the texel each fills. Every source weighs the same in all, an odd length's
/// too, so a level's mean is its source's.
fn halving_taps(len: u32) -> Vec<Vec<(u32, f32)>> {
    let halved = (len / 2).max(1);
    // A source spans `halved` units and a texel `len`.
    (0..halved)
        .map(|to| {
            let (start, end) = (to * len, (to + 1) * len);
            (start / halved..end.div_ceil(halved))
                .map(|from| {
                    let shared = end.min((from + 1) * halved) - start.max(from * halved);
                    (from, shared as f32 / len as f32)
                })
                .collect()
        })
        .collect()
}

/// One level of linear colour times alpha, then the alpha, unadjusted: what the
/// next level filters.
struct Weighted {
    texels: Vec<[f32; 4]>,
    width: u32,
    height: u32,
}

/// One level's linear colours.
struct Colours {
    texels: Vec<[f32; 3]>,
    width: u32,
    height: u32,
}

impl Weighted {
    fn halved(&self) -> Self {
        let (columns, rows) = (halving_taps(self.width), halving_taps(self.height));
        let mut texels = Vec::with_capacity(columns.len() * rows.len());
        for row in &rows {
            for column in &columns {
                let mut sum = [0.0; 4];
                for &(y, down) in row {
                    for &(x, across) in column {
                        let texel = self.texels[(y * self.width + x) as usize];
                        for (sum, value) in sum.iter_mut().zip(texel) {
                            *sum += value * down * across;
                        }
                    }
                }
                texels.push(sum);
            }
        }
        Self {
            texels,
            width: columns.len() as u32,
            height: rows.len() as u32,
        }
    }

    /// Each texel's colour out of its weight; a wholly clear one takes the
    /// colour over it on the `coarser` level.
    fn colours(&self, coarser: &Colours) -> Colours {
        let texels = (0..)
            .zip(&self.texels)
            .map(|(index, &[r, g, b, alpha])| {
                if alpha > 0.0 {
                    return [r / alpha, g / alpha, b / alpha];
                }
                let x = (index % self.width) * coarser.width / self.width;
                let y = (index / self.width) * coarser.height / self.height;
                coarser.texels[(y * coarser.width + x) as usize]
            })
            .collect();
        Colours {
            texels,
            width: self.width,
            height: self.height,
        }
    }

    /// The level's alphas as stored: `coverage`'s share of them over the cut,
    /// and their sum the filtered one's.
    fn stored_alphas(&self, coverage: Coverage) -> Vec<u8> {
        const HIGHEST_HOLE: f32 = HOLE_ALPHA_MAX as f32 / 255.0;
        const LOWEST_SOLID: f32 = (HOLE_ALPHA_MAX + 1) as f32 / 255.0;
        let filtered: Vec<f32> = self.texels.iter().map(|texel| texel[3]).collect();
        let passing = coverage.passing_of(filtered.len());
        let cut = CutTexels::new(&filtered, self.width, passing);
        let sided: Vec<(f32, bool)> = cut
            .texels()
            .map(|(alpha, passes)| {
                let alpha = if passes {
                    alpha.max(LOWEST_SOLID)
                } else {
                    alpha.min(HIGHEST_HOLE)
                };
                (alpha, passes)
            })
            .collect();
        let owed =
            filtered.iter().sum::<f32>() - sided.iter().map(|&(alpha, _)| alpha).sum::<f32>();
        // How far each texel can move toward what is owed and keep its side. A
        // wholly clear one stays clear, so no light appears off the art.
        let room = |alpha: f32, passes: bool| match (owed > 0.0, passes) {
            (true, true) => 1.0 - alpha,
            (true, false) if alpha == 0.0 => 0.0,
            (true, false) => HIGHEST_HOLE - alpha,
            (false, true) => alpha - LOWEST_SOLID,
            (false, false) => alpha,
        };
        let total: f32 = sided
            .iter()
            .map(|&(alpha, passes)| room(alpha, passes))
            .sum();
        let share = if total > 0.0 {
            (owed / total).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        sided
            .iter()
            .map(|&(alpha, passes)| {
                let alpha = alpha + room(alpha, passes) * share;
                (alpha * 255.0).round() as u8
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glow_texels::build_srgb_to_linear_lut;

    fn frame(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        (0..width * height)
            .flat_map(|index| texel(index % width, index / width))
            .collect()
    }

    /// The share of texels a cut keeps, and the mean light an additive draw
    /// takes from each channel.
    fn drawn(mip: &SpriteMip, lut: &[f32; 256]) -> (f32, [f32; 3]) {
        let texels = mip.rgba.as_chunks::<4>().0;
        let count = texels.len() as f32;
        let kept = texels.iter().filter(|t| t[3] >= 128).count() as f32 / count;
        let mut light = [0.0; 3];
        for &texel in texels {
            for (light, value) in light.iter_mut().zip(weighted(texel, lut)) {
                *light += value / count;
            }
        }
        (kept, light)
    }

    /// Art whose coverage plain averaging loses or doubles: a lone thin bar, a
    /// field of separate specks, a soft round puff, and a plate with pinholes.
    fn arts() -> [(&'static str, Vec<u8>, u32, u32); 4] {
        let bar = frame(64, 64, |x, _| [255, 120, 30, if x == 21 { 255 } else { 0 }]);
        let specks = frame(37, 70, |x, y| {
            let on = (x * 7 + y * 13) % 5 == 0;
            [40, 200, 255, if on { 255 } else { 0 }]
        });
        let puff = frame(64, 32, |x, y| {
            let out = ((x as f32 - 31.5) / 32.0).hypot((y as f32 - 15.5) / 16.0);
            let alpha = (1.0 - out).max(0.0) * 255.0;
            [255, (x * 4) as u8, 90, alpha as u8]
        });
        let plate = frame(48, 48, |x, y| {
            let hole = x % 8 == 3 && y % 8 == 3;
            [90, 90, 90, if hole { 0 } else { 255 }]
        });
        [
            ("bar", bar, 64, 64),
            ("specks", specks, 37, 70),
            ("puff", puff, 64, 32),
            ("plate", plate, 48, 48),
        ]
    }

    #[test]
    fn every_drawn_level_keeps_the_cut_share_and_the_additive_light() {
        let lut = build_srgb_to_linear_lut();
        for (name, art, width, height) in arts() {
            let mips = sprite_diffuse_mips(&art, width, height, &lut);
            let levels = sprite_level_count(width, height) as usize;
            assert!(levels >= 3, "{name} has mips to lose coverage in");
            let (kept, light) = drawn(&mips[0], &lut);
            for (level, mip) in mips[..levels].iter().enumerate() {
                assert!(mip.width.min(mip.height) >= 4, "{name} level {level}");
                let (mip_kept, mip_light) = drawn(mip, &lut);
                assert!(
                    (mip_kept - kept).abs() <= 0.04,
                    "{name} level {level} covers {mip_kept}, not {kept}"
                );
                for (mip_light, light) in mip_light.iter().zip(light) {
                    assert!(
                        (mip_light - light).abs() <= 0.04,
                        "{name} level {level} adds {mip_light}, not {light}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_drawn_chain_stops_at_four_texels_on_the_short_side() {
        for (width, height, levels, last) in [
            (64, 64, 5, (4, 4)),
            (128, 32, 4, (16, 4)),
            (37, 70, 4, (4, 8)),
            (7, 300, 1, (7, 300)),
            (4, 4, 1, (4, 4)),
            (2, 9, 1, (2, 9)),
            (1, 1, 1, (1, 1)),
        ] {
            assert_eq!(sprite_level_count(width, height), levels);
            let art = frame(width, height, |_, _| [255; 4]);
            let mips = sprite_diffuse_mips(&art, width, height, &build_srgb_to_linear_lut());
            let mip = &mips[levels as usize - 1];
            assert_eq!((mip.width, mip.height), last, "{width}x{height}");
        }
    }

    #[test]
    fn clear_texels_take_the_arts_colour_and_never_its_paint() {
        let art = frame(16, 16, |x, y| {
            if x < 3 && y < 3 {
                [200, 40, 20, 255]
            } else {
                [0, 255, 0, 0]
            }
        });
        let lut = build_srgb_to_linear_lut();
        for mip in sprite_diffuse_mips(&art, 16, 16, &lut) {
            for texel in mip.rgba.as_chunks::<4>().0 {
                assert_eq!(texel[..3], [200, 40, 20], "{}x{}", mip.width, mip.height);
            }
        }
    }

    #[test]
    fn a_frame_with_nothing_in_it_stays_clear() {
        let lut = build_srgb_to_linear_lut();
        for mip in sprite_diffuse_mips(&[255, 255, 255, 0].repeat(64), 8, 8, &lut) {
            assert!(mip.rgba.iter().all(|&byte| byte == 0));
        }
    }
}
