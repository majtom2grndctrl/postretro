// Batch combat-slot allocation and incumbent hold tracking for engaged enemies.
// See: context/lib/entity_model.md §7c (enemy brain component)

use std::collections::HashMap;

use glam::Vec3;
use postretro_entities::EntityRegistry;
use postretro_entities::components::agent::AgentComponent;
use postretro_foundation::GroundRef;

use super::{EnemyOutcome, engaged_motion};
use crate::ai_host::{AiStageFrame, ai_stage};
use crate::collision::CollisionWorld;
use crate::combat_positioning::{
    CombatAgentSnapshot, CombatCandidate, CombatQuery, PATH_LENGTH_SCORE_WEIGHT,
    select_combat_positions_batch_in,
};
use crate::nav::{NavGraph, NavScratch, default_slopes};
use crate::sim::cpu_stages::SimStage;

/// How many ticks a resolved combat slot is held for its incumbent before the
/// batch solver is free to reassign it to a challenger. Slot choice runs on
/// decides, so each decide spends the ticks since the previous one.
pub(super) const COMBAT_SLOT_HOLD_TICKS: u32 = 8;

pub(super) fn resolve_combat_slots(
    registry: &EntityRegistry,
    outcomes: &mut [EnemyOutcome],
    nav_graph: Option<&NavGraph>,
    mover_nav: crate::nav::MoverNav<'_>,
    collision_world: Option<&CollisionWorld>,
    cpu: Option<&AiStageFrame>,
    nav_scratch: &mut NavScratch,
) {
    for outcome in outcomes.iter_mut() {
        outcome.combat_slot = None;
        if !claims_slots(outcome) {
            clear_combat_slot(outcome);
        } else if !outcome.decide {
            // Slot choice runs on decide ticks; between them an engaged enemy
            // keeps the slot it holds, and a slot verb walks on to it.
            outcome.combat_slot = outcome.brain.combat_slot;
            engaged_motion::walk_on(outcome);
        }
    }

    let (Some(nav_graph), Some(collision_world)) = (nav_graph, collision_world) else {
        for outcome in outcomes.iter_mut() {
            clear_combat_slot(outcome);
            if outcome.engaged_ring.is_some() {
                engaged_motion::settle(outcome, None);
            }
        }
        return;
    };

    if !outcomes
        .iter()
        .any(|outcome| claims_slots(outcome) && outcome.decide)
    {
        return;
    }

    // Opened past the early returns: a tick with no engaged enemy builds no
    // batch and reports no positioning stage.
    let positioning_stage = ai_stage(cpu, SimStage::AiPositioning);
    let other_agents: Vec<CombatAgentSnapshot> = outcomes
        .iter()
        .map(|outcome| CombatAgentSnapshot {
            claimant_id: outcome.id.to_raw(),
            position: outcome.position,
        })
        .collect();

    let mut queries = Vec::new();
    for outcome in outcomes.iter() {
        if !claims_slots(outcome) || !outcome.decide {
            continue;
        }
        let Some(target) = outcome.target else {
            continue;
        };
        let Some(target_aim) = outcome.target_aim else {
            continue;
        };
        // The engaged slot verbs leave the shared ring for their own rotated
        // one and pick afresh each decide, so they present no incumbent.
        let retained_slot = outcome
            .engaged_ring
            .is_none()
            .then(|| retained_combat_slot(outcome))
            .flatten();
        // Steering routes from the agent's ground; scoring a slot from the
        // floor under a lift would price a route the agent cannot walk.
        let agent = registry.get_component::<AgentComponent>(outcome.id).ok();
        queries.push(CombatQuery {
            claimant_id: outcome.id.to_raw(),
            agent_pos: outcome.position,
            agent_ground: agent.map_or(GroundRef::World, |agent| agent.ground),
            agent_height: agent.map_or(nav_graph.agent_params().height, |agent| agent.height),
            agent_slopes: agent.map_or(default_slopes(), |agent| &agent.slopes),
            agent_on_unclimbable: agent.is_some_and(|agent| agent.on_unclimbable),
            // The single query radius feeds both generated ring positions and
            // band scoring; it is the action-relative resolved standoff.
            engagement_radius: outcome.standoff_distance,
            target_pos: target.position,
            enemy_eye_offset: outcome.enemy_eye_offset,
            target_aim,
            combat_slot: retained_slot,
            scan_challengers: retained_slot.is_none(),
            other_agents: &other_agents,
            nav_graph,
            mover_nav,
            collision_world,
            path_length_score_weight: PATH_LENGTH_SCORE_WEIGHT,
            ring: outcome.engaged_ring,
        });
    }

    let assignments: HashMap<u32, Option<CombatCandidate>> =
        select_combat_positions_batch_in(&queries, nav_scratch)
            .into_iter()
            .map(|assignment| (assignment.claimant_id, assignment.candidate))
            .collect();
    drop(positioning_stage);
    let _apply_stage = ai_stage(cpu, SimStage::AiApply);

    for outcome in outcomes.iter_mut() {
        if !claims_slots(outcome) {
            clear_combat_slot(outcome);
            continue;
        }
        if !outcome.decide {
            continue;
        }

        let claim = assignments.get(&outcome.id.to_raw()).copied().flatten();
        if outcome.engaged_ring.is_some() {
            engaged_motion::settle(outcome, claim);
        }
        match claim {
            Some(candidate) => {
                outcome.combat_slot = Some(candidate.position);
                outcome.brain.combat_slot = Some(candidate.position);
                // The hold counts ticks, not decides: an incumbent spends
                // every tick since its previous decide.
                outcome.brain.combat_slot_hold_ticks = if candidate.is_incumbent {
                    outcome
                        .brain
                        .combat_slot_hold_ticks
                        .saturating_sub(outcome.brain.attack_turns.decide_span.max(1))
                } else {
                    COMBAT_SLOT_HOLD_TICKS
                };
            }
            None => clear_combat_slot(outcome),
        }
    }
}

/// An engaged enemy inside its tactical line takes part in slot choice; one
/// past it routes toward its target instead.
fn claims_slots(outcome: &EnemyOutcome) -> bool {
    outcome.engaged && !outcome.brain.beyond_tactical_range
}

fn clear_combat_slot(outcome: &mut EnemyOutcome) {
    outcome.combat_slot = None;
    outcome.brain.combat_slot = None;
    outcome.brain.combat_slot_hold_ticks = 0;
}

/// The slot this enemy may re-present as an incumbent: the one it held while
/// already engaged with this same target, and only while its hold window is
/// open. A state transition also has to preserve the effective standoff;
/// otherwise an old long-reach slot can strand a newly committed short-reach
/// attack outside its reach for the rest of the hold window. A replacement
/// graph always invalidates the incumbent because its state semantics may have
/// changed even when its resolved index or standoff bits did not. Both slot
/// fields are still the prior tick's here.
fn retained_combat_slot(outcome: &EnemyOutcome) -> Option<Vec3> {
    let target = outcome.target?;
    (outcome.engaged
        && outcome.prior_acquired_target == Some(target.entity)
        && !outcome.graph_reseated
        && retained_standoff_matches_committed_state(outcome)
        && outcome.brain.combat_slot_hold_ticks > 0)
        .then_some(outcome.brain.combat_slot)
        .flatten()
}

fn retained_standoff_matches_committed_state(outcome: &EnemyOutcome) -> bool {
    outcome.prior_standoff_distance.to_bits() == outcome.standoff_distance.to_bits()
}
