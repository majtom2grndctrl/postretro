// Per-brain clip clock: game-time clip time for the animation an enemy's path
// selects, the per-entry moment latch of a clip-timed attack, and the flinch
// playing over either. Storage, plus what decides who draws the mesh outside an
// AI run: the two hand-offs that give a brain back its mesh (a held enemy's
// drop, a stopped brain's recovery) and the switch a script asks for.
// `postretro-ai` owns every rule that reads it.
// See: context/lib/entity_model.md §7c (Clip-timed attacks, Pose ownership and
// stagger)

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::BrainComponent;
use crate::components::health::is_quiescent;
use crate::components::mesh::{MeshComponent, SwitchResult, switch_animation_state};
use crate::registry::{EntityId, EntityRegistry};

/// The clip time an enemy's AI tick accumulates for its drawn animation state.
///
/// Everything but the cached clip facts is simulation state, serialized so a
/// restore behaves exactly as an unsaved run: it fires on the same tick and
/// reads the same switches as foreign. The cached facts are runtime-only and
/// rebind lazily, so they stay out of serde and out of equality.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClipClock {
    /// The drawn animation state the clock times: the path-selected state with
    /// its presented travel-variant suffix (`walk_left`). `None` tracks
    /// nothing. Shared, so cloning a brain each tick never allocates; a restart
    /// is the only edge that builds a new name.
    #[serde(default)]
    pub state: Option<Arc<str>>,
    /// Unwrapped clip time in seconds: the state's start (0, or the drawn phase
    /// on a loop) plus every tick's `dt × rate` since. A loop never wraps it, so
    /// each pass of a moment is a distinct crossing.
    #[serde(default)]
    pub time: f64,
    /// [`Self::time`] before this tick's advance. A moment is reached on the
    /// tick its time falls in `(previous_time, time]`.
    #[serde(default)]
    pub previous_time: f64,
    /// Open while the active `at` attack has a moment still pending this entry.
    /// Reaching the last one, leaving the activity, a knockback launch, a
    /// foreign animation switch or a recovery closes it.
    #[serde(default)]
    pub moment_open: bool,
    /// This entry drew a clip that times a moment of its attack. Once it has,
    /// a closed latch is spent: a later clip lacking the event (a travel
    /// variant's) does not fire the attack as without `at`.
    #[serde(default)]
    pub moment_timed: bool,
    /// The tracked state restarted before its clip resolved, at 0: a loop
    /// still owes its drawn phase once the clip resolves.
    #[serde(default)]
    pub unphased: bool,
    /// The clock restarted after its tick's moment check, when apply drew the
    /// tracked clip again: the next tick's window opens just below the start
    /// instead of at it, so a moment exactly at the start is still reached.
    #[serde(default)]
    pub late_restart: bool,
    /// The mesh's switch count the brain last accounted for. A count that
    /// moved since is a switch the brain did not make. `None` on a fresh brain,
    /// or one saved before the count was kept, which binds to the mesh's count.
    #[serde(default)]
    pub mesh_switches: Option<u32>,
    /// The mesh does not draw what the brain asks for, and the brain owes it a
    /// draw: a fresh mesh replaced the one it drew (a held enemy's drop), or
    /// it came back from being stopped. The first AI apply that can draws the
    /// brain's state from its clip's start, which restarts the clock. Until
    /// then the clock holds, reaches no moment and reads not done, and the
    /// enemy is not aiming. A foreign switch first (a flinch) drops the
    /// request: the flinch ends in a redraw of its own.
    #[serde(default)]
    pub redraw: bool,
    /// Which entry of an activity this is, counted up by each. A charge or a
    /// burst outlives the entry that pressed it, and its blow counts for that
    /// one alone.
    #[serde(default)]
    pub entry: u32,
    /// The enemy stood down behind a closed aggro gate in this entry, so its
    /// clip plays no committed swing until it swings under an opened gate.
    /// Cleared by that and by every entry.
    #[serde(default)]
    pub stood_down: bool,
    /// Clip time advanced since the active path's last entry, summed across
    /// the restarts a travel-variant switch makes, never game time: a slowed
    /// stride counts slower. A stance release's one pass of its clip reads it.
    #[serde(default)]
    pub release_elapsed: f64,
    /// The entered release's moment resolved (fired, whiffed or cancelled),
    /// or with no moment its clip played one pass; a repeating release's
    /// moments all resolved and its passes played; or a recovery ended it: its
    /// `afterMoment` rows open on the next evaluation. Cleared by every entry.
    #[serde(default)]
    pub release_resolved: bool,
    /// Passes of the entered activity's clip whose moments have all resolved,
    /// fired or whiffed: up to `passes` on a release that repeats, 1 anywhere
    /// else. Cleared by every entry.
    #[serde(default)]
    pub passes_done: u32,
    /// The moments of the pass under way already reached, a bit each by their
    /// place in the attack's `at`, so a clip drawn afresh repeats none. Cleared
    /// by every entry and as a pass ends.
    #[serde(default)]
    pub moments_done: u16,
    /// The pass whose first swing last started its attack's cooldown: its later
    /// moments leave that cooldown running. Cleared by every entry.
    #[serde(default)]
    pub cooldown_pass: Option<u32>,
    /// A recovery ended the entered release: leaving it is no whiff, so it
    /// starts no cooldown. Cleared by every entry.
    #[serde(default)]
    pub release_cut_short: bool,
    /// The reaction to a switch the brain did not make, in any activity: it
    /// plays out, then the enemy takes the activity's flinch route (`flinchTo`)
    /// or redraws its own state. Entering an activity that draws an animation
    /// ends it early.
    #[serde(default)]
    pub flinch: Option<Flinch>,
    /// The brain's last own draw failed (an undeclared or unresolved state) and
    /// the mesh kept its prior state: the enemy is not aiming until one lands.
    /// The clock runs on meanwhile, so an enemy whose model never binds still
    /// strikes. The AI draws again once the mesh can draw the tracked state.
    #[serde(default)]
    pub own_switch_failed: bool,
    /// The brain was stopped and came back since its last AI run. The next run
    /// takes the mark and cancels the burst the enemy was firing; inside an
    /// apply pass it also voids the outcome decided before the stop.
    #[serde(default)]
    pub recovered: bool,
    /// The tracked state's resolved clip, cached on first use. `None` when not
    /// yet looked up or when the clip did not resolve, which is looked up again.
    #[serde(skip)]
    pub clip: Option<ClipFacts>,
}

