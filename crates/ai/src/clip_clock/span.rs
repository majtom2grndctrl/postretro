// The clip events an attack's moments fell on, where they are spans: how long a
// strike started on one keeps its window open.
// See: context/lib/entity_model.md §7c (Clip-timed attacks)

use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::mesh::MeshComponent;

use super::moments::moments_at;
use super::{ClipSource, timed_owner};

/// Milliseconds the span at place `event` of the attack's `at` keeps a window
/// open, at the rate its state plays at attack speed 1. `from_now`: only what is
/// left of it, 0 when the enemy's run stepped past its end; else the whole
/// span, for one a later moment of the run followed. `None` for an event with no
/// length. The swing divides by the attack speed itself.
pub(crate) fn moment_span_ms(
    brain: &BrainComponent,
    source: &ClipSource<'_>,
    event: usize,
    from_now: bool,
) -> Option<u32> {
    let name = moments_at(brain, timed_owner(brain)?)?.iter().nth(event)?;
    let state = brain.clip_clock.state.as_deref()?;
    let mesh = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()?;
    let animation = mesh.animation.as_ref()?;
    let declared = animation.states.get(state)?;
    let clip = source
        .clips?
        .get_by_name(&mesh.model)?
        .state_clip(declared.clip_index, &declared.clip)?;
    let event = clip.events.iter().find(|event| event.name == name)?;
    let end = f64::from(event.end?);
    let mut time = brain.clip_clock.time;
    if !from_now {
        time = f64::from(event.time);
    } else if declared.looping {
        time = time.rem_euclid(f64::from(clip.duration).max(f64::EPSILON));
        // The run stepped over the clip's end, and the span's with it.
        if time < f64::from(event.time) - super::CLIP_TIME_SLACK {
            return Some(0);
        }
    }
    // A state entered this tick is not on the mesh yet.
    let rate = if animation.current_state == state {
        animation.rate
    } else {
        declared.playback_rate()
    };
    let left_ms = (end - time) * 1000.0 / f64::from(rate);
    // Rounded: clip time sums a tick's fraction at a time, and a whole tick must
    // not fall out of the window to a rounding error.
    left_ms.is_finite().then(|| left_ms.round().max(0.0) as u32)
}
