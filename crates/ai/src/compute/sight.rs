// What one enemy makes of its selected target: whether it sees it, where it last
// did, and whether it can walk there.
// See: context/lib/entity_model.md §7c

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::{EntityId, EntityRegistry, LiveFactionSentiment};
use postretro_foundation::{BRAIN_NO_TARGET_DISTANCE, GroundRef};

use super::entity_faction;
use crate::ai_host::{AiStageFrame, ai_stage};
use crate::collision::moving::CombinedCollisionWorld;
use crate::nav::{self, NavGate, NavGraph, NavScratch, NavStart, find_path_from_in};
use crate::perception::{self, EnemyTargetPerception, LosGrace};
use crate::sim::cpu_stages::SimStage;
use crate::targeting::{TargetPawn, TargetSelection, is_hostile, target_distance};

/// The enemy looking, and what it looks through this tick.
pub(super) struct Looker<'a> {
    pub(super) id: EntityId,
    pub(super) position: Vec3,
    pub(super) faction: f32,
    pub(super) factions: &'a LiveFactionSentiment<'a>,
    pub(super) nav_graph: Option<&'a NavGraph>,
    pub(super) gate: NavGate<'a>,
    pub(super) collision_world: Option<&'a CombinedCollisionWorld<'a>>,
    pub(super) span: u32,
    /// This run re-checks its route.
    pub(super) evaluate_acquisition: bool,
    pub(super) cpu: Option<&'a AiStageFrame>,
}

/// The selected target as every later step reads it, so no two can disagree
/// about which pawn they describe.
pub(super) struct Sighting {
    pub(super) selection: Option<TargetSelection>,
    pub(super) target: Option<TargetPawn>,
    pub(super) perception: Option<EnemyTargetPerception>,
    /// The target, its ground distance and its position.
    pub(super) selected: Option<(EntityId, f32, Vec3)>,
    pub(super) distance_to_last_known: f32,
    pub(super) hostile: bool,
    pub(super) reachable: bool,
}

impl Sighting {
    /// The one debounced sight verdict the graph fact and the fire gate share.
    pub(super) fn visible(&self) -> bool {
        self.perception.is_some_and(|perception| perception.visible)
    }
}

/// Look at `selection`. `dt_ms` is the time since the last look: 0 for a second
/// one on the same run.
pub(super) fn look(
    registry: &EntityRegistry,
    brain: &mut BrainComponent,
    los_grace: &mut LosGrace,
    nav_scratch: &mut NavScratch,
    looker: &Looker<'_>,
    selection: Option<TargetSelection>,
    dt_ms: f32,
) -> Sighting {
    let &Looker {
        id,
        position,
        faction,
        factions,
        nav_graph,
        gate,
        collision_world,
        span,
        evaluate_acquisition,
        cpu,
    } = looker;
    let target = selection.map(|selection| selection.target);
    let perception_stage = target
        .is_some()
        .then(|| ai_stage(cpu, SimStage::AiPerception))
        .flatten();
    let perception = selection.and_then(|selection| {
        perception::perceive_target(
            registry,
            los_grace,
            perception::TargetPerceptionQuery {
                enemy: id,
                enemy_position: position,
                target: selection.target,
                nav_graph,
                collision_world,
                fresh: selection.fresh_perception,
                span,
            },
        )
    });
    drop(perception_stage);
    let _graph_stage = ai_stage(cpu, SimStage::AiGraph);
    if target.is_none() {
        los_grace.remove(id);
    }
    let selected = target.map(|target| {
        (
            target.entity,
            target_distance(target, position),
            target.position,
        )
    });
    let visible = perception.is_some_and(|perception| perception.visible);
    let distance_to_last_known = remember(brain, position, selected, visible, dt_ms);
    let hostile = selected.is_some_and(|(target, _, _)| {
        is_hostile(factions, faction, entity_faction(registry, target))
    });
    let reachable = reachable(
        registry,
        brain,
        nav_scratch,
        RouteQuery {
            id,
            position,
            target,
            nav_graph,
            gate,
            evaluate_acquisition,
        },
    );
    Sighting {
        selection,
        target,
        perception,
        selected,
        distance_to_last_known,
        hostile,
        reachable,
    }
}

/// Sight memory is a host-only fact about the selected target's last
/// visible position. The shared debounced verdict is authoritative: a
/// visible target refreshes this cache, overwriting the prior-tick damage
/// seed. An unseen target preserves that seed for authored investigation.
///
/// Returns the distance to that position.
fn remember(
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
struct RouteQuery<'a> {
    id: EntityId,
    position: Vec3,
    target: Option<TargetPawn>,
    nav_graph: Option<&'a NavGraph>,
    gate: NavGate<'a>,
    evaluate_acquisition: bool,
}

/// Reachability is the nav floor's pathfinder verdict, cached between
/// decides. It deliberately mirrors the gated route query chase
/// consumes, from the agent's own ground, rather than claiming a
/// stronger ground-truth answer. An absent nav graph has no route
/// query, so it is immediately unreachable even if a restored brain
/// retained a cached result from an earlier map or decide.
fn reachable(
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
