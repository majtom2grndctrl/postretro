// Glow through the photosensitivity limiter: what a glowing surface is judged
// by, for emissive volumes and models alike, and the volumes' clamp, one
// per-value flash clamp each, mapped back to the glow factor their table packs.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use postretro_level_format::emissive::{EMISSIVE_VALUE_CEILING, EmissiveSection, EmissiveTexture};

use crate::emissive_volume::VolumeGlow;
use crate::flash_clamp::ValueClamp;
use crate::flash_limiter::{LimiterFrameInput, LimiterFrameUniform, pack_limiter_frame};

/// Rec. 709 luminance, the weights the flash clamp's red rule desaturates
/// at. A drift test proves the two agree.
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

fn luminance(rgb: [f32; 3]) -> f32 {
    rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2]
}

/// A finite value at or above 0; anything else reads 0.
fn non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// What the limiter judges one glowing thing by, an emissive volume or a
/// model: the texture whose glow shows brightest, its strength × the luminance
/// of its mean glow colour. Each texture's mean glow colour stands in for its
/// texels. A volume's textures are its member faces', at their baked strength;
/// a model's are its materials', at theirs (`model_glow_source.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EmissiveFlashSource {
    /// Strength × glow luminance of the brightest texture; 0 where none
    /// glows.
    peak: f32,
    /// That texture's mean glow colour (linear).
    glow: [f32; 3],
}

impl EmissiveFlashSource {
    /// A surface that shows nothing: it feeds the clamp 0.
    pub const DARK: Self = Self {
        peak: 0.0,
        glow: [0.0; 3],
    };

    /// A white source that shows its full brightness at a multiplier of
    /// `brightest`, or at 1 where that is less or not finite.
    pub(crate) fn white_up_to(brightest: f32) -> Self {
        let brightest = if brightest.is_finite() {
            brightest.max(1.0)
        } else {
            1.0
        };
        Self {
            peak: brightest.recip(),
            glow: [1.0; 3],
        }
    }

    /// A surface judged by one texture of `strength` and mean glow colour
    /// `glow`. Non-finite or negative values read 0.
    pub fn new(strength: f32, glow: [f32; 3]) -> Self {
        let glow = glow.map(non_negative);
        let peak = non_negative(non_negative(strength) * luminance(glow));
        if peak > 0.0 {
            Self { peak, glow }
        } else {
            Self::DARK
        }
    }

    /// Whether no texture glows, so no glow declared on it can show.
    pub fn is_dark(self) -> bool {
        self.peak <= 0.0
    }

    /// The source showing brightest, the first of equals; [`Self::DARK`] for
    /// none.
    pub fn brightest_of(sources: impl IntoIterator<Item = Self>) -> Self {
        sources.into_iter().fold(
            Self::DARK,
            |best, next| {
                if next.peak > best.peak { next } else { best }
            },
        )
    }

    /// The brightest of the textures `member_textures` names (indices into
    /// `textures`, `None` for a face with no texture). An empty set, or one
    /// with no glowing texture, is [`Self::DARK`]: no NaN or −inf reaches the
    /// clamp. Ties keep the first.
    pub fn brightest(
        textures: &[EmissiveTexture],
        member_textures: impl IntoIterator<Item = Option<u32>>,
    ) -> Self {
        Self::brightest_of(
            member_textures
                .into_iter()
                .filter_map(|index| textures.get(index? as usize))
                .map(|texture| Self::new(texture.strength, texture.glow_color)),
        )
    }

    /// Every volume of `section`, in record order, judged by its brightest
    /// member texture. `face_texture` maps a Geometry face index to its
    /// texture index. Runs once at level load.
    pub fn for_volumes(
        section: &EmissiveSection,
        face_texture: impl Fn(u32) -> Option<u32>,
    ) -> Vec<Self> {
        section
            .volumes
            .iter()
            .map(|volume| {
                Self::brightest(
                    &section.textures,
                    volume.faces.iter().map(|&face| face_texture(face)),
                )
            })
            .collect()
    }

    /// The clamp's input for `glow`: the luminance the surface shows, tint
    /// included and capped at 1, and its colour, glow colour × the glow's tint.
    /// So the red-flash rule sees what the surface shows.
    pub(crate) fn tinted_input(self, glow: VolumeGlow) -> (f32, [f32; 3]) {
        self.input_at(self.tinted_peak(glow.color), glow)
    }

