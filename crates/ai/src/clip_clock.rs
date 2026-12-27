// Enemy clip clock: game-time clip time for the drawn animation state, the
// clip-timed attack's once-per-entry moment, and `brain.animationDone`.
// See: context/lib/entity_model.md §7c (Clip-timed attacks; Stances and
//      attacks, Release exit)

use std::sync::Arc;

use postretro_entities::components::brain::{BrainComponent, ClipClock, ClipFacts, TravelVariant};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::ActionVerb;

use super::graph_eval::animation_for_path;
use super::{LocomotionIntent, launch, travel_variants};
use crate::agent_steering;
use crate::scripting_systems::hit_zones::{HitZoneStore, instance_phase};

mod flinch;
mod release;
mod span;
mod warnings;
mod wield;
pub(crate) use flinch::{flinch_due, flinch_ends_in_redraw, note_foreign_switch, settle_entry};
pub(crate) use release::{
    awaits_moment, is_release, moment_spent, repeating_release_struck, rewind_release,
    strike_limit, whiffed_release,
};
use release::{
    release_gate, release_passes, resolve_on_passes, resolve_release, whiff_unreached_passes,
};
pub(crate) use span::moment_span_ms;
pub(crate) use warnings::{clips_bound, warn_unclipped_moments};
pub(crate) use wield::{WieldEvent, wield_event};

/// Slack, far below one tick, on every comparison of clip time against a
/// moment or a clip's end. Clip time sums `dt × rate` in floating point, so a
/// moment on a tick boundary must still land on that tick rather than the
/// next. Every test shifts the reached window `(previous, time]` by the same
/// slack, so consecutive ticks' windows stay contiguous.
const CLIP_TIME_SLACK: f64 = 1.0e-4;

/// Where the clock reads an enemy's clips: its mesh's declared states and the
/// loaded model's clips.
#[derive(Clone, Copy)]
pub(super) struct ClipSource<'a> {
    pub(super) registry: &'a EntityRegistry,
    pub(super) clips: Option<&'a HitZoneStore>,
    pub(super) id: EntityId,
}

/// Whether the active path's attack may form a proposal this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Moment {
    /// No clip-timed attack on the path, or one its drawn clip cannot time
    /// (the clip did not resolve or lacks the event) while this entry's moment
    /// is unspent. The untimed rule: the attack may propose from its first
    /// dwell tick. A stance release whose moment an earlier clip of this
    /// entry timed reads [`Moment::Pending`] instead.
    Untimed,
    /// The moment falls on this tick and its once-per-entry latch was open.
    Reached,
    /// Before the moment, or this entry's one chance is spent.
    Pending,
}

impl Moment {
    pub(super) fn allows_proposal(self) -> bool {
        !matches!(self, Moment::Pending)
    }
}

