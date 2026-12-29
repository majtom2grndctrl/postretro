// One behavior step: guard-fact refresh, transition/selector decision or
// recall, then motion resolution. Target selection and clip settlement stay
// in compute, which ranks targets between the two halves where one attack runs
// into the next.
// See: context/lib/entity_model.md §7c · context/lib/scripting.md §11

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::{ActionVerb, MotionVerb};

use crate::attack_turns::{self, AttackTurnRuntime};
use crate::brain_programs::BrainPrograms;
use crate::brain_scope::{BrainFacts, SelectorChoices};
use crate::clip_clock::{self, ClipSource};
use crate::engine_floor::SteeringIntent;
use crate::graph_eval::{
    ResolvedMotion, action_for_path, offered_action, resolved_motion, select_transitions,
};
use crate::leap;
use crate::nav::{self, NavGraph};
use crate::perception;
use crate::steering::position_goal_steering;
use crate::targeting::TargetPawn;

use super::sight::Sighting;

/// Facts already computed for this enemy by the schedule, its clocks and the
/// level.
pub(super) struct Inputs<'a> {
    pub(super) id: EntityId,
    pub(super) slot: usize,
    pub(super) decide: bool,
    pub(super) position: Vec3,
    pub(super) evaluate_acquisition: bool,
    pub(super) distance_from_anchor: f32,
    pub(super) animation_done: bool,
    pub(super) nav_graph: Option<&'a NavGraph>,
}

/// What the rows did, before the path they left resolves its motion.
pub(super) struct Rows {
    pub(super) transitioned: bool,
    pub(super) queued_attack: Option<u16>,
    pub(super) prior_standoff_distance: f32,
    /// The facts selectors read, on a decide that ran the rows.
    facts: Option<BrainFacts>,
}

pub(super) struct Motion {
    pub(super) resolved: Option<ResolvedMotion>,
    pub(super) steering: SteeringIntent,
    pub(super) leap_spot_off_mesh: bool,
}

