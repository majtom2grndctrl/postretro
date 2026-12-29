// The first-person arms' draw input: one arms model posed round whatever grips the
// first-person weapon draws this frame.
// See: context/lib/rendering_pipeline.md §9 · context/lib/entity_model.md §Components
// (Weapon clips)

use glam::Mat4;
use postretro_entities::components::mesh::{ActionBlend, ActionClip, ActionFrom, ActionLayer};
use postretro_foundation::{HandTarget, PoseInputs};
use postretro_model::ModelHandle;
use postretro_model::anim::Loop;
use postretro_model::fade_store::FadeOwner;
use postretro_model::sample_params::{ClipSample, MeshSampleParams};
use postretro_model::skeleton::AnimationClip;
use postretro_render_cpu::mesh_instances::{
    MeshInstanceInput, MeshPaletteCacheKey, MeshPresentation, MirrorReach,
};

use super::hit_zones::{HitZoneStore, ModelHitZones};
use super::viewmodel_render::PosedViewmodel;
use crate::view_feel::presented_weight::smoothstep;

/// The arms model's clip for its fingers, and for a hand with nothing to grip.
pub(crate) const HOLD_CLIP: &str = "hold";
/// The weapon's sockets a palm goes to, left hand then right.
pub(crate) const GRIP_SOCKETS: [&str; 2] = ["grip_l", "grip_r"];
/// The spans of a weapon's clip that free a hand, left then right.
pub(crate) const RELEASE_SPANS: [&str; 2] = ["release_l", "release_r"];

/// The share of a release span a hand takes to leave its grip, and to come back.
const RELEASE_EASE: f32 = 0.25;

/// The arms one frame draws with the first-person weapon.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ArmsDraw<'a> {
    pub(crate) model: &'a str,
    /// The arms model's space in the weapon's, by their two placements alone. What
    /// moves the weapon on screen moves the arms with it, so the solve never sees it.
    pub(crate) from_weapon: Mat4,
    /// How long [`HOLD_CLIP`] has been playing.
    pub(crate) hold_seconds: f64,
}

/// Where `arms` has the [`HOLD_CLIP`] it draws by. `None` for a model that cannot draw.
pub(crate) fn hold_clip(arms: &ModelHitZones) -> Option<usize> {
    let mut clips = arms.clips.iter();
    let clip = clips.position(|clip| clip.name == HOLD_CLIP);
    clip.filter(|_| arms.skinned)
}

/// The arms' own [`HOLD_CLIP`] pose at `seconds`, or `None` for a model that has none.
pub(super) fn hold_sample(arms: &ModelHitZones, seconds: f64) -> Option<MeshSampleParams> {
    let clip_index = hold_clip(arms)?;
    let duration = f64::from(arms.clips[clip_index].duration);
    // Wrapped here, where a long level has not yet cost it its precision.
    let time = if duration > 0.0 {
        seconds.rem_euclid(duration) as f32
    } else {
        0.0
    };
    Some(MeshSampleParams {
        primary: ClipSample {
            clip_index,
            time,
            loop_policy: Loop::Wrap,
        },
        fade: None,
        action: None,
    })
}

/// Each palm's place on `weapon`'s grips, in the arms' model space. `None` with no
/// grip for either hand.
pub(super) fn hand_targets(
    weapon: &PosedViewmodel<'_>,
    models: &HitZoneStore,
    from_weapon: Mat4,
    on_grip: [f32; 2],
) -> Option<[HandTarget; 2]> {
    let to_arms = from_weapon.inverse();
    let grips = GRIP_SOCKETS.map(|socket| weapon.socket(models, socket));
    if grips.iter().all(Option::is_none) {
        return None;
    }
    Some([0, 1].map(|hand| {
        let Some(grip) = grips[hand] else {
            return HandTarget::default();
        };
        let (_, rotation, position) = (to_arms * grip).to_scale_rotation_translation();
        HandTarget {
            position,
            rotation,
            weight: on_grip[hand],
        }
    }))
}

/// The arms' instance, moved with `weapon` and admitted or dropped with it.
pub(super) fn arms_instance(
    weapon: &PosedViewmodel<'_>,
    draw: ArmsDraw<'_>,
    model: ModelHandle,
    number: u32,
    sample: MeshSampleParams,
    hands: [HandTarget; 2],
) -> MeshInstanceInput {
    MeshInstanceInput {
        model,
        transform: weapon.transform * draw.from_weapon,
        shadow_bias_scale: 1.0,
        fade_owner: FadeOwner::Viewmodel(weapon.seed),
        palette_cache_key: MeshPaletteCacheKey::Viewmodel {
            holder: weapon.seed,
            model: number,
        },
        sample,
        pose_inputs: Some(PoseInputs {
            hands,
            ..PoseInputs::default()
        }),
        resample: true,
        forward_visible: true,
        dynamic_shadow_visible: false,
        mirror: MirrorReach::Hidden,
        glow: None,
        presentation: MeshPresentation::Viewmodel,
    }
}