/// The top of an enemy's compute tick, before any guard reads the clock.
///
/// A switch of the mesh that the brain's own apply did not make is a flinch,
/// even one switched off and back since the last AI tick. The check precedes
/// transitions, so an entry this tick opens its moment afresh after it and
/// draws over the reaction: a projectile's impact effect landing before the AI
/// stage never cancels the swing the enemy is only now starting.
///
/// Then the clock advances by `dt` at the rate the previous tick's pose stage
/// set, when the mesh plays the tracked state: the pose stage runs after the
/// AI, so that rate is the one presentation drew the last tick at. The rate is
/// runtime-only on the mesh, so the first tick after a restore advances at 1.
/// A clock tracking nothing binds to the drawn state instead, without
/// advancing. While the brain owes the mesh a redraw the clock holds.
///
/// A flinch already playing advances first ([`flinch::advance`]), so a new
/// reaction landing on the tick it reaches its cap finds it over.
pub(super) fn begin_tick(brain: &mut BrainComponent, source: &ClipSource<'_>, tick_dt: f32) {
    let mesh = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref());
    flinch::advance(&mut brain.clip_clock, mesh, tick_dt);
    note_foreign_switch(&mut brain.clip_clock, source);

    let Some(state) = brain.clip_clock.state.as_deref() else {
        let presented = brain.presented_travel_variant;
        sync_drawn_state(brain, source, presented);
        return;
    };
    // The mesh does not draw the tracked clip yet, and the clock is from before
    // the drop or the recovery: it holds until the redraw restarts it.
    if brain.clip_clock.redraw {
        // The redraw reads the clip's length: a restore drops it.
        if brain.clip_clock.clip.is_none() {
            brain.clip_clock.clip = clip_facts(source, state_name(&brain.clip_clock));
        }
        return;
    }
    let rate = mesh
        .filter(|animation| animation.current_state == state)
        .map_or(1.0, |animation| f64::from(animation.drawn_rate()));
    let clock = &mut brain.clip_clock;
    // A restart after the last tick's check keeps its window opening below
    // the start, so a moment exactly there is reached now.
    if !std::mem::take(&mut clock.late_restart) {
        clock.previous_time = clock.time;
    }
    let advance = f64::from(tick_dt.max(0.0)) * rate;
    clock.time += advance;
    // Summed across restarts: a variant switch restarts `time`, never this.
    clock.release_elapsed += advance;
    if clock.clip.is_none() {
        clock.clip = clip_facts(source, state_name(clock));
        if clock.unphased
            && let Some(facts) = clock.clip
        {
            // A loop restarted while its model was still loading: move it to
            // the drawn phase once, so its moments sit where the renderer and
            // hit zones draw them.
            clock.unphased = false;
            if facts.looping && !facts.zero_phase {
                let phase = f64::from(instance_phase(source.id.to_raw(), facts.duration));
                clock.time += phase;
                clock.previous_time += phase;
            }
        }
    }
}

/// `brain.animationDone`: the drawn non-looping clip reached its duration on
/// an earlier tick, so a moment on its last tick fires before an exit on it.
/// Always false on a loop; true when the clip did not resolve, or the path
/// draws no state. False through a flinch and while a redraw is pending: the
/// clip the redraw starts over has not begun.
pub(super) fn animation_done(clock: &ClipClock, source: &ClipSource<'_>) -> bool {
    let Some(state) = clock.state.as_deref() else {
        return true;
    };
    // Unresolved facts are not cached, because a model may load after the
    // brain binds; they are read again.
    let (looping, duration) = match clock.clip {
        Some(facts) => (facts.looping, Some(facts.duration)),
        None => read_clip(source, state, None)
            .map_or((false, None), |read| (read.looping, read.duration)),
    };
    !looping
        && duration.is_none_or(|duration| {
            !clock.redraw
                && clock.flinch.is_none()
                && f64::from(duration) <= clock.previous_time + CLIP_TIME_SLACK
        })
}

/// `brain.animationDone` for the rest of a tick whose path now draws another
/// state than the clock tracks: the value the clock reads once [`settle`]
/// restarts it. A resolved clip starts short of its end, and a loop never
/// reads done; a clip that did not resolve counts as played through. `None`
/// when the drawn state is unchanged.
///
/// An entered path's selectors, and a reseated path's rows, read this rather
/// than the predecessor's clip.
pub(super) fn entered_animation_done(
    brain: &BrainComponent,
    source: &ClipSource<'_>,
) -> Option<bool> {
    let read = match drawn_state(brain, source, brain.presented_travel_variant) {
        None => return brain.clip_clock.state.is_some().then_some(true),
        Some((base, variant)) if brain.clip_clock.tracks(base, variant.suffix()) => return None,
        Some((base, TravelVariant::Base)) => read_clip(source, base, None),
        Some((base, variant)) => read_clip(source, &format!("{base}{}", variant.suffix()), None),
    };
    Some(read.is_none_or(|read| !read.looping && read.duration.is_none()))
}