    fn input_at(self, peak: f32, glow: VolumeGlow) -> (f32, [f32; 3]) {
        ((glow.multiplier * peak).min(1.0), self.tinted(glow.color))
    }

    fn tinted(self, color: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|channel| self.glow[channel] * color[channel])
    }

    /// What the texture shows a unit of multiplier under the tint `color`:
    /// exactly `peak` for white, 0 where the tint leaves nothing of the glow.
    fn tinted_peak(self, color: [f32; 3]) -> f32 {
        let untinted = luminance(self.glow);
        if untinted > 0.0 {
            self.peak * (luminance(self.tinted(color)) / untinted)
        } else {
            0.0
        }
    }

    /// `glow` through `clamp` for one presented frame, judged by
    /// [`Self::tinted_input`]. Returns what presents, and leaves the clamp
    /// holding the strength that shows.
    ///
    /// The multiplier never passes `ceiling`, the greater of the one asked and
    /// the one last presented. The clamp lets a strength fall only so fast, and
    /// a tint that darkens in a frame would need a multiplier far past the
    /// script's to hold the old strength. So the tint's own fall shows at once,
    /// as a return.
    ///
    /// `makes_up` is whether a held red may take a larger multiplier, still
    /// under `ceiling`, for what its paler colour cannot show. That keeps the
    /// judged texture bright, and strobes any whiter texture beside it.
    pub(crate) fn limit_tinted(
        self,
        clamp: &mut ValueClamp,
        glow: VolumeGlow,
        mut ceiling: f32,
        makes_up: bool,
        frame: &LimiterFrameUniform,
    ) -> VolumeGlow {
        let peak = self.tinted_peak(glow.color);
        let before = *clamp;
        let input = self.input_at(peak, glow);
        let output = clamp.limit(input.0, input.1, frame);
        let mut presented = self.presented_at(peak, glow, input, output);
        if peak <= 0.0 || presented.multiplier > ceiling {
            *clamp = before;
            ceiling = ceiling.min(presented.multiplier);
            let fallen = VolumeGlow {
                multiplier: ceiling,
                ..glow
            };
            let input = self.input_at(peak, fallen);
            let output = clamp.limit_at_any_rate(input.0, input.1, frame);
            presented = self.presented_at(peak, fallen, input, output);
            // Dividing the peak back out can round up.
            presented.multiplier = presented.multiplier.min(ceiling);
        }
        if presented.color == glow.color {
            return presented;
        }
        if !makes_up {
            ceiling = presented.multiplier;
        }
        self.record_shown(clamp, before, presented, input.1, ceiling, frame)
    }

    /// Settle a held red onset: `presented` shows less than `clamp` let through
    /// where the glow colour lacks what desaturating asks of it
    /// ([`Self::presented_at`]). The multiplier makes that up as far as `ceiling`.
    /// The clamp then records what still falls short, from `before` this frame,
    /// so the dip is a return and the release a rise like any other. Left
    /// unrecorded, a red tint alternating with a white one would strobe.
    ///
    /// The strength is judged in the colour asked, `asked_rgb`: in the colour
    /// shown the red would read as gone, and its hold would end. The red stays
    /// at its held level ([`ValueClamp::keep_red_hold`]).
    fn record_shown(
        self,
        clamp: &mut ValueClamp,
        before: ValueClamp,
        presented: VolumeGlow,
        asked_rgb: [f32; 3],
        ceiling: f32,
        frame: &LimiterFrameUniform,
    ) -> VolumeGlow {
        let peak = self.tinted_peak(presented.color);
        let allowed = clamp.strength_allowed(self.tinted(presented.color));
        let shown = |multiplier: f32| (multiplier * peak).min(1.0);
        let near = |a: f32, b: f32| (a - b).abs() <= 1e-6;
        let mut multiplier = presented.multiplier;
        let shows_allowed = near(shown(multiplier), allowed);
        if shows_allowed && near(allowed, clamp.strength()) {
            return presented;
        }
        if !shows_allowed && peak > 0.0 {
            multiplier = (allowed / peak).min(ceiling);
        }
        let held = std::mem::replace(clamp, before);
        let (recorded, _) = clamp.limit_at_any_rate(shown(multiplier), asked_rgb, frame);
        if recorded < shown(multiplier) {
            multiplier = multiplier.min(recorded / peak);
        }
        clamp.keep_red_hold(&held, shown(multiplier), self.tinted(presented.color));
        VolumeGlow {
            multiplier,
            ..presented
        }
    }

    /// The multiplier and colour that present what the clamp let through of an
    /// input judged at `peak`, the glow's [`Self::tinted_peak`].
    ///
    /// - Multiplier: where the clamp passed the input strength unchanged, the
    ///   scripted multiplier exactly, so a volume past 1 presents its full
    ///   value once the clamp has caught up. Otherwise `out ÷ peak`, so the
    ///   presented peak `min(multiplier × peak, 1)` is the clamp's strength
    ///   exactly. A tint that darkens can push that past the script's own, which
    ///   [`Self::limit_tinted`] bounds.
    /// - Colour: where the clamp passed the colour unchanged, the scripted
    ///   colour exactly. Otherwise each channel is `out ÷ glow` where the
    ///   glow colour has that channel, capped at the scripted colour's
    ///   brightest channel. A channel the glow colour lacks cannot show on the
    ///   judged texture and keeps its scripted value.
    ///   - With a neutral glow colour no channel reaches the cap, so glow
    ///     colour × presented colour is the clamp's colour: desaturated toward
    ///     its own luminance, luminance unchanged, redness at the held level.
    ///   - With a coloured glow, desaturating can need a weak glow channel
    ///     boosted past the cap. It stops there, so the judged texture
    ///     presents redness between the held level and the scripted one, and
    ///     dims below the clamp's strength instead of keeping luminance.
    ///
    /// Each presented channel is capped at the scripted colour's brightest
    /// channel, so no member face shows more than it would under a white
    /// volume at the presented multiplier: each packed channel is at most
    /// multiplier × that channel. With a neutral scripted colour no member
    /// brightens. With a coloured scripted colour (red, say) a held red onset
    /// raises the weak channels toward that cap, so member faces or texels
    /// unlike the judged glow can brighten during the hold. That is an
    /// accepted limit, owned by the photosensitivity source floor.
    fn presented_at(
        self,
        peak: f32,
        glow: VolumeGlow,
        (in_strength, in_rgb): (f32, [f32; 3]),
        (out_strength, out_rgb): (f32, [f32; 3]),
    ) -> VolumeGlow {
        let multiplier = if out_strength == in_strength || peak <= 0.0 {
            glow.multiplier
        } else {
            out_strength / peak
        };
        VolumeGlow {
            multiplier,
            color: self.presented_color(glow.color, in_rgb, out_rgb),
        }
    }

    /// The colour half of [`Self::presented_at`].
    fn presented_color(self, asked: [f32; 3], in_rgb: [f32; 3], out_rgb: [f32; 3]) -> [f32; 3] {
        if out_rgb == in_rgb {
            return asked;
        }
        let brightest = asked.into_iter().fold(0.0, f32::max);
        std::array::from_fn(|channel| {
            if self.glow[channel] > 0.0 {
                (out_rgb[channel] / self.glow[channel]).min(brightest)
            } else {
                asked[channel]
            }
        })
    }
}