/// A flinch playing out, since the first switch that started it: the
/// reaction's end in clip time, the cap in game time.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Flinch {
    /// Clip time since the first switch, in seconds.
    pub elapsed: f64,
    /// The latest reaction's end, in clip time since the first switch. `None`
    /// for a loop or a clip that did not resolve, which only the cap ends.
    pub until: Option<f64>,
    /// Game time since the first switch, in seconds. The flinch ends once it
    /// reaches the default recovery duration, whatever rate the reaction plays
    /// at, if the reaction has not ended first.
    #[serde(default)]
    pub game_elapsed: f64,
}

/// What the clock caches of the tracked state's resolved clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipFacts {
    /// Clip length in seconds.
    pub duration: f32,
    /// The animation state loops its clip.
    pub looping: bool,
    /// A loop that starts at clip time 0, not the drawn phase: a repeating
    /// release's state (`MeshAnimation::loop_phase`).
    pub zero_phase: bool,
}

impl ClipClock {
    /// Forget what the entered activity's moments and passes had come to.
    pub(super) fn begin_entry(&mut self) {
        self.entry = self.entry.wrapping_add(1);
        self.stood_down = false;
        self.release_elapsed = 0.0;
        self.release_resolved = false;
        self.passes_done = 0;
        self.moments_done = 0;
        self.cooldown_pass = None;
        self.release_cut_short = false;
    }

    /// Whether the clock tracks `base` drawn with travel-variant `suffix`.
    /// Compared piecewise, so the per-tick check composes no name.
    pub fn tracks(&self, base: &str, suffix: &str) -> bool {
        self.state.as_deref().is_some_and(|state| {
            state.len() == base.len() + suffix.len()
                && state.starts_with(base)
                && state.ends_with(suffix)
        })
    }
}