/// The depth of the activity on the path whose own action fires at a clip
/// event. Read from the path's activities, not the action a selector resolves
/// this tick: a `move` selector resolving a position goal suppresses the action
/// for that tick, and must neither close the latch on entry nor defer the
/// moment past its tick. Only leaves author an action, so the deepest one owns
/// the path's.
fn timed_owner(brain: &BrainComponent) -> Option<usize> {
    let (depth, action) = (0..brain.active_depth()).rev().find_map(|depth| {
        brain
            .activity_at_depth(depth)
            .and_then(|(_, activity)| activity.action.as_ref())
            .map(|action| (depth, action))
    })?;
    matches!(action, ActionVerb::Attack { at: Some(_), .. }).then_some(depth)
}

/// The Attack block's clip work, after transitions and heading: the moment
/// latch opens on its activity's entry; a knockback launch closes it; the
/// clock restarts when the drawn state changed; then the moment is read, and
/// reaching it spends the latch whether or not this tick's gates pass or a
/// selector resolves the action.
pub(super) fn settle(
    brain: &mut BrainComponent,
    source: &ClipSource<'_>,
    entry_depth: Option<usize>,
    travel_variant: TravelVariant,
) -> Moment {
    let owner = timed_owner(brain);
    let clock = &mut brain.clip_clock;
    match (entry_depth, owner) {
        (Some(entry), Some(owner)) if entry <= owner => {
            clock.moment_open = true;
            clock.moment_timed = false;
        }
        (Some(_), None) => {
            clock.moment_open = false;
            clock.moment_timed = false;
        }
        _ => {}
    }
    // Whatever clip shows, a launched swing never connects, including one
    // entered mid-air after drag spent the knockback.
    if launch::launched(&brain.launch) {
        brain.clip_clock.moment_open = false;
    }
    sync_drawn_state(brain, source, travel_variant);
    let gate = release_gate(brain);
    let passes = gate.map_or(1, |depth| release_passes(brain, depth));
    if gate.is_some() && brain.clip_clock.release_cut_short {
        // Its rows open on the next decide. Until then a release whose clip
        // times no moment would begin its attack over again.
        return Moment::Pending;
    }

    let Some(owner) = owner else {
        // No moment: the release lasts its passes of its clip.
        if gate.is_some() {
            resolve_on_passes(&mut brain.clip_clock, passes);
        }
        return Moment::Untimed;
    };
    let timing = event_timing(brain, source, owner);
    let defaulted = brain
        .activity_at_depth(owner)
        .and_then(|(_, activity)| activity.action.as_ref())
        .is_some_and(|action| {
            matches!(
                action,
                ActionVerb::Attack {
                    at_default: true,
                    ..
                }
            )
        });
    let gated = gate == Some(owner);
    let clock = &mut brain.clip_clock;
    let Some((event, facts)) = timing else {
        if gated && clock.moment_timed {
            // A release's moment an earlier clip of this entry timed (or one
            // resolved on its entry tick) stays pending on a later clip that
            // cannot time it, such as a travel variant's lacking the event:
            // it never fires mid-swing as without `at`. Unreached within its
            // summed pass of the clip, it whiffs.
            whiff_unreached_passes(clock, passes);
            resolve_release(clock, passes);
            return Moment::Pending;
        }
        // A clip that cannot time the moment fires as without `at`, unless
        // this entry already spent a moment a clip timed.
        let moment = if clock.moment_timed && !clock.moment_open {
            Moment::Pending
        } else {
            Moment::Untimed
        };
        if gated && defaulted {
            // A defaulted `hit` the clip lacks is no moment at all: the
            // attack fires on its first passing tick, once, while the
            // release lasts its passes of the clip.
            resolve_on_passes(clock, passes);
        } else if gated {
            // A named moment its clip cannot time resolves on this, the
            // release's entry tick, for every pass: the attack fires now if
            // its gates pass, and nothing fires later in the entry.
            clock.moment_timed = true;
            clock.moment_open = false;
            clock.release_moments = passes;
            resolve_release(clock, passes);
        }
        return moment;
    };
    if clock.redraw {
        // The clock holds its old clip time until the redraw restarts it, so
        // no moment is reached on it and the latch stays as it is.
        return Moment::Pending;
    }
    clock.moment_timed = true;
    let moment =
        if clock.moment_open && reached(clock.previous_time, clock.time, f64::from(event), facts) {
            clock.moment_open = false;
            Moment::Reached
        } else {
            Moment::Pending
        };
    if gated {
        // A repeating release reopens its latch for the next pass's moment.
        if moment == Moment::Reached {
            clock.release_moments += 1;
            clock.moment_open = clock.release_moments < passes;
        }
        whiff_unreached_passes(clock, passes);
        resolve_release(clock, passes);
    }
    moment
}