/// The glow factor the volume table packs for a presented glow. Each channel
/// stays at or under the value ceiling, keeping the ceiling's half-float
/// bound.
fn packed(glow: VolumeGlow) -> [f32; 3] {
    glow.factor()
        .map(|channel| non_negative(channel).min(EMISSIVE_VALUE_CEILING))
}

/// One volume's clamp, and the multiplier it last presented: this frame's may
/// stay that bright unless more is asked ([`EmissiveFlashSource::limit_tinted`]).
#[derive(Clone, Copy, Debug, Default)]
struct VolumeClamp {
    clamp: ValueClamp,
    last_multiplier: f32,
}

/// Every emissive volume through the photosensitivity limiter, one
/// [`ValueClamp`] per volume in id-60 record order, judged as a model glow is:
/// by the luminance it shows, tint included.
///
/// Each frame: [`Self::present`] with every volume's scripted glow, culled or
/// not (the limiter judges the source, not its framing), then
/// [`Self::finish_presentation`] once the renderer knows whether the frame
/// presented. Scripts and the wire keep the scripted values; only the packed
/// table sees what this presents.
///
/// - Off, every volume presents its scripted glow and no history is kept.
/// - The frame that turns the limiter on, and the first after
///   [`Self::install`] (a level load), start every clamp fresh against its own
///   value, so that frame presents unchanged and counts nothing.
/// - A frame begun with no limiter input presents scripted glow and leaves
///   history untouched.
/// - A frame that never presented (its surface acquire failed) leaves every
///   clamp where it began; its time merges into the next frame's.
///
/// Sized at install; the frame path never allocates.
#[derive(Clone, Debug, Default)]
pub struct EmissiveFlashClamp {
    sources: Vec<EmissiveFlashSource>,
    clamps: Vec<VolumeClamp>,
    /// `clamps` as the unsettled frame began, restored if it never presents.
    frame_start: Vec<VolumeClamp>,
    /// Whether the previous frame ran with the limiter on.
    history_live: bool,
    /// `history_live` as the unsettled frame began.
    history_live_at_start: bool,
    /// The limiter input of the frame begun and not yet settled.
    unsettled: Option<LimiterFrameUniform>,
    /// Presented time of frames that never presented, which the next limited
    /// frame takes on.
    unconsumed: Option<LimiterFrameInput>,
}