/// Only the serialized half compares: the cached facts are derived, like a
/// brain's bound guard programs.
impl PartialEq for ClipClock {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state
            && self.time == other.time
            && self.previous_time == other.previous_time
            && self.moment_open == other.moment_open
            && self.moment_timed == other.moment_timed
            && self.unphased == other.unphased
            && self.late_restart == other.late_restart
            && self.mesh_switches == other.mesh_switches
            && self.redraw == other.redraw
            && self.entry == other.entry
            && self.stood_down == other.stood_down
            && self.release_elapsed == other.release_elapsed
            && self.release_resolved == other.release_resolved
            && self.passes_done == other.passes_done
            && self.moments_done == other.moments_done
            && self.cooldown_pass == other.cooldown_pass
            && self.release_cut_short == other.release_cut_short
            && self.flinch == other.flinch
            && self.own_switch_failed == other.own_switch_failed
            && self.recovered == other.recovered
    }
}

/// A fresh mesh now stands in for the one `id`'s brain drew: a held enemy's
/// drop attaches one drawing its default state, its switch count back at zero.
/// The drop calls this right after attaching the mesh; it does nothing for an
/// entity without a brain.
pub fn note_replaced_mesh(registry: &mut EntityRegistry, id: EntityId) {
    reclaim_mesh(registry, id);
}

/// Switch `id`'s animation state for a script. A staggered enemy takes no
/// script switch, so a hurt clip on every hit can neither stand a seated body
/// up nor restart its get-up: `None`, and nothing changed. A brain that has
/// stopped (zero health, a body life state, a queued despawn) owns no pose, so
/// a death clip still draws whatever the enemy was doing. Every script route
/// comes through here; the engine's own draws do not.
pub fn script_switch_animation_state(
    registry: &mut EntityRegistry,
    id: EntityId,
    target: &str,
) -> Option<SwitchResult> {
    let staggered = registry
        .get_component::<BrainComponent>(id)
        .is_ok_and(BrainComponent::is_staggered);
    if staggered && !is_quiescent(registry, id) {
        return None;
    }
    Some(switch_animation_state(registry, id, target))
}

/// Give the mesh back to a brain that was stopped and no longer is: health
/// rose from zero, or its body came back to life. Every write that can do
/// either reads [`is_quiescent`] first and passes it as `was_quiescent`, so the
/// brain is handed back at that moment and not on the next AI run: a script
/// switch made before it belonged to the body and is dropped, and one made
/// after it, even in the same policy, is a flinch. It does nothing for an
/// entity without a brain.
///
/// A mesh left drawing something the brain did not draw (a death clip, a
/// running flinch) goes to the graph's rest animation at once, so the body
/// does not hold its death pose until the brain next runs.
///
/// Whatever attack was in progress is over: a moment still pending is spent,
/// a release's own rows open, and the next AI run cancels a burst. An entry
/// the AI has yet to consume has begun no attack and goes ahead.
pub(crate) fn note_brain_recovered(
    registry: &mut EntityRegistry,
    id: EntityId,
    was_quiescent: bool,
) {
    if !was_quiescent || is_quiescent(registry, id) {
        return;
    }
    let Ok(brain) = registry.get_component::<BrainComponent>(id) else {
        return;
    };
    let foreign_drawn = brain.clip_clock.flinch.is_some()
        || brain.clip_clock.mesh_switches != mesh_switches(registry, id);
    if foreign_drawn
        && let Some(rest) = postretro_foundation::rest_animation(&brain.graph).map(str::to_string)
    {
        let _ = switch_animation_state(registry, id, &rest);
    }
    reclaim_mesh(registry, id);
    let draws = draws_any_state(registry, id);
    let Ok(mut brain) = registry.get_component::<BrainComponent>(id).cloned() else {
        return;
    };
    let entry_pending = brain.entry_pending;
    let clock = &mut brain.clip_clock;
    clock.recovered = true;
    if !entry_pending {
        clock.moment_open = false;
        clock.release_resolved = true;
        clock.release_cut_short = true;
    }
    if !draws {
        // The mesh's model never bound, so the redraw could never land and the
        // clock would hold for good. It stands as a failed draw instead.
        clock.redraw = false;
        clock.own_switch_failed = true;
    }
    let _ = registry.set_component(id, brain);
}