/// Game seconds from now until the path's clip moment, read after [`settle`]:
/// it falls on the first later tick whose clip time, advancing at the drawn
/// rate, reaches it (the window [`reached`] tests). `None` once this entry's
/// moment is spent, while a redraw is pending, or when the drawn clip cannot
/// time it. A `leap` arrives by it.
pub(super) fn seconds_to_moment(brain: &BrainComponent, source: &ClipSource<'_>) -> Option<f32> {
    let clock = &brain.clip_clock;
    if !clock.moment_open || clock.redraw {
        return None;
    }
    let (event, facts) = event_timing(brain, source, timed_owner(brain)?)?;
    let state = clock.state.as_deref()?;
    // The rate the clock advances at (`begin_tick`): the mesh's drawn rate, or
    // for a state apply has yet to draw, the rate it will be drawn at.
    let rate = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
        .filter(|animation| animation.current_state == state)
        .map_or_else(
            || undrawn_rate(brain, source, state),
            |animation| f64::from(animation.drawn_rate()),
        );
    if rate <= 0.0 {
        return None;
    }
    let now = clock.time + CLIP_TIME_SLACK;
    let event = f64::from(event);
    let duration = f64::from(facts.duration);
    let pass = if facts.looping && duration > 0.0 {
        event + (((now - event) / duration).floor() + 1.0) * duration
    } else {
        event
    };
    Some(((pass - now) / rate).max(0.0) as f32)
}

/// The rate `state` will play at once drawn: its declared rate times the attack
/// speed its activity latched.
fn undrawn_rate(brain: &BrainComponent, source: &ClipSource<'_>, state: &str) -> f64 {
    let declared = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref()?.states.get(state))
        .map_or(1.0, |declared| declared.playback_rate());
    let pace = brain.attack_pace.as_ref();
    let scale = pace.and_then(|pace| pace.rate_scale(state)).unwrap_or(1.0);
    f64::from(declared) * f64::from(scale)
}

/// The brain's own draw put the tracked state on the mesh from its clip's start
/// (over a flinch, the launch's airborne clip or a fresh mesh, or where an
/// earlier draw had failed). The drawn clip starts over, so clip time does too, as
/// on a change of state. The latch is untouched: a restart reopens no moment.
///
/// Apply draws after this tick's moment check, so the next tick's window opens
/// just below the start, as a restart in compute's own check does.
pub(super) fn redrawn(clock: &mut ClipClock, id: EntityId) {
    let facts = clock.clip;
    restart(clock, id, facts);
    clock.late_restart = true;
}

/// The owner's event time in the drawn state's resolved clip, with the clip's
/// facts. `None` when the clip did not resolve or lacks the event.
fn event_timing(
    brain: &BrainComponent,
    source: &ClipSource<'_>,
    owner: usize,
) -> Option<(f32, ClipFacts)> {
    let (_, activity) = brain.activity_at_depth(owner)?;
    let Some(ActionVerb::Attack {
        at: Some(event), ..
    }) = activity.action.as_ref()
    else {
        return None;
    };
    let read = read_clip(
        source,
        brain.clip_clock.state.as_deref()?,
        Some(event.as_str()),
    )?;
    Some((read.event?, read.facts()?))
}

