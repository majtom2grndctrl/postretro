// Model glow clamp: every declared model glow through the photosensitivity
// limiter, one per-value clamp per glowing instance.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use std::hash::Hash;

use postretro_entities::GlowLevel;

use super::keyed::KeyClamp;
use super::settled::SettledClamp;
use super::value::ValueClamp;
use crate::emissive_flash::EmissiveFlashSource;
use crate::emissive_volume::VolumeGlow;
use crate::flash_limiter::LimiterFrameUniform;
use crate::model_glow::{PresentedGlow, sound_level};

/// One instance's glow and what its model is judged by. The glow is a volume's
/// pair, so the judging math is the emissive volumes'.
#[derive(Clone, Copy, Debug)]
struct SourceGlow {
    source: EmissiveFlashSource,
    glow: VolumeGlow,
    /// What a light that multiplies its intensity by the presented strength is
    /// judged by; `None` where no light follows.
    light: Option<EmissiveFlashSource>,
}

/// Passes a followed glow makes to settle on one strength both judges allow.
/// Each judge's allowed range holds the strength last presented, so the second
/// pass agrees with the first's result; the others take up rounding.
const SETTLING_PASSES: usize = 4;

/// One instance's clamp, judged as a full-screen change on its model's
/// brightest material, and on the light that follows it where one does.
#[derive(Clone, Copy, Debug)]
struct GlowValueClamp {
    body: ValueClamp,
    light: Option<(EmissiveFlashSource, ValueClamp)>,
    /// What the body was judged by last frame, and the strength it presented:
    /// where a judge that joins or changes starts from.
    last: (EmissiveFlashSource, f32),
}

/// `glow` through one judge's clamp.
fn judge(
    clamp: &mut ValueClamp,
    source: EmissiveFlashSource,
    glow: VolumeGlow,
    frame: &LimiterFrameUniform,
) -> VolumeGlow {
    let input = source.input(glow);
    let output = clamp.limit(input.0, input.1, frame);
    source.presented(glow, input, output)
}

fn fresh_judge(source: EmissiveFlashSource, glow: VolumeGlow) -> ValueClamp {
    let (strength, rgb) = source.input(glow);
    ValueClamp::fresh(strength, rgb)
}

fn untinted(glow: VolumeGlow) -> VolumeGlow {
    VolumeGlow {
        color: [1.0; 3],
        ..glow
    }
}

impl KeyClamp for GlowValueClamp {
    type Value = SourceGlow;

    fn fresh(asked: SourceGlow) -> Self {
        Self {
            body: fresh_judge(asked.source, asked.glow),
            light: asked
                .light
                .map(|source| (source, fresh_judge(source, untinted(asked.glow)))),
            last: (asked.source, asked.glow.multiplier),
        }
    }

    fn limit(&mut self, asked: SourceGlow, frame: &LimiterFrameUniform) -> SourceGlow {
        let Some(light_source) = asked.light else {
            self.light = None;
            let glow = judge(&mut self.body, asked.source, asked.glow, frame);
            self.last = (asked.source, glow.multiplier);
            return SourceGlow { glow, ..asked };
        };
        // Body and light show one strength, so both clamps must record that
        // strength: chaining their outputs would leave the body's holding one
        // that never presented, and pass a swing it never saw.
        let was = VolumeGlow {
            multiplier: self.last.1,
            ..asked.glow
        };
        // A model that loads while its light is already lit appears at the
        // strength the light shows: no strength would suit a body rising from
        // dark and a light already bright.
        let body = if self.last.0 == asked.source {
            self.body
        } else {
            fresh_judge(asked.source, was)
        };
        let light = match self.light {
            Some((source, light)) if source == light_source => light,
            _ => fresh_judge(light_source, untinted(was)),
        };
        let mut glow = asked.glow;
        let mut presented = glow;
        for _ in 0..SETTLING_PASSES {
            self.body = body;
            let shown = judge(&mut self.body, asked.source, glow, frame);
            let mut lit = light;
            let settled = judge(&mut lit, light_source, untinted(shown), frame);
            self.light = Some((light_source, lit));
            presented = VolumeGlow {
                multiplier: settled.multiplier,
                ..shown
            };
            if settled.multiplier == glow.multiplier {
                break;
            }
            // The tint stays the asked one: each pass desaturates it afresh.
            glow.multiplier = settled.multiplier;
        }
        self.last = (asked.source, presented.multiplier);
        SourceGlow {
            glow: presented,
            ..asked
        }
    }

    fn absent(&mut self, frame: &LimiterFrameUniform) {
        self.body.absent(frame);
        if let Some((_, light)) = &mut self.light {
            light.absent(frame);
        }
        self.last.1 = 0.0;
    }

