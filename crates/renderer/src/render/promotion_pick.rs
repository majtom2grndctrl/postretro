// Which lights take a shadow-pool slot this frame, dynamic and baked together, as a pure function.
// See: context/lib/rendering_pipeline.md §4 (Dynamic direct), §7.3a (Pool rank)

use glam::Vec3;
use postretro_level_loader::MapLight;
use postretro_lighting::shadow_ranking::{SlotCandidate, SlotIncumbent, SlotRanking};
use postretro_render_cpu::mesh_instances::MeshFramePlan;
use postretro_render_data::cone_frustum::Aabb;
use postretro_render_data::influence::LightInfluence;

use super::level_resource_set::LevelResourceSet;
use super::promotion_lifecycle::release_promoted_baked_incumbents_before_ranking;
use super::renderer_lighting::{
    fill_level_light_index_lookup, level_brightness_for_candidate_indexed,
    shadow_candidate_is_promoted_baked, shadow_candidate_reaches_visible_cell,
};
use super::renderer_mirror_lights::AdmissionTags;
use super::renderer_types::{
    MAX_ANIMATED_BAKED_LIGHTS, PromotedBakedLightState, PromotedShadowPoolKind,
};

/// A light dimmer than this takes no slot.
pub(super) const BRIGHTNESS_SUPPRESSION_THRESHOLD: f32 = 0.01;

/// A level's shadow candidates as plain slices, so the pick runs (and is
/// tested) without a device. All but the last are candidate-indexed.
#[derive(Clone, Copy)]
pub(super) struct ShadowCandidates<'a> {
    pub(super) lights: &'a [MapLight],
    pub(super) influences: &'a [LightInfluence],
    /// Each candidate's index in the full level-light list.
    pub(super) source_indices: &'a [usize],
    pub(super) selection_indices: &'a [Option<usize>],
    pub(super) animated_baked_indices: &'a [Option<usize>],
    /// The same index for each dynamic light brightness is keyed on.
    pub(super) level_light_source_indices: &'a [usize],
}

impl<'a> ShadowCandidates<'a> {
    pub(super) fn of(level: &'a LevelResourceSet) -> Self {
        Self {
            lights: &level.shadow_candidate_lights,
            influences: &level.shadow_candidate_influences,
            source_indices: &level.shadow_candidate_source_indices,
            selection_indices: &level.shadow_candidate_selection_indices,
            animated_baked_indices: &level.shadow_candidate_animated_baked_indices,
            level_light_source_indices: &level.level_light_source_indices,
        }
    }
}

/// Everything the pick reads beside the level's candidates.
#[derive(Clone, Copy)]
pub(super) struct PromotionFacts<'a> {
    pub(super) camera_position: Vec3,
    pub(super) camera_near_clip: f32,
    /// Bounds of the cells the main view reaches. Empty means every cell.
    pub(super) reachable_cell_aabbs: &'a [(Vec3, Vec3)],
    /// Bounds of the cells only the planar mirror reaches. Empty means no
    /// mirror.
    pub(super) mirror_reach: &'a [(Vec3, Vec3)],
    /// World bounds of all a baked light may light or shadow: the mesh
    /// instances ([`mesh_receiver_bounds`]) and the movers, glass ones included.
    pub(super) receivers: &'a [Aabb],
    /// Whether dynamic lights compete. They do on every drawn frame.
    pub(super) dynamic_lights: bool,
    /// Keyed on the level's dynamic lights. A missing entry reads bright.
    pub(super) effective_brightness: &'a [f32],
    /// Keyed on `AnimatedBakedLights`. A missing entry reads dark.
    pub(super) animated_window_brightness: &'a [f32],
    /// Last frame's promotions: the baked lights that hold a slot, and those a
    /// held level predicted, which hold none yet.
    pub(super) static_states: &'a [PromotedBakedLightState],
    pub(super) animated_states: &'a [PromotedBakedLightState],
    /// This frame's lifecycle step. A light that fades out within it gives up
    /// its slot before ranking.
    pub(super) frame_dt: f32,
    pub(super) spot_capacity: usize,
    pub(super) spot_promoted_cap: usize,
    /// Zero means no cube pool.
    pub(super) cube_capacity: usize,
    pub(super) cube_promoted_cap: usize,
    /// Which candidates held last frame's slot as the mirror's alone.
    pub(super) held_mirror_only: &'a [bool],
    /// Last frame's slots, from which dynamic lights keep theirs.
    pub(super) prior_spot: &'a [u32],
    pub(super) prior_cube: &'a [u32],
}

