// A stance release's moment gate on the clip clock: which passes have struck,
// whiffed or played, and when the release's own rows open.
// See: context/lib/entity_model.md §7c (Stances and attacks, Release exit)

use postretro_entities::components::brain::{BrainComponent, ClipClock};
use postretro_foundation::ActionVerb;

use super::moments::moments_at;
use super::{CLIP_TIME_SLACK, Moment, timed_owner};
use crate::attack_turns::attack_index;

/// How many strikes the active leaf's attack may have landed and still fire
/// this tick: once per entry, unless it fires at several clip moments, over one
/// pass or more. The clock spends each of those once, and one moment of a gun
/// may land a whole burst, so none is counted.
pub(crate) fn strike_limit(brain: &BrainComponent, moment: &Moment) -> u32 {
    if !moment.is_clip_moment() {
        return 1;
    }
    if several_moments(brain) { u32::MAX } else { 1 }
}

/// Whether one entry of the path's attack covers more than one clip moment: a
/// repeating stance release, or a list of events.
fn several_moments(brain: &BrainComponent) -> bool {
    release_gate(brain).is_some_and(|depth| release_passes(brain, depth) > 1)
        || timed_owner(brain)
            .and_then(|depth| moments_at(brain, depth))
            .is_some_and(|at| at.count() > 1)
}

/// The path's attack struck with no clip to time it, which is all this entry
/// had: a clip drawn later that can time its moments strikes at none of them. An
/// attack with one moment needs no more than its count ([`strike_limit`]).
pub(crate) fn spend_entry(brain: &mut BrainComponent) {
    if !several_moments(brain) {
        return;
    }
    let passes = release_gate(brain).map_or(1, |depth| release_passes(brain, depth));
    let clock = &mut brain.clip_clock;
    clock.moment_timed = true;
    clock.moment_open = false;
    // A repeating release still lasts its passes of the clip.
    clock.passes_done = passes;
}

/// The leaf's stance release resolved without striking and neither a flinch
/// nor a recovery cut it short: every moment whiffed, or a release with no
/// moment played its passes without reaching its target. Its depth and attack
/// (an index into the graph's attacks). Leaving it is the whiff that starts the
/// attack's cooldown (`compute`).
pub(crate) fn whiffed_release(brain: &BrainComponent) -> Option<(usize, u16)> {
    let clock = &brain.clip_clock;
    if !clock.release_resolved || clock.flinch.is_some() || clock.release_cut_short {
        return None;
    }
    let depth = release_gate(brain)?;
    if brain.activity_attack_count(depth)? > 0 {
        return None;
    }
    let (_, activity) = brain.activity_at_depth(depth)?;
    let Some(ActionVerb::Attack { name, .. }) = activity.action.as_ref() else {
        return None;
    };
    Some((depth, attack_index(&brain.graph, name)?))
}

/// The leaf's attack has struck, and one turn covers all of its moments. Once it
/// loses that turn (a reload that changes its draws) it requests no other for
/// this entry, and the moments left whiff on the hard gate: the last one too,
/// which the clock has already spent on the run that swings it.
pub(crate) fn turn_is_spent(brain: &BrainComponent) -> bool {
    let struck = brain
        .active_depth()
        .checked_sub(1)
        .and_then(|leaf| brain.activity_attack_count(leaf))
        .is_some_and(|strikes| strikes > 0);
    struck && several_moments(brain)
}

/// The pass count (`passes`) of the release at `depth`: 1 unless it repeats.
pub(super) fn release_passes(brain: &BrainComponent, depth: usize) -> u32 {
    brain
        .activity_at_depth(depth)
        .and_then(|(_, activity)| activity.passes)
        .unwrap_or(1)
        .max(1)
}

/// Every moment resolves: the next pass's moments, still unreached once that
/// many passes of the clip have played since entry, are whiffs, as a montage
/// ending without its hit frame. A repeating release then waits on the pass
/// after it.
pub(super) fn whiff_unreached_passes(clock: &mut ClipClock, passes: u32) {
    while clock.moment_open && played_passes(clock, clock.passes_done + 1) {
        end_pass(clock, passes);
    }
}

/// The pass under way has no moment left: the latch waits on the next pass's,
/// or closes after the last.
pub(super) fn end_pass(clock: &mut ClipClock, passes: u32) {
    clock.passes_done += 1;
    clock.moments_done = 0;
    clock.moment_open = clock.passes_done < passes;
}

/// The release's rows open once its last moment is spent: a single pass at that
/// moment, a repeating one once every pass's moments resolved and its passes
/// have played. A latch closed with passes still owed (a knockback launch,
/// a foreign switch) cancels them, and resolves at once.
pub(super) fn resolve_release(clock: &mut ClipClock, passes: u32) {
    clock.release_resolved |= !clock.moment_open
        && (passes <= 1 || clock.passes_done < passes || played_passes(clock, passes));
}

/// A mesh handed back to the brain draws the release's clip from its start, so
/// the pass it was in plays again in full: only the passes already struck or
/// whiffed count as played. Without this the time played before the hand-off
/// would end the last pass before its hit. The moments that pass already reached
/// stay spent.
pub(crate) fn rewind_release(clock: &mut ClipClock) {
    if !clock.release_resolved {
        let pass = clock.clip.map_or(0.0, |facts| f64::from(facts.duration));
        clock.release_elapsed = pass * f64::from(clock.passes_done);
    }
}

/// The depth of the path's leaf when its own rows wait on its moment
/// (`afterMoment`): a stance release. Only a leaf's rows may carry the gate,
/// so the leaf is the one place to look.
pub(super) fn release_gate(brain: &BrainComponent) -> Option<usize> {
    let depth = brain.active_depth().checked_sub(1)?;
    let (name, _) = brain.activity_at_depth(depth)?;
    brain
        .envelope_at_depth(depth)?
        .transitions
        .get(name)?
        .iter()
        .any(|row| row.after_moment)
        .then_some(depth)
}

/// The path's leaf is a stance release.
pub(crate) fn is_release(brain: &BrainComponent) -> bool {
    release_gate(brain).is_some()
}

/// The path's attack has a clip moment ahead this entry: one entered on this
/// run, or whose drawn clip times a moment not yet spent.
pub(crate) fn awaits_moment(brain: &BrainComponent) -> bool {
    let clock = &brain.clip_clock;
    timed_owner(brain).is_some()
        && (brain.entry_pending || (clock.moment_open && (clock.moment_timed || clock.redraw)))
}

/// The path's attack reached or lost every clip moment of this entry.
pub(crate) fn moment_spent(brain: &BrainComponent) -> bool {
    let clock = &brain.clip_clock;
    timed_owner(brain).is_some() && !brain.entry_pending && clock.moment_timed && !clock.moment_open
}

/// Resolve a release with no moment once its clip has played its passes
/// since entry, in clip time summed across variant restarts. A clip that did
/// not resolve, or no drawn state, counts as played through, as
/// `animationDone` reads it.
pub(super) fn resolve_on_passes(clock: &mut ClipClock, passes: u32) {
    if played_passes(clock, passes) {
        clock.release_resolved = true;
    }
}

/// The clip has played `passes` passes since entry, summed across restarts.
fn played_passes(clock: &ClipClock, passes: u32) -> bool {
    clock.clip.is_none_or(|facts| {
        clock.release_elapsed + CLIP_TIME_SLACK >= f64::from(facts.duration) * f64::from(passes)
    })
}
