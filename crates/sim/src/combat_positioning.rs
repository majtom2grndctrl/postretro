//! Pure combat-position candidate selection.
//!
//! This module is deliberately decoupled from AI steering state. Callers pass a
//! target position and the canonical enemy-eye/target-aim LOS endpoints
//! supplied by AI perception, plus the nav/collision
//! query surfaces required to prove each candidate is reachable by a route
//! that respects mover gates and links, statically occupiable, clear of any
//! docked mover, and in sight of the target along a line that passes shots.
//!
//! See: context/lib/entity_model.md §7c.

use std::cmp::Ordering;

use glam::Vec3;
use postretro_foundation::{GroundRef, SlopeParams};

use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::line_of_sight_combined;
use crate::collision::{CapsulePlacement, CollisionWorld, MovingBody, StopRule};
use crate::nav::{NavGraph, NavScratch, distance_xz};

mod placement_cache;
mod rotated_ring;
mod scoring;
#[cfg(test)]
mod uncached_reference;

#[cfg(test)]
pub(crate) use scoring::{PLACEMENT_WORK, PlacementWork};

/// Whether a batch of `queries` shares target-side placement work.
#[cfg(test)]
pub(crate) fn shares_placement_work(queries: &[CombatQuery<'_>]) -> bool {
    placement_cache::BatchPlacements::for_batch(queries).is_some()
}
#[cfg(test)]
pub(crate) use uncached_reference::select_combat_positions_batch_uncached;

pub use rotated_ring::{KeepAway, RING_SLOT_COUNT, SlotRing, arc_slot_mask, slot_spacing};
#[cfg(test)]
use scoring::tactically_direct_path_length_limit;
use scoring::{capsule_placement, dynamic_min_spacing, score_candidate, score_candidate_with};

const RING_DIRECTIONS: [Vec3; 8] = [
    Vec3::new(1.0, 0.0, 0.0),
    Vec3::new(0.70710677, 0.0, 0.70710677),
    Vec3::new(0.0, 0.0, 1.0),
    Vec3::new(-0.70710677, 0.0, 0.70710677),
    Vec3::new(-1.0, 0.0, 0.0),
    Vec3::new(-0.70710677, 0.0, -0.70710677),
    Vec3::new(0.0, 0.0, -1.0),
    Vec3::new(0.70710677, 0.0, -0.70710677),
];
const RADIAL_MULTIPLIERS: [f32; 3] = [1.0, 0.75, 1.25];
pub const PATH_LENGTH_SCORE_WEIGHT: f32 = 0.05;
pub(crate) const COMBAT_SLOT_SWITCH_MARGIN: f32 = 1.0;

#[derive(Debug, Clone, Copy)]
pub struct CombatQuery<'a> {
    pub claimant_id: u32,
    pub agent_pos: Vec3,
    /// What the agent stands on, so a route from a docked lift starts through
    /// its links rather than from the floor beneath it.
    pub agent_ground: GroundRef,
    /// The agent's full standing height, which places its feet on that lift.
    pub agent_height: f32,
    /// What the agent can climb: it claims no slot its own routes would refuse.
    pub agent_slopes: &'a SlopeParams,
    /// The agent stands on ground its slopes gain nothing up.
    pub agent_on_unclimbable: bool,
    pub engagement_radius: f32,
    pub target_pos: Vec3,
    /// Offset from the candidate slot's grounded center to the shared enemy
    /// eye point, derived once by `ai::perception`.
    pub enemy_eye_offset: Vec3,
    /// Shared selected-target aim point derived by `ai::perception`.
    pub target_aim: Vec3,
    pub combat_slot: Option<Vec3>,
    pub scan_challengers: bool,
    pub other_agents: &'a [CombatAgentSnapshot],
    pub nav_graph: &'a NavGraph,
    pub mover_nav: crate::nav::MoverNav<'a>,
    pub collision_world: &'a CollisionWorld,
    pub path_length_score_weight: f32,
    /// A per-query rotated ring and its constraints. When present it replaces
    /// the shared world-axis ring, its radial multipliers and the incumbent
    /// hysteresis: `combat_slot` and `scan_challengers` are not read. `None`
    /// is the chase query.
    pub ring: Option<SlotRing>,
}

