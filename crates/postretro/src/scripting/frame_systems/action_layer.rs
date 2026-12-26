// A mesh's action layer as the draw collectors carry it to the pose samplers.
// See: context/lib/entity_model.md §7b · context/lib/rendering_pipeline.md §9

use postretro_entities::components::mesh::{ActionBlend, ActionClip, ActionFrom, ActionLayer};
use postretro_model::anim::Loop;
use postretro_model::sample_params::{ActionCapture, ActionSample, ActionSource, ClipSample};

pub(super) fn sample(layer: ActionLayer) -> Option<ActionSample> {
    layer.blend().map(blend_sample)
}

/// The capture an interrupting fade asks for, repeated for as long as it runs.
pub(super) fn capture(layer: ActionLayer) -> Option<ActionCapture> {
    layer.interrupt().map(|interrupt| ActionCapture {
        tag: interrupt.tag,
        previous: blend_sample(interrupt.previous),
    })
}

fn blend_sample(blend: ActionBlend) -> ActionSample {
    ActionSample {
        from: match blend.from() {
            ActionFrom::Base => ActionSource::Base,
            ActionFrom::Clip(clip) => ActionSource::Clip(clip_sample(clip)),
            ActionFrom::Snapshot { tag, fallback } => ActionSource::Snapshot {
                tag,
                fallback: fallback.map(clip_sample),
            },
        },
        to: blend.to().map_or(ActionSource::Base, |clip| {
            ActionSource::Clip(clip_sample(clip))
        }),
        weight: blend.weight(),
    }
}

fn clip_sample(clip: ActionClip) -> ClipSample {
    ClipSample {
        clip_index: clip.clip_index,
        time: clip.time,
        loop_policy: if clip.looping {
            Loop::Wrap
        } else {
            Loop::Clamp
        },
    }
}

/// `base`, moved by whatever the layer draws. An empty layer leaves it alone.
pub(super) fn fingerprint(base: u64, layer: ActionLayer) -> u64 {
    let Some(blend) = layer.blend() else {
        return base;
    };
    let (kind, tag, from) = match blend.from() {
        ActionFrom::Base => (0, 0, None),
        ActionFrom::Clip(clip) => (1, 0, Some(clip)),
        ActionFrom::Snapshot { tag, fallback } => (2, tag, fallback),
    };
    let [from_index, from_time] = clip_words(from);
    let [to_index, to_time] = clip_words(blend.to());
    [
        kind,
        tag,
        from_index,
        from_time,
        to_index,
        to_time,
        u64::from(blend.weight().to_bits()),
    ]
    .into_iter()
    .fold(base, |hash, part| {
        // FNV-1a's prime, over words: consecutive frames differ in a few bits.
        (hash ^ part).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// No clip reads as an index no model has.
fn clip_words(clip: Option<ActionClip>) -> [u64; 2] {
    clip.map_or([u64::MAX, 0], |clip| {
        let time = u64::from(clip.time.to_bits()) << 1;
        [clip.clip_index as u64, time | u64::from(clip.looping)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(clip_index: usize, time: f32) -> ActionClip {
        ActionClip {
            clip_index,
            time,
            looping: false,
        }
    }

    /// The collectors resample a body whenever its fingerprint moves, so anything
    /// that changes what the layer draws must move it.
    #[test]
    fn whatever_changes_the_drawn_layer_moves_the_fingerprint() {
        const FRAME: f32 = 1.0 / 240.0;
        let entered = 12.5_f64.to_bits();
        assert_eq!(fingerprint(entered, ActionLayer::default()), entered);

        let (a, b) = (clip(3, 0.5), clip(4, 0.5));
        let looping = ActionClip { looping: true, ..a };
        let cut = |layer: ActionLayer| layer.blend().expect("draws");
        let into_a = cut(ActionLayer::fading(None, Some(a), 0.4));
        let into_b = cut(ActionLayer::fading(None, Some(b), 0.4));
        let layers = [
            ActionLayer::default(),
            ActionLayer::playing(a),
            ActionLayer::playing(b),
            ActionLayer::playing(clip(3, 0.5 + FRAME)),
            ActionLayer::playing(looping),
            ActionLayer::fading(None, Some(a), 0.5),
            ActionLayer::fading(None, Some(a), 0.5 + FRAME),
            ActionLayer::fading(Some(a), None, 0.5),
            ActionLayer::fading(Some(b), Some(a), 0.5),
            ActionLayer::fading(Some(clip(4, 0.5 + FRAME)), Some(a), 0.5),
            ActionLayer::interrupting(1, into_b, Some(a), 0.5),
            ActionLayer::interrupting(2, into_b, Some(a), 0.5),
            ActionLayer::interrupting(1, into_a, Some(a), 0.5),
            ActionLayer::interrupting(1, into_b, None, 0.5),
        ];
        for (i, one) in layers.iter().enumerate() {
            for (j, other) in layers.iter().enumerate().skip(i + 1) {
                assert_ne!(
                    fingerprint(entered, *one),
                    fingerprint(entered, *other),
                    "layers {i} and {j}"
                );
            }
        }
    }
}