/// The slots given out, and the gates that decided them. Every list is
/// candidate-indexed. Kept from one pick to the next, which then allocates
/// nothing.
#[derive(Default)]
pub(super) struct PromotionPick {
    /// Each candidate's spot slot, or `NO_SHADOW_SLOT`.
    pub(super) spot: Vec<u32>,
    /// Each candidate's cube slot. Empty without a cube pool.
    pub(super) cube: Vec<u32>,
    /// Passed every gate, so may take a slot.
    pub(super) eligible: Vec<bool>,
    /// Eligible through the planar mirror's reach alone.
    pub(super) mirror_only: Vec<bool>,
    /// A baked light with a mesh or mover in its influence. Kept apart from
    /// `eligible`: an animated promotion resets the moment this fails.
    pub(super) has_receiver: Vec<bool>,
    pub(super) lookup: PromotionCandidateLookup,
    /// The states ranking reads: last frame's, less what this frame releases.
    static_states: Vec<PromotedBakedLightState>,
    animated_states: Vec<PromotedBakedLightState>,
    /// Each dynamic light's index in the level list, by source index.
    brightness_lookup: Vec<Option<usize>>,
    ranking: PoolRanking,
}

/// The lists one pool's ranking works in.
#[derive(Default)]
struct PoolRanking {
    candidates: Vec<SlotCandidate>,
    incumbents: Vec<SlotIncumbent>,
    slots: SlotRanking,
}

/// Choose this frame's slot holders in both pools, replacing what `pick`
/// holds. Reads only its other arguments.
///
/// A light a held level predicted competes whatever its gate, as the holder of
/// the seat it is yet to take. The lifecycle after the pick reads the real
/// gate.
pub(super) fn pick_promotions(
    candidates: &ShadowCandidates<'_>,
    facts: &PromotionFacts<'_>,
    pick: &mut PromotionPick,
) {
    gate_candidates(candidates, facts, pick);
    let PromotionPick {
        spot,
        cube,
        eligible,
        mirror_only,
        has_receiver,
        lookup,
        static_states,
        animated_states,
        brightness_lookup: _,
        ranking,
    } = pick;
    lookup.fill(
        candidates.selection_indices,
        candidates.animated_baked_indices,
        facts.static_states.len(),
        facts.animated_states.len(),
    );
    static_states.clear();
    static_states.extend_from_slice(facts.static_states);
    animated_states.clear();
    animated_states.extend_from_slice(facts.animated_states);
    release_promoted_baked_incumbents_before_ranking(
        static_states,
        animated_states,
        lookup,
        eligible,
        has_receiver,
        facts.frame_dt,
    );
    let mut rank = |pool_kind, capacity, promoted_cap, prior_assignment, slots: &mut Vec<u32>| {
        ranking.rank(
            ShadowRankingState {
                candidate_lights: candidates.lights,
                selection_indices: candidates.selection_indices,
                animated_baked_indices: candidates.animated_baked_indices,
                promoted_static_states: static_states,
                promoted_animated_states: animated_states,
                prior_assignment,
            },
            ShadowPoolSlotAssignmentInputs {
                pool_kind,
                camera_position: facts.camera_position,
                camera_near_clip: facts.camera_near_clip,
                eligible_lights: eligible,
                capacity,
                promoted_cap,
                promotion_candidate_lookup: lookup,
                admission: AdmissionTags {
                    mirror_present: !facts.mirror_reach.is_empty(),
                    mirror_only,
                    held_mirror_only: facts.held_mirror_only,
                },
            },
            slots,
        );
    };
    rank(
        PromotedShadowPoolKind::Spot,
        facts.spot_capacity,
        facts.spot_promoted_cap,
        facts.prior_spot,
        spot,
    );
    if facts.cube_capacity == 0 {
        cube.clear();
    } else {
        rank(
            PromotedShadowPoolKind::Cube,
            facts.cube_capacity,
            facts.cube_promoted_cap,
            facts.prior_cube,
            cube,
        );
    }
}