impl CombatQuery<'_> {
    /// Whether a slot whose eye is at `eye` can attack the target: it sees it,
    /// and its line passes shots. The second cast runs only for a slot that
    /// sees, on a level where the two verdicts can differ.
    pub(crate) fn slot_can_fire(&self, eye: Vec3) -> bool {
        self.slot_sees_target(eye)
            && (!self.collision_world.shots_and_sight_differ() || self.slot_shot_line_is_clear(eye))
    }

    /// Slot sight from `eye` to the target, past the static surfaces that pass
    /// sight and against movers at this tick's pose. Placement stays static.
    pub(crate) fn slot_sees_target(&self, eye: Vec3) -> bool {
        line_of_sight_combined(eye, self.target_aim, &self.sight_world(), StopRule::Sight)
    }

    /// The same line for shots, past the static surfaces that pass them.
    pub(crate) fn slot_shot_line_is_clear(&self, eye: Vec3) -> bool {
        line_of_sight_combined(eye, self.target_aim, &self.sight_world(), StopRule::Shots)
    }

    fn sight_world(&self) -> CombinedCollisionWorld<'_> {
        CombinedCollisionWorld::new(
            self.collision_world,
            self.mover_nav.movers,
            self.mover_nav.poses,
            MovingBody::Nobody,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatAgentSnapshot {
    pub claimant_id: u32,
    pub position: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatCandidate {
    pub position: Vec3,
    pub score: f32,
    pub attack_band_error: f32,
    pub path_cost: f32,
    pub generation_index: usize,
    pub is_incumbent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatAssignment {
    pub claimant_id: u32,
    pub candidate: Option<CombatCandidate>,
}

#[derive(Clone, Copy)]
struct CombatProposal {
    pending_index: usize,
    claimant_id: u32,
    min_spacing: f32,
    candidate: CombatCandidate,
}

#[cfg(test)]
pub fn select_combat_position(query: &CombatQuery<'_>) -> Option<CombatCandidate> {
    combat_candidates(query).into_iter().next()
}

pub fn select_combat_positions_batch(queries: &[CombatQuery<'_>]) -> Vec<CombatAssignment> {
    select_combat_positions_batch_in(queries, &mut NavScratch::new())
}

/// [`select_combat_positions_batch`] routing every candidate through
/// `scratch`.
pub fn select_combat_positions_batch_in(
    queries: &[CombatQuery<'_>],
    scratch: &mut NavScratch,
) -> Vec<CombatAssignment> {
    // Target-side placement work is shared across the batch's enemies when
    // they read the same world; otherwise each query does its own.
    match placement_cache::BatchPlacements::for_batch(queries) {
        Some(mut shared) => select_batch_with(queries, |query| {
            combat_candidates_with(
                query,
                &mut |query, placement, position, generation, incumbent| {
                    score_candidate_with(
                        &mut shared,
                        scratch,
                        query,
                        placement,
                        position,
                        generation,
                        incumbent,
                    )
                },
            )
        }),
        None => select_batch_with(queries, |query| combat_candidates_in(scratch, query)),
    }
}

/// One candidate's score, or `None` when it cannot hold a slot:
/// `(query, placement, position, generation_index, is_incumbent)`.
pub(super) type ScoreFn<'s> = dyn FnMut(&CombatQuery<'_>, CapsulePlacement, Vec3, usize, bool) -> Option<CombatCandidate>
    + 's;

/// The batch's proposal loop over each query's ordered candidates.
pub(super) fn select_batch_with(
    queries: &[CombatQuery<'_>],
    mut candidates_for: impl FnMut(&CombatQuery<'_>) -> Vec<CombatCandidate>,
) -> Vec<CombatAssignment> {
    struct Pending {
        query_index: usize,
        claimant_id: u32,
        min_spacing: f32,
        candidates: Vec<CombatCandidate>,
        next_candidate: usize,
        accepted: Option<CombatCandidate>,
    }

    #[derive(Clone, Copy)]
    struct AcceptedSlot {
        position: Vec3,
        min_spacing: f32,
    }

    let mut pending: Vec<Pending> = queries
        .iter()
        .enumerate()
        .map(|(query_index, query)| Pending {
            query_index,
            claimant_id: query.claimant_id,
            min_spacing: capsule_placement(query.nav_graph, query.agent_slopes)
                .map(dynamic_min_spacing)
                .unwrap_or(0.0),
            candidates: candidates_for(query),
            next_candidate: 0,
            accepted: None,
        })
        .collect();
    pending.sort_by(|a, b| {
        a.claimant_id
            .cmp(&b.claimant_id)
            .then_with(|| a.query_index.cmp(&b.query_index))
    });

    let mut accepted_slots: Vec<AcceptedSlot> = Vec::new();
    loop {
        let mut proposals = Vec::new();
        for (pending_index, item) in pending.iter().enumerate() {
            if item.accepted.is_some() {
                continue;
            }
            if let Some(&candidate) = item.candidates.get(item.next_candidate) {
                proposals.push(CombatProposal {
                    pending_index,
                    claimant_id: item.claimant_id,
                    min_spacing: item.min_spacing,
                    candidate,
                });
            }
        }

        if proposals.is_empty() {
            break;
        }

        proposals.sort_by(compare_proposals);
        let mut made_progress = false;
        for proposal in proposals {
            let item = &mut pending[proposal.pending_index];
            if item.accepted.is_some()
                || item.candidates.get(item.next_candidate) != Some(&proposal.candidate)
            {
                continue;
            }

            if accepted_slots.iter().any(|accepted| {
                distance_xz(proposal.candidate.position, accepted.position)
                    < proposal.min_spacing.max(accepted.min_spacing)
            }) {
                item.next_candidate += 1;
                made_progress = true;
                continue;
            }

            item.accepted = Some(proposal.candidate);
            accepted_slots.push(AcceptedSlot {
                position: proposal.candidate.position,
                min_spacing: proposal.min_spacing,
            });
            made_progress = true;
        }

        if !made_progress {
            break;
        }
    }

    pending
        .into_iter()
        .map(|item| CombatAssignment {
            claimant_id: item.claimant_id,
            candidate: item.accepted,
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn combat_candidates(query: &CombatQuery<'_>) -> Vec<CombatCandidate> {
    combat_candidates_in(&mut NavScratch::new(), query)
}

fn combat_candidates_in(scratch: &mut NavScratch, query: &CombatQuery<'_>) -> Vec<CombatCandidate> {
    combat_candidates_with(
        query,
        &mut |query, placement, position, generation, incumbent| {
            score_candidate(scratch, query, placement, position, generation, incumbent)
        },
    )
}

/// A query's candidates, best first, each scored by `score`.
pub(super) fn combat_candidates_with(
    query: &CombatQuery<'_>,
    score: &mut ScoreFn<'_>,
) -> Vec<CombatCandidate> {
    if !query.agent_pos.is_finite()
        || !query.target_pos.is_finite()
        || !query.enemy_eye_offset.is_finite()
        || !query.target_aim.is_finite()
        || !query.engagement_radius.is_finite()
        || !query.path_length_score_weight.is_finite()
        || query.engagement_radius <= 0.0
        || query.path_length_score_weight < 0.0
    {
        return Vec::new();
    }

    let placement = match capsule_placement(query.nav_graph, query.agent_slopes) {
        Some(placement) => placement,
        None => return Vec::new(),
    };
    if let Some(ring) = query.ring.as_ref() {
        return rotated_ring::ring_candidates(query, ring, placement, score);
    }

    let mut challengers = Vec::new();
    if query.scan_challengers {
        for (generation_index, position) in
            generated_positions(query.target_pos, query.engagement_radius)
                .into_iter()
                .enumerate()
        {
            if let Some(candidate) = score(query, placement, position, generation_index, false) {
                challengers.push(candidate);
            }
        }
        challengers.sort_by(compare_candidates);
    }

    let incumbent = query
        .combat_slot
        .and_then(|slot| score(query, placement, slot, usize::MAX, true));
    apply_hysteresis(incumbent, challengers)
}

fn generated_positions(target_pos: Vec3, engagement_radius: f32) -> Vec<Vec3> {
    let mut positions = Vec::with_capacity(RING_DIRECTIONS.len() * RADIAL_MULTIPLIERS.len());
    for multiplier in RADIAL_MULTIPLIERS {
        for direction in RING_DIRECTIONS {
            let position = target_pos + direction * (engagement_radius * multiplier);
            if !positions
                .iter()
                .any(|existing| same_position_bits(*existing, position))
            {
                positions.push(position);
            }
        }
    }
    positions
}

fn same_position_bits(a: Vec3, b: Vec3) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.z.to_bits() == b.z.to_bits()
}

fn apply_hysteresis(
    incumbent: Option<CombatCandidate>,
    mut challengers: Vec<CombatCandidate>,
) -> Vec<CombatCandidate> {
    let Some(incumbent) = incumbent else {
        return challengers;
    };

    challengers.retain(|candidate| !same_position_bits(candidate.position, incumbent.position));
    let challenger_beats_margin = challengers
        .first()
        .is_some_and(|candidate| candidate.score + COMBAT_SLOT_SWITCH_MARGIN < incumbent.score);

    if !challenger_beats_margin {
        let mut candidates = Vec::with_capacity(challengers.len() + 1);
        candidates.push(incumbent);
        candidates.extend(challengers);
        return candidates;
    }

    challengers.push(incumbent);
    challengers.sort_by(compare_candidates);
    challengers
}

fn path_length(path: &[Vec3]) -> f32 {
    path.windows(2)
        .map(|segment| distance_xz(segment[0], segment[1]))
        .sum()
}

fn compare_candidates(a: &CombatCandidate, b: &CombatCandidate) -> Ordering {
    a.score
        .total_cmp(&b.score)
        .then_with(|| a.attack_band_error.total_cmp(&b.attack_band_error))
        .then_with(|| a.path_cost.total_cmp(&b.path_cost))
        .then_with(|| a.is_incumbent.cmp(&b.is_incumbent).reverse())
        .then_with(|| a.generation_index.cmp(&b.generation_index))
        .then_with(|| a.position.x.total_cmp(&b.position.x))
        .then_with(|| a.position.y.total_cmp(&b.position.y))
        .then_with(|| a.position.z.total_cmp(&b.position.z))
}

fn compare_proposals(a: &CombatProposal, b: &CombatProposal) -> Ordering {
    a.candidate
        .score
        .total_cmp(&b.candidate.score)
        .then_with(|| {
            a.candidate
                .attack_band_error
                .total_cmp(&b.candidate.attack_band_error)
        })
        .then_with(|| a.candidate.path_cost.total_cmp(&b.candidate.path_cost))
        .then_with(|| {
            a.candidate
                .is_incumbent
                .cmp(&b.candidate.is_incumbent)
                .reverse()
        })
        .then_with(|| {
            a.candidate
                .generation_index
                .cmp(&b.candidate.generation_index)
        })
        .then_with(|| a.candidate.position.x.total_cmp(&b.candidate.position.x))
        .then_with(|| a.candidate.position.y.total_cmp(&b.candidate.position.y))
        .then_with(|| a.candidate.position.z.total_cmp(&b.candidate.position.z))
        .then_with(|| a.claimant_id.cmp(&b.claimant_id))
        .then_with(|| a.pending_index.cmp(&b.pending_index))
}

#[cfg(test)]
mod blocking_volume_sight_tests;
#[cfg(test)]
mod blocking_volume_tests;
#[cfg(test)]
mod mover_sight_tests;
#[cfg(test)]
mod slope_slot_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::find_path;
    use glam::Vec3;
    use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavPortal, NavRegion};

    const EPS: f32 = 1.0e-4;
    const AGENT_RADIUS: f32 = 0.3;
    const AGENT_HEIGHT: f32 = 1.8;
    const STEP_HEIGHT: f32 = 0.4;
    pub(super) const REST_Y: f32 = AGENT_HEIGHT * 0.5 + crate::collision::SKIN_DISTANCE;
    const LOS_EYE_OFFSET: Vec3 = Vec3::new(0.0, 1.0, 0.0);

    fn nav_region(x0: u32, z0: u32, x1: u32, z1: u32) -> NavRegion {
        NavRegion {
            x0,
            z0,
            x1,
            z1,
            floor_y_min: 0.0,
            floor_y_max: 0.25,
            slope_deg: 0.0,
        }
    }

    fn nav_section(regions: Vec<NavRegion>, portals: Vec<NavPortal>) -> NavMeshSection {
        NavMeshSection {
            version: NAVMESH_VERSION,
            origin: [0.0, 0.0, 0.0],
            cell_size: 1.0,
            dim_x: 32,
            dim_z: 32,
            agent_radius: AGENT_RADIUS,
            agent_height: AGENT_HEIGHT,
            step_height: STEP_HEIGHT,
            max_slope_deg: 45.0,
            regions,
            portals,
            gates: Vec::new(),
            links: Vec::new(),
        }
    }

    pub(super) fn open_nav_graph() -> NavGraph {
        NavGraph::from_section(&nav_section(vec![nav_region(0, 0, 12, 12)], vec![]))
    }

    fn portal(region_a: u32, region_b: u32, left: [f32; 3], right: [f32; 3]) -> NavPortal {
        NavPortal {
            region_a,
            region_b,
            left,
            right,
        }
    }

    fn wall_detour_nav_graph() -> NavGraph {
        NavGraph::from_section(&nav_section(
            vec![
                nav_region(0, 0, 3, 8),
                nav_region(0, 8, 3, 12),
                nav_region(3, 8, 5, 12),
                nav_region(5, 8, 8, 12),
                nav_region(5, 0, 8, 8),
            ],
            vec![
                portal(0, 1, [0.0, 0.0, 8.0], [3.0, 0.0, 8.0]),
                portal(1, 2, [3.0, 0.0, 12.0], [3.0, 0.0, 8.0]),
                portal(2, 3, [5.0, 0.0, 12.0], [5.0, 0.0, 8.0]),
                portal(3, 4, [8.0, 0.0, 8.0], [5.0, 0.0, 8.0]),
            ],
        ))
    }

    pub(super) fn floor_world() -> CollisionWorld {
        let points = vec![
            Vec3::new(-20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::new(-20.0, 0.0, 20.0),
        ];
        let triangles = vec![[0u32, 1, 2], [0, 2, 3]];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    fn floor_with_wall_at_west_candidate() -> CollisionWorld {
        let mut points = vec![
            Vec3::new(-20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::new(-20.0, 0.0, 20.0),
            Vec3::new(3.0, 0.0, 4.0),
            Vec3::new(3.0, 2.4, 4.0),
            Vec3::new(3.0, 2.4, 6.0),
            Vec3::new(3.0, 0.0, 6.0),
        ];
        let triangles = vec![[0u32, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        CollisionWorld::from_triangles_for_test(std::mem::take(&mut points), triangles)
    }

    fn floor_with_los_wall() -> CollisionWorld {
        let points = vec![
            Vec3::new(-20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::new(-20.0, 0.0, 20.0),
            Vec3::new(4.0, 0.0, 4.0),
            Vec3::new(4.0, 3.0, 4.0),
            Vec3::new(4.0, 3.0, 6.0),
            Vec3::new(4.0, 0.0, 6.0),
        ];
        let triangles = vec![[0u32, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    fn floor_with_target_los_cage() -> CollisionWorld {
        let points = vec![
            Vec3::new(-20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::new(-20.0, 0.0, 20.0),
            Vec3::new(4.75, 0.0, 4.75),
            Vec3::new(4.75, 3.0, 4.75),
            Vec3::new(4.75, 3.0, 5.25),
            Vec3::new(4.75, 0.0, 5.25),
            Vec3::new(5.25, 0.0, 5.25),
            Vec3::new(5.25, 3.0, 5.25),
            Vec3::new(5.25, 3.0, 4.75),
            Vec3::new(5.25, 0.0, 4.75),
            Vec3::new(5.25, 0.0, 4.75),
            Vec3::new(5.25, 3.0, 4.75),
            Vec3::new(4.75, 3.0, 4.75),
            Vec3::new(4.75, 0.0, 4.75),
            Vec3::new(4.75, 0.0, 5.25),
            Vec3::new(4.75, 3.0, 5.25),
            Vec3::new(5.25, 3.0, 5.25),
            Vec3::new(5.25, 0.0, 5.25),
        ];
        let triangles = vec![
            [0u32, 1, 2],
            [0, 2, 3],
            [4, 5, 6],
            [4, 6, 7],
            [8, 9, 10],
            [8, 10, 11],
            [12, 13, 14],
            [12, 14, 15],
            [16, 17, 18],
            [16, 18, 19],
        ];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    fn query<'a>(
        nav_graph: &'a NavGraph,
        collision_world: &'a CollisionWorld,
        agent_pos: Vec3,
        target_pos: Vec3,
    ) -> CombatQuery<'a> {
        CombatQuery {
            claimant_id: 1,
            agent_pos,
            agent_ground: GroundRef::World,
            agent_height: nav_graph.agent_params().height,
            agent_slopes: crate::nav::default_slopes(),
            agent_on_unclimbable: false,
            engagement_radius: 2.0,
            target_pos,
            enemy_eye_offset: LOS_EYE_OFFSET,
            target_aim: target_pos + LOS_EYE_OFFSET,
            combat_slot: None,
            scan_challengers: true,
            other_agents: &[],
            nav_graph,
            mover_nav: crate::nav::MoverNav::none(),
            collision_world,
            path_length_score_weight: PATH_LENGTH_SCORE_WEIGHT,
            ring: None,
        }
    }

    pub(super) fn query_with<'a>(
        claimant_id: u32,
        nav_graph: &'a NavGraph,
        collision_world: &'a CollisionWorld,
        agent_pos: Vec3,
        target_pos: Vec3,
        combat_slot: Option<Vec3>,
        other_agents: &'a [CombatAgentSnapshot],
    ) -> CombatQuery<'a> {
        CombatQuery {
            claimant_id,
            agent_pos,
            agent_ground: GroundRef::World,
            agent_height: nav_graph.agent_params().height,
            agent_slopes: crate::nav::default_slopes(),
            agent_on_unclimbable: false,
            engagement_radius: 2.0,
            target_pos,
            enemy_eye_offset: LOS_EYE_OFFSET,
            target_aim: target_pos + LOS_EYE_OFFSET,
            combat_slot,
            scan_challengers: true,
            other_agents,
            nav_graph,
            mover_nav: crate::nav::MoverNav::none(),
            collision_world,
            path_length_score_weight: PATH_LENGTH_SCORE_WEIGHT,
            ring: None,
        }
    }

    fn snapshot(claimant_id: u32, position: Vec3) -> CombatAgentSnapshot {
        CombatAgentSnapshot {
            claimant_id,
            position,
        }
    }

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() <= EPS
    }

    fn approx_xz(a: Vec3, b: Vec3) -> bool {
        approx_eq(a.x, b.x) && approx_eq(a.z, b.z)
    }

    #[test]
    fn combat_candidates_returns_distinct_ordered_points_around_target() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let candidates = combat_candidates(&query(
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            target,
        ));
        let repeated = combat_candidates(&query(
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            target,
        ));

        assert!(!candidates.is_empty());
        assert_eq!(candidates, repeated);
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.position != target)
        );
        for (i, candidate) in candidates.iter().enumerate() {
            assert!(
                candidates[..i]
                    .iter()
                    .all(|previous| !same_position_bits(previous.position, candidate.position)),
                "duplicate candidate at {:?}",
                candidate.position
            );
        }
    }

    #[test]
    fn combat_candidates_rejects_unreachable_nav_regions() {
        let nav_graph = NavGraph::from_section(&nav_section(
            vec![nav_region(0, 0, 4, 4), nav_region(8, 8, 12, 12)],
            vec![],
        ));
        let world = floor_world();
        let candidates = combat_candidates(&CombatQuery {
            claimant_id: 1,
            agent_pos: Vec3::new(2.0, REST_Y, 2.0),
            agent_ground: GroundRef::World,
            agent_height: nav_graph.agent_params().height,
            agent_slopes: crate::nav::default_slopes(),
            agent_on_unclimbable: false,
            engagement_radius: 1.0,
            target_pos: Vec3::new(10.0, REST_Y, 10.0),
            enemy_eye_offset: LOS_EYE_OFFSET,
            target_aim: Vec3::new(10.0, REST_Y, 10.0) + LOS_EYE_OFFSET,
            combat_slot: None,
            scan_challengers: true,
            other_agents: &[],
            nav_graph: &nav_graph,
            mover_nav: crate::nav::MoverNav::none(),
            collision_world: &world,
            path_length_score_weight: PATH_LENGTH_SCORE_WEIGHT,
            ring: None,
        });

        assert!(
            candidates.is_empty(),
            "disconnected candidates must be filtered out: {candidates:?}"
        );
    }

    // Regression: a corral wall left a reachable ring point on the agent side,
    // even though that point had no navigation connection to the raw target.
    #[test]
    fn combat_candidates_reject_agent_side_slot_disconnected_from_target() {
        let nav_graph = NavGraph::from_section(&nav_section(
            vec![nav_region(0, 0, 4, 8), nav_region(4, 0, 8, 8)],
            vec![],
        ));
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let agent_side_slot = Vec3::new(3.0, REST_Y, 5.0);

        assert!(
            find_path(&nav_graph, Vec3::new(1.0, REST_Y, 5.0), agent_side_slot).is_some(),
            "fixture slot must remain reachable by the agent"
        );
        let candidates = combat_candidates(&query(
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            target,
        ));

        assert!(
            candidates
                .iter()
                .all(|candidate| !approx_xz(candidate.position, agent_side_slot)),
            "target-disconnected slot must be rejected: {candidates:?}"
        );
    }

    // Regression: a slot across a wall was connected to the target, but
    // reaching the target required a long route around the wall end.
    #[test]
    fn combat_candidates_reject_same_component_slot_with_long_target_detour() {
        let nav_graph = wall_detour_nav_graph();
        let world = floor_world();
        let slot = Vec3::new(2.5, REST_Y, 5.0);
        let target = Vec3::new(5.5, REST_Y, 5.0);
        let target_path = find_path(&nav_graph, slot, target).expect("fixture must be connected");
        assert!(
            path_length(&target_path)
                > tactically_direct_path_length_limit(
                    capsule_placement(&nav_graph, crate::nav::default_slopes())
                        .expect("valid fixture agent"),
                    distance_xz(slot, target),
                ) + EPS,
            "fixture route must exceed the tactical detour bound: {target_path:?}"
        );
        let mut incumbent_only = query_with(1, &nav_graph, &world, slot, target, Some(slot), &[]);
        incumbent_only.scan_challengers = false;

        assert!(
            combat_candidates(&incumbent_only).is_empty(),
            "long-detour incumbent must be rejected"
        );
    }

    // Regression: the tactical target-path guard must preserve an ordinary
    // close slot whose navigation path is the direct engagement segment.
    #[test]
    fn combat_candidates_accept_near_unobstructed_target_slot() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let slot = Vec3::new(3.0, REST_Y, 5.0);
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let mut incumbent_only = query_with(1, &nav_graph, &world, slot, target, Some(slot), &[]);
        incumbent_only.scan_challengers = false;

        let candidates = combat_candidates(&incumbent_only);

        assert_eq!(candidates.len(), 1);
        assert!(approx_xz(candidates[0].position, slot));
    }

    // P10: an incumbent held across ticks must be re-scored against the target's
    // latest aim point, even while challengers are not being scanned.
    #[test]
    fn combat_candidates_clear_a_held_slot_that_loses_line_of_sight() {
        let nav_graph = open_nav_graph();
        let world = floor_with_los_wall();
        let held_slot = Vec3::new(3.0, REST_Y, 5.0);
        let mut clear_incumbent = query_with(
            1,
            &nav_graph,
            &world,
            held_slot,
            Vec3::new(3.0, REST_Y, 7.0),
            Some(held_slot),
            &[],
        );
        clear_incumbent.scan_challengers = false;
        assert!(
            select_combat_position(&clear_incumbent).is_some(),
            "the held slot must begin clear before the target moves behind cover"
        );

        let mut blocked_incumbent = query_with(
            1,
            &nav_graph,
            &world,
            held_slot,
            Vec3::new(5.0, REST_Y, 5.0),
            Some(held_slot),
            &[],
        );
        blocked_incumbent.scan_challengers = false;

        assert!(
            combat_candidates(&blocked_incumbent).is_empty(),
            "a held slot behind static cover must clear instead of remaining fireable"
        );
    }

    // P11: each generated in-band slot is visible only when its own eye-to-aim
    // segment is clear. With all segments blocked, batch allocation receives no
    // firing proposal and the caller holds/repositions.
    #[test]
    fn combat_candidates_yield_no_slot_when_all_in_band_positions_are_occluded() {
        let nav_graph = open_nav_graph();
        let world = floor_with_target_los_cage();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let candidates = combat_candidates(&query(
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            target,
        ));

        assert!(
            candidates.is_empty(),
            "all blocked ring positions must yield no firing slot: {candidates:?}"
        );
    }

    #[test]
    fn combat_candidates_skip_static_capsule_occupancy_failures() {
        let nav_graph = open_nav_graph();
        let world = floor_with_wall_at_west_candidate();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let west_candidate = Vec3::new(3.0, REST_Y, 5.0);
        assert!(
            nav_graph.region_at(west_candidate).is_some()
                && find_path(&nav_graph, Vec3::new(1.0, REST_Y, 5.0), west_candidate).is_some(),
            "fixture candidate must be nav-accepted so this test isolates static occupancy"
        );
        let candidates = combat_candidates(&query(
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            target,
        ));

        assert!(!candidates.is_empty());
        assert!(
            candidates
                .iter()
                .all(|candidate| !approx_xz(candidate.position, west_candidate)),
            "wall-overlapping candidate should be skipped: {candidates:?}"
        );
        assert!(
            !approx_xz(candidates[0].position, west_candidate),
            "selector should fall through to the next valid candidate"
        );
    }

    #[test]
    fn combat_candidates_ground_ring_slots_when_target_center_y_is_offset() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y + 1.5, 5.0);

        let selected = select_combat_position(&query(
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            target,
        ))
        .expect("offset target center should still yield a grounded ring slot");

        assert!(
            (selected.position.y - REST_Y).abs() <= EPS,
            "combat slot should use grounded capsule center, got {:?}",
            selected.position
        );
    }

    #[test]
    fn capsule_placement_allows_sphere_shaped_nav_agents() {
        let graph = NavGraph::from_section(&nav_section(vec![nav_region(0, 0, 12, 12)], vec![]));
        let mut section = nav_section(vec![nav_region(0, 0, 12, 12)], vec![]);
        section.agent_height = section.agent_radius * 2.0;
        let sphere_graph = NavGraph::from_section(&section);

        assert!(capsule_placement(&graph, crate::nav::default_slopes()).is_some());
        assert_eq!(
            capsule_placement(&sphere_graph, crate::nav::default_slopes())
                .map(|placement| placement.half_height),
            Some(0.0)
        );
    }

    #[test]
    fn select_combat_position_is_deterministic_for_identical_inputs() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let query = query(
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            Vec3::new(5.0, REST_Y, 5.0),
        );

        let first = select_combat_position(&query);
        let second = select_combat_position(&query);

        assert_eq!(first, second);
        assert!(first.is_some());
    }

    #[test]
    fn combat_candidates_do_not_treat_unvalidated_snapshot_slots_as_blockers() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let claimed_slot = Vec3::new(7.0, REST_Y, 5.0);
        let blockers = [snapshot(2, Vec3::new(1.0, REST_Y, 1.0))];

        let candidates = combat_candidates(&query_with(
            1,
            &nav_graph,
            &world,
            Vec3::new(1.0, REST_Y, 5.0),
            target,
            None,
            &blockers,
        ));

        assert!(!candidates.is_empty());
        assert!(
            candidates
                .iter()
                .any(|candidate| approx_xz(candidate.position, claimed_slot)),
            "snapshot combat slots are proposals, not hard blockers: {candidates:?}"
        );
    }

    #[test]
    fn batch_assignment_is_order_independent_and_distinct() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let agent_pos = Vec3::new(1.0, REST_Y, 1.0);
        let frozen = [
            snapshot(30, agent_pos),
            snapshot(10, agent_pos),
            snapshot(20, agent_pos),
        ];
        let queries = [
            query_with(30, &nav_graph, &world, agent_pos, target, None, &frozen),
            query_with(10, &nav_graph, &world, agent_pos, target, None, &frozen),
            query_with(20, &nav_graph, &world, agent_pos, target, None, &frozen),
        ];
        let reversed = [queries[2], queries[1], queries[0]];

        let first = select_combat_positions_batch(&queries);
        let second = select_combat_positions_batch(&reversed);

        assert_eq!(first, second);
        assert!(
            first
                .iter()
                .all(|assignment| assignment.candidate.is_some())
        );
        for (i, assignment) in first.iter().enumerate() {
            let position = assignment.candidate.unwrap().position;
            assert!(
                first[..i]
                    .iter()
                    .all(|previous| { !approx_xz(previous.candidate.unwrap().position, position) }),
                "accepted slots should be distinct: {first:?}"
            );
        }
    }

    #[test]
    fn scarce_slots_leave_extra_agents_unassigned() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let agent_pos = Vec3::new(1.0, REST_Y, 1.0);
        let open_slot = Vec3::new(target.x + 2.0, REST_Y, target.z);
        let frozen = [
            snapshot(10, agent_pos),
            snapshot(20, agent_pos),
            snapshot(30, agent_pos),
        ];
        let mut queries = [
            query_with(
                10,
                &nav_graph,
                &world,
                agent_pos,
                target,
                Some(open_slot),
                &frozen,
            ),
            query_with(
                20,
                &nav_graph,
                &world,
                agent_pos,
                target,
                Some(open_slot),
                &frozen,
            ),
            query_with(
                30,
                &nav_graph,
                &world,
                agent_pos,
                target,
                Some(open_slot),
                &frozen,
            ),
        ];
        for query in &mut queries {
            query.scan_challengers = false;
        }

        let assignments = select_combat_positions_batch(&queries);
        let assigned: Vec<_> = assignments
            .iter()
            .filter_map(|assignment| assignment.candidate)
            .collect();

        assert_eq!(assigned.len(), 1, "only one slot should remain claimable");
        assert!(approx_xz(assigned[0].position, open_slot));
        assert_eq!(
            assignments
                .iter()
                .filter(|assignment| assignment.candidate.is_none())
                .count(),
            2
        );
    }

    #[test]
    fn hysteresis_keeps_incumbent_inside_switch_margin() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let incumbent = Vec3::new(
            target.x + 2.0 + COMBAT_SLOT_SWITCH_MARGIN - 0.1,
            REST_Y,
            target.z,
        );
        let mut query = query_with(1, &nav_graph, &world, target, target, Some(incumbent), &[]);
        query.path_length_score_weight = 0.0;

        let selected = select_combat_position(&query).expect("incumbent should be valid");

        assert!(selected.is_incumbent);
        assert!(approx_xz(selected.position, incumbent));
    }

    #[test]
    fn hysteresis_switches_when_challenger_beats_margin() {
        let nav_graph = open_nav_graph();
        let world = floor_world();
        let target = Vec3::new(5.0, REST_Y, 5.0);
        let incumbent = Vec3::new(
            target.x + 2.0 + COMBAT_SLOT_SWITCH_MARGIN + 0.1,
            REST_Y,
            target.z,
        );
        let mut query = query_with(1, &nav_graph, &world, target, target, Some(incumbent), &[]);
        query.path_length_score_weight = 0.0;

        let selected = select_combat_position(&query).expect("challenger should be valid");

        assert!(!selected.is_incumbent);
        assert!(!approx_xz(selected.position, incumbent));
        assert!(selected.score + COMBAT_SLOT_SWITCH_MARGIN < COMBAT_SLOT_SWITCH_MARGIN + 0.1);
    }
}