/// How far each hand is on its grip, `0..=1`, left then right.
///
/// The weights go through the fades the weapon's own pose goes through. So a fade
/// that interrupts another starts from the weights drawn when it did, held here for as
/// long as [`FadePoseStore`](postretro_model::fade_store::FadePoseStore) holds the pose.
#[derive(Clone, Debug, Default)]
pub(super) struct GripWeights {
    /// One at most for each weapon drawn.
    interrupted: Vec<Interrupted>,
}

#[derive(Debug, Clone, Copy)]
struct Interrupted {
    seed: u32,
    tag: u64,
    weights: [f32; 2],
    /// Whether its weapon drew since the last
    /// [`end_collection`](GripWeights::end_collection).
    drew: bool,
}

impl GripWeights {
    /// Forget what nothing read since the last call. Called with the pose store's own
    /// `end_collection`, so a hand's weight and the pose under it go together.
    pub(super) fn end_collection(&mut self) {
        self.interrupted
            .retain_mut(|held| std::mem::take(&mut held.drew));
    }

    /// The weights under `layer`, as the weapon of `seed` draws it from `clips`.
    pub(super) fn sample(
        &mut self,
        seed: u32,
        clips: &[AnimationClip],
        layer: ActionLayer,
    ) -> [f32; 2] {
        for held in self.interrupted.iter_mut().filter(|held| held.seed == seed) {
            held.drew = true;
        }
        if let Some(interrupt) = layer.interrupt()
            && self.held(seed, interrupt.tag).is_none()
        {
            let weights = self.blended(seed, clips, interrupt.previous);
            self.forget(seed);
            self.interrupted.push(Interrupted {
                seed,
                tag: interrupt.tag,
                weights,
                drew: true,
            });
        }
        let Some(blend) = layer.blend() else {
            self.forget(seed);
            return [1.0; 2];
        };
        let weights = self.blended(seed, clips, blend);
        if !matches!(blend.from(), ActionFrom::Snapshot { .. }) {
            self.forget(seed);
        }
        weights
    }

    fn forget(&mut self, seed: u32) {
        self.interrupted.retain(|held| held.seed != seed);
    }

    fn held(&self, seed: u32, tag: u64) -> Option<[f32; 2]> {
        let mut held = self.interrupted.iter();
        held.find(|held| held.seed == seed && held.tag == tag)
            .map(|held| held.weights)
    }

    fn blended(&self, seed: u32, clips: &[AnimationClip], blend: ActionBlend) -> [f32; 2] {
        let to = clip_weights(clips, blend.to());
        let share = blend.weight();
        if share >= 1.0 {
            return to;
        }
        let from = match blend.from() {
            ActionFrom::Base => [1.0; 2],
            ActionFrom::Clip(clip) => clip_weights(clips, Some(clip)),
            ActionFrom::Snapshot { tag, fallback } => self
                .held(seed, tag)
                .unwrap_or_else(|| clip_weights(clips, fallback)),
        };
        [0, 1].map(|hand| from[hand] + (to[hand] - from[hand]) * share)
    }
}

/// Each hand's weight at `clip`'s time: 1 outside that hand's release span.
fn clip_weights(clips: &[AnimationClip], clip: Option<ActionClip>) -> [f32; 2] {
    let playing = clip.and_then(|playing| Some((clips.get(playing.clip_index)?, playing)));
    let Some((clip, playing)) = playing else {
        return [1.0; 2];
    };
    // Where the pose sampler reads the clip.
    let time = if playing.looping && clip.duration > 0.0 {
        playing.time.rem_euclid(clip.duration)
    } else {
        playing.time.clamp(0.0, clip.duration.max(0.0))
    };
    RELEASE_SPANS.map(|name| {
        let mut events = clip.events.iter();
        events
            .find(|event| event.name == name)
            .and_then(|span| span.span_progress(time))
            .map_or(1.0, |progress| {
                1.0 - smoothstep(progress.min(1.0 - progress) / RELEASE_EASE)
            })
    })
}

#[cfg(test)]
#[path = "viewmodel_arms_tests.rs"]
mod tests;
