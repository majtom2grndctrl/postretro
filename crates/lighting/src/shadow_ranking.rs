// Shadow-slot scoring and ranking: one score formula, the dynamic rankers, the hysteresis assigner.
// See: context/lib/rendering_pipeline.md §4, §7.3a (Pool rank)

use glam::Vec3;
use postretro_level_loader::{LightType, MapLight};

use crate::NO_SHADOW_SLOT;

/// The one shadow-slot score formula, shared by every ranker so the spot, cube,
/// and promotion paths cannot drift. `distance` is the light→camera distance;
/// `near_clip` floors the denominator so a light sitting on the camera does not
/// divide by zero. Larger reach and closer lights score higher.
pub fn slot_score(falloff_range: f32, distance: f32, near_clip: f32) -> f32 {
    let denom = distance.max(near_clip);
    (falloff_range / denom).powi(2)
}

/// Shared scoring/drop core for shadow-slot rankers. Takes pre-filtered,
/// pre-scored candidates — each `(light_index, influence_score)` — plus the
/// pool `capacity` and the total light count, and returns a `slot_assignment`
/// Vec indexed by light index: each entry is a slot (`0..capacity`) or
/// [`NO_SHADOW_SLOT`].
///
/// Sorts by score descending, breaking ties by ascending light index for
/// determinism, then assigns the top `capacity` to dense slots `0..capacity`;
/// every lower-ranked candidate keeps `NO_SHADOW_SLOT` (dropped gracefully).
///
/// `candidates` is taken by value so the caller does not pay a clone.
pub fn assign_ranked_slots(
    mut candidates: Vec<(usize, f32)>,
    capacity: usize,
    light_count: usize,
) -> Vec<u32> {
    let mut slot_assignment = vec![NO_SHADOW_SLOT; light_count];

    candidates.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });

    for (slot, (light_idx, _score)) in candidates.iter().take(capacity).enumerate() {
        slot_assignment[*light_idx] = slot as u32;
    }

    slot_assignment
}

/// Rank dynamic spot lights into a fixed-capacity shadow pool.
///
/// Pool eligibility is `is_dynamic && Spot`. The caller owns the renderer pool
/// capacity and the per-light visibility/brightness gate; an empty or short
/// `eligible_lights` slice treats missing entries as eligible.
pub fn rank_spot_lights(
    lights: &[MapLight],
    camera_position: Vec3,
    camera_near_clip: f32,
    eligible_lights: &[bool],
    capacity: usize,
) -> Vec<u32> {
    let candidates = rank_candidates(
        lights,
        camera_position,
        camera_near_clip,
        eligible_lights,
        LightType::Spot,
    );

    if candidates.len() > capacity {
        log::debug!(
            "[ShadowPool] {} pool-eligible spot lights visible; {} assigned to slots, {} unshadowed",
            candidates.len(),
            capacity,
            candidates.len() - capacity
        );
    }

    assign_ranked_slots(candidates, capacity, lights.len())
}

/// Rank dynamic point lights into a fixed-capacity cube shadow pool.
///
/// Pool eligibility is `is_dynamic && Point`. The scoring and overflow policy
/// intentionally match [`rank_spot_lights`] so spot and point pools cannot drift.
pub fn rank_point_lights(
    lights: &[MapLight],
    camera_position: Vec3,
    camera_near_clip: f32,
    eligible_lights: &[bool],
    capacity: usize,
) -> Vec<u32> {
    let candidates = rank_candidates(
        lights,
        camera_position,
        camera_near_clip,
        eligible_lights,
        LightType::Point,
    );

    if candidates.len() > capacity {
        log::debug!(
            "[CubeShadowPool] {} pool-eligible point lights; {} assigned to cube slots, {} unshadowed",
            candidates.len(),
            capacity,
            candidates.len() - capacity
        );
    }

    assign_ranked_slots(candidates, capacity, lights.len())
}

fn rank_candidates(
    lights: &[MapLight],
    camera_position: Vec3,
    camera_near_clip: f32,
    eligible_lights: &[bool],
    light_type: LightType,
) -> Vec<(usize, f32)> {
    lights
        .iter()
        .enumerate()
        .filter_map(|(idx, light)| {
            if !light.is_dynamic || light.light_type != light_type {
                return None;
            }
            if idx < eligible_lights.len() && !eligible_lights[idx] {
                return None;
            }

            let light_pos = Vec3::new(
                light.origin[0] as f32,
                light.origin[1] as f32,
                light.origin[2] as f32,
            );
            let dist = (light_pos - camera_position).length();
            let score = slot_score(light.falloff_range, dist, camera_near_clip);
            Some((idx, score))
        })
        .collect()
}

/// A shadow-slot candidate in the unified (dynamic + promoted-baked) ranking.
/// `candidate_index` indexes the renderer's shadow-candidate light list;
/// `is_promoted_baked` marks a baked light competing for a promoted slot
/// (subject to `promoted_cap`) — a dynamic-tier light has it `false`. Both
/// tiers score through [`slot_score`] and compete on that score alone; no tier
/// is reserved ahead of the sort.
///
/// `mirror_only` tags a light only the planar water mirror reaches this frame
/// (`rendering_pipeline.md` §7.3a, Pool rank). Mirror-only candidates rank
/// after every main-view admission and take only slots the main view leaves
/// free; without a mirror every candidate is main-view.
#[derive(Clone, Copy, Debug)]
pub struct SlotCandidate {
    pub candidate_index: usize,
    pub score: f32,
    pub is_promoted_baked: bool,
    pub mirror_only: bool,
}

/// The previous frame's occupant of a shadow slot, supplied so eviction
/// hysteresis is tier-neutral: a challenger takes a held slot only when it
/// out-scores the incumbent by the eviction margin, in BOTH directions
/// (dynamic⇄baked and dynamic⇄dynamic). Baked incumbents are the promoted
/// lights still holding a slot with weight `w > 0` (including the demote sticky
/// window, when the light is no longer a candidate); dynamic incumbents are
/// the still-eligible lights that held a slot last frame. `score` is the
/// incumbent's current-frame score.
///
/// A `mirror_only` incumbent holds its slot only against other mirror-only
/// lights: it is seated after every main-view admission, so a slot held from
/// an earlier frame gives it no claim against a main-view light, whatever the
/// eviction margin.
#[derive(Clone, Copy, Debug)]
pub struct SlotIncumbent {
    pub slot: usize,
    pub candidate_index: usize,
    pub score: f32,
    pub is_promoted_baked: bool,
    pub mirror_only: bool,
}

#[derive(Clone, Copy)]
struct SlotOccupant {
    candidate_index: usize,
    score: f32,
    is_promoted_baked: bool,
    mirror_only: bool,
}