impl EmissiveFlashClamp {
    /// A level's volumes, in record order: every clamp starts fresh on the
    /// next limited frame, and nothing from an earlier level carries over.
    pub fn install(&mut self, sources: &[EmissiveFlashSource]) {
        self.sources.clear();
        self.sources.extend_from_slice(sources);
        self.clamps.clear();
        self.clamps.resize(sources.len(), VolumeClamp::default());
        self.frame_start.clone_from(&self.clamps);
        self.history_live = false;
        self.history_live_at_start = false;
        self.unsettled = None;
        self.unconsumed = None;
    }

    /// Present one frame: write each volume's packed glow factor into
    /// `presented` from its scripted glow in `scripted` (both in record
    /// order). `frame` is this frame's limiter input (presented-frame time and
    /// the fail-safe enable flag), or `None` for a frame outside the limiter.
    /// A frame begun before the last one settled settles that one as
    /// presented.
    pub fn present(
        &mut self,
        frame: Option<&LimiterFrameUniform>,
        scripted: &[VolumeGlow],
        presented: &mut [[f32; 3]],
    ) {
        debug_assert_eq!(scripted.len(), presented.len());
        self.unsettled = None;
        let Some(frame) = frame else {
            pass_through(scripted, presented);
            return;
        };
        let frame = match self.unconsumed.take() {
            Some(unconsumed) => pack_limiter_frame(
                unconsumed.merge(LimiterFrameInput {
                    elapsed_seconds: frame.dt_window,
                }),
                frame.enabled,
                frame.init,
            ),
            None => *frame,
        };
        self.frame_start.copy_from_slice(&self.clamps);
        self.history_live_at_start = self.history_live;
        let fresh = frame.enabled && (frame.init || !self.history_live);
        self.history_live = frame.enabled;
        self.unsettled = Some(frame);
        if !frame.enabled {
            pass_through(scripted, presented);
            return;
        }
        debug_assert_eq!(scripted.len(), self.clamps.len());
        for (((volume, source), &glow), out) in self
            .clamps
            .iter_mut()
            .zip(&self.sources)
            .zip(scripted)
            .zip(presented.iter_mut())
        {
            if fresh {
                let (strength, rgb) = source.tinted_input(glow);
                volume.clamp.restart(strength, rgb);
                volume.last_multiplier = glow.multiplier;
            }
            let ceiling = glow.multiplier.max(volume.last_multiplier);
            // The volume's other faces may be whiter than the one judged.
            let shown = source.limit_tinted(&mut volume.clamp, glow, ceiling, false, &frame);
            volume.last_multiplier = shown.multiplier;
            *out = packed(shown);
        }
    }

    /// Settle the frame last begun once the renderer knows whether it
    /// presented. A frame that presented nothing never consumes its presented
    /// time: every clamp returns to where the frame began, and its time merges
    /// into the next limited frame's, as the resolve's limiter input does.
    pub fn finish_presentation(&mut self, presented: bool) {
        let Some(frame) = self.unsettled.take() else {
            return;
        };
        if presented {
            return;
        }
        std::mem::swap(&mut self.clamps, &mut self.frame_start);
        self.history_live = self.history_live_at_start;
        // The frame's time already holds any earlier unconsumed time.
        self.unconsumed = Some(LimiterFrameInput {
            elapsed_seconds: frame.dt_window,
        });
    }
}

fn pass_through(scripted: &[VolumeGlow], presented: &mut [[f32; 3]]) {
    for (out, glow) in presented.iter_mut().zip(scripted) {
        *out = glow.factor();
    }
}

#[cfg(test)]
#[path = "emissive_flash_tests.rs"]
mod tests;