/// A light is eligible when its runtime influence reaches a cell the view can
/// reach, empty cells included, not when its own cell is in view: it casts
/// onto receivers the camera sees, like a world occluder (§7.1 step 6). A
/// light assigned to no cell never is. One that reaches only a mirror cell is
/// eligible as mirror-only, and ranks after every main-view light. A baked
/// light also needs a receiver.
fn gate_candidates(
    candidates: &ShadowCandidates<'_>,
    facts: &PromotionFacts<'_>,
    pick: &mut PromotionPick,
) {
    let count = candidates.lights.len();
    for gate in [
        &mut pick.eligible,
        &mut pick.mirror_only,
        &mut pick.has_receiver,
    ] {
        gate.clear();
        gate.resize(count, false);
    }
    fill_level_light_index_lookup(
        candidates.level_light_source_indices,
        &mut pick.brightness_lookup,
    );
    for (i, light) in candidates.lights.iter().enumerate() {
        if candidates
            .animated_baked_indices
            .get(i)
            .and_then(|index| *index)
            .is_some_and(|index| index >= MAX_ANIMATED_BAKED_LIGHTS)
        {
            // Pass B has no compose-weight entry for this raw roster row. It
            // stays fully baked and takes no slot, which could only produce a
            // forward-only term.
            continue;
        }
        let influence = candidates.influences.get(i);
        if shadow_candidate_is_promoted_baked(
            candidates.selection_indices,
            candidates.animated_baked_indices,
            i,
        ) {
            pick.has_receiver[i] = baked_light_reaches_receiver(light, influence, facts.receivers);
            if !pick.has_receiver[i] {
                continue;
            }
        } else if !facts.dynamic_lights {
            continue;
        }
        let reaches_view =
            shadow_candidate_reaches_visible_cell(light, influence, facts.reachable_cell_aabbs);
        let reaches_mirror_only = !reaches_view
            && !facts.mirror_reach.is_empty()
            && shadow_candidate_reaches_visible_cell(light, influence, facts.mirror_reach);
        if !reaches_view && !reaches_mirror_only {
            continue;
        }
        let brightness = candidate_gate_brightness(
            candidates.source_indices,
            candidates.animated_baked_indices,
            i,
            &pick.brightness_lookup,
            facts.effective_brightness,
            facts.animated_window_brightness,
        );
        if brightness < BRIGHTNESS_SUPPRESSION_THRESHOLD {
            continue;
        }
        pick.eligible[i] = true;
        pick.mirror_only[i] = reaches_mirror_only;
    }
}

/// Reverse maps from each promotion-state namespace to the shared candidate
/// index. The candidate-side tag vectors remain the identity source; building
/// this once per frame avoids rescanning them for every state and pool.
#[derive(Default)]
pub(super) struct PromotionCandidateLookup {
    pub(super) selected_static: Vec<Option<usize>>,
    pub(super) animated_baked: Vec<Option<usize>>,
}

impl PromotionCandidateLookup {
    fn fill(
        &mut self,
        selection_indices: &[Option<usize>],
        animated_baked_indices: &[Option<usize>],
        selected_static_count: usize,
        animated_baked_count: usize,
    ) {
        for (candidates, count) in [
            (&mut self.selected_static, selected_static_count),
            (&mut self.animated_baked, animated_baked_count),
        ] {
            candidates.clear();
            candidates.resize(count, None);
        }
        for candidate_index in 0..selection_indices.len().max(animated_baked_indices.len()) {
            let selection_index = selection_indices.get(candidate_index).copied().flatten();
            let animated_index = animated_baked_indices
                .get(candidate_index)
                .copied()
                .flatten();
            debug_assert!(
                selection_index.is_none() || animated_index.is_none(),
                "one shadow candidate cannot occupy both promotion namespaces",
            );
            if let Some(slot) =
                selection_index.and_then(|index| self.selected_static.get_mut(index))
            {
                debug_assert!(
                    slot.is_none(),
                    "selected-static candidate identity must be unique"
                );
                if slot.is_none() {
                    *slot = Some(candidate_index);
                }
            }
            if let Some(slot) = animated_index.and_then(|index| self.animated_baked.get_mut(index))
            {
                debug_assert!(
                    slot.is_none(),
                    "animated-baked candidate identity must be unique"
                );
                if slot.is_none() {
                    *slot = Some(candidate_index);
                }
            }
        }
    }
}

