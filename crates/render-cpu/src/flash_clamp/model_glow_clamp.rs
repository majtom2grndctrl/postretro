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
use crate::model_glow::{PresentedGlow, sound_level, sound_strength};

/// One instance's glow and what its model is judged by. The glow is a volume's
/// pair, so the judging math is the emissive volumes'
/// (`EmissiveFlashSource::limit_tinted`).
#[derive(Clone, Copy, Debug)]
struct SourceGlow {
    source: EmissiveFlashSource,
    glow: VolumeGlow,
    /// What a light that multiplies its intensity by the presented strength is
    /// judged by; `None` where no light follows.
    light: Option<EmissiveFlashSource>,
}

/// Passes a followed glow makes to settle on one strength both judges allow.
/// While the tint holds and no red onset is held, each judge's allowed range
/// holds the strength last presented, so the second pass agrees with the
/// first's result; the others take up rounding. A tint that brightens, or a
/// held red that dims the body, can leave the two ranges apart, and no pass
/// settles them.
const SETTLING_PASSES: usize = 4;

/// One instance's clamp, judged as a full-screen change on its model's
/// brightest material, and on the light that follows it where one does.
#[derive(Clone, Copy, Debug)]
struct GlowValueClamp {
    body: ValueClamp,
    /// The light's judge, from the first frame one follows. It is kept while
    /// none does: the light shows nothing to it then.
    light: Option<ValueClamp>,
    /// What presented last frame. Its strength is where a judge that joins
    /// starts from, and as bright as this frame's may stay unless more is asked.
    last: SourceGlow,
}

impl GlowValueClamp {
    /// A clamp whose judges `judge` starts, each from the strength and colour it
    /// reads in `asked`.
    fn judged(asked: SourceGlow, judge: impl Fn(f32, [f32; 3]) -> ValueClamp) -> Self {
        let start = |source: EmissiveFlashSource, glow: VolumeGlow| {
            let (strength, rgb) = source.tinted_input(glow);
            judge(strength, rgb)
        };
        Self {
            body: start(asked.source, asked.glow),
            light: asked
                .light
                .map(|source| start(source, untinted(asked.glow))),
            last: asked,
        }
    }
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
        Self::judged(asked, ValueClamp::fresh)
    }

    /// Appearing counts. A clamp that started at the strength appearing would
    /// miss the rise to it; a dim glow can then vanish uncounted as well and be
    /// dropped, so one that comes and goes would start over every time.
    fn appearing(asked: SourceGlow) -> Self {
        Self::judged(asked, |strength, _| {
            let mut clamp = ValueClamp::default();
            clamp.appear_at(strength);
            clamp
        })
    }

    fn limit(&mut self, asked: SourceGlow, frame: &LimiterFrameUniform) -> SourceGlow {
        let ceiling = asked.glow.multiplier.max(self.last.glow.multiplier);
        let Some(light_source) = asked.light else {
            if let Some(light) = &mut self.light {
                light.absent(frame);
            }
            let glow = asked
                .source
                .limit_tinted(&mut self.body, asked.glow, ceiling, true, frame);
            self.last = SourceGlow { glow, ..asked };
            return self.last;
        };
        // Body and light show one strength, so both clamps must record that
        // strength: chaining their outputs would leave the body's holding one
        // that never presented, and pass a swing it never saw.
        let was = VolumeGlow {
            multiplier: self.last.glow.multiplier,
            ..asked.glow
        };
        // A model that loads while its light is already lit appears at the
        // strength the light shows, and a light that starts to follow at the
        // body's: rising from dark, either would drag the other down. The
        // appearance counts, so one that comes and goes is limited. Any other
        // change of source, or of the light's brightest point, keeps the
        // history as it is.
        let mut body = self.body;
        if self.last.source.is_dark() && !asked.source.is_dark() {
            body.appear_at(asked.source.tinted_input(was).0);
        }
        let mut light = self.light.unwrap_or_default();
        if self.last.light.is_none() {
            light.appear_at(light_source.tinted_input(untinted(was)).0);
        }

        let mut glow = asked.glow;
        let mut shown = glow;
        let mut lit = glow.multiplier;
        for _ in 0..SETTLING_PASSES {
            let (mut body, mut light) = (body, light);
            // The tint stays the asked one: each pass desaturates it afresh.
            shown = asked
                .source
                .limit_tinted(&mut body, glow, ceiling, true, frame);
            lit = light_source
                .limit_tinted(&mut light, untinted(shown), ceiling, true, frame)
                .multiplier;
            self.body = body;
            self.light = Some(light);
            if lit == glow.multiplier {
                break;
            }
            glow.multiplier = lit;
        }
        if shown.multiplier != lit {
            // The judges disagree. Each allows any strength below its own,
            // since a return always passes, so both take the dimmer one.
            let (mut body, mut light) = (body, light);
            glow.multiplier = shown.multiplier.min(lit);
            shown = asked
                .source
                .limit_tinted(&mut body, glow, glow.multiplier, true, frame);
            shown.multiplier = light_source
                .limit_tinted(&mut light, untinted(shown), shown.multiplier, true, frame)
                .multiplier;
            self.body = body;
            self.light = Some(light);
        }
        self.last = SourceGlow {
            glow: shown,
            ..asked
        };
        self.last
    }

    fn absent(&mut self, frame: &LimiterFrameUniform) {
        self.body.absent(frame);
        if let Some(light) = &mut self.light {
            light.absent(frame);
        }
        self.last.glow.multiplier = 0.0;
    }

    fn is_at_rest(&self) -> bool {
        self.body.is_at_rest() && self.light.is_none_or(|light| light.is_at_rest())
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
/// - An instance presents at most 3 flashes in any 1 s, judged by what it shows,
///   tint included. Over budget it rests at its pre-flash level; a red onset
///   over budget desaturates, and dims where the glow colour cannot show that.
/// - The strength presented never passes the greater of the one asked and the
///   one last presented, so a tint that darkens under a held glow never blows
///   out.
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

    /// Between two frames, name each instance as `next` does. What it has shown
    /// still counts under the new name; one `next` gives no name is forgotten.
    pub fn rename(&mut self, next: impl Fn(K) -> Option<K>) {
        self.glows.rename(next);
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
        let light = EmissiveFlashSource::white_up_to(sound_strength(brightest));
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