/// Whether a moment at `event` seconds falls in this tick's window. A loop
/// tests the first pass after the window opens; clip time never wraps.
fn reached(previous: f64, time: f64, event: f64, facts: ClipFacts) -> bool {
    let (open, close) = (previous + CLIP_TIME_SLACK, time + CLIP_TIME_SLACK);
    let duration = f64::from(facts.duration);
    let pass = if facts.looping && duration > 0.0 {
        event + (((open - event) / duration).floor() + 1.0) * duration
    } else {
        event
    };
    open < pass && pass <= close
}

/// Track the drawn state: the path's animation state with the travel variant
/// the mesh can present, or the base state while an airborne launch clip
/// shows, as apply requests them. A different state restarts the clock. The
/// same state keeps its time, so activities sharing a state share its clip.
fn sync_drawn_state(brain: &mut BrainComponent, source: &ClipSource<'_>, wanted: TravelVariant) {
    let name: Option<Arc<str>> = match drawn_state(brain, source, wanted) {
        None => None,
        Some((base, variant)) if brain.clip_clock.tracks(base, variant.suffix()) => return,
        Some((base, TravelVariant::Base)) => Some(Arc::from(base)),
        Some((base, variant)) => Some(Arc::from(format!("{base}{}", variant.suffix()))),
    };
    let clock = &mut brain.clip_clock;
    let Some(name) = name else {
        clock.state = None;
        clock.clip = None;
        return;
    };
    let facts = clip_facts(source, &name);
    clock.state = Some(name);
    restart(clock, source.id, facts);
}

/// Whether the mesh's clip indices have yet to fill: a fresh or newly spawned
/// mesh declares its states before its model binds, and draws none of them. A
/// mesh that resolved some but not others is bound; what it lacks it never
/// draws.
pub(crate) fn awaits_clips(registry: &EntityRegistry, id: EntityId) -> bool {
    registry
        .get_component::<MeshComponent>(id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
        .is_some_and(|animation| {
            animation
                .states
                .values()
                .all(|state| state.clip_index.is_none())
        })
}

/// Whether the enemy starts no attack this tick whatever its gates read: a
/// flinch plays, its last tick included, or apply is about to redraw the
/// brain's state. A redraw still waiting on its mesh's clips holds nothing
/// here, since a mesh whose model never binds would never strike again.
pub(super) fn holds_attacks(
    brain: &BrainComponent,
    registry: &EntityRegistry,
    id: EntityId,
) -> bool {
    let clock = &brain.clip_clock;
    clock.flinch.is_some() || (clock.redraw && !awaits_clips(registry, id))
}

/// The clip time the tracked state's clip starts at when drawn afresh: the
/// time [`restart`] sets.
pub(super) fn start_time(clock: &ClipClock, id: EntityId) -> f64 {
    match clock.clip {
        Some(ClipFacts {
            duration,
            looping: true,
            zero_phase: false,
        }) => f64::from(instance_phase(id.to_raw(), duration)),
        _ => 0.0,
    }
}

/// Start the tracked state's clip over: at 0 for a one-shot or a repeating
/// release's loop, at the enemy's drawn phase on any other loop (the seed its
/// renderer and hit zones use), the window
/// opening just below the start so a moment exactly there is reached on the
/// restart tick. A clip not yet resolved starts at 0 and owes its phase.
fn restart(clock: &mut ClipClock, id: EntityId, facts: Option<ClipFacts>) {
    clock.clip = facts;
    let start = start_time(clock, id);
    clock.unphased = facts.is_none();
    clock.time = start;
    clock.previous_time = start - 2.0 * CLIP_TIME_SLACK;
    clock.late_restart = false;
}

fn drawn_state<'b>(
    brain: &'b BrainComponent,
    source: &ClipSource<'_>,
    wanted: TravelVariant,
) -> Option<(&'b str, TravelVariant)> {
    // The stride apply reads: steering velocity alone, behind the aggro gate.
    let moving = brain.aggro_armed
        && agent_steering::path_state(source.registry, source.id)
            .is_some_and(|path| LocomotionIntent::from_velocity(path.steering_velocity()).moving);
    let base = animation_for_path(brain, moving)?;
    let variant = if launch::airborne_clip(source.registry, source.id, &brain.launch).is_some() {
        TravelVariant::Base
    } else {
        travel_variants::presentable(source.registry, source.id, Some(base), wanted)
    };
    Some((base, variant))
}