/// Assign shadow-pool slots from a unified candidate set with tier-neutral
/// eviction hysteresis and a promoted-baked cap.
///
/// Dynamic and promoted-baked candidates compete on `score` alone. Prior-frame
/// `incumbents` seed the slots: a held slot stays the incumbent's until a
/// challenger out-scores its occupant by `eviction_margin`, applied regardless
/// of tier and in both directions.
/// `promoted_cap` bounds how many promoted-baked lights may occupy the pool at
/// once. A baked challenger already at the cap may only swap into another
/// baked light's slot, never grow the promoted population through a free or
/// dynamic-held slot.
///
/// Ranking runs in two phases. The main-view phase seats main-view incumbents
/// and ranks main-view candidates exactly as if no mirror-only light existed,
/// so its result is the assignment without the mirror. The mirror-only phase
/// then seats mirror-only incumbents and ranks mirror-only candidates into
/// the slots the main view left free, under the promoted budget it left: it
/// may evict only another mirror-only occupant (hysteresis applies among
/// them), never a main-view one.
///
/// The handoff errs dark: an evicted baked light simply loses its slot here; its
/// weight ramp-down (the SH-delta subtraction) is the renderer's job.
///
/// Returns a `candidate_count`-length Vec indexed by candidate index: each entry
/// is a slot (`0..capacity`) or [`NO_SHADOW_SLOT`].
pub fn assign_slots_with_hysteresis(
    candidates: &[SlotCandidate],
    incumbents: &[SlotIncumbent],
    capacity: usize,
    promoted_cap: usize,
    candidate_count: usize,
    eviction_margin: f32,
) -> Vec<u32> {
    let mut assignment = Vec::new();
    SlotRanking::default().assign_into(
        candidates,
        incumbents,
        capacity,
        promoted_cap,
        candidate_count,
        eviction_margin,
        &mut assignment,
    );
    assignment
}

/// [`assign_slots_with_hysteresis`] for a caller that ranks every frame: it
/// keeps the lists a ranking works in, so one no larger than an earlier one
/// allocates nothing.
#[derive(Default)]
pub struct SlotRanking {
    ranked: Vec<SlotCandidate>,
    slots: Vec<Option<SlotOccupant>>,
}

impl SlotRanking {
    /// Replace `assignment` with what [`assign_slots_with_hysteresis`] returns.
    #[expect(
        clippy::too_many_arguments,
        reason = "the wrapped function's inputs and the buffer it fills"
    )]
    pub fn assign_into(
        &mut self,
        candidates: &[SlotCandidate],
        incumbents: &[SlotIncumbent],
        capacity: usize,
        promoted_cap: usize,
        candidate_count: usize,
        eviction_margin: f32,
        assignment: &mut Vec<u32>,
    ) {
        assignment.clear();
        assignment.resize(candidate_count, NO_SHADOW_SLOT);
        self.slots.clear();
        self.slots.resize(capacity, None);
        let mut table = SlotTable {
            assignment,
            slots: &mut self.slots,
            promoted_count: 0,
            promoted_cap,
        };

        // Main view first, mirror-only after. The split is by tag before any
        // sort, so no score — NaN included — can carry a candidate across it;
        // each phase then sorts in score order, whose index tie-break leaves
        // nothing for a stable sort to keep.
        let ranked = &mut self.ranked;
        ranked.clear();
        ranked.extend(candidates.iter().filter(|cand| !cand.mirror_only));
        let mirror_start = ranked.len();
        ranked.extend(candidates.iter().filter(|cand| cand.mirror_only));
        let (main_ranked, mirror_ranked) = ranked.split_at_mut(mirror_start);
        main_ranked.sort_unstable_by(score_order);
        mirror_ranked.sort_unstable_by(score_order);

        table.seat_incumbents(incumbents, false);
        table.rank(main_ranked, eviction_margin, false);
        table.seat_incumbents(incumbents, true);
        table.rank(mirror_ranked, eviction_margin, true);
    }
}

/// The pool while one ranking runs: the candidate-indexed assignment, each
/// slot's occupant, and the promoted-baked population against its cap.
struct SlotTable<'a> {
    assignment: &'a mut [u32],
    slots: &'a mut [Option<SlotOccupant>],
    promoted_count: usize,
    promoted_cap: usize,
}