/// Decide the path: refresh the facts and take this tick's rows, or recall the
/// last decide's choices.
#[allow(clippy::too_many_arguments)] // one step's facts, each from its own owner.
pub(super) fn take_rows(
    registry: &EntityRegistry,
    brain: &mut BrainComponent,
    programs: &mut BrainPrograms,
    turns: &AttackTurnRuntime,
    clip_source: &ClipSource<'_>,
    prior_choices: Option<SelectorChoices>,
    inputs: &Inputs<'_>,
    sighting: &Sighting,
) -> Rows {
    let &Inputs {
        id,
        decide,
        evaluate_acquisition,
        distance_from_anchor,
        animation_done,
        nav_graph,
        ..
    } = inputs;
    if !brain.acts() {
        // THE AGGRO GATE, and the only thing that suppresses evaluation. Its
        // v1 disengage policy is hold: a brain that has stood down for it
        // consults neither target selection nor its guards, where one still
        // finishing a swing (`acts`) takes its rows. Standing down clears
        // steering outright rather than deferring to the resting state's motion
        // verb. Clearing the destination sends the agent through steering's
        // destination-less idle-settle path, which has no separation push.
        let transitioned = !brain.is_seated_at_initial() && brain.reseat_to_initial();
        brain.clip_clock.stood_down = true;
        clip_clock::settle_entry(brain, clip_source);
        return Rows {
            transitioned,
            queued_attack: None,
            prior_standoff_distance: brain.graph.standoff_distance_for_action(None),
            facts: None,
        };
    }
    if !decide {
        let recalled = programs
            .scope_mut()
            .begin_recall(prior_choices, brain.active_path());
        debug_assert!(recalled, "a decide follows any path move");
        return Rows {
            transitioned: false,
            queued_attack: prior_choices.as_ref().and_then(SelectorChoices::queued),
            prior_standoff_distance: standoff_distance(programs, brain, id),
            facts: None,
        };
    }
    // On a decide tick, facts refresh and the guard set runs: with no
    // target the facts still refresh (`hasTarget` false,
    // `targetDistance` at its sentinel), because an armed brain
    // evaluates its whole guard set whether or not it has a pawn. The
    // ticks between act on the path and selector rows it chose.
    programs.scope_mut().begin_decide(brain.active_path());
    // A queued row opens on a turn granted since the previous
    // decide.
    brain.attack_turns.decide_span = prior_choices
        .as_ref()
        .and_then(|choices| u32::try_from(turns.tick - choices.tick()).ok())
        .unwrap_or(1)
        .max(1);
    brain.attack_turns.last_decide_tick = turns.tick;
    refresh_turn_facts(programs, brain, turns, inputs, sighting);
    // Selector guards may choose the current action, but their input
    // snapshot has not yet been refreshed for this enemy. Seed a
    // type-correct zero cooldown first, resolve that action without
    // cloning it, then refresh the one action-relative cooldown fact
    // the transition planner is allowed to observe.
    let facts = seen(
        BrainFacts {
            target: None,
            attack_cooldown_ms: 0.0,
            time_since_damage_ms: brain.time_since_damage_ms,
            time_since_target_visible: 0.0,
            distance_to_last_known: 0.0,
            damage_bearing: brain.damage_bearing,
            damage_source_known: brain.damage_source_known,
            acquisition_due: evaluate_acquisition,
            distance_from_anchor,
            target_hostile: false,
            target_reachable: false,
            target_visible: false,
            attacks_fired_in_activity: brain.activity_attack_count(0).unwrap_or(0),
            attacks_held_in_activity: brain.activity_held_count(0).unwrap_or(0),
            has_attack_turn: brain.attack_turns.holds_any(),
            animation_done,
            awareness: 0.0,
        },
        brain,
        sighting,
    );
    programs.scope_mut().refresh(registry, id, facts);
    let attack_cooldown_ms = programs
        .with_entry_scope(id, |bound, scope| {
            offered_action(bound, scope, brain).and_then(|action| match action {
                ActionVerb::Attack { name, .. } => {
                    brain.attack_cooldown_remaining_ms.get(name).copied()
                }
                ActionVerb::Wield { .. } => None,
            })
        })
        .flatten()
        .unwrap_or(0.0);
    let mut facts = BrainFacts {
        attack_cooldown_ms,
        ..facts
    };
    programs.scope_mut().refresh(registry, id, facts);
    let prior_standoff_distance = standoff_distance(programs, brain, id);
    // The pass also names the attack a standing rest's first open
    // queued row waits on; arbitration turns it into this tick's
    // request. A hold's release row reads its turn against the target
    // selected now, as the turn facts do.
    let selected = sighting.target.map(|target| target.entity);
    let pass = programs
        .with_entry_scope(id, |bound, scope| {
            let reach = selected.filter(|_| !bound.strike_attacks().is_empty());
            scope.set_target_reach(reach.and_then(|target| {
                perception::strike_reach(registry, clip_source.clips, nav_graph, id, target)
            }));
            select_transitions(bound, scope, brain, selected)
        })
        .unwrap_or_default();
    // An entry draws over a flinch, so the entered activity moves and
    // acts from this tick.
    clip_clock::settle_entry(brain, clip_source);
    // The entered path's selectors read the clip `settle` is about to
    // restart, not its predecessor's; a path back onto the tracked
    // state reads the clock's own value, which a reseat's rows did not.
    // The rows above read one value and the selectors below another,
    // one per evaluation pass.
    if pass.transitioned {
        let entered = clip_clock::entered_animation_done(brain, clip_source)
            .unwrap_or_else(|| clip_clock::animation_done(&brain.clip_clock, clip_source));
        if entered != facts.animation_done {
            facts.animation_done = entered;
            programs.scope_mut().refresh(registry, id, facts);
        }
    }
    // Selectors record against the path the rows left.
    programs.scope_mut().begin_decide(brain.active_path());
    Rows {
        transitioned: pass.transitioned,
        queued_attack: pass.queued,
        prior_standoff_distance,
        facts: Some(facts),
    }
}

/// The rows ran one attack into the next, and targets were ranked between
/// them: the entered path's selectors read the target taken.
pub(super) fn retarget(
    registry: &EntityRegistry,
    brain: &BrainComponent,
    programs: &mut BrainPrograms,
    turns: &AttackTurnRuntime,
    inputs: &Inputs<'_>,
    rows: &Rows,
    sighting: &Sighting,
) {
    let Some(facts) = rows.facts else {
        return;
    };
    refresh_turn_facts(programs, brain, turns, inputs, sighting);
    let facts = seen(facts, brain, sighting);
    programs.scope_mut().refresh(registry, inputs.id, facts);
}