/// Whether `id`'s mesh can draw any of its states, or has none to draw.
fn draws_any_state(registry: &EntityRegistry, id: EntityId) -> bool {
    registry
        .get_component::<MeshComponent>(id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
        .is_none_or(|animation| {
            animation
                .states
                .values()
                .any(|state| state.clip_index.is_some())
        })
}

/// The brain accounts for every switch its mesh has made, so only a later one
/// is foreign, drops the flinch that was playing, and asks the AI to draw its
/// state again.
fn reclaim_mesh(registry: &mut EntityRegistry, id: EntityId) {
    let Ok(mut brain) = registry.get_component::<BrainComponent>(id).cloned() else {
        return;
    };
    brain.clip_clock.mesh_switches = mesh_switches(registry, id);
    brain.clip_clock.flinch = None;
    brain.clip_clock.redraw = true;
    let _ = registry.set_component(id, brain);
}

/// How many switches `id`'s mesh has made; `None` with no animated mesh.
fn mesh_switches(registry: &EntityRegistry, id: EntityId) -> Option<u32> {
    registry
        .get_component::<MeshComponent>(id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
        .map(|animation| animation.switches.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_clock_serializes_its_clock_latch_gate_and_switch_count_but_not_its_clip_cache() {
        let clock = ClipClock {
            entry: 7,
            stood_down: true,
            state: Some(Arc::from("walk_left")),
            time: 1.25,
            previous_time: 1.25 - 1.0 / 60.0,
            moment_open: true,
            moment_timed: true,
            unphased: true,
            late_restart: true,
            mesh_switches: Some(7),
            redraw: true,
            release_elapsed: 0.5,
            release_resolved: true,
            passes_done: 2,
            moments_done: 0b101,
            cooldown_pass: Some(1),
            release_cut_short: true,
            flinch: Some(Flinch {
                elapsed: 0.1,
                until: Some(0.4),
                game_elapsed: 0.05,
            }),
            own_switch_failed: true,
            recovered: true,
            clip: Some(ClipFacts {
                duration: 2.0,
                looping: true,
                zero_phase: false,
            }),
        };
        let json = serde_json::to_value(&clock).expect("clip clock serializes");
        let object = json.as_object().expect("clip clock is an object");
        assert!(!object.contains_key("clip"));

        let restored: ClipClock = serde_json::from_value(json).expect("clip clock loads");
        assert_eq!(restored, clock, "the serialized half round-trips");
        assert_eq!(restored.mesh_switches, Some(7), "the switch count survives");
        assert!(
            restored.own_switch_failed,
            "the failed-switch record survives a restore"
        );
        assert_eq!(restored.clip, None, "clip facts rebind lazily");

        let old: ClipClock =
            serde_json::from_value(serde_json::json!({ "state": "walk", "time": 0.5 }))
                .expect("a clock saved before the count was kept loads");
        assert_eq!(old.mesh_switches, None, "and binds to the mesh's count");
        assert!(!old.redraw && !old.late_restart);
        assert!(
            !old.release_resolved
                && old.passes_done == 0
                && old.moments_done == 0
                && old.flinch.is_none(),
            "a clock saved before the release exit holds no gate and no flinch"
        );
        assert!(!old.own_switch_failed && !old.recovered && !old.release_cut_short);
    }

    #[test]
    fn clip_clock_tracks_a_drawn_state_by_base_and_suffix() {
        let clock = ClipClock {
            state: Some(Arc::from("walk_left")),
            ..ClipClock::default()
        };
        assert!(clock.tracks("walk", "_left"));
        assert!(clock.tracks("walk_left", ""));
        assert!(!clock.tracks("walk", ""));
        assert!(!clock.tracks("walk", "_right"));
        assert!(!ClipClock::default().tracks("walk", ""));
    }
}
