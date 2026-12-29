// Target selection for one enemy: keep, switch or notice a pawn this tick.
// Mid-attack it only keeps (`kept_target`).
// See: context/lib/entity_model.md §7c

use glam::Vec3;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::{EntityId, EntityRegistry, LiveFactionSentiment};
use postretro_sim::body_line::npc_eye;

use crate::brain_programs::BrainPrograms;
use crate::collision::moving::CombinedCollisionWorld;
use crate::graph_eval::retains_target;
use crate::kept_target;
use crate::nav::NavGraph;
use crate::pawn_index::PawnIndex;
use crate::perception;
use crate::targeting::{
    TargetPawn, TargetSelection, notice_target, select_target_with_attacker_ledger,
    target_candidate, target_distance, target_offers,
};

/// Who is choosing, and what it may see this tick.
#[derive(Clone, Copy)]
pub(super) struct Query<'a> {
    pub(super) id: EntityId,
    pub(super) position: Vec3,
    pub(super) enemy_faction: f32,
    pub(super) factions: &'a LiveFactionSentiment<'a>,
    pub(super) pawns: &'a PawnIndex,
    pub(super) nav_graph: Option<&'a NavGraph>,
    pub(super) collision_world: Option<&'a CombinedCollisionWorld<'a>>,
    pub(super) decide: bool,
    pub(super) notice_on_sight: bool,
    /// One tick, never the run's span.
    pub(super) one_tick_dt_ms: f32,
}

/// The target selected this tick, and whether acquisition was evaluated. A
/// brain a closed aggro gate stood down selects nothing, and one finishing its
/// swing first takes nobody new.
pub(super) fn select(
    registry: &EntityRegistry,
    brain: &mut BrainComponent,
    programs: &mut BrainPrograms,
    query: Query<'_>,
) -> (Option<TargetSelection>, bool) {
    let Query {
        id,
        position,
        enemy_faction,
        factions,
        pawns,
        nav_graph,
        collision_world,
        decide,
        notice_on_sight,
        one_tick_dt_ms,
    } = query;
    if !brain.acts() {
        return (None, false);
    }
    if let Some(kept) = kept_target::kept(registry, brain, position) {
        // Neither ranked nor noticed: no other body takes its place. On a path
        // that lets its target go, the ticks between decides have none.
        let kept = kept.filter(|_| decide || retains_target(brain));
        return (kept.map(|target| retained_selection(brain, target)), decide);
    }
    // A target is retained across ticks only while the brain is engaged
    // — chasing one, or acting on one — or staggered. A resting brain
    // notices through its awareness meters on each check instead of
    // honoring a stale acquired id.
    let retained_target = retains_target(brain)
        .then_some(brain.acquired_target)
        .flatten();
    let retained = retained_target.and_then(|entity| target_candidate(registry, entity, position));
    if brain.stand_down_due {
        let kept = retained.map(|retained| retained_selection(brain, retained.target));
        return (kept, decide);
    }
    let (target, evaluate_acquisition) = if let Some(retained) = retained {
        // A retained target is re-checked for a switch only on a
        // decide; between decides it is kept.
        let evaluate_acquisition = decide;
        let target = if evaluate_acquisition {
            let (candidate_filter, candidate_scope) = programs.candidate_filter_context(id);
            let offers = target_offers(position, Some(retained.target.entity));
            let enemy_eye = npc_eye(registry, id, position, perception::agent_height(nav_graph));
            let mut candidate_perception = |candidate| {
                perception::raw_target_perception(registry, enemy_eye, candidate, collision_world)
            };
            let selection = select_target_with_attacker_ledger(
                Some(retained),
                &offers,
                pawns,
                registry,
                factions,
                Some(id),
                enemy_faction,
                candidate_filter,
                candidate_scope,
                &brain.recent_attackers,
                brain.retaliation_acquired_target,
                brain.graph.retaliation(),
                // The retaliation window is compared with one tick,
                // never the run's span.
                one_tick_dt_ms,
                &mut candidate_perception,
            );
            // Switching to a different target is a new acquisition;
            // re-selecting the retained one is not.
            if let Some(selection) = selection
                && selection.target.entity != retained.target.entity
            {
                brain.awareness.acquire(
                    selection.target.entity,
                    target_distance(selection.target, position),
                    selection.target.life,
                );
            }
            selection
        } else {
            Some(retained_selection(brain, retained.target))
        };
        (target, evaluate_acquisition)
    } else if !decide {
        // Between decides an enemy without a retained target acquires
        // nothing and scans nothing.
        (None, false)
    } else {
        // Without a retained target the decide's check notices
        // through the awareness meters: a candidate is selected only
        // once its meter is full.
        let rates = programs
            .get(id)
            .map_or_else(|| brain.graph.awareness(), |entry| entry.awareness());
        let (candidate_filter, candidate_scope) = programs.candidate_filter_context(id);
        let enemy_eye = npc_eye(registry, id, position, perception::agent_height(nav_graph));
        let mut candidate_perception = |candidate| {
            perception::raw_target_perception(registry, enemy_eye, candidate, collision_world)
        };
        let retaliation = brain.graph.retaliation();
        let target = if notice_on_sight {
            select_target_with_attacker_ledger(
                None,
                &target_offers(position, None),
                pawns,
                registry,
                factions,
                Some(id),
                enemy_faction,
                candidate_filter,
                candidate_scope,
                &brain.recent_attackers,
                brain.retaliation_acquired_target,
                retaliation,
                one_tick_dt_ms,
                &mut candidate_perception,
            )
        } else {
            notice_target(
                position,
                pawns,
                registry,
                factions,
                Some(id),
                enemy_faction,
                candidate_filter,
                candidate_scope,
                &brain.recent_attackers,
                retaliation,
                one_tick_dt_ms,
                &mut brain.awareness,
                rates,
                &mut candidate_perception,
            )
        };
        (target, true)
    };
    (target, evaluate_acquisition)
}

/// `target` kept from the last run, with the retaliation that acquired it.
fn retained_selection(brain: &BrainComponent, target: TargetPawn) -> TargetSelection {
    TargetSelection {
        target,
        fresh_perception: None,
        retaliation_acquired_target: brain
            .retaliation_acquired_target
            .filter(|retaliation| *retaliation == target.entity),
    }
}
