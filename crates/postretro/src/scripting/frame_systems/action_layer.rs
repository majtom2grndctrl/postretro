// A mesh's action layer as the draw collectors carry it to the pose samplers.
// See: context/lib/entity_model.md §7b · context/lib/rendering_pipeline.md §9

use postretro_entities::components::mesh::ActionLayer;
use postretro_model::anim::Loop;
use postretro_model::sample_params::{ActionSample, ClipSample};

/// Actions clamp whatever their state's `loop` says: presentation already fitted
/// the clip time to the action, so its end is its last pose.
pub(super) fn sample(layer: ActionLayer) -> Option<ActionSample> {
    layer.clip.map(|clip| ActionSample {
        clip: ClipSample {
            clip_index: clip.clip_index,
            time: clip.time,
            loop_policy: Loop::Clamp,
        },
        weight: clip.weight,
    })
}

/// `base`, moved by whatever the layer plays. An empty layer leaves it alone.
pub(super) fn fingerprint(base: u64, layer: ActionLayer) -> u64 {
    let Some(clip) = layer.clip else {
        return base;
    };
    [
        clip.clip_index as u64,
        u64::from(clip.time.to_bits()),
        u64::from(clip.weight.to_bits()),
    ]
    .into_iter()
    .fold(base, |hash, part| {
        // FNV-1a's prime, over words: consecutive frames differ in a few bits.
        (hash ^ part).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::components::mesh::ActionClip;

    /// The collectors resample a body whenever its fingerprint moves.
    #[test]
    fn a_playing_action_moves_the_fingerprint_each_frame_and_when_it_ends() {
        let entered = 12.5_f64.to_bits();
        let at = |time| ActionLayer {
            clip: Some(ActionClip {
                clip_index: 3,
                time,
                weight: 1.0,
            }),
        };
        assert_eq!(fingerprint(entered, ActionLayer::default()), entered);
        assert_ne!(fingerprint(entered, at(0.0)), entered);
        assert_ne!(
            fingerprint(entered, at(0.5)),
            fingerprint(entered, at(0.5 + 1.0 / 240.0))
        );
    }
}
