// Shadow-mask geometry: each channel's resolution, tile size, and samples per
// texel. Pure math, no GPU.
// See: context/lib/ui.md §5

/// The most texels one axis pass reads for one texel of a mask, at any style
/// and scale. A wider blur or outline lowers its channel's resolution instead
/// of reading more. The mask shader takes the two radii below as constants.
pub(super) const MAX_SAMPLES_PER_TEXEL: u32 = 64;
pub(super) const MAX_OUTLINE_RADIUS: u32 = 16;
pub(super) const MAX_BLUR_RADIUS: u32 = 12;

const _: () = assert!(taps(MAX_OUTLINE_RADIUS) + taps(MAX_BLUR_RADIUS) <= MAX_SAMPLES_PER_TEXEL);

/// The blur kernel's reach, in standard deviations.
const BLUR_REACH_SIGMAS: f32 = 3.0;

const fn taps(radius: u32) -> u32 {
    2 * radius + 1
}

/// One channel of a mask. A tile holds both, each at its own resolution and
/// both from the tile's origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Channel {
    pub(super) px_per_texel: u32,
    /// Texels a pass reads on each side of the one it writes.
    pub(super) radius: u32,
}

impl Channel {
    /// Texels around the letter: the kernel's reach, then one the kernel cannot
    /// reach, so a linear filter fades to nothing at the tile's edge.
    pub(super) fn margin(self) -> u32 {
        self.radius + 1
    }

    pub(super) fn size(self, letter: [u32; 2]) -> [u32; 2] {
        letter.map(|px| px.div_ceil(self.px_per_texel) + 2 * self.margin())
    }
}

/// How to build one letter's mask. Every size of letter shares the plan of its
/// style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MaskPlan {
    /// `None` for a shadow with no outline.
    pub(super) outline: Option<Channel>,
    pub(super) blur: Channel,
    /// The blur's standard deviation, in texels of its channel.
    pub(super) sigma: f32,
}

impl MaskPlan {
    /// `blur` is the CSS radius and `outline_reach` the outline's width rounded
    /// up, both in device px.
    pub(super) fn new(blur: f32, outline_reach: u32) -> Self {
        let mut blur_px = 1;
        let mut sigma = blur / 2.0;
        while (sigma * BLUR_REACH_SIGMAS).ceil() > MAX_BLUR_RADIUS as f32 {
            blur_px *= 2;
            sigma /= 2.0;
        }
        let mut outline_px = 1;
        while outline_reach.div_ceil(outline_px) > MAX_OUTLINE_RADIUS {
            outline_px *= 2;
        }
        Self {
            outline: (outline_reach > 0).then(|| Channel {
                px_per_texel: outline_px,
                radius: outline_reach.div_ceil(outline_px),
            }),
            blur: Channel {
                px_per_texel: blur_px,
                radius: (sigma * BLUR_REACH_SIGMAS).ceil() as u32,
            },
            sigma,
        }
    }

    pub(super) fn outline_size(&self, letter: [u32; 2]) -> [u32; 2] {
        self.outline.map_or([0, 0], |outline| outline.size(letter))
    }

    /// Texels the tile takes: room for the larger channel on each axis.
    pub(super) fn tile_size(&self, letter: [u32; 2]) -> [u32; 2] {
        let outline = self.outline_size(letter);
        let blur = self.blur.size(letter);
        [outline[0].max(blur[0]), outline[1].max(blur[1])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UI scales from 720p to 8K; 3 is 4K.
    const SCALES: [f32; 5] = [1.0, 1.5, 2.0, 3.0, 6.0];

    fn samples(plan: &MaskPlan) -> u32 {
        taps(plan.blur.radius) + plan.outline.map_or(0, |outline| taps(outline.radius))
    }

    /// AC 27.
    #[test]
    fn samples_per_texel_stay_under_the_cap_for_every_allowed_style() {
        for scale in SCALES {
            for outline in 0..=32 {
                for blur in 0..=128 {
                    let reach = (outline as f32 / 4.0 * scale).ceil() as u32;
                    let plan = MaskPlan::new(blur as f32 / 4.0 * scale, reach);
                    assert!(
                        samples(&plan) <= MAX_SAMPLES_PER_TEXEL,
                        "blur {blur}/4 outline {outline}/4 at scale {scale}: {plan:?}",
                    );
                    assert!(plan.blur.radius <= MAX_BLUR_RADIUS);
                    assert!(plan.outline.is_none_or(|o| o.radius <= MAX_OUTLINE_RADIUS));
                }
            }
        }
    }

    #[test]
    fn a_channel_reaches_as_far_on_screen_as_its_style_asks() {
        for scale in SCALES {
            for (outline, blur) in [(1.0, 4.0), (8.0, 32.0), (3.0, 0.0)] {
                let reach = f32::ceil(outline * scale) as u32;
                let blur = blur * scale;
                let plan = MaskPlan::new(blur, reach);
                let channel = plan.outline.expect("an outline was asked for");
                assert!(channel.radius * channel.px_per_texel >= reach);
                assert!((plan.sigma * plan.blur.px_per_texel as f32 - blur / 2.0).abs() < 1e-3);
                let blur_reach = plan.blur.radius * plan.blur.px_per_texel;
                assert!(blur_reach as f32 >= blur / 2.0 * BLUR_REACH_SIGMAS - 1e-3);
            }
        }
    }

    /// AC 27.
    #[test]
    fn a_narrow_outline_reads_less_and_stays_at_full_resolution() {
        for scale in SCALES {
            let thin = MaskPlan::new(0.0, scale.ceil() as u32);
            let wide = MaskPlan::new(0.0, (8.0 * scale).ceil() as u32);
            assert!(samples(&thin) < samples(&wide), "scale {scale}");
        }
        for blur in [4.0, 96.0] {
            let outline = MaskPlan::new(blur, 1).outline.expect("outline 1");
            assert_eq!((outline.px_per_texel, outline.radius), (1, 1));
        }
    }

    #[test]
    fn a_shadow_with_no_blur_and_no_outline_reads_the_letter_alone() {
        let plan = MaskPlan::new(0.0, 0);
        assert_eq!(plan.outline, None);
        assert_eq!(samples(&plan), 1);
        assert_eq!(plan.tile_size([10, 12]), [12, 14]);
    }

    #[test]
    fn a_tile_holds_the_larger_channel_on_each_axis() {
        let plan = MaskPlan::new(12.0, 3);
        assert_eq!(plan.outline_size([30, 40]), [38, 48]);
        assert_eq!(plan.blur.size([30, 40]), [35, 40]);
        assert_eq!(plan.tile_size([30, 40]), [38, 48]);
        assert_eq!(plan.tile_size([5, 40]), [23, 48]);
    }
}
