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
}

/// One instance's clamp, judged as a full-screen change on its model's
/// brightest material.
#[derive(Clone, Copy, Debug)]
struct GlowValueClamp(ValueClamp);

impl KeyClamp for GlowValueClamp {
    type Value = SourceGlow;

    fn fresh(asked: SourceGlow) -> Self {
        let (strength, rgb) = asked.source.input(asked.glow);
        Self(ValueClamp::fresh(strength, rgb))
    }

    fn limit(&mut self, asked: SourceGlow, frame: &LimiterFrameUniform) -> SourceGlow {
        let input = asked.source.input(asked.glow);
        let output = self.0.limit(input.0, input.1, frame);
        SourceGlow {
            glow: asked.source.presented(asked.glow, input, output),
            ..asked
        }
    }

    fn absent(&mut self, frame: &LimiterFrameUniform) {
        self.0.absent(frame);
    }

    fn is_at_rest(&self) -> bool {
        self.0.is_at_rest()
    }
}

/// Every declared model glow through the photosensitivity limiter: the one
/// place a [`PresentedGlow`] comes from, so nothing can draw or light by a glow
/// that was not limited.
///
/// Key each instance by a generation-checked identity. The first- and
/// third-person copies of one weapon are two instances and hold two keys.
///
/// Each frame: [`Self::begin_frame`], then [`Self::present`] once per instance
/// that declares a glow, drawn or not, then [`Self::end_frame`], then
/// [`Self::finish_presentation`] once the renderer knows whether the frame
/// presented.
///
/// - An instance presents at most 3 flashes in any 1 s. Over budget it rests at
///   its pre-flash level; a red onset over budget desaturates.
/// - An instance not presented on a frame vanished. Its history is kept until
///   it is at rest, so a glow that strobes by coming and going is limited too.
/// - An instance whose glow is declared only at times presents
///   [`AUTHORED_GLOW`](crate::model_glow::AUTHORED_GLOW) at the others.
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
        let asked = sound_level(asked);
        let presented = self.glows.limit(
            key,
            SourceGlow {
                source,
                glow: VolumeGlow {
                    multiplier: asked.strength,
                    color: asked.color,
                },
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