/// Per-pool inputs for shadow-slot assignment. These values travel together:
/// they describe one frame's candidate eligibility and the pool competing for
/// those candidates.
#[derive(Clone, Copy)]
pub(super) struct ShadowPoolSlotAssignmentInputs<'a> {
    pub(super) pool_kind: PromotedShadowPoolKind,
    pub(super) camera_position: Vec3,
    pub(super) camera_near_clip: f32,
    pub(super) eligible_lights: &'a [bool],
    pub(super) capacity: usize,
    pub(super) promoted_cap: usize,
    pub(super) promotion_candidate_lookup: &'a PromotionCandidateLookup,
    pub(super) admission: AdmissionTags<'a>,
}

#[cfg(test)]
pub(super) fn build_promotion_candidate_lookup(
    selection_indices: &[Option<usize>],
    animated_baked_indices: &[Option<usize>],
    selected_static_count: usize,
    animated_baked_count: usize,
) -> PromotionCandidateLookup {
    let mut lookup = PromotionCandidateLookup::default();
    lookup.fill(
        selection_indices,
        animated_baked_indices,
        selected_static_count,
        animated_baked_count,
    );
    lookup
}

/// Read the brightness channel appropriate to this candidate's identity.
/// Selected-static candidates have no animated suppression channel and remain
/// bright unless another gate rejects them. Animated-baked candidates fail
/// closed when the bridge's keyed lookahead vector is absent or short.
pub(super) fn candidate_gate_brightness(
    source_indices: &[usize],
    animated_baked_indices: &[Option<usize>],
    candidate_index: usize,
    level_light_index_lookup: &[Option<usize>],
    effective_brightness: &[f32],
    animated_window_brightness: &[f32],
) -> f32 {
    if let Some(animated_index) = animated_baked_indices
        .get(candidate_index)
        .and_then(|index| *index)
    {
        return animated_window_brightness
            .get(animated_index)
            .copied()
            .unwrap_or(0.0);
    }
    source_indices
        .get(candidate_index)
        .and_then(|&source_index| {
            level_brightness_for_candidate_indexed(
                level_light_index_lookup,
                source_index,
                effective_brightness,
            )
        })
        .unwrap_or(1.0)
}

/// Adapts a `MapLight` + camera to the shared shadow-slot score. The score
/// FORMULA lives once in [`postretro_lighting::shadow_ranking::slot_score`];
/// this only supplies the light→camera distance from the renderer's light type.
pub(super) fn candidate_slot_score(
    light: &MapLight,
    camera_position: Vec3,
    camera_near_clip: f32,
) -> f32 {
    let light_pos = Vec3::new(
        light.origin[0] as f32,
        light.origin[1] as f32,
        light.origin[2] as f32,
    );
    let dist = (light_pos - camera_position).length();
    postretro_lighting::shadow_ranking::slot_score(light.falloff_range, dist, camera_near_clip)
}

/// Eviction hysteresis margin: a challenger takes an incumbent's slot only when
/// it out-scores the incumbent by this factor.
pub(super) const EVICTION_MARGIN: f32 = 1.25;

impl PoolRanking {
    /// Rank this pool's lights (dynamic-tier + promoted-baked) into `slots`
    /// through the shared [`postretro_lighting::shadow_ranking`] core. The
    /// renderer-specific state — which lights are promoted-baked, each light's
    /// admission rank, and each slot's prior occupant for hysteresis — is
    /// assembled here; the pure score sort, cap enforcement, tier-neutral
    /// eviction and the main-view-first phases live in the lighting crate so
    /// the spot and cube pools cannot drift and no scoring/assignment formula
    /// is duplicated.
    fn rank(
        &mut self,
        state: ShadowRankingState<'_>,
        inputs: ShadowPoolSlotAssignmentInputs<'_>,
        slots: &mut Vec<u32>,
    ) {
        let light_type = match inputs.pool_kind {
            PromotedShadowPoolKind::Spot => postretro_level_loader::LightType::Spot,
            PromotedShadowPoolKind::Cube => postretro_level_loader::LightType::Point,
        };

        // Unified candidate set: every eligible light of this pool's type
        // competes on score alone; no tier is reserved ahead of the sort. A
        // light only the mirror reaches ranks after every main-view one.
        self.candidates.clear();
        for (candidate_index, light) in state.candidate_lights.iter().enumerate() {
            if light.light_type != light_type {
                continue;
            }
            let unseated = state
                .promotion(candidate_index)
                .is_some_and(PromotedBakedLightState::is_unseated);
            if !unseated
                && inputs
                    .eligible_lights
                    .get(candidate_index)
                    .is_some_and(|eligible| !eligible)
            {
                continue;
            }
            let is_promoted_baked = shadow_candidate_is_promoted_baked(
                state.selection_indices,
                state.animated_baked_indices,
                candidate_index,
            );
            // A baked, non-selected light never earns a runtime slot.
            if !is_promoted_baked && !light.is_dynamic {
                continue;
            }
            let score =
                candidate_slot_score(light, inputs.camera_position, inputs.camera_near_clip);
            self.candidates.push(SlotCandidate {
                candidate_index,
                // With no slot to hold, a predicted light keeps the margin a
                // holder has, so two lights of like score do not take turns.
                score: if unseated {
                    score * EVICTION_MARGIN
                } else {
                    score
                },
                is_promoted_baked,
                mirror_only: inputs.admission.mirror_only(candidate_index),
            });
        }

        fill_slot_incumbents(&state, &inputs, &mut self.incumbents);

        self.slots.assign_into(
            &self.candidates,
            &self.incumbents,
            inputs.capacity,
            inputs.promoted_cap,
            state.candidate_lights.len(),
            EVICTION_MARGIN,
            slots,
        );
    }
}