    fn is_at_rest(&self) -> bool {
        self.body.is_at_rest() && self.light.is_none_or(|(_, light)| light.is_at_rest())
    }
}

/// Every declared model glow through the photosensitivity limiter: the one
/// place a [`PresentedGlow`] comes from, so nothing can draw or light by a glow
/// that was not limited.
///
/// Key each instance by a generation-checked identity. The first- and
/// third-person copies of one weapon are two instances and hold two keys.
///
/// Each frame: [`Self::begin_frame`], then [`Self::present`] (or
/// [`Self::present_followed`]) once per instance that declares a glow, drawn or
/// not, then [`Self::end_frame`], then [`Self::finish_presentation`] once the
/// renderer knows whether the frame presented.
///
/// - An instance presents at most 3 flashes in any 1 s. Over budget it rests at
///   its pre-flash level; a red onset over budget desaturates.
/// - An instance not presented on a frame vanished. Its history is kept until
///   it is at rest, so a glow that strobes by coming and going is limited too.
/// - An instance whose glow is declared only at times presents
///   [`AUTHORED_GLOW`](crate::model_glow::AUTHORED_GLOW) at the others.
/// - An instance a light follows is judged on the light's swing too
///   ([`Self::present_followed`]).
/// - Off, and on a capture, glows pass through unchanged.
///
/// Renderer-side presentation state only: scripts never read a limited value.
#[derive(Clone, Debug)]
pub struct ModelGlowClamp<K> {
    glows: SettledClamp<K, GlowValueClamp>,
}

impl<K> Default for ModelGlowClamp<K> {
    fn default() -> Self {
        Self {
            glows: SettledClamp::default(),
        }
    }
}

impl<K: Copy + Eq + Hash> ModelGlowClamp<K> {
    /// Start a frame. `frame` is the frame's limiter input, the ghosts' own
    /// (presented-frame time and the fail-safe enable flag), or `None` for a
    /// capture, which passes every glow through and leaves history untouched.
    /// Time from earlier frames that never presented merges into it.
    pub fn begin_frame(&mut self, frame: Option<&LimiterFrameUniform>) {
        self.glows.begin_frame(frame);
    }

    /// The glow instance `key` presents this frame, from the glow it asks for
    /// and what its model is judged by. A model not loaded yet is
    /// [`EmissiveFlashSource::DARK`]: it draws nothing, and its glow rises at
    /// the limiter's rate once it does.
    pub fn present(
        &mut self,
        key: K,
        source: EmissiveFlashSource,
        asked: GlowLevel,
    ) -> PresentedGlow {
        self.limited(key, source, asked, None)
    }

    /// [`Self::present`] for an instance whose glow a light follows: the light
    /// multiplies its intensity by the strength returned.
    ///
    /// It is judged on the light's own swing as well. A model far past white
    /// reads as white throughout while its light strobes, and one with dark
    /// materials, or not loaded yet, shows nothing while its light does.
    ///
    /// `brightest` is the greatest strength the glow declares. The light is
    /// judged as a white source that saturates there, or at 1 for a dimmer
    /// glow: nothing the glow asks for is capped, and a strobe wholly above 1
    /// still counts.
    pub fn present_followed(
        &mut self,
        key: K,
        source: EmissiveFlashSource,
        asked: GlowLevel,
        brightest: f32,
    ) -> PresentedGlow {
        let light = EmissiveFlashSource::white_up_to(brightest);
        self.limited(key, source, asked, Some(light))
    }

    fn limited(
        &mut self,
        key: K,
        source: EmissiveFlashSource,
        asked: GlowLevel,
        light: Option<EmissiveFlashSource>,
    ) -> PresentedGlow {
        let asked = sound_level(asked);
        let presented = self.glows.limit(
            key,
            SourceGlow {
                source,
                glow: VolumeGlow {
                    multiplier: asked.strength,
                    color: asked.color,
                },
                light,
            },
        );
        PresentedGlow::limited(GlowLevel {
            strength: presented.glow.multiplier,
            color: presented.glow.color,
        })
    }

    /// End the frame: an instance not presented this frame vanished, and one
    /// at rest is dropped.
    pub fn end_frame(&mut self) {
        self.glows.end_frame();
    }

    /// Settle the frame last begun once the renderer knows whether it
    /// presented. One that did not leaves every clamp where the frame began.
    pub fn finish_presentation(&mut self, presented: bool) {
        self.glows.finish_presentation(presented);
    }
}

#[cfg(test)]
#[path = "model_glow_clamp_tests.rs"]
mod tests;
