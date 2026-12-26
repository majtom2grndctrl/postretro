// A flinch on the clip clock: a switch the brain did not make, played out in
// any activity until its end, when the enemy takes the activity's flinch route
// or redraws its own state.
// See: context/lib/entity_model.md §7c (Pose ownership and stagger)

use postretro_entities::components::brain::{BrainComponent, ClipClock, Flinch};
use postretro_entities::components::mesh::{MeshAnimation, MeshComponent};
use postretro_foundation::stance_defaults::DEFAULT_RECOVERY_MS;

use super::{CLIP_TIME_SLACK, ClipSource, clip_facts, drawn_state, read_clip, restart};

/// Advance a flinch already playing: its clip time at the rate presentation
/// drew it, its cap's clock by `dt`. A reaction state with a `playbackRate`
/// ends its clip sooner or later in game time, but the cap stays game time.
pub(super) fn advance(clock: &mut ClipClock, mesh: Option<&MeshAnimation>, tick_dt: f32) {
    if let Some(flinch) = clock.flinch.as_mut() {
        let rate = mesh.map_or(1.0, |animation| f64::from(animation.drawn_rate()));
        let dt = f64::from(tick_dt.max(0.0));
        flinch.elapsed += dt * rate;
        flinch.game_elapsed += dt;
    }
}

/// Account for the switches `source`'s mesh made since the brain last looked.
/// One the brain did not make closes the pending moment and starts a flinch,
/// or moves a playing one's end to the new reaction's: the reaction plays
/// through, timed in clip time from its resolved clip's duration, and a loop
/// or a clip that did not resolve takes the cap. The cap, the default recovery
/// duration, runs in game time from the first switch, so a later reaction
/// never moves the end past it: a flinch at its cap stays due, and its redraw
/// draws over whatever landed. Returns whether the brain did not make a switch.
///
/// The compute pass calls this before transitions, so a switch landing before
/// the AI pass on the tick a release is entered plays under the hold's path.
/// Apply calls it again for a switch an earlier outcome made since.
pub(crate) fn note_foreign_switch(clock: &mut ClipClock, source: &ClipSource<'_>) -> bool {
    let Some(animation) = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
    else {
        return false;
    };
    let switches = animation.switches.get();
    let foreign = match clock.mesh_switches {
        Some(seen) if switches >= seen => switches != seen,
        // Defensive: a count below the one seen is a mesh replaced without
        // the drop's hand-off (`note_replaced_mesh`), which counts from
        // zero, so only the switches it made since are foreign.
        Some(_) => switches != 0,
        // A fresh brain, or one saved before the count was kept: bind.
        None => false,
    };
    clock.mesh_switches = Some(switches);
    if !foreign {
        return false;
    }
    clock.moment_open = false;
    // The reaction wins over a draw the brain still owed: the flinch stays on
    // screen and ends in a redraw of its own.
    clock.redraw = false;
    let reaction = read_clip(source, &animation.current_state, None)
        .filter(|read| !read.looping)
        .and_then(|read| read.duration);
    let flinch = clock.flinch.get_or_insert(Flinch::default());
    flinch.until = reaction.map(|reaction| flinch.elapsed + f64::from(reaction));
    true
}

/// An activity on the path routes its flinch (`flinchTo`): the flinch ends in
/// that route, taken on a decide, rather than in a redraw.
pub(super) fn routes_flinches(brain: &BrainComponent) -> bool {
    (0..brain.active_depth()).any(|depth| {
        brain
            .activity_at_depth(depth)
            .is_some_and(|(_, activity)| activity.flinch_to.is_some())
    })
}

/// The flinch has played out: its reaction's clip ended, or the cap passed
/// in game time.
pub(crate) fn flinch_due(clock: &ClipClock) -> bool {
    cap_reached(clock)
        || clock.flinch.is_some_and(|flinch| {
            flinch
                .until
                .is_some_and(|until| flinch.elapsed + CLIP_TIME_SLACK >= until)
        })
}

fn cap_reached(clock: &ClipClock) -> bool {
    let cap = f64::from(DEFAULT_RECOVERY_MS) / 1000.0;
    clock
        .flinch
        .is_some_and(|flinch| flinch.game_elapsed + CLIP_TIME_SLACK >= cap)
}

/// Whether this tick's apply ends the flinch in a redraw, read once the tick's
/// rows have run. The end keeps its own time, on a decide or between two and
/// behind a closed aggro gate. Only an activity that routes its flinch holds
/// it for the decide that takes the route.
pub(crate) fn flinch_ends_in_redraw(brain: &BrainComponent, decide: bool) -> bool {
    flinch_due(&brain.clip_clock) && (decide || !brain.aggro_armed || !routes_flinches(brain))
}

/// An entry this tick owes its draw over whatever the mesh shows, so it ends a
/// flinch and the clip it draws starts over, though the clock tracked that
/// state already. An entry into an activity that draws nothing leaves the
/// flinch playing, and leaves no draw of the brain's to have failed.
pub(crate) fn settle_entry(brain: &mut BrainComponent, source: &ClipSource<'_>) {
    if brain.entry_pending_depth().is_none() {
        return;
    }
    let draws = drawn_state(brain, source, brain.presented_travel_variant).is_some();
    let clock = &mut brain.clip_clock;
    if !draws {
        clock.own_switch_failed = false;
        return;
    }
    let over_reaction = clock.flinch.take().is_some();
    if (over_reaction || clock.own_switch_failed)
        && let Some(state) = clock.state.clone()
    {
        let facts = clip_facts(source, &state);
        restart(clock, source.id, facts);
    }
}