#[cfg(test)]
pub(super) fn assign_shadow_pool_slots_with_promoted_baked(
    state: ShadowRankingState<'_>,
    inputs: ShadowPoolSlotAssignmentInputs<'_>,
) -> Vec<u32> {
    let mut slots = Vec::new();
    PoolRanking::default().rank(state, inputs, &mut slots);
    slots
}

/// What shadow-slot ranking reads of the renderer for one pool, as plain
/// slices, so ranking runs (and is tested) without a device.
#[derive(Clone, Copy)]
pub(super) struct ShadowRankingState<'a> {
    pub(super) candidate_lights: &'a [MapLight],
    pub(super) selection_indices: &'a [Option<usize>],
    pub(super) animated_baked_indices: &'a [Option<usize>],
    pub(super) promoted_static_states: &'a [PromotedBakedLightState],
    pub(super) promoted_animated_states: &'a [PromotedBakedLightState],
    /// The pool's assignment last frame, candidate-indexed.
    pub(super) prior_assignment: &'a [u32],
}

impl ShadowRankingState<'_> {
    /// The promotion state of a baked candidate.
    fn promotion(&self, candidate_index: usize) -> Option<&PromotedBakedLightState> {
        let row = |rows: &[Option<usize>]| rows.get(candidate_index).copied().flatten();
        match row(self.selection_indices) {
            Some(row) => self.promoted_static_states.get(row),
            None => self
                .promoted_animated_states
                .get(row(self.animated_baked_indices)?),
        }
    }
}