fn state_name(clock: &ClipClock) -> &str {
    clock.state.as_deref().unwrap_or_default()
}

/// What the clock reads of a drawn state's clip.
#[derive(Clone, Copy)]
struct ClipRead {
    /// The mesh state loops its clip.
    looping: bool,
    /// The loop starts at clip time 0 (a repeating release's state).
    zero_phase: bool,
    /// The clip's length, when it resolves.
    duration: Option<f32>,
    /// The asked-for event's time, when the resolved clip carries it.
    event: Option<f32>,
}

impl ClipRead {
    fn facts(self) -> Option<ClipFacts> {
        self.duration.map(|duration| ClipFacts {
            duration,
            looping: self.looping,
            zero_phase: self.zero_phase,
        })
    }
}

/// Read `state`'s clip through the lookup the playback-rate path uses: the
/// mesh's declared state, then the model's clip by index or name. `None` when
/// the mesh does not declare the state.
fn read_clip(source: &ClipSource<'_>, state: &str, event: Option<&str>) -> Option<ClipRead> {
    let mesh = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()?;
    let animation = mesh.animation.as_ref()?;
    let declared = animation.states.get(state)?;
    let clip = source
        .clips
        .and_then(|store| store.get_by_name(&mesh.model))
        .and_then(|model| model.state_clip(declared.clip_index, &declared.clip));
    Some(ClipRead {
        looping: declared.looping,
        zero_phase: animation.zero_phase_states.contains(state),
        duration: clip.map(|clip| clip.duration),
        event: clip
            .zip(event)
            .and_then(|(clip, event)| clip.event_time(event)),
    })
}

fn clip_facts(source: &ClipSource<'_>, state: &str) -> Option<ClipFacts> {
    read_clip(source, state, None).and_then(ClipRead::facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A loop played at a fixed 2.5× (`playbackRate`) advances clip time by
    // `dt × 2.5` per tick, and every pass of its moment falls in exactly one
    // tick's window: once per pass, never skipped or doubled.
    #[test]
    fn a_loop_at_two_and_a_half_times_reaches_its_moment_once_per_pass() {
        const DT: f64 = 1.0 / 60.0;
        const RATE: f64 = 2.5;
        let facts = ClipFacts {
            duration: 0.8,
            looping: true,
            zero_phase: false,
        };
        let ticks = 600; // 10 s of game time: 25 s of clip time.
        let mut time = 0.0f64;
        let mut reached_ticks = Vec::new();
        for tick in 0..ticks {
            let previous = time;
            time += DT * RATE;
            if reached(previous, time, 0.4, facts) {
                reached_ticks.push(tick);
            }
        }
        // Passes at 0.4, 1.2, … 24.4 s of clip time: 31 of them.
        assert_eq!(reached_ticks.len(), 31, "{reached_ticks:?}");
        assert!(
            reached_ticks
                .windows(2)
                .all(|pair| (19..=20).contains(&(pair[1] - pair[0]))),
            "one pass per 0.32 s of game time: {reached_ticks:?}"
        );
    }
}
