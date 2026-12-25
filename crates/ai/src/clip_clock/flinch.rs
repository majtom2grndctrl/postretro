// A flinch on the clip clock: a switch the brain did not make, played out
// before the activity's flinch route is taken.
// See: context/lib/entity_model.md §7c (Stances and attacks, Release exit)

use postretro_entities::components::brain::{BrainComponent, ClipClock, Flinch};
use postretro_entities::components::mesh::MeshAnimation;
use postretro_foundation::stance_defaults::DEFAULT_RECOVERY_MS;

use super::{CLIP_TIME_SLACK, ClipSource, read_clip};

/// Advance a flinch already playing: its clip time at the rate presentation
/// drew it, its cap's clock by `dt`. A reaction state with a `playbackRate`
/// ends its clip sooner or later in game time, but the cap stays game time.
pub(super) fn advance(clock: &mut ClipClock, mesh: Option<&MeshAnimation>, tick_dt: f32) {
    if let Some(flinch) = clock.flinch.as_mut() {
        let rate = mesh.map_or(1.0, |animation| f64::from(animation.rate));
        let dt = f64::from(tick_dt.max(0.0));
        flinch.elapsed += dt * rate;
        flinch.game_elapsed += dt;
    }
}

/// Start or extend a flinch: a switch the brain did not make, while an
/// activity on the path routes flinches (`flinchTo`). The reaction now on
/// the mesh plays through, timed in clip time from its resolved clip's
/// duration; a loop, or a clip that did not resolve, takes the cap. The cap,
/// the default recovery duration, runs in game time from the first switch,
/// so a later flinch can move the end to its own reaction's but never past
/// it.
///
/// The compute pass reads this before transitions, so a switch landing before
/// the AI pass on the tick a release is entered starts nothing: the path is
/// still the hold's.
pub(super) fn start_flinch(
    brain: &mut BrainComponent,
    source: &ClipSource<'_>,
    reaction_state: &str,
) {
    if !routes_flinches(brain) {
        return;
    }
    let reaction = read_clip(source, reaction_state, None)
        .filter(|read| !read.looping)
        .and_then(|read| read.duration);
    let flinch = brain.clip_clock.flinch.get_or_insert(Flinch::default());
    flinch.until = reaction.map(|reaction| flinch.elapsed + f64::from(reaction));
}

/// An activity on the path routes an impact flinch (`flinchTo`).
pub(crate) fn routes_flinches(brain: &BrainComponent) -> bool {
    (0..brain.active_depth()).any(|depth| {
        brain
            .activity_at_depth(depth)
            .is_some_and(|(_, activity)| activity.flinch_to.is_some())
    })
}

/// The flinch has played out: its reaction's clip ended, or the cap passed
/// in game time. Its route is taken on this evaluation.
pub(crate) fn flinch_due(clock: &ClipClock) -> bool {
    let cap = f64::from(DEFAULT_RECOVERY_MS) / 1000.0;
    clock.flinch.is_some_and(|flinch| {
        flinch
            .until
            .is_some_and(|until| flinch.elapsed + CLIP_TIME_SLACK >= until)
            || flinch.game_elapsed + CLIP_TIME_SLACK >= cap
    })
}