impl SlotTable<'_> {
    /// Seat one phase's prior-frame occupants. A held slot is the
    /// incumbent's until a stronger challenger of its phase displaces it —
    /// this is the hysteresis. Baked sticky-window incumbents that are no
    /// longer candidates hold their slot here too (their weight ramps down
    /// while the slot stays assigned). A mirror-only incumbent whose slot or
    /// promoted seat a main-view light took is not seated; as a candidate it
    /// may still take a free slot.
    fn seat_incumbents(&mut self, incumbents: &[SlotIncumbent], mirror_only: bool) {
        let capacity = self.slots.len();
        let candidate_count = self.assignment.len();
        for inc in incumbents
            .iter()
            .filter(|inc| inc.mirror_only == mirror_only)
        {
            if inc.slot >= capacity || inc.candidate_index >= candidate_count {
                continue;
            }
            if self.slots[inc.slot].is_some()
                || self.assignment[inc.candidate_index] != NO_SHADOW_SLOT
            {
                continue;
            }
            if inc.is_promoted_baked && self.promoted_count >= self.promoted_cap {
                // In the main-view phase a prior frame honoured the cap, so
                // this is defensive there; in the mirror-only phase it is the
                // seat a main-view baked light took. Never seed more baked
                // lights than the budget.
                continue;
            }
            self.slots[inc.slot] = Some(SlotOccupant {
                candidate_index: inc.candidate_index,
                score: inc.score,
                is_promoted_baked: inc.is_promoted_baked,
                mirror_only: inc.mirror_only,
            });
            self.assignment[inc.candidate_index] = inc.slot as u32;
            if inc.is_promoted_baked {
                self.promoted_count += 1;
            }
        }
    }

    /// Rank one phase's candidates, already in score order. Only occupants of
    /// the same phase may be evicted, so the mirror-only phase never
    /// displaces a main-view admission.
    fn rank(&mut self, ranked: &[SlotCandidate], eviction_margin: f32, mirror_only: bool) {
        let candidate_count = self.assignment.len();
        for cand in ranked {
            if cand.candidate_index >= candidate_count
                || self.assignment[cand.candidate_index] != NO_SHADOW_SLOT
            {
                // Already holds a slot (an incumbent) — hysteresis keeps it.
                continue;
            }
            let cand_baked = cand.is_promoted_baked;
            // A baked light already at the cap may not grow the promoted
            // population; it can only swap into another baked light's slot below.
            let may_grow_promoted = !cand_baked || self.promoted_count < self.promoted_cap;

            if may_grow_promoted
                && let Some(free) = self.slots.iter().position(|slot| slot.is_none())
            {
                self.seat(free, cand);
                continue;
            }

            // No free slot the candidate may take — try to evict the weakest
            // incumbent it is allowed to displace. A capped baked light may only
            // take a slot another baked light holds (swap; net count unchanged);
            // every other candidate may evict any tier of its own phase.
            let promoted_only = cand_baked && self.promoted_count >= self.promoted_cap;
            let target = self
                .slots
                .iter()
                .enumerate()
                .filter_map(|(slot, occ)| occ.as_ref().map(|occ| (slot, *occ)))
                .filter(|(_, occ)| occ.mirror_only == mirror_only)
                .filter(|(_, occ)| !promoted_only || occ.is_promoted_baked)
                .min_by(|(_, a), (_, b)| {
                    a.score
                        .partial_cmp(&b.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some((slot, occ)) = target
                && challenger_can_evict(cand.score, occ.score, eviction_margin)
            {
                self.assignment[occ.candidate_index] = NO_SHADOW_SLOT;
                if occ.is_promoted_baked {
                    self.promoted_count -= 1;
                }
                self.seat(slot, cand);
            }
        }
    }

    fn seat(&mut self, slot: usize, cand: &SlotCandidate) {
        self.slots[slot] = Some(SlotOccupant {
            candidate_index: cand.candidate_index,
            score: cand.score,
            is_promoted_baked: cand.is_promoted_baked,
            mirror_only: cand.mirror_only,
        });
        self.assignment[cand.candidate_index] = slot as u32;
        if cand.is_promoted_baked {
            self.promoted_count += 1;
        }
    }
}

/// Score descending, then ascending candidate index for determinism. A total
/// order, so a NaN score cannot break the sort; NaN of either sign ranks as
/// negative infinity, last, so a degenerate score never takes a free slot
/// ahead of a finite one.
fn score_order(a: &SlotCandidate, b: &SlotCandidate) -> std::cmp::Ordering {
    let key = |score: f32| {
        if score.is_nan() {
            f32::NEG_INFINITY
        } else {
            score
        }
    };
    key(b.score)
        .total_cmp(&key(a.score))
        .then(a.candidate_index.cmp(&b.candidate_index))
}

/// A challenger displaces an incumbent only when it out-scores it by `margin`.
/// The incumbent score is floored at zero so a degenerate negative score cannot
/// invert the comparison.
fn challenger_can_evict(challenger_score: f32, incumbent_score: f32, margin: f32) -> bool {
    challenger_score > incumbent_score.max(0.0) * margin
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_loader::{FalloffModel, ShadowType};
    use proptest::prelude::*;

    const SPOT_CAPACITY: usize = 48;
    const CUBE_CAPACITY: usize = 6;

    fn spot_light(origin: [f64; 3], falloff_range: f32, is_dynamic: bool) -> MapLight {
        MapLight {
            origin,
            light_type: LightType::Spot,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range,
            cone_angle_inner: 0.3,
            cone_angle_outer: 0.6,
            cone_direction: [0.0, 0.0, -1.0],
            is_dynamic,
            casts_entity_shadows: false,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: ShadowType::StaticLightMap,
        }
    }

    fn point_light(origin: [f64; 3], falloff_range: f32, is_dynamic: bool) -> MapLight {
        MapLight {
            origin,
            light_type: LightType::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::InverseSquared,
            falloff_range,
            cone_angle_inner: 0.0,
            cone_angle_outer: 0.0,
            cone_direction: [0.0, 0.0, 0.0],
            is_dynamic,
            casts_entity_shadows: false,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: ShadowType::StaticLightMap,
        }
    }

    #[test]
    fn empty_light_list_produces_empty_spot_assignment() {
        let assignment = rank_spot_lights(&[], Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert!(assignment.is_empty());
    }

    #[test]
    fn baked_spots_are_not_assigned() {
        let lights = vec![
            spot_light([0.0, 0.0, 0.0], 10.0, false),
            spot_light([10.0, 0.0, 0.0], 10.0, false),
        ];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(assignment[0], NO_SHADOW_SLOT);
        assert_eq!(assignment[1], NO_SHADOW_SLOT);
    }

    #[test]
    fn dynamic_spot_qualifies_for_pool() {
        let lights = vec![spot_light([0.0, 0.0, 0.0], 10.0, true)];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_ne!(assignment[0], NO_SHADOW_SLOT);
    }

    #[test]
    fn dynamic_point_light_is_not_assigned_to_spot_pool() {
        let mut light = spot_light([0.0, 0.0, 0.0], 10.0, true);
        light.light_type = LightType::Point;
        let lights = vec![light];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(assignment[0], NO_SHADOW_SLOT);
    }

    #[test]
    fn two_dynamic_spots_both_assigned() {
        let lights = vec![
            spot_light([0.0, 0.0, 0.0], 10.0, true),
            spot_light([10.0, 0.0, 0.0], 10.0, true),
        ];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_ne!(assignment[0], NO_SHADOW_SLOT);
        assert_ne!(assignment[1], NO_SHADOW_SLOT);
        assert_ne!(assignment[0], assignment[1]);
    }

    #[test]
    fn spot_pool_assigns_all_candidates_within_capacity() {
        let lights: Vec<MapLight> = (0..9)
            .map(|i| spot_light([i as f64 * 10.0, 0.0, 0.0], 10.0, true))
            .collect();
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);

        let assigned_count = assignment.iter().filter(|&&s| s != NO_SHADOW_SLOT).count();
        assert_eq!(assigned_count, 9);
    }

    #[test]
    fn closer_spot_light_ranks_higher() {
        let lights = vec![
            spot_light([0.0, 0.0, 0.0], 10.0, true),
            spot_light([100.0, 0.0, 0.0], 10.0, true),
        ];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(assignment[0], 0);
        assert_eq!(assignment[1], 1);
    }

    #[test]
    fn larger_spot_falloff_ranks_higher() {
        let lights = vec![
            spot_light([0.0, 0.0, -10.0], 20.0, true),
            spot_light([0.0, 0.0, -10.0], 10.0, true),
        ];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(assignment[0], 0);
        assert_eq!(assignment[1], 1);
    }

    #[test]
    fn equal_spot_scores_break_ties_by_light_index() {
        let lights = vec![
            spot_light([10.0, 0.0, 0.0], 10.0, true),
            spot_light([10.0, 0.0, 0.0], 10.0, true),
        ];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(assignment[0], 0);
        assert_eq!(assignment[1], 1);
    }

    #[test]
    fn spot_eligibility_slice_culls_ineligible_lights() {
        let lights = vec![
            spot_light([0.0, 0.0, -10.0], 10.0, true),
            spot_light([10.0, 0.0, -10.0], 10.0, true),
            spot_light([20.0, 0.0, -10.0], 10.0, true),
        ];
        let assignment = rank_spot_lights(
            &lights,
            Vec3::ZERO,
            0.1,
            &[true, false, true],
            SPOT_CAPACITY,
        );
        assert_ne!(assignment[0], NO_SHADOW_SLOT);
        assert_eq!(assignment[1], NO_SHADOW_SLOT);
        assert_ne!(assignment[2], NO_SHADOW_SLOT);
    }

    #[test]
    fn spot_eligibility_slice_can_hide_closest_light() {
        let mut lights = vec![spot_light([0.0, 0.0, -1.0], 10.0, true)];
        for i in 1..9 {
            lights.push(spot_light([i as f64 * 50.0, 0.0, -10.0], 10.0, true));
        }
        let mut eligible = vec![true; 9];
        eligible[0] = false;
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &eligible, SPOT_CAPACITY);

        assert_eq!(assignment[0], NO_SHADOW_SLOT);
        let assigned_count = assignment[1..]
            .iter()
            .filter(|&&s| s != NO_SHADOW_SLOT)
            .count();
        assert_eq!(assigned_count, 8);
    }

    #[test]
    fn empty_eligibility_slice_treated_as_all_spots_eligible() {
        let lights = vec![
            spot_light([0.0, 0.0, -10.0], 10.0, true),
            spot_light([10.0, 0.0, -10.0], 10.0, true),
            spot_light([20.0, 0.0, -10.0], 10.0, true),
        ];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_ne!(assignment[0], NO_SHADOW_SLOT);
        assert_ne!(assignment[1], NO_SHADOW_SLOT);
        assert_ne!(assignment[2], NO_SHADOW_SLOT);
    }

    #[test]
    fn camera_near_clip_clamps_spot_score_denominator() {
        let lights = vec![spot_light([0.001, 0.0, 0.0], 10.0, true)];
        let assignment = rank_spot_lights(&lights, Vec3::ZERO, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(assignment[0], 0);
    }

    #[test]
    fn spot_ranking_is_deterministic_for_fixed_camera_position() {
        let lights = vec![
            spot_light([0.0, 0.0, -10.0], 10.0, true),
            spot_light([500.0, 0.0, -10.0], 10.0, true),
            spot_light([-300.0, 50.0, 200.0], 10.0, true),
            spot_light([0.0, 200.0, 0.0], 10.0, true),
        ];
        let eye = Vec3::ZERO;

        let first = rank_spot_lights(&lights, eye, 0.1, &[], SPOT_CAPACITY);
        let second = rank_spot_lights(&lights, eye, 0.1, &[], SPOT_CAPACITY);

        assert_eq!(first, second);
    }

    #[test]
    fn spot_ranking_follows_camera_position_when_pool_overflows() {
        let near_a = Vec3::ZERO;
        let near_b = Vec3::new(100.0, 0.0, 0.0);
        let lights = vec![
            spot_light([0.0, 0.0, 0.0], 10.0, true),
            spot_light([100.0, 0.0, 0.0], 10.0, true),
        ];

        let from_a = rank_spot_lights(&lights, near_a, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(from_a[0], 0);
        assert_eq!(from_a[1], 1);

        let from_b = rank_spot_lights(&lights, near_b, 0.1, &[], SPOT_CAPACITY);
        assert_eq!(from_b[1], 0);
        assert_eq!(from_b[0], 1);

        let score = |light: &MapLight, cam: Vec3| -> f32 {
            let p = Vec3::new(
                light.origin[0] as f32,
                light.origin[1] as f32,
                light.origin[2] as f32,
            );
            (light.falloff_range / (p - cam).length().max(0.1)).powi(2)
        };
        let cands_a: Vec<(usize, f32)> = lights
            .iter()
            .enumerate()
            .map(|(i, l)| (i, score(l, near_a)))
            .collect();
        let overflow_a = assign_ranked_slots(cands_a, 1, lights.len());
        assert_eq!(overflow_a[0], 0);
        assert_eq!(overflow_a[1], NO_SHADOW_SLOT);
    }

    #[test]
    fn dynamic_point_qualifies_baked_point_and_spot_do_not() {
        let mut spot = point_light([0.0, 0.0, 0.0], 10.0, true);
        spot.light_type = LightType::Spot;
        let lights = vec![
            point_light([0.0, 0.0, 0.0], 10.0, true),
            point_light([5.0, 0.0, 0.0], 10.0, false),
            spot,
        ];
        let assignment = rank_point_lights(&lights, Vec3::ZERO, 0.1, &[], CUBE_CAPACITY);
        assert_ne!(assignment[0], NO_SHADOW_SLOT);
        assert_eq!(assignment[1], NO_SHADOW_SLOT);
        assert_eq!(assignment[2], NO_SHADOW_SLOT);
    }

    #[test]
    fn closer_point_light_ranks_higher() {
        let lights = vec![
            point_light([0.0, 0.0, 0.0], 10.0, true),
            point_light([100.0, 0.0, 0.0], 10.0, true),
        ];
        let assignment = rank_point_lights(&lights, Vec3::ZERO, 0.1, &[], CUBE_CAPACITY);
        assert_eq!(assignment[0], 0);
        assert_eq!(assignment[1], 1);
    }

    #[test]
    fn point_overflow_drops_lowest_ranked_within_capacity() {
        let overflow = 4;
        let total = CUBE_CAPACITY + overflow;
        let lights: Vec<MapLight> = (0..total)
            .map(|i| point_light([i as f64 * 10.0, 0.0, 0.0], 10.0, true))
            .collect();
        let assignment = rank_point_lights(&lights, Vec3::ZERO, 0.1, &[], CUBE_CAPACITY);

        let assigned: Vec<u32> = assignment
            .iter()
            .copied()
            .filter(|&s| s != NO_SHADOW_SLOT)
            .collect();
        assert_eq!(assigned.len(), CUBE_CAPACITY);

        let mut sorted = assigned.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), assigned.len());
        assert!(assigned.iter().all(|&s| (s as usize) < CUBE_CAPACITY));

        for (i, slot) in assignment.iter().enumerate() {
            if i < CUBE_CAPACITY {
                assert_ne!(*slot, NO_SHADOW_SLOT);
            } else {
                assert_eq!(*slot, NO_SHADOW_SLOT);
            }
        }
    }

    #[test]
    fn point_eligibility_slice_culls_ineligible_lights() {
        let lights = vec![
            point_light([0.0, 0.0, 0.0], 10.0, true),
            point_light([50.0, 0.0, 0.0], 10.0, true),
        ];
        let assignment = rank_point_lights(&lights, Vec3::ZERO, 0.1, &[false, true], CUBE_CAPACITY);
        assert_eq!(assignment[0], NO_SHADOW_SLOT);
        assert_ne!(assignment[1], NO_SHADOW_SLOT);
    }

    #[test]
    fn empty_light_list_produces_empty_point_assignment() {
        let assignment = rank_point_lights(&[], Vec3::ZERO, 0.1, &[], CUBE_CAPACITY);
        assert!(assignment.is_empty());
    }

    // --- Unified tier-neutral hysteresis ranking -----------------------------

    const EVICTION_MARGIN: f32 = 1.25;

    fn dynamic_candidate(candidate_index: usize, score: f32) -> SlotCandidate {
        SlotCandidate {
            candidate_index,
            score,
            is_promoted_baked: false,
            mirror_only: false,
        }
    }

    fn static_candidate(candidate_index: usize, score: f32) -> SlotCandidate {
        SlotCandidate {
            candidate_index,
            score,
            is_promoted_baked: true,
            mirror_only: false,
        }
    }

    #[test]
    fn eviction_requires_one_and_quarter_score_margin() {
        assert!(!challenger_can_evict(1.24, 1.0, EVICTION_MARGIN));
        assert!(!challenger_can_evict(1.25, 1.0, EVICTION_MARGIN));
        assert!(challenger_can_evict(1.251, 1.0, EVICTION_MARGIN));
    }

    #[test]
    fn cap_full_stronger_static_challenger_evicts_weaker_static_incumbent() {
        // Regression: the promoted-static cap must not truncate a challenger
        // before the hysteresis comparison — a cap-full pool can still swap a
        // weaker static incumbent for a stronger static challenger.
        let incumbents = [SlotIncumbent {
            slot: 0,
            candidate_index: 0,
            score: 1.0,
            is_promoted_baked: true,
            mirror_only: false,
        }];
        let challengers = [static_candidate(1, 1.251)];

        let assignment =
            assign_slots_with_hysteresis(&challengers, &incumbents, 1, 1, 2, EVICTION_MARGIN);

        assert_eq!(assignment[0], NO_SHADOW_SLOT);
        assert_eq!(assignment[1], 0);
    }

    #[test]
    fn dynamic_challenger_evicts_weaker_static_incumbent_on_margin() {
        // Even competition: a stronger dynamic challenger displaces a weaker
        // static incumbent (no static reservation shields it). The incumbent
        // score is the current-frame value supplied by the caller, so a camera
        // jump is reflected before the margin test.
        let incumbents = [SlotIncumbent {
            slot: 0,
            candidate_index: 0,
            score: 1.0,
            is_promoted_baked: true,
            mirror_only: false,
        }];
        let challengers = [dynamic_candidate(1, 1.251)];

        let assignment =
            assign_slots_with_hysteresis(&challengers, &incumbents, 1, 1, 2, EVICTION_MARGIN);

        assert_eq!(assignment[0], NO_SHADOW_SLOT);
        assert_eq!(assignment[1], 0);
    }

    #[test]
    fn static_challenger_evicts_weaker_dynamic_incumbent_on_margin() {
        // The new capability the reservation blocked: a static challenger CAN
        // take a dynamic-held slot, subject to the same tier-neutral margin.
        let incumbents = [SlotIncumbent {
            slot: 0,
            candidate_index: 0,
            score: 1.0,
            is_promoted_baked: false,
            mirror_only: false,
        }];
        let challengers = [static_candidate(1, 1.251)];

        let assignment =
            assign_slots_with_hysteresis(&challengers, &incumbents, 1, 1, 2, EVICTION_MARGIN);

        assert_eq!(assignment[0], NO_SHADOW_SLOT);
        assert_eq!(assignment[1], 0);
    }

    #[test]
    fn dynamic_incumbent_survives_challenger_within_margin() {
        // Tier-neutral hysteresis now protects dynamic incumbents too: a
        // dynamic challenger only barely stronger than a dynamic incumbent does
        // not clear the 1.25x margin, so the incumbent keeps its slot.
        let incumbents = [SlotIncumbent {
            slot: 0,
            candidate_index: 0,
            score: 1.0,
            is_promoted_baked: false,
            mirror_only: false,
        }];
        let challengers = [dynamic_candidate(1, 1.1)];

        let assignment =
            assign_slots_with_hysteresis(&challengers, &incumbents, 1, 1, 2, EVICTION_MARGIN);

        assert_eq!(
            assignment[0], 0,
            "dynamic incumbent keeps its slot within the margin"
        );
        assert_eq!(assignment[1], NO_SHADOW_SLOT);
    }

    #[test]
    fn promoted_cap_blocks_static_from_taking_a_dynamic_slot() {
        // A cap-full static population may not grow by evicting a dynamic, even
        // when the static challenger vastly out-scores it: statics keep their
        // budget. The challenger instead swaps the weaker static.
        let incumbents = [
            SlotIncumbent {
                slot: 0,
                candidate_index: 0,
                score: 1.0,
                is_promoted_baked: true,
                mirror_only: false,
            },
            SlotIncumbent {
                slot: 1,
                candidate_index: 1,
                score: 0.5,
                is_promoted_baked: false,
                mirror_only: false,
            },
        ];
        let challengers = [static_candidate(2, 5.0)];

        let assignment =
            assign_slots_with_hysteresis(&challengers, &incumbents, 2, 1, 3, EVICTION_MARGIN);

        assert_eq!(
            assignment[0], NO_SHADOW_SLOT,
            "weaker static incumbent swapped out"
        );
        assert_eq!(assignment[1], 1, "dynamic slot untouched — cap holds");
        assert_eq!(
            assignment[2], 0,
            "static challenger swaps into the static slot only"
        );
    }

    #[test]
    fn free_slots_assign_by_score_without_reservation() {
        // With free slots and no incumbents, dynamic and static candidates
        // simply take slots in score order — no tier is reserved.
        let candidates = [static_candidate(0, 1.0), dynamic_candidate(1, 2.0)];
        let assignment = assign_slots_with_hysteresis(&candidates, &[], 2, 1, 2, EVICTION_MARGIN);
        // Higher-scored dynamic takes the first free slot; static takes the next.
        assert_eq!(assignment[1], 0);
        assert_eq!(assignment[0], 1);
    }

    // --- Admission rank: mirror-only lights yield to the main view ----------

    fn mirror_only(candidate: SlotCandidate) -> SlotCandidate {
        SlotCandidate {
            mirror_only: true,
            ..candidate
        }
    }

    fn incumbent(
        slot: usize,
        candidate_index: usize,
        score: f32,
        is_promoted_baked: bool,
        mirror_only: bool,
    ) -> SlotIncumbent {
        SlotIncumbent {
            slot,
            candidate_index,
            score,
            is_promoted_baked,
            mirror_only,
        }
    }

    /// The assignment restricted to `indices`.
    fn assigned(assignment: &[u32], indices: impl IntoIterator<Item = usize>) -> Vec<(usize, u32)> {
        indices
            .into_iter()
            .map(|index| (index, assignment[index]))
            .collect()
    }

    // AC 22: a pool full of main-view admissions (dynamic and promoted, the
    // main view's incumbents included) keeps every one of them, slot for slot,
    // when far stronger mirror-only lights and mirror-only incumbents join; the
    // mirror-only ones drop.
    #[test]
    fn mirror_only_lights_evict_no_main_view_admission_from_a_full_pool() {
        let main = [
            dynamic_candidate(0, 1.0),
            static_candidate(1, 2.0),
            dynamic_candidate(2, 3.0),
            static_candidate(3, 4.0),
        ];
        let main_incumbents = [incumbent(2, 0, 1.0, false, false)];
        let without =
            assign_slots_with_hysteresis(&main, &main_incumbents, 4, 2, 8, EVICTION_MARGIN);
        assert!(without[..4].iter().all(|&slot| slot != NO_SHADOW_SLOT));

        let mut candidates = main.to_vec();
        candidates.extend([
            mirror_only(dynamic_candidate(4, 100.0)),
            mirror_only(static_candidate(5, 100.0)),
            mirror_only(dynamic_candidate(6, 50.0)),
        ]);
        let mut incumbents = main_incumbents.to_vec();
        // Mirror-only incumbents from last frame, including one in the slot a
        // main-view light now holds and a sticky baked one that is no longer a
        // candidate.
        incumbents.extend([
            incumbent(0, 4, 100.0, false, true),
            incumbent(1, 5, 100.0, true, true),
            incumbent(3, 7, 100.0, true, true),
        ]);
        let with = assign_slots_with_hysteresis(&candidates, &incumbents, 4, 2, 8, EVICTION_MARGIN);

        assert_eq!(assigned(&with, 0..4), assigned(&without, 0..4));
        assert!(
            with[4..].iter().all(|&slot| slot == NO_SHADOW_SLOT),
            "a full pool drops every mirror-only light: {with:?}"
        );
    }

    // AC 22: with room, mirror-only lights take the slots and the promoted
    // seats the main view leaves free, strongest first, and never a main-view
    // light's.
    #[test]
    fn mirror_only_lights_take_slots_the_main_view_leaves_free() {
        let candidates = [
            dynamic_candidate(0, 1.0),
            static_candidate(1, 1.5),
            mirror_only(static_candidate(2, 9.0)),
            mirror_only(static_candidate(3, 8.0)),
            mirror_only(dynamic_candidate(4, 7.0)),
            mirror_only(dynamic_candidate(5, 6.0)),
        ];
        let assignment = assign_slots_with_hysteresis(&candidates, &[], 4, 2, 6, EVICTION_MARGIN);

        assert_eq!(assignment[0], 1, "main view first, by score");
        assert_eq!(assignment[1], 0);
        assert_eq!(
            assignment[2], 2,
            "the strongest mirror-only baked light takes the promoted seat left"
        );
        assert_eq!(
            assignment[3], NO_SHADOW_SLOT,
            "the main view holds one of the two promoted seats"
        );
        assert_eq!(
            assignment[4], 3,
            "a mirror-only dynamic takes the last slot"
        );
        assert_eq!(assignment[5], NO_SHADOW_SLOT);
    }

    // Regression: the phase split followed one sort whose comparator called a
    // NaN score equal to every score, which is not a total order, so a
    // mirror-only light could be placed among the main view's.
    #[test]
    fn nan_scored_mirror_only_lights_stay_after_the_main_view() {
        let main = [dynamic_candidate(0, 1.0), dynamic_candidate(2, 2.0)];
        let without = assign_slots_with_hysteresis(&main, &[], 2, 1, 5, EVICTION_MARGIN);

        let candidates = [
            mirror_only(dynamic_candidate(1, f32::NAN)),
            main[0],
            mirror_only(dynamic_candidate(3, 9.0)),
            main[1],
            mirror_only(dynamic_candidate(4, f32::NAN)),
        ];
        let with = assign_slots_with_hysteresis(&candidates, &[], 2, 1, 5, EVICTION_MARGIN);

        assert_eq!(assigned(&with, [0, 2]), assigned(&without, [0, 2]));
        assert!(
            [1, 3, 4].iter().all(|&index| with[index] == NO_SHADOW_SLOT),
            "a full pool drops every mirror-only light: {with:?}"
        );
    }

    // A NaN score of either sign ranks after every finite one in its phase:
    // a positive NaN sorts above infinity under `total_cmp`, which would seat
    // it first and take a free slot from a finite main-view light.
    #[test]
    fn nan_scored_main_candidate_ranks_after_finite_main_candidates() {
        for nan in [f32::NAN, -f32::NAN] {
            let candidates = [
                dynamic_candidate(0, nan),
                dynamic_candidate(1, 1.0),
                dynamic_candidate(2, 2.0),
            ];
            let assignment =
                assign_slots_with_hysteresis(&candidates, &[], 2, 1, 3, EVICTION_MARGIN);
            assert_eq!(
                assignment[0],
                NO_SHADOW_SLOT,
                "NaN sign negative {}: {assignment:?}",
                nan.is_sign_negative()
            );
            assert!(
                [1, 2]
                    .iter()
                    .all(|&index| assignment[index] != NO_SHADOW_SLOT),
                "the finite lights hold the pool: {assignment:?}"
            );
        }
    }

    // O7: a mirror-only light holding a slot from frame N−1 yields it on frame
    // N to a main-view light scoring under the eviction margin (here even
    // under the incumbent itself), for dynamic and baked incumbents and
    // challengers alike, and for a baked incumbent in its sticky window (no
    // longer a candidate). The same incumbent tagged main-view keeps its slot.
    #[test]
    fn mirror_only_incumbent_yields_to_a_main_challenger_under_the_margin() {
        for incumbent_baked in [false, true] {
            for challenger_baked in [false, true] {
                for sticky in [false, true] {
                    if sticky && !incumbent_baked {
                        // Only promoted-baked lights have a sticky window.
                        continue;
                    }
                    let challenger = SlotCandidate {
                        candidate_index: 1,
                        score: 0.9,
                        is_promoted_baked: challenger_baked,
                        mirror_only: false,
                    };
                    let held = SlotCandidate {
                        candidate_index: 0,
                        score: 1.0,
                        is_promoted_baked: incumbent_baked,
                        mirror_only: true,
                    };
                    let mut candidates = vec![challenger];
                    if !sticky {
                        candidates.push(held);
                    }
                    let case = format!(
                        "incumbent baked {incumbent_baked}, challenger baked {challenger_baked}, sticky {sticky}"
                    );

                    let yielded = assign_slots_with_hysteresis(
                        &candidates,
                        &[incumbent(0, 0, 1.0, incumbent_baked, true)],
                        1,
                        1,
                        2,
                        EVICTION_MARGIN,
                    );
                    assert_eq!(yielded[1], 0, "{case}: the main-view light takes the slot");
                    assert_eq!(yielded[0], NO_SHADOW_SLOT, "{case}");

                    // Control: a main-view incumbent keeps its slot under the margin.
                    let main_candidates: Vec<_> = candidates
                        .iter()
                        .map(|candidate| SlotCandidate {
                            mirror_only: false,
                            ..*candidate
                        })
                        .collect();
                    let kept = assign_slots_with_hysteresis(
                        &main_candidates,
                        &[incumbent(0, 0, 1.0, incumbent_baked, false)],
                        1,
                        1,
                        2,
                        EVICTION_MARGIN,
                    );
                    assert_eq!(
                        kept[0], 0,
                        "{case}: hysteresis holds among main-view lights"
                    );
                    assert_eq!(kept[1], NO_SHADOW_SLOT, "{case}");
                }
            }
        }
    }

    // O7, promoted cap: mirror-only baked lights hold every promoted seat from
    // frame N−1; a main-view baked light still gets one on frame N, even
    // scoring under them, and the mirror-only lights keep only the seats left.
    #[test]
    fn main_view_baked_light_takes_a_promoted_seat_mirror_only_baked_lights_hold() {
        let candidates = [
            static_candidate(2, 0.5),
            mirror_only(static_candidate(0, 1.0)),
            mirror_only(static_candidate(1, 1.0)),
        ];
        let incumbents = [
            incumbent(0, 0, 1.0, true, true),
            incumbent(1, 1, 1.0, true, true),
        ];
        let assignment =
            assign_slots_with_hysteresis(&candidates, &incumbents, 4, 2, 3, EVICTION_MARGIN);

        assert_ne!(
            assignment[2], NO_SHADOW_SLOT,
            "the main-view baked light promotes"
        );
        let mirror_seats = assignment[..2]
            .iter()
            .filter(|&&slot| slot != NO_SHADOW_SLOT)
            .count();
        assert_eq!(mirror_seats, 1, "one promoted seat is left for the mirror");
        let promoted: Vec<u32> = assignment
            .iter()
            .copied()
            .filter(|&slot| slot != NO_SHADOW_SLOT)
            .collect();
        assert_eq!(promoted.len(), 2, "the promoted cap holds: {assignment:?}");
    }

    // Hysteresis still holds among mirror-only lights: a mirror-only
    // challenger within the margin leaves a mirror-only incumbent its slot,
    // and one past it takes the slot.
    #[test]
    fn mirror_only_lights_keep_hysteresis_among_themselves() {
        for (score, takes) in [(1.2, false), (1.3, true)] {
            let assignment = assign_slots_with_hysteresis(
                &[
                    mirror_only(dynamic_candidate(0, 1.0)),
                    mirror_only(dynamic_candidate(1, score)),
                ],
                &[incumbent(0, 0, 1.0, false, true)],
                1,
                1,
                2,
                EVICTION_MARGIN,
            );
            assert_eq!(assignment[1] == 0, takes, "challenger at {score}");
            assert_eq!(assignment[0] == 0, !takes, "incumbent against {score}");
        }
    }

    /// Distinct slots and candidates for generated incumbents.
    fn generated_incumbents(
        slots: &[usize],
        scores: &[f32],
        baked: &[bool],
        first_candidate: usize,
        mirror_only: bool,
    ) -> Vec<SlotIncumbent> {
        slots
            .iter()
            .enumerate()
            .map(|(offset, &slot)| SlotIncumbent {
                slot,
                candidate_index: first_candidate + offset,
                score: scores[offset % scores.len()],
                is_promoted_baked: baked[offset % baked.len()],
                mirror_only,
            })
            .collect()
    }

    proptest! {
        /// AC 22: the main-view assignment is the assignment without the
        /// mirror, for any pool, cap and mix of main-view and mirror-only
        /// candidates and incumbents; every mirror-only light lands only on a
        /// slot no main-view light holds, and the promoted cap holds overall.
        #[test]
        fn main_view_assignment_matches_the_frame_without_mirror_only_lights(
            capacity in 1usize..8,
            promoted_cap in 0usize..4,
            main_scores in proptest::collection::vec(0.0f32..10.0, 0..10),
            main_baked in proptest::collection::vec(any::<bool>(), 1..10),
            mirror_scores in proptest::collection::vec(0.0f32..10.0, 0..10),
            mirror_baked in proptest::collection::vec(any::<bool>(), 1..10),
            held in proptest::sample::subsequence((0..8usize).collect::<Vec<_>>(), 0..8),
            split in 0usize..8,
        ) {
            let main_count = main_scores.len();
            let mirror_count = mirror_scores.len();
            let candidate_count = main_count + mirror_count + 8;
            let main: Vec<SlotCandidate> = main_scores
                .iter()
                .enumerate()
                .map(|(index, &score)| SlotCandidate {
                    candidate_index: index,
                    score,
                    is_promoted_baked: main_baked[index % main_baked.len()],
                    mirror_only: false,
                })
                .collect();
            let mirror: Vec<SlotCandidate> = mirror_scores
                .iter()
                .enumerate()
                .map(|(offset, &score)| SlotCandidate {
                    candidate_index: main_count + offset,
                    score,
                    is_promoted_baked: mirror_baked[offset % mirror_baked.len()],
                    mirror_only: true,
                })
                .collect();
            // Prior-frame slots split between main-view incumbents (seated
            // within the cap) and mirror-only ones (some sticky, past the
            // candidate list).
            let held: Vec<usize> = held.into_iter().filter(|&slot| slot < capacity).collect();
            let split = split.min(held.len());
            let mut main_incumbents = Vec::new();
            let mut promoted = 0;
            for (offset, &slot) in held[..split].iter().enumerate() {
                if offset >= main_count {
                    break;
                }
                let baked = main[offset].is_promoted_baked;
                if baked {
                    if promoted >= promoted_cap {
                        continue;
                    }
                    promoted += 1;
                }
                main_incumbents.push(SlotIncumbent {
                    slot,
                    candidate_index: offset,
                    score: main[offset].score,
                    is_promoted_baked: baked,
                    mirror_only: false,
                });
            }
            let mirror_incumbents = generated_incumbents(
                &held[split..],
                &[1.0, 20.0],
                &mirror_baked,
                main_count + mirror_count,
                true,
            );

            let without = assign_slots_with_hysteresis(
                &main,
                &main_incumbents,
                capacity,
                promoted_cap,
                candidate_count,
                EVICTION_MARGIN,
            );
            let mut candidates = main.clone();
            candidates.extend(&mirror);
            let mut incumbents = main_incumbents.clone();
            incumbents.extend(&mirror_incumbents);
            let with = assign_slots_with_hysteresis(
                &candidates,
                &incumbents,
                capacity,
                promoted_cap,
                candidate_count,
                EVICTION_MARGIN,
            );

            // Lists that ranked another pool leave nothing of it behind.
            let (mut reused, mut assignment) = (SlotRanking::default(), Vec::new());
            for (ranked, held, expected) in [
                (&candidates, &incumbents, &with),
                (&main, &main_incumbents, &without),
                (&candidates, &incumbents, &with),
            ] {
                reused.assign_into(
                    ranked,
                    held,
                    capacity,
                    promoted_cap,
                    candidate_count,
                    EVICTION_MARGIN,
                    &mut assignment,
                );
                prop_assert_eq!(&assignment, expected);
            }

            prop_assert_eq!(&with[..main_count], &without[..main_count]);
            let main_slots: Vec<u32> = without[..main_count]
                .iter()
                .copied()
                .filter(|&slot| slot != NO_SHADOW_SLOT)
                .collect();
            let mut taken = std::collections::BTreeSet::new();
            for &slot in with.iter().filter(|&&slot| slot != NO_SHADOW_SLOT) {
                prop_assert!((slot as usize) < capacity);
                prop_assert!(taken.insert(slot), "slot {} assigned twice", slot);
            }
            for &slot in &with[main_count..] {
                prop_assert!(slot == NO_SHADOW_SLOT || !main_slots.contains(&slot));
            }
            let baked_of = |index: usize| {
                candidates
                    .iter()
                    .find(|candidate| candidate.candidate_index == index)
                    .map(|candidate| candidate.is_promoted_baked)
                    .or_else(|| {
                        incumbents
                            .iter()
                            .find(|incumbent| incumbent.candidate_index == index)
                            .map(|incumbent| incumbent.is_promoted_baked)
                    })
                    .unwrap_or(false)
            };
            let promoted_seats = (0..candidate_count)
                .filter(|&index| with[index] != NO_SHADOW_SLOT && baked_of(index))
                .count();
            prop_assert!(promoted_seats <= promoted_cap.max(promoted));
        }
    }

    // --- Restored camera-orientation regressions (Task 1 move) ---------------

    /// Build a `view_proj` from an eye, pitch, and yaw (radians), varying only
    /// the looking direction while holding position fixed. Used to document the
    /// swept camera pose in the orientation-invariance tests.
    fn camera_view_proj(eye: Vec3, pitch: f32, yaw: f32) -> glam::Mat4 {
        let forward = Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        )
        .normalize();
        let world_up = if forward.y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let view = glam::camera::rh::view::look_at_mat4(eye, eye + forward, world_up);
        let proj = glam::camera::rh::proj::directx::perspective(
            std::f32::consts::FRAC_PI_2,
            1.0,
            0.1,
            4096.0,
        );
        proj * view
    }

    /// Regression: a dynamic spot lost its shadow slot when its cone AABB left
    /// the pitched camera frustum (floor shadow vanished on pitch-down). Slot
    /// eligibility must not depend on camera orientation — only on the
    /// position-based score — so the light keeps its slot even though its cone
    /// AABB sits outside the pitched frustum.
    #[test]
    fn dynamic_spot_keeps_slot_when_cone_aabb_outside_pitched_camera_frustum() {
        use crate::light_space_matrix;
        use postretro_render_data::cone_frustum::{
            aabb_intersects_frustum, cone_enclosing_aabb, extract_frustum_planes_for_gpu,
        };

        // Light far off to the +X side, aimed straight down -Z.
        let lights = vec![spot_light([500.0, 0.0, -10.0], 10.0, true)];
        let camera_eye = Vec3::ZERO;
        // Camera at the origin pitched sharply down — its frustum points at the
        // floor near x=0 and does not contain the light's cone AABB.
        let pitched_down = camera_view_proj(camera_eye, -std::f32::consts::FRAC_PI_2 + 0.2, 0.0);
        let cone_aabb = cone_enclosing_aabb(&light_space_matrix(&lights[0]));
        let planes: [glam::Vec4; 6] = extract_frustum_planes_for_gpu(&pitched_down)
            .map(|p| glam::Vec4::new(p[0], p[1], p[2], p[3]));
        assert!(
            !aabb_intersects_frustum(&cone_aabb, &planes),
            "test precondition: cone AABB must sit outside the pitched camera frustum"
        );

        let assignment = rank_spot_lights(&lights, camera_eye, 0.1, &[], SPOT_CAPACITY);
        assert_ne!(
            assignment[0], NO_SHADOW_SLOT,
            "dynamic spot must keep its shadow slot regardless of where the camera looks"
        );
    }

    proptest! {
        /// The SET of lights receiving a shadow slot is invariant under camera
        /// orientation. Fix the lights and the camera position, sweep pitch and
        /// yaw, and assert the assigned-slot set never changes — the ranker
        /// consumes only the eye position, so orientation cannot drop a slot
        /// (the pitch-down "shadow vanished" symptom).
        #[test]
        fn shadow_slot_set_invariant_under_camera_orientation(
            pitch in -1.55f32..1.55,
            yaw in -std::f32::consts::PI..std::f32::consts::PI,
        ) {
            let lights = vec![
                spot_light([0.0, 0.0, -10.0], 10.0, true),
                spot_light([500.0, 0.0, -10.0], 10.0, true),
                spot_light([-300.0, 50.0, 200.0], 10.0, true),
                spot_light([0.0, 200.0, 0.0], 10.0, true),
            ];
            let eye = Vec3::ZERO;

            let baseline = rank_spot_lights(&lights, eye, 0.1, &[], SPOT_CAPACITY);
            let baseline_set: std::collections::BTreeSet<usize> = baseline
                .iter()
                .enumerate()
                .filter(|&(_, s)| *s != NO_SHADOW_SLOT)
                .map(|(i, _)| i)
                .collect();

            // Orientation only changes the (unused) view direction; the eye is
            // the only camera input the ranker consumes.
            let _ = camera_view_proj(eye, pitch, yaw);
            let swept = rank_spot_lights(&lights, eye, 0.1, &[], SPOT_CAPACITY);
            let swept_set: std::collections::BTreeSet<usize> = swept
                .iter()
                .enumerate()
                .filter(|&(_, s)| *s != NO_SHADOW_SLOT)
                .map(|(i, _)| i)
                .collect();

            prop_assert_eq!(
                swept_set,
                baseline_set,
                "the set of shadow-slot lights must not change with camera orientation",
            );
        }
    }
}
