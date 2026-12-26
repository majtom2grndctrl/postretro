// What one enemy keeps of its target: where it last saw it, and whether it can
// walk there.
// See: context/lib/entity_model.md §7c

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::{BRAIN_NO_TARGET_DISTANCE, GroundRef};

use crate::nav::{self, NavGate, NavGraph, NavScratch, NavStart, find_path_from_in};
use crate::targeting::TargetPawn;

/// Sight memory is a host-only fact about the selected target's last
/// visible position. The shared debounced verdict is authoritative: a
/// visible target refreshes this cache, overwriting the prior-tick damage
/// seed. An unseen target preserves that seed for authored investigation.
///
/// Returns the distance to that position.
pub(super) fn remember(
    brain: &mut BrainComponent,
    position: Vec3,
    selected_target: Option<(EntityId, f32, Vec3)>,
    target_visible: bool,
    dt_ms: f32,
) -> f32 {
    if target_visible {
        if let Some((_, _, target_position)) = selected_target {
            brain.last_known_target_pos = Some(target_position);
            brain.time_since_target_visible = 0.0;
        }
    } else {
        brain.time_since_target_visible =
            (brain.time_since_target_visible + dt_ms).clamp(0.0, BRAIN_NO_TARGET_DISTANCE);
    }
    brain
        .last_known_target_pos
        .map(|last_known| crate::nav::distance_xz(position, last_known))
        .unwrap_or(BRAIN_NO_TARGET_DISTANCE)
}

/// The enemy asking for a route, and the ground it would walk.
pub(super) struct RouteQuery<'a> {
    pub(super) id: EntityId,
    pub(super) position: Vec3,
    pub(super) target: Option<TargetPawn>,
    pub(super) nav_graph: Option<&'a NavGraph>,
    pub(super) gate: NavGate<'a>,
    pub(super) evaluate_acquisition: bool,
}

/// Reachability is the nav floor's pathfinder verdict, cached between
/// decides. It deliberately mirrors the gated route query chase
/// consumes, from the agent's own ground, rather than claiming a
/// stronger ground-truth answer. An absent nav graph has no route
/// query, so it is immediately unreachable even if a restored brain
/// retained a cached result from an earlier map or decide.
pub(super) fn reachable(
    registry: &EntityRegistry,
    brain: &mut BrainComponent,
    nav_scratch: &mut NavScratch,
    query: RouteQuery<'_>,
) -> bool {
    let RouteQuery {
        id,
        position,
        target,
        nav_graph,
        gate,
        evaluate_acquisition,
    } = query;
    match (target, nav_graph) {
        (Some(_), None) => {
            brain.target_reachable = false;
            false
        }
        (Some(target), Some(graph)) if evaluate_acquisition => {
            let agent = registry.get_component::<AgentComponent>(id).ok();
            let ground = agent.map_or(GroundRef::World, |agent| agent.ground);
            let height = agent.map_or(graph.agent_params().height, |agent| agent.height);
            // A rider's route is the ride, so the fact holds its boarding
            // value until it steps off. A body carried between docks
            // before steering starts its ride has no route start until
            // the mover docks, so its last verdict holds too.
            let holds = agent.is_some_and(|agent| agent.ride.is_some())
                || graph.between_docks(gate, ground);
            if !holds {
                let from = NavStart {
                    position,
                    ground,
                    height,
                    slopes: agent.map_or(nav::default_slopes(), |agent| &agent.slopes),
                    on_unclimbable: agent.is_some_and(|agent| agent.on_unclimbable),
                };
                brain.target_reachable =
                    find_path_from_in(nav_scratch, graph, gate, from, target.position).is_some();
            }
            brain.target_reachable
        }
        (Some(_), Some(_)) => brain.target_reachable,
        (None, _) => {
            brain.target_reachable = false;
            false
        }
    }
}
