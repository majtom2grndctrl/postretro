// Apply's steering writes: the destination the enemy's motion asks for, and
// the warnings for one its agent cannot reach.
// See: context/lib/entity_model.md §7c

use std::collections::HashSet;

use postretro_entities::components::agent::ArrivalLeash;

use crate::agent_steering;
use crate::engine_floor::SteeringIntent;
use crate::nav::distance_xz;

/// Prefix of the warn-once key for a leap whose clip cannot time its moment,
/// keyed by entity class and animation state.
const LEAP_UNTIMED_WARNING: &str = "leap-untimed:";

/// Prefix of the warn-once key for a leap spot with no ground its enemy can climb
/// to near it, keyed by entity class.
const LEAP_SPOT_WARNING: &str = "leap-spot:";

/// The name warnings give an enemy's class: its descriptor's, else its model.
fn entity_class(
    registry: &postretro_entities::EntityRegistry,
    id: postretro_entities::EntityId,
) -> String {
    registry
        .get_component::<postretro_entities::provenance::DescriptorProvenance>(id)
        .map(|provenance| provenance.canonical_name.clone())
        .ok()
        .or_else(|| {
            registry
                .get_component::<postretro_entities::components::mesh::MeshComponent>(id)
                .ok()
                .map(|mesh| mesh.model.clone())
        })
        .unwrap_or_else(|| "<unnamed>".to_string())
}

/// Diagnostic read of the steering surface: an agent that cannot route to the
/// destination it was given AND holds no previous path to keep following is
/// `blocked`. Surface it once per enemy so a genuinely unroutable target (a
/// disconnected region, a spawn or leap spot far off the navmesh — near-wall
/// positions are snap-resolved by pathfinding and never latch this) is
/// visible without per-tick spam. The steering tick holds a pathless blocked
/// agent in place and keeps retrying under its replan cooldown; this only
/// reports. `going` names what the enemy was doing: "chasing", "leaping to".
///
/// `path_state` was snapshotted BEFORE this tick's destination write, so the
/// verdict is the steering tick's answer about the destination the enemy was
/// bound for LAST tick, not the one just written. Reading it after the write
/// would not help — a destination write deliberately leaves the plan intact
/// and `agent_steering::tick` owns the replan — so the message says which
/// tick it is describing instead.
fn warn_blocked(
    path_state: Option<&agent_steering::AgentPathState>,
    blocked_warned: &mut HashSet<postretro_entities::EntityId>,
    id: postretro_entities::EntityId,
    going: &str,
) {
    if path_state.is_some_and(|state| state.blocked) && blocked_warned.insert(id) {
        log::warn!(
            "[AI] enemy {id} entered this tick blocked: as of the last steering tick its \
             agent had no path to the destination it was {going}, so it is holding \
             position. Warned once per enemy."
        );
    }
}

/// Write this tick's steering. Chase sets the destination to a selected combat
/// slot when one is available, otherwise to the raw target position. A slot
/// destination is leashed to the target: the agent arrives only once
/// it stands no farther from the target than the slot does (never less
/// than the standoff), so the slot's arrival band cannot park it
/// outside the ring the standoff placed the slot on.
///
/// A leap writes its spot paced to its clip moment. Other fixed
/// position goals write their resolved destination directly.
///
/// Clear stands down; hold releases the agent on the tick it takes
/// over and leaves it untouched thereafter.
/// `set_destination`/`clear_destination` no-op when the enemy carries no
/// agent component.
pub(super) fn write_steering(
    registry: &mut postretro_entities::EntityRegistry,
    outcome: &crate::EnemyOutcome,
    path_state: Option<&agent_steering::AgentPathState>,
    warned: &mut HashSet<String>,
    blocked_warned: &mut HashSet<postretro_entities::EntityId>,
) {
    if outcome.leap_spot_off_mesh {
        let class = entity_class(registry, outcome.id);
        if warned.insert(format!("{LEAP_SPOT_WARNING}{class}")) {
            log::warn!(
                "[AI] `{class}` leap: no ground it can climb to near its landing spot \
                 or on the line back to it, so it has no route there and stands through the \
                 release. Warned once per entity class."
            );
        }
    }
    match outcome.steering {
        SteeringIntent::Chase => {
            if let Some(target) = outcome.target {
                let destination = outcome.combat_slot.unwrap_or(target.position);
                let leash = outcome.combat_slot.map(|slot| ArrivalLeash {
                    anchor: target.position,
                    radius: outcome
                        .standoff_distance
                        .max(distance_xz(slot, target.position)),
                });
                agent_steering::set_destination_leashed(registry, outcome.id, destination, leash);
                warn_blocked(path_state, blocked_warned, outcome.id, "chasing");
            }
        }
        SteeringIntent::MoveTo(goal) => match outcome.leap {
            Some(leap) => {
                agent_steering::set_destination_paced(registry, outcome.id, goal, leap.arrive_in_s);
                if leap.arrive_in_s.is_none() {
                    let class = entity_class(registry, outcome.id);
                    let state = outcome.brain.clip_clock.state.as_deref().unwrap_or("");
                    if warned.insert(format!("{LEAP_UNTIMED_WARNING}{class}:{state}")) {
                        log::warn!(
                            "[AI] `{class}` leap on animation state `{state}`: its clip \
                             cannot time the attack's moment, so the leap cannot pace its \
                             arrival and flies at its top speed. Warned once per entity \
                             class and state."
                        );
                    }
                }
                warn_blocked(path_state, blocked_warned, outcome.id, "leaping to");
            }
            None => agent_steering::set_destination(registry, outcome.id, goal),
        },
        SteeringIntent::Clear => {
            agent_steering::clear_destination(registry, outcome.id);
        }
        SteeringIntent::Hold => {
            // `freeze` touches nothing PER TICK, but it cannot touch nothing
            // on the way IN. Entering a freeze state with no action verb
            // makes the brain unengaged, so `resolve_combat_slots` has just
            // surrendered its combat slot — and `set_destination` semantics
            // preserve the existing path, so leaving steering alone would
            // walk the agent into ground another enemy may claim on the very
            // next batch. Releasing the claim and continuing to walk into it
            // are mutually exclusive; the claim is what the slot solver
            // owns, so the walk is what has to stop. Clearing once on ENTRY
            // (not every tick) keeps the verb's contract intact afterwards:
            // a death animation, ragdoll, or scripted mover can drive the
            // frozen entity without this arm fighting it.
            if outcome.state_changed {
                agent_steering::clear_destination(registry, outcome.id);
            }
        }
    }
}