/// Prior-frame slot occupants for tier-neutral eviction hysteresis. Static
/// incumbents are the promoted lights still holding a slot with weight `w > 0`
/// (the demote sticky window keeps them here after their gate fails, so their
/// weight ramps down while the slot is held). Dynamic incumbents are the
/// still-eligible dynamic lights that held a slot last frame — they have no
/// sticky window, so an ineligible dynamic frees its slot immediately. Every
/// incumbent's `score` is the CURRENT-frame score so a camera jump is reflected
/// before the margin comparison, and its rank is this frame's
/// ([`AdmissionTags::incumbent_mirror_only`]).
fn fill_slot_incumbents(
    state: &ShadowRankingState<'_>,
    inputs: &ShadowPoolSlotAssignmentInputs<'_>,
    incumbents: &mut Vec<SlotIncumbent>,
) {
    let ShadowPoolSlotAssignmentInputs {
        pool_kind,
        capacity,
        camera_position,
        camera_near_clip,
        eligible_lights,
        promotion_candidate_lookup,
        admission,
        ..
    } = *inputs;
    let eligible = |candidate_index: usize| {
        eligible_lights
            .get(candidate_index)
            .copied()
            .unwrap_or(true)
    };
    incumbents.clear();

    // Selected-static incumbents: their dedicated weight state owns the slot and
    // sticky window, independent of this frame's eligibility. Animated-baked
    // incumbents use the same shared ranker and sticky ramp, but their state
    // index is the section-45 `AnimatedBakedLights` index rather than an
    // `EntityShadowLights` index.
    let promoted = state
        .promoted_static_states
        .iter()
        .enumerate()
        .map(|(index, promotion)| {
            (
                promotion,
                promotion_candidate_lookup.selected_static.get(index),
            )
        })
        .chain(
            state
                .promoted_animated_states
                .iter()
                .enumerate()
                .map(|(index, promotion)| {
                    (
                        promotion,
                        promotion_candidate_lookup.animated_baked.get(index),
                    )
                }),
        );
    for (promotion, candidate_index) in promoted {
        if promotion.pool_kind != Some(pool_kind) || promotion.weight <= 0.0 {
            continue;
        }
        let slot = promotion.slot as usize;
        if slot >= capacity {
            continue;
        }
        let Some(candidate_index) = candidate_index.copied().flatten() else {
            continue;
        };
        let Some(mirror_only) =
            admission.incumbent_mirror_only(candidate_index, eligible(candidate_index))
        else {
            continue;
        };
        let score = state
            .candidate_lights
            .get(candidate_index)
            .map(|light| candidate_slot_score(light, camera_position, camera_near_clip))
            .unwrap_or(promotion.last_score)
            .max(0.0);
        incumbents.push(SlotIncumbent {
            slot,
            candidate_index,
            score,
            is_promoted_baked: true,
            mirror_only,
        });
    }

    // Dynamic incumbents: last frame's assignment for this pool, restricted to
    // still-eligible dynamic (non-selected) lights.
    for (candidate_index, &slot) in state.prior_assignment.iter().enumerate() {
        if slot == postretro_lighting::NO_SHADOW_SLOT {
            continue;
        }
        let slot = slot as usize;
        if slot >= capacity {
            continue;
        }
        let is_promoted_baked = shadow_candidate_is_promoted_baked(
            state.selection_indices,
            state.animated_baked_indices,
            candidate_index,
        );
        if is_promoted_baked {
            // Statics come from the weight state above; skip so a slot is not
            // seeded twice.
            continue;
        }
        let Some(light) = state.candidate_lights.get(candidate_index) else {
            continue;
        };
        if !light.is_dynamic {
            continue;
        }
        if !eligible(candidate_index) {
            continue;
        }
        let Some(mirror_only) = admission.incumbent_mirror_only(candidate_index, true) else {
            continue;
        };
        incumbents.push(SlotIncumbent {
            slot,
            candidate_index,
            score: candidate_slot_score(light, camera_position, camera_near_clip).max(0.0),
            is_promoted_baked: false,
            mirror_only,
        });
    }
}

/// World bounds of the planned instances that count as a promoted light's
/// receivers. An instance only the planar mirror reaches never does: promoted
/// depth never draws it, so it cannot make a main-view light eligible or hold
/// one's slot (`rendering_pipeline.md` §7.3a, Pool rank).
pub(super) fn mesh_receiver_bounds(plan: Option<&MeshFramePlan>) -> impl Iterator<Item = Aabb> {
    plan.into_iter()
        .flat_map(|plan| &plan.groups)
        .flat_map(|group| &group.instances)
        .filter(|instance| !instance.mirror.is_only())
        .map(|instance| instance.bounds.transformed(&instance.transform))
}

/// Whether any of `receivers` lies in a baked light's influence.
pub(super) fn baked_light_reaches_receiver(
    light: &MapLight,
    influence: Option<&LightInfluence>,
    receivers: &[Aabb],
) -> bool {
    let influence = selected_static_light_shadow_influence(light, influence);
    receivers
        .iter()
        .any(|bounds| static_light_influence_intersects_aabb(light, &influence, bounds))
}

fn selected_static_light_shadow_influence(
    light: &MapLight,
    influence: Option<&LightInfluence>,
) -> LightInfluence {
    influence.cloned().unwrap_or(LightInfluence {
        center: Vec3::new(
            light.origin[0] as f32,
            light.origin[1] as f32,
            light.origin[2] as f32,
        ),
        radius: f32::MAX,
    })
}

fn static_light_influence_intersects_aabb(
    light: &MapLight,
    influence: &LightInfluence,
    world_aabb: &Aabb,
) -> bool {
    let center = influence.center;
    let radius_sq = influence.radius.max(light.falloff_range).max(0.0).powi(2);
    let closest = center.clamp(world_aabb.min, world_aabb.max);
    closest.distance_squared(center) <= radius_sq
}