/// `facts` with everything they say of the target read from `sighting`.
fn seen(facts: BrainFacts, brain: &BrainComponent, sighting: &Sighting) -> BrainFacts {
    BrainFacts {
        target: sighting.selected,
        time_since_target_visible: brain.time_since_target_visible,
        distance_to_last_known: sighting.distance_to_last_known,
        target_hostile: sighting.hostile,
        target_reachable: sighting.reachable,
        target_visible: sighting.visible(),
        // The value this decide's check produced.
        awareness: if sighting.target.is_some() {
            1.0
        } else {
            brain.awareness.highest()
        },
        ..facts
    }
}

/// Turn facts read the previous tick's turns and line, against the target
/// selected now.
fn refresh_turn_facts(
    programs: &mut BrainPrograms,
    brain: &BrainComponent,
    turns: &AttackTurnRuntime,
    inputs: &Inputs<'_>,
    sighting: &Sighting,
) {
    programs.with_entry_scope(inputs.id, |bound, scope| {
        let reader = attack_turns::TurnFactReader {
            line: &turns.previous,
            budgets: &turns.budgets,
            refresh: turns.previous_refresh(),
            entity: inputs.id,
            slot: inputs.slot as u32,
            pool: attack_turns::attack_pool_of(&turns.budgets, brain),
            target: sighting.target.map(|target| target.entity),
            turns: &brain.attack_turns,
            graph: &brain.graph,
            programs: bound,
        };
        scope.refresh_attack_turns(|attack, read| reader.read(attack, read));
    });
}

/// The standoff of the action the path resolves now.
fn standoff_distance(programs: &mut BrainPrograms, brain: &BrainComponent, id: EntityId) -> f32 {
    programs
        .with_entry_scope(id, |bound, scope| {
            action_for_path(bound, scope, brain).map(|action| bound.standoff_distance(Some(action)))
        })
        .flatten()
        .unwrap_or_else(|| brain.graph.standoff_distance_for_action(None))
}

/// Resolve the motion of the path the rows left, and steer by it.
pub(super) fn resolve_motion(
    registry: &EntityRegistry,
    brain: &mut BrainComponent,
    programs: &mut BrainPrograms,
    inputs: &Inputs<'_>,
    target: Option<TargetPawn>,
) -> Motion {
    let &Inputs {
        id,
        position,
        nav_graph,
        ..
    } = inputs;
    if !brain.acts() {
        return Motion {
            resolved: None,
            steering: SteeringIntent::Clear,
            leap_spot_off_mesh: false,
        };
    }
    let resolved = programs
        .with_entry_scope(id, |bound, scope| resolved_motion(bound, scope, brain))
        .flatten();
    let steering = resolved
        .map(|motion| position_goal_steering(motion.verb, brain, position))
        .unwrap_or(SteeringIntent::Clear);
    // A chase with nothing to chase degrades to a stand-down: with no
    // target there is nothing to move relative to, and leaving the intent
    // as Chase would keep the agent walking to the last destination it
    // was given.
    let steering = match (steering, target) {
        (SteeringIntent::Chase, None) => SteeringIntent::Clear,
        (steering, _) => steering,
    };
    // A leap travels to the spot it fixed on entry, never re-aiming.
    let slopes = registry
        .get_component::<AgentComponent>(id)
        .map_or(nav::default_slopes(), |agent| agent.slopes.as_ref());
    // Set on a leap's entry whose spot found no walkable ground.
    let (steering, leap_spot_off_mesh) = leap::steer(
        brain,
        programs.get(id),
        resolved,
        target,
        position,
        steering,
        nav_graph,
        slopes,
    );
    // A flinch plants the enemy until it ends, whatever its motion: a
    // flinching charge stops where it was hit.
    let (resolved, steering) = if brain.clip_clock.flinch.is_some() {
        (
            resolved.map(|motion| ResolvedMotion {
                verb: MotionVerb::Hold,
                ..motion
            }),
            SteeringIntent::Clear,
        )
    } else {
        (resolved, steering)
    };
    Motion {
        resolved,
        steering,
        leap_spot_off_mesh,
    }
}
