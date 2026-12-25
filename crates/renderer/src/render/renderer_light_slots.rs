// Runtime direct-light slot assignment, spot/cube shadow-pool packing, and the
// shadow-debug trace.
// See: context/lib/rendering_pipeline.md §4

use super::renderer_lighting::LIGHT_INFLUENCE_SIZE;
use super::renderer_mirror_lights::{
    AdmissionTags, clear_mirror_only_promoted_slots, pool_occupancy, update_held_as_mirror_only,
};
use super::renderer_types::{
    MAX_ANIMATED_BAKED_LIGHTS, MAX_PROMOTED_CUBE, MAX_PROMOTED_SPOT, PromotedBakedLightRecord,
    PromotedBakedLightSource, PromotedBakedLightState, PromotedShadowPoolKind,
    animated_baked_promotion_weight,
};
use super::*;
use postretro_render_cpu::frame_uniforms::TOTAL_LIGHT_COUNT_OFFSET;

/// Duration of the promoted baked-light fade-in. Kept public so the game-side
/// bridge can open an animated candidate's lookahead gate exactly one ramp
/// window before its next bright interval.
pub const PROMOTE_SECONDS: f32 = 0.3;
const STICKY_SECONDS: f32 = 0.5;
const DEMOTE_SECONDS: f32 = 0.3;

/// Dynamic-tier records occupy the world-forward prefix. Every raw
/// `AnimatedBakedLights` entry then owns a mover-only forward tail record;
/// selected-static promotion records append after that tail.
fn forward_light_count(level: &LevelResourceSet) -> u32 {
    level.light_count + level.animated_baked_light_count as u32
}

/// Only selected-static cache records append a new forward GpuLight. Animated
/// records reuse their fixed raw section-45 tail position, so counting all
/// cache records here would make the forward/influence prefixes diverge.
fn selected_static_record_count(records: &[PromotedBakedLightRecord]) -> usize {
    records
        .iter()
        .filter(|record| record.source.selected_static_index().is_some())
        .count()
}

/// Reverse maps from each promotion-state namespace to the shared candidate
/// index. The candidate-side tag vectors remain the identity source; building
/// this once per frame avoids rescanning them for every state and pool.
pub(super) struct PromotionCandidateLookup {
    pub(super) selected_static: Vec<Option<usize>>,
    pub(super) animated_baked: Vec<Option<usize>>,
}

/// Per-pool inputs for shadow-slot assignment. These values travel together:
/// they describe one frame's candidate eligibility and the pool competing for
/// those candidates.
#[derive(Clone, Copy)]
struct ShadowPoolSlotAssignmentInputs<'a> {
    pool_kind: PromotedShadowPoolKind,
    camera_position: Vec3,
    camera_near_clip: f32,
    eligible_lights: &'a [bool],
    capacity: usize,
    promoted_cap: usize,
    promotion_candidate_lookup: &'a PromotionCandidateLookup,
    admission: AdmissionTags<'a>,
}

fn build_promotion_candidate_lookup(
    selection_indices: &[Option<usize>],
    animated_baked_indices: &[Option<usize>],
    selected_static_count: usize,
    animated_baked_count: usize,
) -> PromotionCandidateLookup {
    let mut lookup = PromotionCandidateLookup {
        selected_static: vec![None; selected_static_count],
        animated_baked: vec![None; animated_baked_count],
    };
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
        if let Some(slot) = selection_index.and_then(|index| lookup.selected_static.get_mut(index))
        {
            debug_assert!(
                slot.is_none(),
                "selected-static candidate identity must be unique"
            );
            if slot.is_none() {
                *slot = Some(candidate_index);
            }
        }
        if let Some(slot) = animated_index.and_then(|index| lookup.animated_baked.get_mut(index)) {
            debug_assert!(
                slot.is_none(),
                "animated-baked candidate identity must be unique"
            );
            if slot.is_none() {
                *slot = Some(candidate_index);
            }
        }
    }
    lookup
}

// Read the renderer's CPU mirror of the exact dynamic GPU record. The live
// bridge can move attached lights and animate their radius; level-load
// MapLights are therefore not a valid source for shadow projections.
fn read_light_float(record: &[u8], offset: usize) -> f32 {
    f32::from_ne_bytes(
        record[offset..offset + 4]
            .try_into()
            .expect("validated light record"),
    )
}

fn refresh_shadow_candidate_from_upload(light: &mut MapLight, record: &[u8]) {
    debug_assert_eq!(record.len(), GPU_LIGHT_SIZE);
    light.origin = [0, 4, 8].map(|offset| read_light_float(record, offset) as f64);
    light.cone_direction = [32, 36, 40].map(|offset| read_light_float(record, offset));
    light.falloff_range = read_light_float(record, 44);
    light.cone_angle_inner = read_light_float(record, 48);
    light.cone_angle_outer = read_light_float(record, 52);
}

/// Read the brightness channel appropriate to this candidate's identity.
/// Selected-static candidates have no animated suppression channel and remain
/// bright unless another gate rejects them. Animated-baked candidates fail
/// closed when the bridge's keyed lookahead vector is absent or short.
fn candidate_gate_brightness(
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

impl Renderer {
    /// The next light-slot update is a level's first drawn frame: lights promoted
    /// on it start at full weight instead of crossfading in.
    pub fn start_next_promotions_whole(&mut self) {
        if let Some(level) = self.full.as_mut().and_then(|full| full.level.as_mut()) {
            level.promotions_start_whole = true;
        }
    }

    /// Whether [`Self::start_next_promotions_whole`] still waits for a
    /// light-slot update.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn next_promotions_start_whole(&self) -> bool {
        self.level().promotions_start_whole
    }

    // Animated lifecycle, cache validation, and tail packing stay with the
    // shared-pool owner because their same-frame order is load-bearing:
    // assign slot -> advance state -> validate cache -> encode both w arms.
    /// Sub-0.01 lights excluded from slot ranking — animated-dark lights don't waste a shadow slot.
    /// Short/empty dynamic `effective_brightness` defaults to 1.0 for the
    /// pre-bridge frame. Missing animated-baked lookahead data defaults to 0.0
    /// and fails closed; the two vectors use unrelated index spaces.
    ///
    /// `reachable_cell_aabbs` are the AABBs of the fog/light-reachable cells —
    /// the WIDER portal-reachable set (same source as `light_reachable_cell_mask`)
    /// that deliberately includes empty `face_count == 0` cells, NOT the narrower
    /// drawable `VisibleCells` set. A light is shadow-eligible when its runtime
    /// `LightInfluence` sphere reaches one of these reachable cells — NOT when
    /// the light's OWN cell is in the camera PVS, and NOT from origin+range
    /// reconstruction. Empty = DrawAll sentinel (fallback visibility paths):
    /// every cell-assigned light stays eligible.
    ///
    /// The **candidate set** is `self.shadow_candidate_lights`: dynamic-tier,
    /// compiler-selected static, and section-45 animated-baked lights. Dynamic
    /// brightness is keyed on `level_lights`; animated brightness is supplied
    /// separately in `animated_window_brightness`, keyed by
    /// `AnimatedBakedLights` index.
    ///
    /// It also consumes the reach set by `set_planar_mirror_light_reach` and
    /// tags the lights only the planar mirror reaches, which rank after every
    /// main-view light (`renderer_mirror_lights.rs`; `rendering_pipeline.md`
    /// §7.3a, Pool rank).
    #[allow(clippy::too_many_arguments)] // Per-frame bridge inputs remain separate index spaces.
    pub fn update_dynamic_light_slots(
        &mut self,
        camera_position: Vec3,
        camera_near_clip: f32,
        effective_brightness: &[f32],
        animated_window_brightness: &[f32],
        reachable_cell_aabbs: &[(Vec3, Vec3)],
        now_seconds: f64,
        promotion_mesh_frame_plan: Option<&mesh_instances::MeshFramePlan>,
    ) {
        self.update_dynamic_light_slots_with_capture_overrides(
            camera_position,
            camera_near_clip,
            effective_brightness,
            animated_window_brightness,
            reachable_cell_aabbs,
            now_seconds,
            promotion_mesh_frame_plan,
            &[],
        )
        .expect("empty capture override cannot fail");
    }

    /// Capture-only variant that pins `w` after allocation and before the
    /// animated forward tail is packed. Ordinary runtime uses the public
    /// override-free entry point above.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn update_dynamic_light_slots_with_capture_overrides(
        &mut self,
        camera_position: Vec3,
        camera_near_clip: f32,
        effective_brightness: &[f32],
        animated_window_brightness: &[f32],
        reachable_cell_aabbs: &[(Vec3, Vec3)],
        now_seconds: f64,
        promotion_mesh_frame_plan: Option<&mesh_instances::MeshFramePlan>,
        capture_promotion_weights: &[CapturePromotionPin],
    ) -> Result<()> {
        // No runtime shadow candidates this frame. Clear both pools' occupancy:
        // a stale `Some` cone/face matrix carried over from a previous level
        // would keep its depth passes running against slots no light samples.
        // Cached dynamic slots normally clear and redraw live entity occluders;
        // static world depth renders only when their cache key is cold.
        if self.full().level.is_none() {
            // No level, no candidate: clear both pools' occupancy as an
            // empty candidate set would, and touch no level state.
            let full = self.full_mut();
            full.spot_shadow_pool.clear_occupancy();
            if let Some(pool) = &mut full.cube_shadow_pool {
                pool.clear_occupancy();
            }
            full.promoted_depth_cache_frame_plan = PromotedDepthCacheFramePlan::default();
            full.dynamic_depth_cache_frame_plan = DynamicDepthCachePlan::default();
            return Ok(());
        }
        // Last frame's capture pins end here: release, ranking, the ramp and
        // the record set below all run on the lifecycle's own weights.
        {
            let level = self.level_mut();
            restore_capture_natural_weights(
                &mut level.promoted_static_states,
                &mut level.promoted_animated_states,
            );
        }
        if self.level().shadow_candidate_lights.is_empty() {
            let Self { queue, full, .. } = self;
            let full = full
                .as_mut()
                .expect("renderer full-init must complete before full-ready paths run");
            let level = full
                .level
                .as_mut()
                .expect("a level-gated renderer path requires an active level set");
            full.spot_shadow_pool.clear_occupancy();
            if let Some(pool) = &mut full.cube_shadow_pool {
                pool.clear_occupancy();
            }
            level.promoted_baked_records.clear();
            level.promoted_baked_cache_layers.clear();
            level.promoted_static_weights.fill(0.0);
            level
                .promoted_static_states
                .fill(PromotedBakedLightState::default());
            level
                .promoted_animated_states
                .fill(PromotedBakedLightState::default());
            // A level with no surviving candidates must not retain a
            // static-world cache layer from its prior animated receiver.
            if let Some(cache) = &mut full.promoted_depth_cache {
                cache.reset_level();
            }
            full.promoted_depth_cache_frame_plan = PromotedDepthCacheFramePlan::default();
            level.total_light_count = forward_light_count(level);
            // The raw section-45 tail survives even when none of its rows is a
            // promotion candidate. Rebuild it after zeroing state so authored
            // RGB from the bridge cannot remain live with `w == 0`.
            let mut scratch = std::mem::take(&mut level.lights_pack_scratch);
            build_count_split_light_upload(level, &[], &[], &mut scratch);
            if scratch != level.last_lights_upload {
                queue.write_buffer(&level.lights_buffer, 0, &scratch);
                level.last_lights_upload.clear();
                level.last_lights_upload.extend_from_slice(&scratch);
            }
            level.lights_pack_scratch = scratch;
            queue.write_buffer(
                &full.uniform_buffer,
                TOTAL_LIGHT_COUNT_OFFSET,
                &level.total_light_count.to_ne_bytes(),
            );
            full.dynamic_depth_cache.state.reset_level();
            full.dynamic_depth_cache_frame_plan = DynamicDepthCachePlan::default();
            // No candidate, no mirror-only light: the mirror reads the main
            // view's records, and the frame's reach is spent.
            level.mirror_lighting.clear_reach();
            level.mirror_lighting.clear_frame();
            level.mirror_lighting.report(now_seconds);
            full.mesh_pass.set_mirror_light_records(false);
            full.kinematic_brush.set_mirror_light_records(false);
            // No candidate holds a slot, so any pinned row fails here.
            apply_capture_promotion_weights(
                CapturePromotionTargets::of(level),
                capture_promotion_weights,
            )?;
            return Ok(());
        }

        // Shadow-slot eligibility: a light is eligible when its runtime influence
        // volume reaches a fog/light-reachable cell (`reachable_cell_aabbs` =
        // AABBs of the WIDER portal-reachable set, including empty
        // `face_count == 0` cells) — NOT when the light's own cell is in the
        // camera PVS. The light is a shadow caster (onto receivers the camera
        // sees); like a world occluder (§7.1 step 6 reach) it need not sit in the
        // camera PVS itself. The prior own-cell-PVS gate dropped a light whose
        // cell left the shrinking PVS on pitch-down even though it still lit and
        // shadowed geometry in view, so entity shadows vanished.
        //
        // Empty `reachable_cell_aabbs` = DrawAll sentinel (fallback visibility
        // paths) → all cell-assigned lights eligible. ALPHA_LIGHT_LEAF_UNASSIGNED
        // = degenerate (couldn't assign to a non-solid cell) → always cull.
        //
        // The planar mirror's reach (cells only the mirror reaches) tags the
        // rest: a light reaching no main-view cell but a mirror cell is
        // eligible as mirror-only, and ranks after every main-view light
        // (`rendering_pipeline.md` §7.3a, Pool rank). An empty mirror reach
        // means no mirror; on the main view's empty sentinel every light is
        // main-view already.
        const BRIGHTNESS_SUPPRESSION_THRESHOLD: f32 = 0.01;
        let candidate_count = self.level().shadow_candidate_lights.len();
        let mut visible_lights = vec![false; candidate_count];
        let mirror_reach = self.level_mut().mirror_lighting.take_reach();
        let mirror_present = !mirror_reach.is_empty();
        let mut mirror_only_lights = std::mem::take(&mut self.level_mut().mirror_lighting.tags);
        mirror_only_lights.clear();
        mirror_only_lights.resize(candidate_count, false);
        // Distinct from the brightness/visibility gate: a receiver despawn
        // resets animated promotion immediately, so no stale `(1 - w)` compose
        // factor or cache key survives.
        let mut promoted_baked_has_shadow_receiver = vec![false; candidate_count];
        {
            let full = self.full_mut();
            let level = full
                .level
                .as_mut()
                .expect("a level-gated renderer path requires an active level set");
            // Fixed within the frame — build the source→level reverse lookup once
            // so each candidate's brightness read is O(1) instead of scanning
            // `level_light_source_indices`.
            let level_light_index_lookup =
                build_level_light_index_lookup(&level.level_light_source_indices);
            // The bridge has already uploaded this frame's dynamic prefix.
            // Refresh shadow projections and reachability from those exact
            // records before ranking; promoted baked candidates stay authored.
            for (i, light) in level.shadow_candidate_lights.iter_mut().enumerate() {
                if shadow_candidate_is_promoted_baked(
                    &level.shadow_candidate_selection_indices,
                    &level.shadow_candidate_animated_baked_indices,
                    i,
                ) {
                    continue;
                }
                let source = level.shadow_candidate_source_indices[i];
                let Some(level_index) = level_light_index_lookup.get(source).copied().flatten()
                else {
                    continue;
                };
                let offset = level_index * GPU_LIGHT_SIZE;
                if let Some(record) = level
                    .last_lights_upload
                    .get(offset..offset + GPU_LIGHT_SIZE)
                {
                    refresh_shadow_candidate_from_upload(light, record);
                }
                let influence_offset = level_index * LIGHT_INFLUENCE_SIZE;
                if let (Some(influence), Some(record)) = (
                    level.shadow_candidate_influences.get_mut(i),
                    level
                        .last_influence_upload
                        .get(influence_offset..influence_offset + LIGHT_INFLUENCE_SIZE),
                ) {
                    influence.center = Vec3::new(
                        read_light_float(record, 0),
                        read_light_float(record, 4),
                        read_light_float(record, 8),
                    );
                    influence.radius = read_light_float(record, 12);
                }
            }
            for (i, light) in level.shadow_candidate_lights.iter().enumerate() {
                if level
                    .shadow_candidate_animated_baked_indices
                    .get(i)
                    .and_then(|index| *index)
                    .is_some_and(|index| index >= MAX_ANIMATED_BAKED_LIGHTS)
                {
                    // Pass B has no compose-weight entry for this raw roster
                    // row. It must remain fully baked and may not consume a
                    // shared pool slot that could produce a forward-only term.
                    continue;
                }
                let is_promoted_baked = shadow_candidate_is_promoted_baked(
                    &level.shadow_candidate_selection_indices,
                    &level.shadow_candidate_animated_baked_indices,
                    i,
                );
                if is_promoted_baked {
                    let has_shadow_mesh = selected_static_light_has_shadow_entity(
                        light,
                        level.shadow_candidate_influences.get(i),
                        promotion_mesh_frame_plan,
                    );
                    let has_shadow_mover = selected_static_light_has_mover_occluder(
                        light,
                        level.shadow_candidate_influences.get(i),
                        &full.mover_occluder_aabbs,
                    );
                    promoted_baked_has_shadow_receiver[i] = has_shadow_mesh || has_shadow_mover;
                    if !has_shadow_mesh && !has_shadow_mover {
                        continue;
                    }
                }
                let reaches_view = shadow_candidate_reaches_visible_cell(
                    light,
                    level.shadow_candidate_influences.get(i),
                    reachable_cell_aabbs,
                );
                let reaches_mirror_only = !reaches_view
                    && mirror_present
                    && shadow_candidate_reaches_visible_cell(
                        light,
                        level.shadow_candidate_influences.get(i),
                        &mirror_reach,
                    );
                if !reaches_view && !reaches_mirror_only {
                    continue;
                }
                // Dynamic and animated-baked candidates intentionally read
                // different keyed channels. The latter must never fall through
                // to a dynamic-tier default of 1.0: it has no `level_lights`
                // entry, and its window max is the actual promotion signal.
                let b = candidate_gate_brightness(
                    &level.shadow_candidate_source_indices,
                    &level.shadow_candidate_animated_baked_indices,
                    i,
                    &level_light_index_lookup,
                    effective_brightness,
                    animated_window_brightness,
                );
                if b < BRIGHTNESS_SUPPRESSION_THRESHOLD {
                    continue;
                }
                visible_lights[i] = true;
                mirror_only_lights[i] = reaches_mirror_only;
            }
        }
        self.level_mut().mirror_lighting.return_reach(mirror_reach);
        // Last frame's mirror-only seats: the incumbency rank input.
        let mut held_mirror_only = std::mem::take(&mut self.level_mut().mirror_lighting.held);
        let admission = AdmissionTags {
            mirror_present,
            mirror_only: &mirror_only_lights,
            held_mirror_only: &held_mirror_only,
        };

        let frame_dt = {
            let full = self.full_mut();
            let level = full
                .level
                .as_mut()
                .expect("a level-gated renderer path requires an active level set");
            let previous = level.promoted_baked_last_update_time.replace(now_seconds);
            promotion_frame_dt(
                previous.map(|t| (now_seconds - t).clamp(0.0, 0.25) as f32),
                std::mem::take(&mut level.promotions_start_whole),
            )
        };
        let promotion_candidate_lookup = {
            let full = self.full();
            let level = full
                .level
                .as_ref()
                .expect("a level-gated renderer path requires an active level set");
            build_promotion_candidate_lookup(
                &level.shadow_candidate_selection_indices,
                &level.shadow_candidate_animated_baked_indices,
                level.promoted_static_states.len(),
                level.promoted_animated_states.len(),
            )
        };
        {
            let full = self.full_mut();
            let level = full
                .level
                .as_mut()
                .expect("a level-gated renderer path requires an active level set");
            release_promoted_baked_incumbents_before_ranking(
                &mut level.promoted_static_states,
                &mut level.promoted_animated_states,
                &promotion_candidate_lookup,
                &visible_lights,
                &promoted_baked_has_shadow_receiver,
                frame_dt,
            );
        }

        let mut slot_assignment = assign_shadow_pool_slots_with_promoted_baked(
            ShadowRankingState::of(
                &self.full().spot_shadow_pool,
                self.full().cube_shadow_pool.as_ref(),
                self.level(),
                PromotedShadowPoolKind::Spot,
            ),
            ShadowPoolSlotAssignmentInputs {
                pool_kind: PromotedShadowPoolKind::Spot,
                camera_position,
                camera_near_clip,
                eligible_lights: &visible_lights,
                capacity: crate::lighting::spot_shadow::SHADOW_POOL_SIZE,
                promoted_cap: MAX_PROMOTED_SPOT,
                promotion_candidate_lookup: &promotion_candidate_lookup,
                admission,
            },
        );

        // Rank point candidates, including promoted animated-baked lights, into
        // the cube pool and upload their per-face matrices. Returns the
        // candidate-indexed assignment (empty when the pool is disabled),
        // which is patched into the light buffer below alongside spot slots.
        let stride = self.full().shadow_vs_stride as usize;
        let mut cube_slot_assignment = self.update_cube_light_slots(
            camera_position,
            camera_near_clip,
            &visible_lights,
            stride,
            &promotion_candidate_lookup,
            admission,
        );
        self.update_promoted_baked_weights_and_records(
            &slot_assignment,
            &cube_slot_assignment,
            &visible_lights,
            &promoted_baked_has_shadow_receiver,
            camera_position,
            camera_near_clip,
            frame_dt,
            &promotion_candidate_lookup,
        );
        {
            let full = self.full();
            let level = full
                .level
                .as_ref()
                .expect("a level-gated renderer path requires an active level set");
            clear_zero_weight_promoted_assignments(
                &level.shadow_candidate_selection_indices,
                &level.promoted_static_weights,
                &level.shadow_candidate_animated_baked_indices,
                &level.promoted_animated_states,
                &mut slot_assignment,
            );
            clear_zero_weight_promoted_assignments(
                &level.shadow_candidate_selection_indices,
                &level.promoted_static_weights,
                &level.shadow_candidate_animated_baked_indices,
                &level.promoted_animated_states,
                &mut cube_slot_assignment,
            );
        }
        // This frame's mirror-only seats, from the final assignments.
        update_held_as_mirror_only(
            &slot_assignment,
            &cube_slot_assignment,
            &visible_lights,
            &mirror_only_lights,
            &mut held_mirror_only,
        );
        let mirror_view_differs = held_mirror_only.iter().any(|&held| held);
        {
            let full = self.full_mut();
            let level = full
                .level
                .as_mut()
                .expect("a level-gated renderer path requires an active level set");
            level.mirror_lighting.tags = mirror_only_lights;
            level.mirror_lighting.held = held_mirror_only;
            let spot = pool_occupancy(
                &slot_assignment,
                crate::lighting::spot_shadow::SHADOW_POOL_SIZE,
                level,
                &level.mirror_lighting.held,
            );
            let cube = pool_occupancy(
                &cube_slot_assignment,
                if full.cube_shadow_pool.is_some() {
                    crate::lighting::cube_shadow::CUBE_COUNT
                } else {
                    0
                },
                level,
                &level.mirror_lighting.held,
            );
            level.mirror_lighting.set_pool_occupancy(spot, cube);
            level.mirror_lighting.report(now_seconds);
            full.mesh_pass.set_mirror_light_records(mirror_view_differs);
            full.kinematic_brush
                .set_mirror_light_records(mirror_view_differs);
        }
        {
            // Capture pins the already-assigned state before either arm is
            // packed: Pass B reads `(1 - w)` and the handoff compose reads the
            // selected-static weight buffer from this state, while the light
            // upload below writes forward `color * w` and the matching slot.
            // Ranking and cache/slot lifecycles retain their natural result,
            // and the next frame restores the natural weight before its own
            // lifecycle step; windowed frames always supply an empty slice.
            let Self { queue, full, .. } = self;
            let level = full
                .as_mut()
                .expect("renderer full-init must complete before full-ready paths run")
                .level
                .as_mut()
                .expect("a level-gated renderer path requires an active level set");
            if apply_capture_promotion_weights(
                CapturePromotionTargets::of(level),
                capture_promotion_weights,
            )? {
                // The natural weights were uploaded with the records above.
                upload_promoted_static_weights(queue, level);
            }
        }
        if !cube_slot_assignment.is_empty()
            && let Some(pool) = self.full_mut().cube_shadow_pool.as_mut()
        {
            let mut live_slots = [false; crate::lighting::cube_shadow::CUBE_COUNT];
            for &slot in &cube_slot_assignment {
                if slot != postretro_lighting::NO_SHADOW_SLOT
                    && let Some(live) = live_slots.get_mut(slot as usize)
                {
                    *live = true;
                }
            }
            for (slot, live) in live_slots.iter().copied().enumerate() {
                if live {
                    continue;
                }
                pool.slot_entity_eligible[slot] = false;
                for face in 0..crate::lighting::cube_shadow::CUBE_FACES {
                    let layer =
                        crate::lighting::cube_shadow::CubeShadowPool::face_layer(slot as u32, face);
                    pool.face_matrices[layer] = None;
                }
            }
            pool.slot_assignment = cube_slot_assignment.clone();
        }

        // The GPU lights buffer is keyed on `level_lights`. Translate slot
        // assignments from candidate-index space into `level_lights`-index
        // space via each light's original full level-light index. This keeps
        // duplicate dynamic lights with identical origin/type independent.
        //
        // The main view's records drop every mirror-only light's slot, so the
        // main passes shade it exactly as with no slot; the mirror's copy
        // keeps them (built below only while one is held, in buffers it
        // reuses across frames).
        let mut level_slots = Vec::new();
        let mut level_cube_slots = Vec::new();
        {
            let full = self.full();
            let level = full
                .level
                .as_ref()
                .expect("a level-gated renderer path requires an active level set");
            let held = &level.mirror_lighting.held;
            fill_level_slots(level, &slot_assignment, held, &mut level_slots);
            fill_level_slots(level, &cube_slot_assignment, held, &mut level_cube_slots);
        }

        // Patch the per-light spot AND cube shadow-slot fields onto the CPU
        // mirror of the light buffer, then re-upload only if a slot changed. The
        // mirror holds whatever was last uploaded — the animated bridge's base
        // bytes once it has run, otherwise this fn's static pack. Patching
        // (rather than re-packing static `level_lights`) is what lets the slots
        // and the bridge's animated base data coexist: the two writers share one
        // buffer, so a full re-pack here would clobber the animation, and the
        // bridge's sentinel slot would clobber the shadow. The spot slot rides
        // `cone_angles_and_pad.z` and the cube slot rides `.w` — disjoint bytes,
        // so the two patches compose. See `upload_bridge_lights`.
        let Self { queue, full, .. } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let level = full
            .level
            .as_mut()
            .expect("a level-gated renderer path requires an active level set");
        let mut scratch = std::mem::take(&mut level.lights_pack_scratch);
        if mirror_view_differs {
            // Built before the main upload: both start from the same base.
            let mut mirror = std::mem::take(&mut level.mirror_lighting.scratch);
            let mut mirror_spot = std::mem::take(&mut level.mirror_lighting.spot_level_slots);
            let mut mirror_cube = std::mem::take(&mut level.mirror_lighting.cube_level_slots);
            fill_level_slots(level, &slot_assignment, &[], &mut mirror_spot);
            fill_level_slots(level, &cube_slot_assignment, &[], &mut mirror_cube);
            build_count_split_light_upload(level, &mirror_spot, &mirror_cube, &mut mirror);
            level.mirror_lighting.scratch = mirror;
            level.mirror_lighting.spot_level_slots = mirror_spot;
            level.mirror_lighting.cube_level_slots = mirror_cube;
        }
        build_count_split_light_upload(level, &level_slots, &level_cube_slots, &mut scratch);
        if mirror_view_differs {
            clear_mirror_only_promoted_slots(
                &mut scratch,
                level,
                &promotion_candidate_lookup,
                &level.mirror_lighting.held,
            );
        }
        if scratch != level.last_lights_upload {
            queue.write_buffer(&level.lights_buffer, 0, &scratch);
            level.last_lights_upload.clear();
            level.last_lights_upload.extend_from_slice(&scratch);
        }
        level.lights_pack_scratch = scratch;
        level
            .mirror_lighting
            .finish_light_records(queue, mirror_view_differs);

        // The bridge owns the complete dynamic prefix plus one raw section-45
        // influence per animated-baked tail record. Selected-static promotion
        // appends after both. A promoted animated record also needs its raw
        // metadata cache-layer prefix, so every surviving cache record enters
        // this combined re-upload.
        // The `entity_shadow_light_influences` vector is raw-length N and
        // index-parallel to the selection index, so `[selection_index]` is a
        // direct aligned lookup for every promoted record.
        if !level.promoted_baked_records.is_empty() {
            debug_assert_eq!(
                level.entity_shadow_light_influences.len(),
                level.promoted_static_states.len(),
                "selected-static influence vector must be raw-length N, index-parallel to selection index",
            );
            let mut influence_bytes = std::mem::take(&mut level.influence_pack_scratch);
            influence_bytes.clear();
            let dynamic_bytes = level.light_count as usize * 16;
            let forward_prefix_bytes =
                dynamic_bytes + level.animated_baked_light_count * LIGHT_INFLUENCE_SIZE;
            if level.last_influence_upload.len() >= forward_prefix_bytes {
                influence_bytes
                    .extend_from_slice(&level.last_influence_upload[..forward_prefix_bytes]);
            } else {
                influence::pack_influence_into(&mut influence_bytes, &level.level_light_influences);
                influence_bytes.resize(dynamic_bytes, 0);
                influence_bytes.resize(forward_prefix_bytes, 0);
            }
            for record in level
                .promoted_baked_records
                .iter()
                .filter(|record| record.source.selected_static_index().is_some())
            {
                let selection_index = record
                    .source
                    .selected_static_index()
                    .expect("selected-static record filter");
                let influence = &level.entity_shadow_light_influences[selection_index];
                influence::pack_influence_into(
                    &mut influence_bytes,
                    std::slice::from_ref(influence),
                );
            }
            shadowmask::pack_forward_shadowmask_metadata(
                level.animated_baked_light_count,
                &level.promoted_baked_records,
                &level.promoted_baked_cache_layers,
                &level.entity_shadow_spec_light_indices,
                &mut level.forward_shadowmask_metadata_scratch,
            );
            influence_bytes.extend_from_slice(&level.forward_shadowmask_metadata_scratch);
            if influence_bytes.is_empty() {
                influence_bytes.resize(16, 0);
            }
            queue.write_buffer(&level.influence_buffer, 0, &influence_bytes);
            level.influence_pack_scratch = influence_bytes;
        }
        queue.write_buffer(
            &full.uniform_buffer,
            TOTAL_LIGHT_COUNT_OFFSET,
            &level.total_light_count.to_ne_bytes(),
        );

        // Upload slot matrices to both fragment-side storage (group 5 binding 2)
        // and vertex-side dynamic-offset uniform buffer. Matrices come from
        // the candidate list — that's the index space `slot_assignment` is
        // keyed on.
        const MAT_BYTES: usize = 64;
        let mut fragment_matrices =
            vec![0u8; MAT_BYTES * crate::lighting::spot_shadow::SHADOW_POOL_SIZE];
        let mut vertex_uniforms =
            vec![0u8; stride * crate::lighting::spot_shadow::SHADOW_POOL_SIZE];
        // Reset the per-slot cone-matrix stash; reoccupied slots overwrite, the
        // rest stay `None` so the shadow-depth loop skips them this frame. The
        // entity-occluder gate resets to `false` in lockstep.
        full.spot_shadow_pool.slot_cone_matrices =
            [None; crate::lighting::spot_shadow::SHADOW_POOL_SIZE];
        full.spot_shadow_pool.slot_entity_eligible =
            [false; crate::lighting::spot_shadow::SHADOW_POOL_SIZE];
        for (light_idx, &slot) in slot_assignment.iter().enumerate() {
            if slot == crate::lighting::spot_shadow::NO_SHADOW_SLOT {
                continue;
            }
            let candidate = &level.shadow_candidate_lights[light_idx];
            let m = postretro_lighting::light_space_matrix(candidate);
            // Stash the SAME light-space matrix uploaded to bind-group-5 below —
            // the shadow-depth render loop reads it to build this slot's cone
            // cull frustum planes (one source of truth, no recomputation).
            full.spot_shadow_pool.slot_cone_matrices[slot as usize] = Some(m);
            // Record whether this slot's occupant renders entity occluders. The
            // shadow-depth loop draws skinned meshes and rigid movers into the slot only when
            // this is set; an ineligible (e.g. toggle-off dynamic) slot keeps its
            // world shadow but draws none.
            let promoted_baked = shadow_candidate_is_promoted_baked(
                &level.shadow_candidate_selection_indices,
                &level.shadow_candidate_animated_baked_indices,
                light_idx,
            );
            full.spot_shadow_pool.slot_entity_eligible[slot as usize] =
                postretro_lighting::entity_occluder_eligible(candidate, promoted_baked);
            let cols = m.to_cols_array();
            let mut bytes = [0u8; MAT_BYTES];
            for (i, v) in cols.iter().enumerate() {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
            }
            let slot_usize = slot as usize;
            fragment_matrices[slot_usize * MAT_BYTES..(slot_usize + 1) * MAT_BYTES]
                .copy_from_slice(&bytes);
            vertex_uniforms[slot_usize * stride..slot_usize * stride + MAT_BYTES]
                .copy_from_slice(&bytes);
        }
        queue.write_buffer(
            &full.spot_shadow_pool.textures.matrices_buffer,
            0,
            &fragment_matrices,
        );
        queue.write_buffer(&full.shadow_vs_uniform_buffer, 0, &vertex_uniforms);

        full.spot_shadow_pool.slot_assignment = slot_assignment;

        // Dynamic-tier cache planning follows the existing rank result, but its
        // key is the source identity plus the current uploaded projection, never the
        // pool slot. Build the per-slot channel from scratch every frame so a
        // retained layer cannot leak through a slot that was vacated or
        // re-tenanted this frame.
        use crate::lighting::cube_shadow::{CUBE_COUNT, CUBE_FACES, CubeShadowPool};
        use crate::lighting::spot_shadow::{NO_SHADOW_SLOT, SHADOW_POOL_SIZE};
        // Main-view slots feed the cache first: it hands out free layers in
        // input order, so a light only the mirror holds never takes a free
        // layer ahead of a main-view light. Order picks layers, never pixels.
        let held = &level.mirror_lighting.held;
        let mirror_held =
            |candidate_index: usize| held.get(candidate_index).copied().unwrap_or(false);
        let cache_input = |candidate_index: usize, slot: u32, mirror_pass: bool| {
            slot != NO_SHADOW_SLOT
                && mirror_held(candidate_index) == mirror_pass
                && !shadow_candidate_is_promoted_baked(
                    &level.shadow_candidate_selection_indices,
                    &level.shadow_candidate_animated_baked_indices,
                    candidate_index,
                )
        };
        let mut spot_inputs = [(0, 0, Mat4::IDENTITY); SHADOW_POOL_SIZE];
        let mut spot_count = 0;
        for mirror_pass in [false, true] {
            for (candidate_index, &slot) in full.spot_shadow_pool.slot_assignment.iter().enumerate()
            {
                if !cache_input(candidate_index, slot, mirror_pass) {
                    continue;
                }
                if let Some(matrix) = full.spot_shadow_pool.slot_cone_matrices[slot as usize] {
                    spot_inputs[spot_count] = (
                        slot,
                        level.shadow_candidate_source_indices[candidate_index],
                        matrix,
                    );
                    spot_count += 1;
                }
            }
        }
        let mut cube_inputs = [(0, 0, [Mat4::IDENTITY; CUBE_FACES]); CUBE_COUNT];
        let mut cube_count = 0;
        if let Some(pool) = &full.cube_shadow_pool {
            for mirror_pass in [false, true] {
                for (candidate_index, &slot) in pool.slot_assignment.iter().enumerate() {
                    if !cache_input(candidate_index, slot, mirror_pass) {
                        continue;
                    }
                    let mut matrices = [Mat4::IDENTITY; CUBE_FACES];
                    let mut complete = true;
                    for (face, matrix) in matrices.iter_mut().enumerate() {
                        if let Some(live) =
                            pool.face_matrices[CubeShadowPool::face_layer(slot, face)]
                        {
                            *matrix = live;
                        } else {
                            complete = false;
                            break;
                        }
                    }
                    if complete {
                        cube_inputs[cube_count] = (
                            slot,
                            level.shadow_candidate_source_indices[candidate_index],
                            matrices,
                        );
                        cube_count += 1;
                    }
                }
            }
        }
        let plan = full
            .dynamic_depth_cache
            .state
            .plan_frame(&spot_inputs[..spot_count], &cube_inputs[..cube_count]);
        full.dynamic_depth_cache_frame_plan = plan;
        Ok(())
    }

    /// Env-gated shadow-pipeline diagnostics (`POSTRETRO_SHADOW_DEBUG=1`).
    ///
    /// READ-ONLY: logs the per-frame shadow decisions so a non-author can watch
    /// which one flips as the camera pitches down until an entity shadow vanishes.
    /// It changes no culling/selection state — it re-reads the values
    /// `update_dynamic_light_slots` just computed (the pool's `slot_assignment`,
    /// the candidate lights, the dynamic `effective_brightness`, animated
    /// lookahead brightness, and the mesh visibility split) and renders them
    /// human-readable.
    ///
    /// Throttled: emits the full per-light table only when the decision
    /// fingerprint changes (spot/cube slot occupancy or the mesh visibility split),
    /// plus a heartbeat every ~120 frames, so normal play with the flag on still
    /// stays quiet between transitions. Off by default → zero overhead.
    ///
    /// Field guide (match these against the symptom):
    /// - `pitch` / `fwd` — camera look direction; `pitch` negative = looking down.
    /// - `cell` / `vis_cells` — camera cell + portal-reachable
    ///   (fog/light-reachable) cells, or `fallback_all_active` when the reachable
    ///   AABB list is empty and every cell-assigned light stays eligible.
    ///   `vis_cells` shrinking on pitch-down used to drop lights via the old
    ///   own-cell gate; the fix decouples eligibility from it (see `reach` below).
    /// - Per light `Lk`: `pos`, `range`, `dyn`, `cell`, `cell_ok` (legacy: its own
    ///   cell is in the portal-reachable set — NO LONGER the eligibility criterion,
    ///   kept for diagnosis), `reach` (THE criterion: its runtime
    ///   `LightInfluence` sphere reaches a fog/light-reachable cell), `bright`
    ///   (dynamic current effective brightness, or animated-baked lookahead
    ///   promotion-gate brightness), `elig`
    ///   (passed
    ///   the reach+brightness gate feeding the spot/point shadow rankers), and
    ///   `slot` (assigned SPOT shadow slot or `NONE:<reason>`) plus `cube`
    ///   (assigned POINT cube shadow slot or `NONE:<reason>` — closes the prior
    ///   blind spot where point lights only ever showed `NONE:not_spot`). NOTE
    ///   these read candidates refreshed from the current dynamic GPU upload.
    /// - `casters`: `forward` vs `non_forward` collected mesh draw inputs.
    ///   `non_forward` includes explicit dynamic `shadowOnly` casters and the
    ///   broader promoted-baked shadow-relevance set; `forward` is a mesh-pass
    ///   classification, not a raw PVS count.
    /// - `admission:` — the frame's admissions by rank (`[Admission]`'s
    ///   segment): mesh-cap main and mirror-only counts with what the cap
    ///   dropped of each, then each shadow pool as `main+mirror_only/capacity`
    ///   with its promoted part. Mirror-only seats are lights only the planar
    ///   mirror reaches (`rendering_pipeline.md` §7.3a, Pool rank).
    #[allow(clippy::too_many_arguments)] // Mirrors the shadow-slot diagnostics inputs.
    pub(super) fn emit_shadow_debug(
        &mut self,
        view_proj: Mat4,
        visible: &VisibleCells,
        light_reachable_cell_mask: &[bool],
        reachable_cell_aabbs: &[(Vec3, Vec3)],
        effective_brightness: &[f32],
        animated_window_brightness: &[f32],
        camera_cell: Option<u32>,
    ) {
        use crate::lighting::spot_shadow::NO_SHADOW_SLOT;
        use postretro_level_loader::LightType;

        const BRIGHTNESS_SUPPRESSION_THRESHOLD: f32 = 0.01;
        let f = self.full().debug_frame;

        // Camera forward = -Z row of the view matrix recovered from view_proj is
        // awkward; instead read the cached eye + derive a forward proxy from the
        // inverse view-projection (project a point down the -Z clip axis). Cheap
        // and only runs under the flag.
        let eye = self.full().last_camera_position;
        let inv = view_proj.inverse();
        let near_pt = inv.project_point3(glam::Vec3::new(0.0, 0.0, 0.0));
        let far_pt = inv.project_point3(glam::Vec3::new(0.0, 0.0, 1.0));
        let fwd = (far_pt - near_pt).normalize_or_zero();
        let pitch_deg = fwd.y.clamp(-1.0, 1.0).asin().to_degrees();

        let reachable_cell_count = light_reachable_cell_mask.iter().filter(|&&b| b).count();
        let vis_cells = if reachable_cell_aabbs.is_empty() {
            let mode = match visible {
                VisibleCells::DrawAll => "draw_all",
                VisibleCells::Culled(_) => "culled_empty",
            };
            format!("fallback_all_active({mode},mask={reachable_cell_count})")
        } else {
            reachable_cell_count.to_string()
        };

        // Per-candidate-light shadow status. Mirrors the eligibility logic in
        // `update_dynamic_light_slots` WITHOUT mutating anything — pure read.
        let mut slot_occupancy: u128 = 0;
        let mut cube_occupancy: u128 = 0;
        // Pool-saturation tallies (read-only): how many candidates passed the
        // reach/eligibility gate per pool, and how many of those were dropped
        // by ranking because the pool was full (the over-inclusion signal from
        // the looser shadow-eligibility gate, commit 3fef618).
        let mut elig_spot: usize = 0;
        let mut elig_cube: usize = 0;
        let mut spot_overflow: usize = 0;
        let mut cube_overflow: usize = 0;
        let mut light_lines: Vec<String> = Vec::new();
        // Fixed within the frame — build the source→level reverse lookup once so
        // the per-light brightness read is O(1).
        let level_light_index_lookup =
            build_level_light_index_lookup(&self.level().level_light_source_indices);
        for (i, light) in self.level().shadow_candidate_lights.iter().enumerate() {
            // Legacy own-cell-PVS membership (no longer the gate; kept so a reader
            // can SEE it diverge from `reach` — the whole point of the fix).
            let cell_ok = if light.cell_index == ALPHA_LIGHT_LEAF_UNASSIGNED {
                false
            } else if light_reachable_cell_mask.is_empty() {
                true
            } else {
                let cell = light.cell_index as usize;
                cell < light_reachable_cell_mask.len() && light_reachable_cell_mask[cell]
            };
            // THE eligibility criterion: runtime influence sphere reaches a
            // fog/light-reachable cell. Mirrors `update_dynamic_light_slots`
            // for main-view reach only (pure read): a seated light only the
            // planar mirror reaches shows `slot=`, an unseated one
            // `NONE:no_reach_to_view`.
            let reach = shadow_candidate_reaches_visible_cell(
                light,
                self.level().shadow_candidate_influences.get(i),
                reachable_cell_aabbs,
            );
            let bright = candidate_gate_brightness(
                &self.level().shadow_candidate_source_indices,
                &self.level().shadow_candidate_animated_baked_indices,
                i,
                &level_light_index_lookup,
                effective_brightness,
                animated_window_brightness,
            );
            let is_spot = light.light_type == LightType::Spot;
            let is_point = light.light_type == LightType::Point;
            let elig = reach && bright >= BRIGHTNESS_SUPPRESSION_THRESHOLD;

            // SPOT slot assigned to this candidate (slot_assignment is
            // candidate-indexed). Reason codes explain a NONE.
            let slot = self
                .full()
                .spot_shadow_pool
                .slot_assignment
                .get(i)
                .copied()
                .unwrap_or(NO_SHADOW_SLOT);
            let slot_str = if slot != NO_SHADOW_SLOT {
                if (slot as usize) < 128 {
                    slot_occupancy |= 1u128 << slot;
                }
                format!("slot={slot}")
            } else if !light.is_dynamic {
                "NONE:baked".to_string()
            } else if !is_spot {
                "NONE:not_spot".to_string()
            } else if !reach {
                "NONE:no_reach_to_view".to_string()
            } else if bright < BRIGHTNESS_SUPPRESSION_THRESHOLD {
                "NONE:dark".to_string()
            } else {
                spot_overflow += 1;
                "NONE:pool_overflow_or_unranked".to_string()
            };
            // A spot that passed the gate is an eligible candidate for the spot
            // pool whether or not it won a slot.
            if elig && is_spot {
                elig_spot += 1;
            }

            // CUBE (point-light) slot — closes the prior blind spot. The cube
            // pool's `slot_assignment` is candidate-indexed (same as spot).
            // `None` pool = adapter lacks CUBE_ARRAY_TEXTURES (point shadows off).
            let cube_str = match self.full().cube_shadow_pool.as_ref() {
                None if is_point => "NONE:cube_pool_off".to_string(),
                None => "NONE:not_point".to_string(),
                Some(pool) => {
                    let cslot = pool
                        .slot_assignment
                        .get(i)
                        .copied()
                        .unwrap_or(NO_SHADOW_SLOT);
                    if cslot != NO_SHADOW_SLOT {
                        if (cslot as usize) < 128 {
                            cube_occupancy |= 1u128 << cslot;
                        }
                        let promoted_baked = shadow_candidate_is_promoted_baked(
                            &self.level().shadow_candidate_selection_indices,
                            &self.level().shadow_candidate_animated_baked_indices,
                            i,
                        );
                        let ent_ok =
                            postretro_lighting::entity_occluder_eligible(light, promoted_baked);
                        format!("cube={cslot}{}", if ent_ok { "" } else { "(no_ent)" })
                    } else if !light.is_dynamic {
                        "NONE:baked".to_string()
                    } else if !is_point {
                        "NONE:not_point".to_string()
                    } else if !reach {
                        "NONE:no_reach_to_view".to_string()
                    } else if bright < BRIGHTNESS_SUPPRESSION_THRESHOLD {
                        "NONE:dark".to_string()
                    } else {
                        cube_overflow += 1;
                        "NONE:pool_overflow_or_unranked".to_string()
                    }
                }
            };
            // A point light that passed the gate is an eligible candidate for the
            // cube pool (only counted when the pool exists; with the pool off the
            // reason is `cube_pool_off`, not overflow).
            if elig && is_point && self.full().cube_shadow_pool.is_some() {
                elig_cube += 1;
            }

            light_lines.push(format!(
                "L{i}[pos({:.0},{:.0},{:.0}) range={:.0} dyn={} ent={} cell={} cell_ok={} reach={} bright={:.2} elig={} {} {}]",
                light.origin[0],
                light.origin[1],
                light.origin[2],
                light.falloff_range,
                light.is_dynamic as u8,
                light.casts_entity_shadows as u8,
                light.cell_index as i64,
                cell_ok as u8,
                reach as u8,
                bright,
                elig as u8,
                slot_str,
                cube_str,
            ));
        }

        // Mesh presentation split. Non-forward inputs include explicit
        // shadow-only casters and the broader promoted-baked relevance set;
        // `forward_visible` intentionally is not a raw PVS signal.
        let forward_visible = self
            .full()
            .mesh_draws
            .iter()
            .filter(|m| m.forward_visible)
            .count() as u32;
        let non_forward = self
            .full()
            .mesh_draws
            .iter()
            .filter(|m| !m.forward_visible)
            .count() as u32;

        // Throttle: emit on a decision change, plus a ~2s heartbeat. Spot and
        // cube occupancy are carried as separate fields (not XOR-folded) so a
        // POINT-light slot flip (the path that most likely casts the monster
        // shadows) always triggers a re-emit and can never XOR-cancel against a
        // simultaneous spot flip.
        let fingerprint = (slot_occupancy, cube_occupancy, forward_visible, non_forward);
        let heartbeat = f.is_multiple_of(120);
        if fingerprint == self.full().shadow_debug_prev && !heartbeat {
            return;
        }
        let changed = fingerprint != self.full().shadow_debug_prev;
        self.full_mut().shadow_debug_prev = fingerprint;

        let cell_str = camera_cell
            .map(|l| l.to_string())
            .unwrap_or_else(|| "?".to_string());
        // Compact pool-saturation summary. `spot_overflow`/`cube_overflow` are
        // THE over-inclusion signal: > 0 means more lights cleared the reach gate
        // than the capped pool can shadow, so some were dropped by ranking.
        let spot_used = slot_occupancy.count_ones() as usize;
        let cube_used = cube_occupancy.count_ones() as usize;
        let cube_pool_size = if self.full().cube_shadow_pool.is_some() {
            crate::lighting::cube_shadow::CUBE_COUNT
        } else {
            0
        };
        let admission =
            super::renderer_mirror_lights::describe(&self.level().mirror_lighting.occupancy());
        log::info!(
            "[shadow_dbg f={f}{}] cam: pitch={:.1}deg fwd({:.2},{:.2},{:.2}) eye({:.0},{:.0},{:.0}) cell={cell_str} vis_cells={vis_cells} | pools: spot={spot_used}/{} cube={cube_used}/{cube_pool_size} elig_spot={elig_spot} elig_cube={elig_cube} spot_overflow={spot_overflow} cube_overflow={cube_overflow} | casters: forward={forward_visible} non_forward={non_forward} total={} | occupied_spot_slots={} occupied_cube_slots={} | admission: {admission} | lights[{}]: {}",
            if changed { " CHANGED" } else { " (hb)" },
            pitch_deg,
            fwd.x,
            fwd.y,
            fwd.z,
            eye.x,
            eye.y,
            eye.z,
            crate::lighting::spot_shadow::SHADOW_POOL_SIZE,
            self.full().mesh_draws.len(),
            slot_occupancy.count_ones(),
            cube_occupancy.count_ones(),
            light_lines.len(),
            light_lines.join(" "),
        );
    }

    /// Rank dynamic POINT lights into the cube pool and write each occupied
    /// slot's 6 per-face light-space matrices into the cube VS uniform buffer.
    /// Returns the candidate-indexed cube slot assignment so the caller can
    /// patch each point light's cube slot into the forward light buffer
    /// (`cone_angles_and_pad.w`). An EMPTY return means the pool is disabled
    /// (adapter lacks `CUBE_ARRAY_TEXTURES`) — every point light then keeps the
    /// sentinel and does unshadowed attenuation.
    ///
    /// Shares the spot path's per-light eligibility (`visible_lights`) and the
    /// SHARED scoring/drop ranking core, so cube and spot slot assignment cannot
    /// drift. Cube faces render WORLD geometry (each face's CPU reach, mirroring
    /// the spot depth pass) plus entity occluders; `slot_entity_eligible` gates
    /// only the entity draw, exactly like the spot path's per-slot entity gate.
    ///
    /// Every ranked slot's faces get matrices — occupancy is independent of
    /// `entity_occluder_eligible`. Each occupied face receives a Clear(1.0) +
    /// world-depth baseline every frame (the invariant that makes it safe for
    /// the shader to sample any ranked slot), so the returned assignment is the
    /// raw rank with no shader-facing masking.
    fn update_cube_light_slots(
        &mut self,
        camera_position: Vec3,
        camera_near_clip: f32,
        visible_lights: &[bool],
        stride: usize,
        promotion_candidate_lookup: &PromotionCandidateLookup,
        admission: AdmissionTags<'_>,
    ) -> Vec<u32> {
        use crate::lighting::cube_shadow;

        let Self { queue, full, .. } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let level = full
            .level
            .as_mut()
            .expect("a level-gated renderer path requires an active level set");

        if full.cube_shadow_pool.is_none() {
            return Vec::new();
        }

        let slot_assignment = assign_shadow_pool_slots_with_promoted_baked(
            ShadowRankingState::of(
                &full.spot_shadow_pool,
                full.cube_shadow_pool.as_ref(),
                level,
                PromotedShadowPoolKind::Cube,
            ),
            ShadowPoolSlotAssignmentInputs {
                pool_kind: PromotedShadowPoolKind::Cube,
                camera_position,
                camera_near_clip,
                eligible_lights: visible_lights,
                capacity: cube_shadow::CUBE_COUNT,
                promoted_cap: MAX_PROMOTED_CUBE,
                promotion_candidate_lookup,
                admission,
            },
        );

        let pool = full
            .cube_shadow_pool
            .as_mut()
            .expect("cube pool presence checked above");

        // Reset per-face matrices + per-slot entity gate; reoccupied faces
        // overwrite, the rest stay `None`/`false` so the render loop skips them.
        let face_count = cube_shadow::CUBE_COUNT * cube_shadow::CUBE_FACES;
        for m in pool.face_matrices.iter_mut() {
            *m = None;
        }
        for e in pool.slot_entity_eligible.iter_mut() {
            *e = false;
        }

        let mut vertex_uniforms = vec![0u8; stride * face_count];
        for (light_idx, &slot) in slot_assignment.iter().enumerate() {
            if slot == crate::lighting::spot_shadow::NO_SHADOW_SLOT {
                continue;
            }
            let candidate = &level.shadow_candidate_lights[light_idx];
            // EVERY ranked slot gets face matrices: the depth loop clears each
            // occupied face to the far plane and gives it world depth every
            // frame — drawn from its reach, or copied from a warm cache layer —
            // so the shader may sample any ranked slot.
            // `slot_entity_eligible` gates only whether skinned ENTITY
            // occluders are additionally drawn into the faces — the same
            // occluder split as the spot path.
            let promoted_baked = shadow_candidate_is_promoted_baked(
                &level.shadow_candidate_selection_indices,
                &level.shadow_candidate_animated_baked_indices,
                light_idx,
            );
            pool.slot_entity_eligible[slot as usize] =
                postretro_lighting::entity_occluder_eligible(candidate, promoted_baked);
            let face_mats = cube_shadow::cube_face_matrices(candidate);
            for (face, m) in face_mats.iter().enumerate() {
                let layer = cube_shadow::CubeShadowPool::face_layer(slot, face);
                pool.face_matrices[layer] = Some(*m);
                let cols = m.to_cols_array();
                let off = layer * stride;
                for (i, v) in cols.iter().enumerate() {
                    vertex_uniforms[off + i * 4..off + i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
                }
            }
        }
        queue.write_buffer(&full.cube_shadow_vs_uniform_buffer, 0, &vertex_uniforms);

        pool.slot_assignment = slot_assignment.clone();
        // The raw rank IS the shader-facing assignment: every ranked slot's
        // faces carry a rendered world-depth baseline, so no masking is needed.
        slot_assignment
    }

    #[allow(clippy::too_many_arguments)] // Keeps shared pool assignments and lifecycle inputs explicit.
    fn update_promoted_baked_weights_and_records(
        &mut self,
        spot_assignment: &[u32],
        cube_assignment: &[u32],
        visible_lights: &[bool],
        promoted_baked_has_shadow_receiver: &[bool],
        camera_position: Vec3,
        camera_near_clip: f32,
        frame_dt: f32,
        promotion_candidate_lookup: &PromotionCandidateLookup,
    ) {
        let Self { queue, full, .. } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let level = full
            .level
            .as_mut()
            .expect("a level-gated renderer path requires an active level set");

        level.promoted_baked_records.clear();
        if level.promoted_static_weights.len() != level.promoted_static_states.len() {
            level
                .promoted_static_weights
                .resize(level.promoted_static_states.len(), 0.0);
        }
        // The selected-static vectors are raw-length N and index-parallel to the
        // selection index, so every `[selection_index]` below is a direct aligned
        // lookup into the same N-length space the weight buffer and baked delta
        // `affinity_lights` use.
        debug_assert_eq!(
            level.entity_shadow_light_source_indices.len(),
            level.promoted_static_states.len(),
            "selected-static source-index vector must be raw-length N, index-parallel to selection index",
        );

        for (selection_index, state) in level.promoted_static_states.iter_mut().enumerate() {
            let candidate_index = promotion_candidate_lookup
                .selected_static
                .get(selection_index)
                .copied()
                .flatten();

            let assigned = candidate_index.and_then(|candidate_index| {
                let spot = spot_assignment
                    .get(candidate_index)
                    .copied()
                    .unwrap_or(postretro_lighting::NO_SHADOW_SLOT);
                if spot != postretro_lighting::NO_SHADOW_SLOT {
                    return Some((PromotedShadowPoolKind::Spot, spot, candidate_index));
                }
                let cube = cube_assignment
                    .get(candidate_index)
                    .copied()
                    .unwrap_or(postretro_lighting::NO_SHADOW_SLOT);
                (cube != postretro_lighting::NO_SHADOW_SLOT).then_some((
                    PromotedShadowPoolKind::Cube,
                    cube,
                    candidate_index,
                ))
            });

            let assigned = assigned.map(|(pool_kind, slot, candidate_index)| {
                let score = level
                    .shadow_candidate_lights
                    .get(candidate_index)
                    .map(|light| candidate_slot_score(light, camera_position, camera_near_clip))
                    .unwrap_or(state.last_score);
                (
                    pool_kind,
                    slot,
                    score,
                    visible_lights.get(candidate_index).copied().unwrap_or(true),
                )
            });
            advance_selected_static_promoted_baked_state(state, assigned, frame_dt);
            if state.weight > 0.0
                && let Some(pool_kind) = state.pool_kind
            {
                let global_light_index = level.entity_shadow_light_source_indices[selection_index];
                level.promoted_baked_records.push(PromotedBakedLightRecord {
                    global_light_index: global_light_index as u32,
                    pool_kind,
                    slot: state.slot,
                    weight: state.weight.clamp(0.0, 1.0),
                    source: PromotedBakedLightSource::SelectedStatic {
                        selection_index: selection_index as u32,
                    },
                });
            }

            level.promoted_static_weights[selection_index] = state.weight.clamp(0.0, 1.0);
        }

        // Section-45 animated lights own an equally-shaped ramp state, but in
        // their independent `AnimatedBakedLights` namespace. The forward and
        // compose paths consume this state; the lookahead and sticky window
        // keep a short dark strobe from churning a shared-pool slot every frame.
        for (animated_index, state) in level.promoted_animated_states.iter_mut().enumerate() {
            if animated_index >= MAX_ANIMATED_BAKED_LIGHTS {
                *state = PromotedBakedLightState::default();
                continue;
            }
            let candidate_index = promotion_candidate_lookup
                .animated_baked
                .get(animated_index)
                .copied()
                .flatten();

            let has_shadow_receiver = candidate_index
                .and_then(|candidate_index| {
                    promoted_baked_has_shadow_receiver
                        .get(candidate_index)
                        .copied()
                })
                .unwrap_or(false);
            if reset_animated_promotion_without_receiver(state, has_shadow_receiver) {
                continue;
            }

            let assigned = candidate_index.and_then(|candidate_index| {
                let spot = spot_assignment
                    .get(candidate_index)
                    .copied()
                    .unwrap_or(postretro_lighting::NO_SHADOW_SLOT);
                if spot != postretro_lighting::NO_SHADOW_SLOT {
                    return Some((PromotedShadowPoolKind::Spot, spot, candidate_index));
                }
                let cube = cube_assignment
                    .get(candidate_index)
                    .copied()
                    .unwrap_or(postretro_lighting::NO_SHADOW_SLOT);
                (cube != postretro_lighting::NO_SHADOW_SLOT).then_some((
                    PromotedShadowPoolKind::Cube,
                    cube,
                    candidate_index,
                ))
            });

            let assigned = assigned.map(|(pool_kind, slot, candidate_index)| {
                let score = level
                    .shadow_candidate_lights
                    .get(candidate_index)
                    .map(|light| candidate_slot_score(light, camera_position, camera_near_clip))
                    .unwrap_or(state.last_score);
                (
                    pool_kind,
                    slot,
                    score,
                    visible_lights
                        .get(candidate_index)
                        .copied()
                        .unwrap_or(false),
                )
            });
            advance_animated_promoted_baked_state(state, assigned, frame_dt);

            // The animated forward record already lives at this raw section-45
            // index. This cache record supplies its fixed world-depth layer;
            // it never appends a duplicate light record or aliases an
            // EntityShadowLights selection index.
            if state.weight > 0.0
                && let (Some(pool_kind), Some(candidate_index)) = (state.pool_kind, candidate_index)
                && let Some(&global_light_index) =
                    level.shadow_candidate_source_indices.get(candidate_index)
            {
                level.promoted_baked_records.push(PromotedBakedLightRecord {
                    global_light_index: global_light_index as u32,
                    pool_kind,
                    slot: state.slot,
                    weight: state.weight.clamp(0.0, 1.0),
                    source: PromotedBakedLightSource::AnimatedBaked {
                        animated_baked_index: animated_index as u32,
                    },
                });
            }
        }

        let record_count_before_cache_layers = level.promoted_baked_records.len();
        if let Some(cache) = &mut full.promoted_depth_cache {
            let mut plan = cache.plan_frame(&level.promoted_baked_records);
            level.promoted_baked_cache_layers = apply_promoted_cache_layers(
                &mut level.promoted_baked_records,
                &mut level.promoted_static_weights,
                &mut level.promoted_animated_states,
                &mut plan,
            );
            if level.promoted_baked_records.len() != record_count_before_cache_layers
                && !full.promoted_depth_cache_missing_layer_warned
            {
                log::warn!(
                    "[Renderer] promoted shadow record had no depth-cache plan layer; dropping it for this frame"
                );
                full.promoted_depth_cache_missing_layer_warned = true;
            }
            full.promoted_depth_cache_promoted_count = plan.counters.promoted_count;
            full.promoted_depth_cache_world_render_skips = plan.counters.cached_world_render_skips;
            full.promoted_entity_occluders_submitted = 0;
            full.promoted_depth_cache_frame_plan = plan;
        } else {
            assert!(
                level.promoted_baked_records.is_empty(),
                "promoted records require a promoted depth cache"
            );
            level.promoted_baked_cache_layers.clear();
            full.promoted_depth_cache_frame_plan = PromotedDepthCacheFramePlan::default();
            full.promoted_depth_cache_promoted_count = 0;
            full.promoted_depth_cache_world_render_skips = 0;
            full.promoted_entity_occluders_submitted = 0;
        }

        upload_promoted_static_weights(queue, level);
        level.total_light_count = forward_light_count(level)
            + selected_static_record_count(&level.promoted_baked_records) as u32;
    }
}

/// Write the selected-static promotion weights the direct-SH handoff compose
/// reads. A one-float placeholder keeps the binding valid with no selection.
fn upload_promoted_static_weights(queue: &mut uploads::UploadQueue, level: &mut LevelResourceSet) {
    level.promoted_static_weight_scratch.clear();
    level
        .promoted_static_weight_scratch
        .reserve(level.promoted_static_weights.len().max(1).saturating_mul(4));
    if level.promoted_static_weights.is_empty() {
        level
            .promoted_static_weight_scratch
            .extend_from_slice(&0.0f32.to_ne_bytes());
    } else {
        for &weight in &level.promoted_static_weights {
            level
                .promoted_static_weight_scratch
                .extend_from_slice(&weight.clamp(0.0, 1.0).to_ne_bytes());
        }
    }
    queue.write_buffer(
        &level.promoted_static_weight_buffer,
        0,
        &level.promoted_static_weight_scratch,
    );
}

/// The promotion state a capture override pins, one slice per raw namespace,
/// plus the selected-static weights the handoff compose reads.
struct CapturePromotionTargets<'a> {
    static_states: &'a mut [PromotedBakedLightState],
    static_weights: &'a mut [f32],
    animated_states: &'a mut [PromotedBakedLightState],
    records: &'a mut [PromotedBakedLightRecord],
}

impl<'a> CapturePromotionTargets<'a> {
    fn of(level: &'a mut LevelResourceSet) -> Self {
        Self {
            static_states: &mut level.promoted_static_states,
            static_weights: &mut level.promoted_static_weights,
            animated_states: &mut level.promoted_animated_states,
            records: &mut level.promoted_baked_records,
        }
    }
}

/// Name a pinned row by the `force_promotion` tag the author wrote, with the
/// raw row for diagnosis.
fn describe_capture_promotion_pin(pin: &CapturePromotionPin) -> String {
    let row = match pin.row {
        CapturePromotionRow::SelectedStatic(index) => format!("selected-static row {index}"),
        CapturePromotionRow::AnimatedBaked(index) => format!("animated-baked row {index}"),
    };
    format!("force_promotion tag `{}` ({row})", pin.tag)
}

fn record_is_capture_promotion_row(
    record: &PromotedBakedLightRecord,
    row: CapturePromotionRow,
) -> bool {
    match row {
        CapturePromotionRow::SelectedStatic(index) => {
            record.source.selected_static_index() == Some(index)
        }
        CapturePromotionRow::AnimatedBaked(index) => {
            record.source.animated_baked_index() == Some(index)
        }
    }
}

/// End the previous frame's capture pins: each pinned state returns to the
/// weight its own lifecycle produced. A pin therefore never reaches release,
/// ranking incumbency, the promote/demote ramp, the zero-weight slot clear or
/// record presence; it only replaces the `w` the arms read after allocation.
fn restore_capture_natural_weights(
    static_states: &mut [PromotedBakedLightState],
    animated_states: &mut [PromotedBakedLightState],
) {
    for state in static_states.iter_mut().chain(animated_states.iter_mut()) {
        if let Some(natural) = state.capture_natural_weight.take() {
            state.weight = natural;
        }
    }
}

/// Pin already-assigned promotion records for one frame. This runs after
/// ranking/cache allocation but before forward-record packing, so the state is
/// the single source for both the forward `w` and the compose weight. The
/// state keeps its natural weight for the next frame's lifecycle step
/// ([`restore_capture_natural_weights`]), so a pinned `w=0` keeps the slot,
/// record and depth work the lifecycle gave it on every pinned frame,
/// including one rendered at the same instant as the frame before. A row that
/// holds no shadow-pool slot or record this frame fails the capture by its
/// tag: a pinned `w` on an unpromoted light would change nothing and pass
/// vacuously. Returns whether a selected-static weight was pinned, which the
/// caller re-uploads.
fn apply_capture_promotion_weights(
    targets: CapturePromotionTargets<'_>,
    pins: &[CapturePromotionPin],
) -> Result<bool> {
    let CapturePromotionTargets {
        static_states,
        static_weights,
        animated_states,
        records,
    } = targets;
    // Validate the complete override batch first. A malformed later row must
    // not leave earlier compose/forward weights partially pinned.
    for pin in pins {
        let (row, weight) = (pin.row, pin.weight);
        let describe = || describe_capture_promotion_pin(pin);
        let state = match row {
            CapturePromotionRow::SelectedStatic(index) => static_states.get(index),
            CapturePromotionRow::AnimatedBaked(index) => animated_states.get(index),
        };
        let (pool_kind, slot) = state
            .and_then(|state| state.pool_kind.map(|pool_kind| (pool_kind, state.slot)))
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "capture promotion {} did not win a shadow-pool slot",
                    describe()
                )
            })?;
        let record = records
            .iter()
            .find(|record| record_is_capture_promotion_row(record, row))
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "capture promotion {} has no promoted depth-cache record",
                    describe()
                )
            })?;
        if record.pool_kind != pool_kind || record.slot != slot {
            anyhow::bail!(
                "capture promotion {} disagrees with its shadow-pool record",
                describe()
            );
        }
        if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
            anyhow::bail!(
                "capture promotion {} has invalid weight {weight}",
                describe()
            );
        }
    }
    let mut static_weight_pinned = false;
    for pin in pins {
        let weight = pin.weight.clamp(0.0, 1.0);
        records
            .iter_mut()
            .find(|record| record_is_capture_promotion_row(record, pin.row))
            .expect("validated capture override record")
            .weight = weight;
        let state = match pin.row {
            CapturePromotionRow::SelectedStatic(index) => {
                *static_weights.get_mut(index).expect(
                    "promoted_static_weights is index-parallel to promoted_static_states: \
                     the record pass resizes it to the state count every frame",
                ) = weight;
                static_weight_pinned = true;
                &mut static_states[index]
            }
            CapturePromotionRow::AnimatedBaked(index) => &mut animated_states[index],
        };
        // A row listed twice keeps the first, lifecycle-produced weight.
        if state.capture_natural_weight.is_none() {
            state.capture_natural_weight = Some(state.weight);
        }
        state.weight = weight;
    }
    Ok(static_weight_pinned)
}

/// Associate each promoted record with its static-depth cache layer before the
/// renderer uploads weights and appends shadowmask metadata. A missing layer is
/// recoverable defensive degradation: remove the record and zero its selection
/// weight so every downstream count and tail starts from the same surviving set.
///
fn apply_promoted_cache_layers(
    records: &mut Vec<PromotedBakedLightRecord>,
    selected_static_weights: &mut [f32],
    animated_states: &mut [PromotedBakedLightState],
    plan: &mut PromotedDepthCacheFramePlan,
) -> Vec<i32> {
    let mut cache_layers = Vec::with_capacity(records.len());
    records.retain(|record| {
        let layer = match record.pool_kind {
            PromotedShadowPoolKind::Spot => plan
                .spot_for_slot(record.slot)
                .map(|spot| spot.cache_layer as i32),
            PromotedShadowPoolKind::Cube => plan.cube_for_slot(record.slot).map(|cube| {
                (cube.cache_layer_base / crate::lighting::cube_shadow::CUBE_FACES as u32) as i32
            }),
        };
        let Some(layer) = layer else {
            match record.source {
                PromotedBakedLightSource::SelectedStatic { selection_index } => {
                    if let Some(weight) = selected_static_weights.get_mut(selection_index as usize)
                    {
                        *weight = 0.0;
                    }
                }
                PromotedBakedLightSource::AnimatedBaked {
                    animated_baked_index,
                } => {
                    // Reset the raw AnimatedBakedLights state in the same drop
                    // pass that removes its runtime cache record; otherwise
                    // compose would retain `(1 - w)` with no replacement term.
                    if let Some(state) = animated_states.get_mut(animated_baked_index as usize) {
                        *state = PromotedBakedLightState::default();
                    }
                }
            }
            return false;
        };
        cache_layers.push(layer);
        true
    });
    plan.counters.promoted_count = records.len() as u32;
    cache_layers
}

/// Adapts a `MapLight` + camera to the shared shadow-slot score. The score
/// FORMULA lives once in [`postretro_lighting::shadow_ranking::slot_score`];
/// this only supplies the light→camera distance from the renderer's light type.
fn candidate_slot_score(light: &MapLight, camera_position: Vec3, camera_near_clip: f32) -> f32 {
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
const EVICTION_MARGIN: f32 = 1.25;

/// Rank this pool's lights (dynamic-tier + promoted-baked) into slots through
/// the shared [`postretro_lighting::shadow_ranking`] core. The renderer-specific
/// state — which lights are promoted-baked, each light's admission rank, and
/// each slot's prior occupant for hysteresis — is assembled here; the pure
/// score sort, cap enforcement, tier-neutral eviction and the main-view-first
/// phases live in the lighting crate so the spot and cube pools cannot drift
/// and no scoring/assignment formula is duplicated.
fn assign_shadow_pool_slots_with_promoted_baked(
    state: ShadowRankingState<'_>,
    inputs: ShadowPoolSlotAssignmentInputs<'_>,
) -> Vec<u32> {
    let light_type = match inputs.pool_kind {
        PromotedShadowPoolKind::Spot => postretro_level_loader::LightType::Spot,
        PromotedShadowPoolKind::Cube => postretro_level_loader::LightType::Point,
    };

    // Unified candidate set: every eligible light of this pool's type competes
    // on score alone; no tier is reserved ahead of the sort. A light only the
    // mirror reaches ranks after every main-view one.
    let mut candidates = Vec::new();
    for (candidate_index, light) in state.candidate_lights.iter().enumerate() {
        if light.light_type != light_type {
            continue;
        }
        if inputs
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
        candidates.push(postretro_lighting::shadow_ranking::SlotCandidate {
            candidate_index,
            score: candidate_slot_score(light, inputs.camera_position, inputs.camera_near_clip),
            is_promoted_baked,
            mirror_only: inputs.admission.mirror_only(candidate_index),
        });
    }

    let incumbents = build_slot_incumbents(&state, &inputs);

    postretro_lighting::shadow_ranking::assign_slots_with_hysteresis(
        &candidates,
        &incumbents,
        inputs.capacity,
        inputs.promoted_cap,
        state.candidate_lights.len(),
        EVICTION_MARGIN,
    )
}

/// What shadow-slot ranking reads of the renderer for one pool, as plain
/// slices, so ranking runs (and is tested) without a device.
#[derive(Clone, Copy)]
struct ShadowRankingState<'a> {
    candidate_lights: &'a [MapLight],
    selection_indices: &'a [Option<usize>],
    animated_baked_indices: &'a [Option<usize>],
    promoted_static_states: &'a [PromotedBakedLightState],
    promoted_animated_states: &'a [PromotedBakedLightState],
    /// The pool's assignment last frame, candidate-indexed.
    prior_assignment: &'a [u32],
}

impl<'a> ShadowRankingState<'a> {
    fn of(
        spot_shadow_pool: &'a SpotShadowPool,
        cube_shadow_pool: Option<&'a crate::lighting::cube_shadow::CubeShadowPool>,
        level: &'a LevelResourceSet,
        pool_kind: PromotedShadowPoolKind,
    ) -> Self {
        let prior_assignment = match pool_kind {
            PromotedShadowPoolKind::Spot => spot_shadow_pool.slot_assignment.as_slice(),
            PromotedShadowPoolKind::Cube => cube_shadow_pool
                .map(|pool| pool.slot_assignment.as_slice())
                .unwrap_or(&[]),
        };
        Self {
            candidate_lights: &level.shadow_candidate_lights,
            selection_indices: &level.shadow_candidate_selection_indices,
            animated_baked_indices: &level.shadow_candidate_animated_baked_indices,
            promoted_static_states: &level.promoted_static_states,
            promoted_animated_states: &level.promoted_animated_states,
            prior_assignment,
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
fn build_slot_incumbents(
    state: &ShadowRankingState<'_>,
    inputs: &ShadowPoolSlotAssignmentInputs<'_>,
) -> Vec<postretro_lighting::shadow_ranking::SlotIncumbent> {
    use postretro_lighting::shadow_ranking::SlotIncumbent;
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
    let mut incumbents = Vec::new();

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

    incumbents
}

/// Drop incumbents that cannot contribute after this frame's lifecycle step.
/// Ranking must see the released slot immediately; clearing its assignment only
/// after ranking would leave a one-frame hole that no challenger can fill.
fn release_promoted_baked_incumbents_before_ranking(
    selected_static_states: &mut [PromotedBakedLightState],
    animated_baked_states: &mut [PromotedBakedLightState],
    promotion_candidate_lookup: &PromotionCandidateLookup,
    visible_lights: &[bool],
    promoted_baked_has_shadow_receiver: &[bool],
    frame_dt: f32,
) {
    for (selection_index, state) in selected_static_states.iter_mut().enumerate() {
        let Some(candidate_index) = promotion_candidate_lookup
            .selected_static
            .get(selection_index)
            .copied()
            .flatten()
        else {
            continue;
        };
        let gate_passed = visible_lights.get(candidate_index).copied().unwrap_or(true);
        if promoted_incumbent_reaches_zero(state, gate_passed, frame_dt) {
            *state = PromotedBakedLightState::default();
        }
    }

    for (animated_index, state) in animated_baked_states.iter_mut().enumerate() {
        let candidate_index = promotion_candidate_lookup
            .animated_baked
            .get(animated_index)
            .copied()
            .flatten();
        let has_shadow_receiver = candidate_index
            .and_then(|candidate_index| {
                promoted_baked_has_shadow_receiver
                    .get(candidate_index)
                    .copied()
            })
            .unwrap_or(false);
        if reset_animated_promotion_without_receiver(state, has_shadow_receiver) {
            continue;
        }
        let gate_passed = candidate_index
            .and_then(|candidate_index| visible_lights.get(candidate_index).copied())
            .unwrap_or(false);
        if promoted_incumbent_reaches_zero(state, gate_passed, frame_dt) {
            *state = PromotedBakedLightState::default();
        }
    }
}

fn promoted_incumbent_reaches_zero(
    state: &PromotedBakedLightState,
    gate_passed: bool,
    frame_dt: f32,
) -> bool {
    state.pool_kind.is_some()
        && !gate_passed
        && state.sticky_remaining <= 0.0
        && step_toward(state.weight, 0.0, frame_dt / DEMOTE_SECONDS) <= 0.0
}

fn clear_zero_weight_promoted_assignments(
    selection_indices: &[Option<usize>],
    weights: &[f32],
    animated_baked_indices: &[Option<usize>],
    animated_states: &[PromotedBakedLightState],
    assignment: &mut [u32],
) {
    for (candidate_index, slot) in assignment.iter_mut().enumerate() {
        if *slot == postretro_lighting::NO_SHADOW_SLOT {
            continue;
        }
        let static_weight = selection_indices
            .get(candidate_index)
            .and_then(|selection_index| *selection_index)
            .and_then(|selection_index| weights.get(selection_index).copied());
        let animated_weight = animated_baked_indices
            .get(candidate_index)
            .and_then(|animated_index| *animated_index)
            .and_then(|animated_index| animated_states.get(animated_index))
            .map(|state| state.weight);
        if static_weight
            .or(animated_weight)
            .is_some_and(|weight| weight <= 0.0)
        {
            *slot = postretro_lighting::NO_SHADOW_SLOT;
        }
    }
}

fn step_toward(value: f32, target: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return value.clamp(0.0, 1.0);
    }
    if value < target {
        (value + step).min(target)
    } else {
        (value - step).max(target)
    }
    .clamp(0.0, 1.0)
}

/// The step the promote/demote lifecycle advances by this frame. A level's
/// first drawn frame steps a whole promotion, so a light promoted on it starts
/// at full weight; later promotions crossfade over [`PROMOTE_SECONDS`].
fn promotion_frame_dt(elapsed: Option<f32>, start_whole: bool) -> f32 {
    let frame_dt = elapsed.unwrap_or(1.0 / 60.0);
    if start_whole {
        frame_dt.max(PROMOTE_SECONDS)
    } else {
        frame_dt
    }
}

/// Advance the sticky promote/demote lifecycle while the candidate
/// retains its assignment. The wrapper below handles resource loss first.
fn advance_promoted_baked_state(
    state: &mut PromotedBakedLightState,
    assigned: Option<(PromotedShadowPoolKind, u32, f32, bool)>,
    frame_dt: f32,
) {
    if let Some((pool_kind, slot, score, gate_passed)) = assigned {
        state.pool_kind = Some(pool_kind);
        state.slot = slot;
        state.last_score = score;
        if gate_passed {
            state.sticky_remaining = STICKY_SECONDS;
            state.weight = step_toward(state.weight, 1.0, frame_dt / PROMOTE_SECONDS);
        } else if state.sticky_remaining > 0.0 {
            state.sticky_remaining = (state.sticky_remaining - frame_dt).max(0.0);
        } else {
            state.weight = step_toward(state.weight, 0.0, frame_dt / DEMOTE_SECONDS);
        }
    } else {
        state.pool_kind = None;
        state.sticky_remaining = 0.0;
        state.weight = step_toward(state.weight, 0.0, frame_dt / DEMOTE_SECONDS);
    }
}

/// A selected-static fade is valid only while the pool assignment keeps its
/// forward replacement record alive. Ordinary visibility loss retains the
/// incumbent slot and can demote smoothly; eviction by a shared challenger
/// restores the full baked delta atomically.
fn advance_selected_static_promoted_baked_state(
    state: &mut PromotedBakedLightState,
    assigned: Option<(PromotedShadowPoolKind, u32, f32, bool)>,
    frame_dt: f32,
) {
    if assigned.is_none() {
        *state = PromotedBakedLightState::default();
        return;
    }
    advance_promoted_baked_state(state, assigned, frame_dt);
}

/// Animated promotion can fade only while it still owns a shadow slot. A pool
/// eviction has no runtime resource to support a partial forward arm, so it
/// falls back atomically to the full baked delta.
fn advance_animated_promoted_baked_state(
    state: &mut PromotedBakedLightState,
    assigned: Option<(PromotedShadowPoolKind, u32, f32, bool)>,
    frame_dt: f32,
) {
    if assigned.is_none() {
        *state = PromotedBakedLightState::default();
        return;
    }
    advance_promoted_baked_state(state, assigned, frame_dt);
}

/// Unlike a normal eligibility or brightness miss (which participates in the
/// sticky crossfade), no receiver means no
/// runtime shadow term exists to cover a partially reduced baked delta. Clear
/// the raw AnimatedBakedLights state in one step; the caller then drops its
/// cache record and slot assignment in the same frame.
fn reset_animated_promotion_without_receiver(
    state: &mut PromotedBakedLightState,
    has_shadow_receiver: bool,
) -> bool {
    if has_shadow_receiver {
        return false;
    }
    *state = PromotedBakedLightState::default();
    true
}

/// Whether a planned world instance lies in a promoted light's influence. An
/// instance only the planar mirror reaches never counts: promoted depth never
/// draws it, so it cannot make a main-view light eligible or hold one's slot
/// (`rendering_pipeline.md` §7.3a, Pool rank).
fn selected_static_light_has_shadow_entity(
    light: &MapLight,
    influence: Option<&LightInfluence>,
    plan: Option<&mesh_instances::MeshFramePlan>,
) -> bool {
    let Some(plan) = plan else {
        return false;
    };
    let influence = selected_static_light_shadow_influence(light, influence);
    plan.groups
        .iter()
        .flat_map(|group| group.instances.iter())
        .filter(|instance| !instance.mirror.is_only())
        .any(|instance| {
            let world = instance.bounds.transformed(&instance.transform);
            static_light_influence_intersects_aabb(light, &influence, &world)
        })
}

/// The mover counterpart to [`selected_static_light_has_shadow_entity`]. This
/// stays separate from `MeshFramePlan`: movers have their own renderer-owned
/// rigid-occluder data path and must share promotion capacity rather than mesh
/// planning or palette budgets.
fn selected_static_light_has_mover_occluder(
    light: &MapLight,
    influence: Option<&LightInfluence>,
    movers: &[rigid_occluder_depth::MoverOccluderAabb],
) -> bool {
    let influence = selected_static_light_shadow_influence(light, influence);
    movers
        .iter()
        .any(|mover| static_light_influence_intersects_aabb(light, &influence, &mover.world_aabb))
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
    world_aabb: &postretro_render_data::cone_frustum::Aabb,
) -> bool {
    let center = influence.center;
    let radius_sq = influence.radius.max(light.falloff_range).max(0.0).powi(2);
    let closest = center.clamp(world_aabb.min, world_aabb.max);
    closest.distance_squared(center) <= radius_sq
}

/// One candidate-indexed assignment in `level_lights` space, written into a
/// reused buffer; candidates `skipped` marks keep no slot. An empty
/// assignment (a disabled pool) leaves every level light unslotted.
fn fill_level_slots(
    level: &LevelResourceSet,
    assignment: &[u32],
    skipped: &[bool],
    out: &mut Vec<u32>,
) {
    if assignment.is_empty() {
        out.clear();
        out.resize(
            level.level_lights.len(),
            crate::lighting::spot_shadow::NO_SHADOW_SLOT,
        );
    } else {
        fill_level_light_slots(
            &level.level_light_source_indices,
            &level.shadow_candidate_source_indices,
            assignment,
            skipped,
            out,
        );
    }
}

fn build_count_split_light_upload(
    level: &LevelResourceSet,
    level_spot_slots: &[u32],
    level_cube_slots: &[u32],
    bytes: &mut Vec<u8>,
) {
    bytes.clear();
    let dynamic_bytes = level.light_count as usize * postretro_lighting::GPU_LIGHT_SIZE;
    let animated_tail_bytes = level.animated_baked_light_count * postretro_lighting::GPU_LIGHT_SIZE;
    let forward_prefix_bytes = dynamic_bytes + animated_tail_bytes;
    if level.last_lights_upload.len() >= forward_prefix_bytes && forward_prefix_bytes > 0 {
        bytes.extend_from_slice(&level.last_lights_upload[..forward_prefix_bytes]);
        postretro_lighting::patch_shadow_slots(bytes, level_spot_slots);
        postretro_lighting::patch_cube_slots(bytes, level_cube_slots);
    } else if !level.level_lights.is_empty() {
        pack_lights_with_slots_into(bytes, &level.level_lights, level_spot_slots);
        postretro_lighting::patch_cube_slots(bytes, level_cube_slots);
        bytes.resize(dynamic_bytes, 0);
    }

    // Start the section-45 tail from the bridge's authored records, never the
    // weighted mirror. Apply the exact same `state.weight` that Pass B converts
    // into its `(1 - w)` compose factor, then patch the shadow-pool slot
    // selected this frame. Tail records at/above the fixed uniform cap remain
    // unpromotable.
    if bytes.len() < forward_prefix_bytes {
        bytes.resize(forward_prefix_bytes, 0);
    }
    restore_authored_animated_tail(
        &mut bytes[dynamic_bytes..forward_prefix_bytes],
        &level.authored_animated_tail,
    );
    patch_animated_promotion_tail_records(
        bytes,
        level.light_count as usize,
        level.animated_baked_light_count,
        &level.promoted_animated_states,
    );

    // `entity_shadow_lights` is raw-length N and index-parallel to the selection
    // index, so `[selection_index]` is a direct aligned lookup for every promoted
    // record — no compacted-vs-raw index divergence, and the light record it
    // appends stays in lock-step with the influence tail packed in
    // `update_dynamic_light_slots` (both key on the same selection index).
    debug_assert_eq!(
        level.entity_shadow_lights.len(),
        level.promoted_static_states.len(),
        "selected-static light vector must be raw-length N, index-parallel to selection index",
    );
    for record in level
        .promoted_baked_records
        .iter()
        .filter(|record| record.source.selected_static_index().is_some())
    {
        let selection_index = record
            .source
            .selected_static_index()
            .expect("selected-static record filter");
        let light = &level.entity_shadow_lights[selection_index];
        let mut weighted = light.clone();
        weighted.intensity *= record.weight.clamp(0.0, 1.0);
        let spot_slot = match record.pool_kind {
            PromotedShadowPoolKind::Spot => record.slot,
            PromotedShadowPoolKind::Cube => postretro_lighting::NO_SHADOW_SLOT,
        };
        bytes.extend_from_slice(&postretro_lighting::pack_light_with_slot(
            &weighted, spot_slot,
        ));
        if record.pool_kind == PromotedShadowPoolKind::Cube {
            let start = bytes.len() - postretro_lighting::GPU_LIGHT_SIZE;
            postretro_lighting::patch_cube_slots(&mut bytes[start..], &[record.slot]);
        }
    }

    if bytes.is_empty() {
        bytes.resize(postretro_lighting::GPU_LIGHT_SIZE, 0);
    }
}

/// A tail without a bridge snapshot has no authored light and stays zero.
fn restore_authored_animated_tail(tail: &mut [u8], authored: &[u8]) {
    if authored.len() == tail.len() {
        tail.copy_from_slice(authored);
    } else {
        tail.fill(0);
    }
}

fn patch_animated_promotion_tail_records(
    bytes: &mut [u8],
    dynamic_light_count: usize,
    animated_baked_light_count: usize,
    states: &[PromotedBakedLightState],
) {
    let dynamic_bytes = dynamic_light_count * postretro_lighting::GPU_LIGHT_SIZE;
    let default_state = PromotedBakedLightState::default();
    for animated_baked_index in 0..animated_baked_light_count {
        let start = dynamic_bytes + animated_baked_index * postretro_lighting::GPU_LIGHT_SIZE;
        let end = start + postretro_lighting::GPU_LIGHT_SIZE;
        let Some(record) = bytes.get_mut(start..end) else {
            continue;
        };
        let state = states.get(animated_baked_index).unwrap_or(&default_state);
        apply_animated_promotion_to_tail_record(record, animated_baked_index, state);
    }
}

/// Turn one authored bridge tail record into its mover-only runtime term.
/// `w` is deliberately read once and supplies both its RGB multiplier and the
/// slot enable. The compose uploader derives the complementary `(1 - w)` from
/// that same state in `AnimatedDirectShDebugOverride::bytes`.
fn apply_animated_promotion_to_tail_record(
    record: &mut [u8],
    animated_baked_index: usize,
    state: &PromotedBakedLightState,
) {
    debug_assert_eq!(record.len(), postretro_lighting::GPU_LIGHT_SIZE);
    let weight = animated_baked_promotion_weight(animated_baked_index, Some(state));
    for offset in [16, 20, 24] {
        let color = read_light_float(record, offset);
        record[offset..offset + 4].copy_from_slice(&(color * weight).to_ne_bytes());
    }

    let spot_slot = if weight > 0.0 && state.pool_kind == Some(PromotedShadowPoolKind::Spot) {
        state.slot
    } else {
        postretro_lighting::NO_SHADOW_SLOT
    };
    let cube_slot = if weight > 0.0 && state.pool_kind == Some(PromotedShadowPoolKind::Cube) {
        state.slot
    } else {
        postretro_lighting::NO_SHADOW_SLOT
    };
    postretro_lighting::patch_shadow_slots(record, &[spot_slot]);
    postretro_lighting::patch_cube_slots(record, &[cube_slot]);
}

#[cfg(test)]
#[path = "renderer_light_slots_admission_tests.rs"]
mod admission_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn dynamic_shadow_light(light_type: postretro_level_loader::LightType) -> MapLight {
        MapLight {
            origin: [0.0, 0.0, 0.0],
            light_type,
            intensity: 1.0,
            color: [1.0; 3],
            falloff_model: postretro_level_loader::FalloffModel::Linear,
            falloff_range: 20.0,
            cone_angle_inner: 0.3,
            cone_angle_outer: 0.4,
            cone_direction: [0.0, 0.0, -1.0],
            is_dynamic: true,
            casts_entity_shadows: true,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: postretro_level_loader::ShadowType::StaticLightMap,
        }
    }

    // Regression: moved/carried lights and animated ranges uploaded live GPU
    // records while shadow matrices/cache keys kept the level-load projection.
    #[test]
    fn live_light_move_and_radius_change_recold_cache_with_uploaded_projection() {
        use dynamic_depth_cache::DynamicDepthCache;
        use postretro_level_loader::LightType;
        for light_type in [LightType::Spot, LightType::Point] {
            let mut candidate = dynamic_shadow_light(light_type);
            let mut live = candidate.clone();
            let mut cache = DynamicDepthCache::default();
            let plan_light = |cache: &mut DynamicDepthCache, light: &MapLight| {
                if light_type == LightType::Spot {
                    cache.plan_frame(
                        &[(2, 7, postretro_lighting::light_space_matrix(light))],
                        &[],
                    )
                } else {
                    cache.plan_frame(
                        &[],
                        &[(
                            2,
                            7,
                            crate::lighting::cube_shadow::cube_face_matrices(light),
                        )],
                    )
                }
            };
            for change in 0..3 {
                let cold = plan_light(&mut cache, &candidate);
                for &plan in cold.spot() {
                    cache.mark_spot_world_rendered(plan);
                }
                for &plan in cold.cube() {
                    cache.mark_cube_world_rendered(plan);
                }
                let warm = plan_light(&mut cache, &candidate);
                assert!(warm.spot().iter().all(|p| !p.needs_world_render));
                assert!(warm.cube().iter().all(|p| !p.needs_world_render));
                match change {
                    0 => live.origin = [2.0, 3.0, 4.0],
                    1 => live.falloff_range = 35.0,
                    _ => live.origin = [-3.0, 1.0, 6.0],
                }
                refresh_shadow_candidate_from_upload(
                    &mut candidate,
                    &postretro_lighting::pack_light(&live),
                );
                assert!(
                    postretro_lighting::light_space_matrix(&candidate)
                        .abs_diff_eq(postretro_lighting::light_space_matrix(&live), 1.0e-6)
                );
                for (actual, expected) in
                    crate::lighting::cube_shadow::cube_face_matrices(&candidate)
                        .into_iter()
                        .zip(crate::lighting::cube_shadow::cube_face_matrices(&live))
                {
                    assert!(actual.abs_diff_eq(expected, 1.0e-6));
                }
                let changed = plan_light(&mut cache, &candidate);
                assert!(
                    changed.spot().iter().any(|p| p.needs_world_render)
                        || changed.cube().iter().any(|p| p.needs_world_render)
                );
            }
        }
    }

    #[test]
    fn dynamic_cache_allocation_is_independent_by_light_type_and_adapter() {
        use dynamic_depth_cache::DynamicCacheAllocation;
        use postretro_level_loader::LightType;
        let spot = dynamic_shadow_light(LightType::Spot);
        let point = dynamic_shadow_light(LightType::Point);
        assert_eq!(
            DynamicCacheAllocation::for_lights(std::slice::from_ref(&spot), true),
            DynamicCacheAllocation {
                spot: true,
                cube: false
            }
        );
        assert_eq!(
            DynamicCacheAllocation::for_lights(std::slice::from_ref(&point), true),
            DynamicCacheAllocation {
                spot: false,
                cube: true
            }
        );
        assert_eq!(
            DynamicCacheAllocation::for_lights(&[spot.clone(), point.clone()], true),
            DynamicCacheAllocation {
                spot: true,
                cube: true
            }
        );
        assert_eq!(
            DynamicCacheAllocation::for_lights(&[spot, point], false),
            DynamicCacheAllocation {
                spot: true,
                cube: false
            }
        );
        assert_eq!(
            DynamicCacheAllocation::for_lights(&[], true),
            DynamicCacheAllocation::default()
        );
        let mut baked = dynamic_shadow_light(LightType::Spot);
        baked.is_dynamic = false;
        assert_eq!(
            DynamicCacheAllocation::for_lights(&[baked], true),
            DynamicCacheAllocation::default()
        );
    }

    #[test]
    fn promoted_baked_record_carries_pool_assignment_and_weight() {
        let record = PromotedBakedLightRecord {
            global_light_index: 42,
            pool_kind: PromotedShadowPoolKind::Cube,
            slot: 1,
            weight: 0.75,
            source: PromotedBakedLightSource::SelectedStatic { selection_index: 3 },
        };

        assert_eq!(record.global_light_index, 42);
        assert_eq!(record.source.selected_static_index(), Some(3));
        assert_eq!(record.source.animated_baked_index(), None);
        assert_eq!(record.pool_kind, PromotedShadowPoolKind::Cube);
        assert_eq!(record.slot, 1);
        assert!((0.0..=1.0).contains(&record.weight));
    }

    #[test]
    fn promoted_baked_caps_match_pool_budget() {
        assert_eq!(MAX_PROMOTED_SPOT, 8);
        assert_eq!(MAX_PROMOTED_CUBE, 2);
    }

    #[test]
    fn promotion_candidate_lookup_preserves_both_index_namespaces() {
        let lookup = build_promotion_candidate_lookup(
            &[None, Some(1), Some(0), None],
            &[Some(1), None, None, Some(0)],
            2,
            2,
        );

        assert_eq!(lookup.selected_static, [Some(2), Some(1)]);
        assert_eq!(lookup.animated_baked, [Some(3), Some(0)]);
    }

    #[test]
    fn missing_cache_plan_layer_drops_record_and_zeros_weight_before_metadata_pack() {
        let mut records = vec![PromotedBakedLightRecord {
            global_light_index: 42,
            pool_kind: PromotedShadowPoolKind::Spot,
            slot: 3,
            weight: 0.75,
            source: PromotedBakedLightSource::SelectedStatic { selection_index: 0 },
        }];
        let mut weights = [0.75];
        let mut animated_states = [];
        let mut plan = PromotedDepthCacheFramePlan::default();

        let cache_layers = apply_promoted_cache_layers(
            &mut records,
            &mut weights,
            &mut animated_states,
            &mut plan,
        );

        assert!(
            records.is_empty(),
            "a record without a cache layer must not upload"
        );
        assert_eq!(
            weights,
            [0.0],
            "dropped records must zero their selection weight"
        );
        assert!(
            cache_layers.is_empty(),
            "dropped records must not pack a metadata tail"
        );
        assert_eq!(plan.counters.promoted_count, 0);
        // The zeroed weight then frees the light's pool slot, so a dropped
        // light holds no shadow region and draws no world depth.
        let mut assignment = [3];
        clear_zero_weight_promoted_assignments(&[Some(0)], &weights, &[None], &[], &mut assignment);
        assert_eq!(assignment, [postretro_lighting::NO_SHADOW_SLOT]);
    }

    #[test]
    fn missing_cache_layer_drops_animated_record_at_raw_index_and_restores_full_delta() {
        let mut records = vec![PromotedBakedLightRecord {
            global_light_index: 42,
            pool_kind: PromotedShadowPoolKind::Spot,
            slot: 3,
            weight: 0.75,
            // Deliberately distinct from the static selection index so an
            // animated roster index cannot zero `promoted_static_weights[0]`.
            source: PromotedBakedLightSource::AnimatedBaked {
                animated_baked_index: 2,
            },
        }];
        let mut selected_static_weights = [0.4];
        let mut animated_states = vec![
            PromotedBakedLightState {
                weight: 0.1,
                ..PromotedBakedLightState::default()
            },
            PromotedBakedLightState {
                weight: 0.2,
                ..PromotedBakedLightState::default()
            },
            PromotedBakedLightState {
                weight: 0.75,
                pool_kind: Some(PromotedShadowPoolKind::Spot),
                slot: 3,
                ..PromotedBakedLightState::default()
            },
        ];
        let mut plan = PromotedDepthCacheFramePlan::default();

        let cache_layers = apply_promoted_cache_layers(
            &mut records,
            &mut selected_static_weights,
            &mut animated_states,
            &mut plan,
        );

        assert!(records.is_empty());
        assert!(cache_layers.is_empty());
        assert_eq!(
            selected_static_weights,
            [0.4],
            "an AnimatedBakedLights index must not alias into static weights"
        );
        assert_eq!(
            animated_baked_promotion_weight(2, animated_states.get(2)),
            0.0,
            "dropping the runtime cache record restores compose's full (1-w) delta"
        );
        assert_eq!(animated_states[0].weight, 0.1);
        assert_eq!(animated_states[1].weight, 0.2);
        assert_eq!(plan.counters.promoted_count, 0);
        // The reset state frees the light's pool slot, as the static drop does.
        let mut assignment = [3];
        clear_zero_weight_promoted_assignments(
            &[None],
            &selected_static_weights,
            &[Some(2)],
            &animated_states,
            &mut assignment,
        );
        assert_eq!(assignment, [postretro_lighting::NO_SHADOW_SLOT]);
    }

    #[test]
    fn receiver_despawn_resets_animated_state_and_full_delta_compose_factor() {
        let mut state = PromotedBakedLightState {
            weight: 0.75,
            sticky_remaining: STICKY_SECONDS,
            pool_kind: Some(PromotedShadowPoolKind::Cube),
            slot: 1,
            last_score: 4.0,
            ..PromotedBakedLightState::default()
        };

        assert!(reset_animated_promotion_without_receiver(&mut state, false));
        assert_eq!(
            animated_baked_promotion_weight(5, Some(&state)),
            0.0,
            "a despawned receiver restores compose's full `(1 - w)` delta"
        );
        assert_eq!(state.pool_kind, None);
        assert_eq!(state.slot, 0);
        assert_eq!(state.sticky_remaining, 0.0);

        let mut retained = PromotedBakedLightState {
            weight: 0.75,
            ..PromotedBakedLightState::default()
        };
        assert!(!reset_animated_promotion_without_receiver(
            &mut retained,
            true
        ));
        assert_eq!(retained.weight, 0.75);
    }

    #[test]
    fn terminal_incumbents_release_before_ranking() {
        let lookup = build_promotion_candidate_lookup(
            &[Some(0), Some(1), None, None],
            &[None, None, Some(0), Some(1)],
            2,
            2,
        );
        let incumbent = |weight| PromotedBakedLightState {
            weight,
            pool_kind: Some(PromotedShadowPoolKind::Spot),
            slot: 1,
            ..PromotedBakedLightState::default()
        };
        let mut selected_static_states = vec![incumbent(0.05), incumbent(0.5)];
        let mut animated_baked_states = vec![incumbent(0.5), incumbent(0.05)];
        let visible_lights = [false; 4];
        let has_shadow_receiver = [true, true, false, true];

        release_promoted_baked_incumbents_before_ranking(
            &mut selected_static_states,
            &mut animated_baked_states,
            &lookup,
            &visible_lights,
            &has_shadow_receiver,
            0.03,
        );

        assert_eq!(selected_static_states[0].pool_kind, None);
        assert_eq!(selected_static_states[0].weight, 0.0);
        assert_eq!(selected_static_states[1].weight, 0.5);
        assert_eq!(animated_baked_states[0].pool_kind, None);
        assert_eq!(animated_baked_states[0].weight, 0.0);
        assert_eq!(animated_baked_states[1].pool_kind, None);
        assert_eq!(animated_baked_states[1].weight, 0.0);
    }

    #[test]
    fn shared_pool_eviction_atomically_restores_full_delta_and_zeros_forward_tail() {
        let source = dynamic_shadow_light(postretro_level_loader::LightType::Spot);
        let mut state = PromotedBakedLightState {
            weight: 0.75,
            sticky_remaining: STICKY_SECONDS,
            pool_kind: Some(PromotedShadowPoolKind::Spot),
            slot: 3,
            last_score: 4.0,
            ..PromotedBakedLightState::default()
        };

        advance_animated_promoted_baked_state(&mut state, None, 1.0 / 60.0);

        assert_eq!(
            animated_baked_promotion_weight(0, Some(&state)),
            0.0,
            "an evicted light cannot retain a forward share without a shadow slot",
        );
        assert_eq!(1.0 - animated_baked_promotion_weight(0, Some(&state)), 1.0);
        let mut tail = postretro_lighting::pack_light(&source);
        apply_animated_promotion_to_tail_record(&mut tail, 0, &state);
        for offset in [16, 20, 24] {
            assert_eq!(read_light_float(&tail, offset), 0.0);
        }
        assert_eq!(
            u32::from_ne_bytes(
                tail[postretro_lighting::SHADOW_SLOT_BYTE_OFFSET
                    ..postretro_lighting::SHADOW_SLOT_BYTE_OFFSET + 4]
                    .try_into()
                    .unwrap(),
            ),
            postretro_lighting::NO_SHADOW_SLOT,
        );
        assert_eq!(state.weight, 0.0);
        assert_eq!(state.sticky_remaining, 0.0);
        assert_eq!(state.pool_kind, None);
        assert_eq!(state.slot, 0);
        assert_eq!(state.last_score, 0.0);
    }

    // Regression: selected-static promotion kept a partial compose subtraction
    // after a shared-pool challenger removed the only forward shadow record.
    #[test]
    fn selected_static_visibility_fade_keeps_its_slot_but_challenger_eviction_resets_weight() {
        let mut state = PromotedBakedLightState {
            weight: 0.75,
            sticky_remaining: STICKY_SECONDS,
            pool_kind: Some(PromotedShadowPoolKind::Spot),
            slot: 2,
            last_score: 4.0,
            ..PromotedBakedLightState::default()
        };

        let visibility_loss = Some((PromotedShadowPoolKind::Spot, 2, 2.0, false));
        advance_selected_static_promoted_baked_state(&mut state, visibility_loss, 1.0 / 60.0);
        assert_eq!(state.pool_kind, Some(PromotedShadowPoolKind::Spot));
        assert_eq!(
            state.weight, 0.75,
            "visibility loss demotes only while the incumbent slot can still emit the forward arm",
        );

        advance_selected_static_promoted_baked_state(&mut state, None, 1.0 / 60.0);
        assert_eq!(state.pool_kind, None);
        assert_eq!(state.slot, 0);
        assert_eq!(state.sticky_remaining, 0.0);
        assert_eq!(state.last_score, 0.0);
        assert_eq!(
            1.0 - state.weight,
            1.0,
            "challenger eviction must atomically restore the complete baked contribution",
        );
    }

    #[test]
    fn first_drawn_frame_promotion_starts_whole_later_promotion_ramps() {
        let promoted = Some((PromotedShadowPoolKind::Spot, 0, 1.0, true));
        let mut first = PromotedBakedLightState::default();
        advance_promoted_baked_state(
            &mut first,
            promoted,
            promotion_frame_dt(Some(1.0 / 60.0), true),
        );
        assert_eq!(first.weight, 1.0, "a first-frame promotion starts whole");

        let mut later = PromotedBakedLightState::default();
        let frame = promotion_frame_dt(Some(1.0 / 60.0), false);
        advance_promoted_baked_state(&mut later, promoted, frame);
        assert!(
            later.weight > 0.0 && later.weight < 1.0,
            "a later promotion ramps"
        );
        let mut frames = 1;
        while later.weight < 1.0 {
            advance_promoted_baked_state(&mut later, promoted, frame);
            frames += 1;
        }
        assert_eq!(frames, (PROMOTE_SECONDS * 60.0).round() as usize);
    }

    #[test]
    fn promoted_weight_step_is_reversible_and_clamped() {
        let w = step_toward(0.0, 1.0, 0.5);
        assert!((w - 0.5).abs() < 1.0e-6);
        let w = step_toward(w, 0.0, 0.2);
        assert!((w - 0.3).abs() < 1.0e-6);
        assert_eq!(step_toward(0.95, 1.0, 0.2), 1.0);
        assert_eq!(step_toward(0.05, 0.0, 0.2), 0.0);
    }

    #[test]
    fn animated_tail_uses_one_state_weight_without_cross_light_bleed() {
        let source = dynamic_shadow_light(postretro_level_loader::LightType::Spot);
        let mut first = postretro_lighting::pack_light(&source);
        let mut second = postretro_lighting::pack_light(&source);
        let mut unpromoted = postretro_lighting::pack_light(&source);
        let mut overflow = postretro_lighting::pack_light(&source);
        let first_state = PromotedBakedLightState {
            weight: 0.25,
            pool_kind: Some(PromotedShadowPoolKind::Spot),
            slot: 3,
            ..PromotedBakedLightState::default()
        };
        let second_state = PromotedBakedLightState {
            weight: 0.75,
            pool_kind: Some(PromotedShadowPoolKind::Cube),
            slot: 1,
            ..PromotedBakedLightState::default()
        };

        apply_animated_promotion_to_tail_record(&mut first, 0, &first_state);
        apply_animated_promotion_to_tail_record(&mut second, 1, &second_state);
        apply_animated_promotion_to_tail_record(
            &mut unpromoted,
            2,
            &PromotedBakedLightState::default(),
        );
        // The cap is keyed by raw AnimatedBakedLights index, not batch
        // position. An over-cap state cannot affect a prior valid tail.
        apply_animated_promotion_to_tail_record(
            &mut overflow,
            MAX_ANIMATED_BAKED_LIGHTS,
            &PromotedBakedLightState {
                weight: 1.0,
                pool_kind: Some(PromotedShadowPoolKind::Spot),
                slot: 0,
                ..PromotedBakedLightState::default()
            },
        );

        let read_rgb = |record: &[u8]| [16, 20, 24].map(|offset| read_light_float(record, offset));
        assert_eq!(read_rgb(&first), [0.25, 0.25, 0.25]);
        assert_eq!(read_rgb(&second), [0.75, 0.75, 0.75]);
        assert_eq!(
            read_rgb(&unpromoted),
            [0.0, 0.0, 0.0],
            "w=0 leaves the reserved runtime tail byte-identical to no runtime radiance",
        );
        assert_eq!(read_rgb(&overflow), [0.0, 0.0, 0.0]);
        assert_eq!(
            animated_baked_promotion_weight(0, Some(&first_state))
                + (1.0 - animated_baked_promotion_weight(0, Some(&first_state))),
            1.0,
            "forward w and compose (1-w) derive from the identical state entry",
        );
    }

    // Regression: the tail was re-weighted from the previous frame's weighted
    // upload, so a promoted term decayed as w^n between bridge uploads.
    #[test]
    fn animated_tail_weight_does_not_compound_across_frames_without_bridge_upload() {
        let animated = dynamic_shadow_light(postretro_level_loader::LightType::Spot);
        let authored = postretro_lighting::pack_light(&animated).to_vec();
        let states = [PromotedBakedLightState {
            weight: 0.5,
            pool_kind: Some(PromotedShadowPoolKind::Spot),
            slot: 3,
            ..PromotedBakedLightState::default()
        }];

        // Each frame starts from the previous weighted upload, as
        // `build_count_split_light_upload` does when the bridge is idle.
        let mut uploaded = authored.clone();
        let mut frames = Vec::new();
        for _ in 0..3 {
            let mut bytes = uploaded.clone();
            restore_authored_animated_tail(&mut bytes, &authored);
            patch_animated_promotion_tail_records(&mut bytes, 0, 1, &states);
            frames.push(bytes.clone());
            uploaded = bytes;
        }

        for offset in [16, 20, 24] {
            assert_eq!(
                read_light_float(&frames[0], offset),
                0.5 * read_light_float(&authored, offset),
            );
        }
        assert!(
            frames.windows(2).all(|pair| pair[0] == pair[1]),
            "a steady w must upload identical tail records every frame",
        );

        let mut without_snapshot = authored.clone();
        restore_authored_animated_tail(&mut without_snapshot, &[]);
        assert!(without_snapshot.iter().all(|&byte| byte == 0));
    }

    // Regression: an all-non-promotable sparse roster took the empty-candidate
    // return after resetting w, leaving authored RGB live in retained tail rows.
    #[test]
    fn empty_candidate_sparse_roster_zeros_every_retained_animated_tail_row() {
        let dynamic = dynamic_shadow_light(postretro_level_loader::LightType::Point);
        let animated = dynamic_shadow_light(postretro_level_loader::LightType::Spot);
        let dynamic_record = postretro_lighting::pack_light(&dynamic);
        let mut bytes = dynamic_record.to_vec();
        bytes.resize(
            dynamic_record.len() + 3 * postretro_lighting::GPU_LIGHT_SIZE,
            0,
        );
        let authored = postretro_lighting::pack_light_with_slot(&animated, 4);
        let row_one = 2 * postretro_lighting::GPU_LIGHT_SIZE;
        let row_two = 3 * postretro_lighting::GPU_LIGHT_SIZE;
        bytes[row_one..row_one + postretro_lighting::GPU_LIGHT_SIZE].copy_from_slice(&authored);
        bytes[row_two..row_two + postretro_lighting::GPU_LIGHT_SIZE].copy_from_slice(&authored);
        let retained_len = bytes.len();
        let states = vec![PromotedBakedLightState::default(); 3];

        patch_animated_promotion_tail_records(&mut bytes, 1, 3, &states);

        assert_eq!(
            bytes.len(),
            retained_len,
            "raw roster count must stay stable"
        );
        assert_eq!(
            &bytes[..postretro_lighting::GPU_LIGHT_SIZE],
            &dynamic_record
        );
        for animated_baked_index in 0..3 {
            let start = (1 + animated_baked_index) * postretro_lighting::GPU_LIGHT_SIZE;
            let record = &bytes[start..start + postretro_lighting::GPU_LIGHT_SIZE];
            for offset in [16, 20, 24] {
                assert_eq!(read_light_float(record, offset), 0.0);
            }
            assert_eq!(
                u32::from_ne_bytes(
                    record[postretro_lighting::SHADOW_SLOT_BYTE_OFFSET
                        ..postretro_lighting::SHADOW_SLOT_BYTE_OFFSET + 4]
                        .try_into()
                        .unwrap(),
                ),
                postretro_lighting::NO_SHADOW_SLOT,
            );
            assert_eq!(
                u32::from_ne_bytes(
                    record[postretro_lighting::CUBE_SLOT_BYTE_OFFSET
                        ..postretro_lighting::CUBE_SLOT_BYTE_OFFSET + 4]
                        .try_into()
                        .unwrap(),
                ),
                postretro_lighting::NO_SHADOW_SLOT,
            );
        }
    }

    // Regression: capture changed Pass B's state after the forward tail had
    // already been packed and uploaded with the natural ramp weight.
    #[test]
    fn capture_promotion_override_controls_compose_and_forward_tail_radiance() {
        let source = dynamic_shadow_light(postretro_level_loader::LightType::Spot);
        let mut animated_states = [PromotedBakedLightState {
            weight: 0.5,
            pool_kind: Some(PromotedShadowPoolKind::Spot),
            slot: 3,
            ..PromotedBakedLightState::default()
        }];
        let mut promoted_records = [PromotedBakedLightRecord {
            global_light_index: 7,
            pool_kind: PromotedShadowPoolKind::Spot,
            slot: 3,
            weight: 0.5,
            source: PromotedBakedLightSource::AnimatedBaked {
                animated_baked_index: 0,
            },
        }];
        let read_rgb = |record: &[u8]| [16, 20, 24].map(|offset| read_light_float(record, offset));
        let read_slot = |record: &[u8]| {
            u32::from_ne_bytes(
                record[postretro_lighting::SHADOW_SLOT_BYTE_OFFSET
                    ..postretro_lighting::SHADOW_SLOT_BYTE_OFFSET + 4]
                    .try_into()
                    .expect("GpuLight shadow-slot bytes"),
            )
        };

        apply_capture_promotion_weights(
            CapturePromotionTargets {
                static_states: &mut [],
                static_weights: &mut [],
                animated_states: &mut animated_states,
                records: &mut promoted_records,
            },
            &[capture_pin(CapturePromotionRow::AnimatedBaked(0), 0.0)],
        )
        .expect("assigned animated promotion accepts capture override");
        let mut zero_weight_tail = postretro_lighting::pack_light(&source);
        apply_animated_promotion_to_tail_record(&mut zero_weight_tail, 0, &animated_states[0]);
        assert_eq!(1.0 - animated_states[0].weight, 1.0);
        assert_eq!(promoted_records[0].weight, 0.0);
        assert_eq!(read_rgb(&zero_weight_tail), [0.0; 3]);
        assert_eq!(
            read_slot(&zero_weight_tail),
            postretro_lighting::NO_SHADOW_SLOT,
            "w=0 removes the forward radiance and disables its shadow slot",
        );

        apply_capture_promotion_weights(
            CapturePromotionTargets {
                static_states: &mut [],
                static_weights: &mut [],
                animated_states: &mut animated_states,
                records: &mut promoted_records,
            },
            &[capture_pin(CapturePromotionRow::AnimatedBaked(0), 1.0)],
        )
        .expect("assigned animated promotion accepts capture override");
        let mut full_weight_tail = postretro_lighting::pack_light(&source);
        apply_animated_promotion_to_tail_record(&mut full_weight_tail, 0, &animated_states[0]);
        assert_eq!(1.0 - animated_states[0].weight, 0.0);
        assert_eq!(promoted_records[0].weight, 1.0);
        assert_eq!(read_rgb(&full_weight_tail), [1.0; 3]);
        assert_eq!(
            read_slot(&full_weight_tail),
            3,
            "w=1 keeps the authored forward radiance and assigned shadow slot",
        );
    }

    // A selected-static override pins the record, its state, and the weight
    // the handoff compose reads, and reports that the buffer needs a re-upload.
    #[test]
    fn capture_promotion_override_pins_selected_static_record_state_and_weight() {
        let mut static_states = [
            PromotedBakedLightState::default(),
            PromotedBakedLightState {
                weight: 1.0,
                pool_kind: Some(PromotedShadowPoolKind::Cube),
                slot: 1,
                ..PromotedBakedLightState::default()
            },
        ];
        let mut static_weights = [0.0, 1.0];
        let mut promoted_records = [PromotedBakedLightRecord {
            global_light_index: 4,
            pool_kind: PromotedShadowPoolKind::Cube,
            slot: 1,
            weight: 1.0,
            source: PromotedBakedLightSource::SelectedStatic { selection_index: 1 },
        }];

        let pinned = apply_capture_promotion_weights(
            CapturePromotionTargets {
                static_states: &mut static_states,
                static_weights: &mut static_weights,
                animated_states: &mut [],
                records: &mut promoted_records,
            },
            &[capture_pin(CapturePromotionRow::SelectedStatic(1), 0.0)],
        )
        .expect("an assigned selected-static promotion accepts a capture override");

        assert!(pinned, "a pinned static weight must be re-uploaded");
        assert_eq!(static_states[1].weight, 0.0);
        assert_eq!(static_weights, [0.0, 0.0]);
        assert_eq!(promoted_records[0].weight, 0.0);
        assert_eq!(
            (promoted_records[0].pool_kind, promoted_records[0].slot),
            (PromotedShadowPoolKind::Cube, 1),
            "a pinned w=0 keeps the natural slot assignment",
        );
    }

    // A pinned row on a light that holds no slot would change nothing, so a
    // capture asserting on it could pass vacuously. It must fail instead, and
    // leave every earlier row in the batch unpinned.
    #[test]
    fn capture_promotion_override_rejects_selected_static_row_without_a_slot() {
        let mut static_states = [
            PromotedBakedLightState {
                weight: 1.0,
                pool_kind: Some(PromotedShadowPoolKind::Spot),
                slot: 0,
                ..PromotedBakedLightState::default()
            },
            PromotedBakedLightState::default(),
        ];
        let mut static_weights = [1.0, 0.0];
        let mut promoted_records = [PromotedBakedLightRecord {
            global_light_index: 2,
            pool_kind: PromotedShadowPoolKind::Spot,
            slot: 0,
            weight: 1.0,
            source: PromotedBakedLightSource::SelectedStatic { selection_index: 0 },
        }];

        let error = apply_capture_promotion_weights(
            CapturePromotionTargets {
                static_states: &mut static_states,
                static_weights: &mut static_weights,
                animated_states: &mut [],
                records: &mut promoted_records,
            },
            &[
                capture_pin(CapturePromotionRow::SelectedStatic(0), 0.0),
                CapturePromotionPin {
                    tag: "unslotted_light".into(),
                    ..capture_pin(CapturePromotionRow::SelectedStatic(1), 0.0)
                },
            ],
        )
        .expect_err("an unpromoted selected-static row must fail the capture");

        let message = error.to_string();
        assert!(
            message.contains(
                "force_promotion tag `unslotted_light` (selected-static row 1) \
                 did not win a shadow-pool slot"
            ),
            "the failure must name the authored tag: {error:#}",
        );
        assert_eq!(static_weights, [1.0, 0.0], "no row may be partially pinned");
        assert_eq!(promoted_records[0].weight, 1.0);
        assert_eq!(static_states[0].capture_natural_weight, None);
    }

    // A pinned w=0 must keep its record on a frame rendered at the previous
    // frame's instant (dt 0), as measurement's output frame is.
    #[test]
    fn capture_pin_at_zero_keeps_its_record_on_a_same_instant_frame() {
        for row in [
            CapturePromotionRow::SelectedStatic(0),
            CapturePromotionRow::AnimatedBaked(0),
        ] {
            let natural = PromotedBakedLightState {
                weight: 1.0,
                sticky_remaining: STICKY_SECONDS,
                pool_kind: Some(PromotedShadowPoolKind::Spot),
                slot: 2,
                last_score: 4.0,
                ..PromotedBakedLightState::default()
            };
            let mut static_states = [natural];
            let mut animated_states = [natural];
            let mut static_weights = [1.0];
            let source = match row {
                CapturePromotionRow::SelectedStatic(_) => {
                    PromotedBakedLightSource::SelectedStatic { selection_index: 0 }
                }
                CapturePromotionRow::AnimatedBaked(_) => PromotedBakedLightSource::AnimatedBaked {
                    animated_baked_index: 0,
                },
            };
            let assigned = Some((PromotedShadowPoolKind::Spot, 2, 4.0, true));
            // A timed frame, then the output frame at the same instant.
            for frame_dt in [1.0 / 60.0, 0.0] {
                restore_capture_natural_weights(&mut static_states, &mut animated_states);
                let state = match row {
                    CapturePromotionRow::SelectedStatic(_) => {
                        advance_selected_static_promoted_baked_state(
                            &mut static_states[0],
                            assigned,
                            frame_dt,
                        );
                        static_states[0]
                    }
                    CapturePromotionRow::AnimatedBaked(_) => {
                        advance_animated_promoted_baked_state(
                            &mut animated_states[0],
                            assigned,
                            frame_dt,
                        );
                        animated_states[0]
                    }
                };
                // The record pass's push condition, for both kinds.
                assert!(
                    state.weight > 0.0 && state.pool_kind.is_some(),
                    "{row:?} at dt {frame_dt}: the lifecycle must still push a record",
                );
                let mut records = [PromotedBakedLightRecord {
                    global_light_index: 0,
                    pool_kind: PromotedShadowPoolKind::Spot,
                    slot: 2,
                    weight: state.weight,
                    source,
                }];
                apply_capture_promotion_weights(
                    CapturePromotionTargets {
                        static_states: &mut static_states,
                        static_weights: &mut static_weights,
                        animated_states: &mut animated_states,
                        records: &mut records,
                    },
                    &[capture_pin(row, 0.0)],
                )
                .unwrap_or_else(|error| {
                    panic!("{row:?} at dt {frame_dt}: a pinned w=0 must keep its slot: {error:#}")
                });
                assert_eq!(records[0].weight, 0.0);
                let pinned = match row {
                    CapturePromotionRow::SelectedStatic(_) => {
                        assert_eq!(static_weights, [0.0]);
                        static_states[0]
                    }
                    CapturePromotionRow::AnimatedBaked(_) => animated_states[0],
                };
                assert_eq!(pinned.weight, 0.0);
                assert_eq!(pinned.capture_natural_weight, Some(1.0));
            }
        }
    }

    fn capture_pin(row: CapturePromotionRow, weight: f32) -> CapturePromotionPin {
        CapturePromotionPin {
            row,
            weight,
            tag: "pinned_light".into(),
        }
    }

    // The pure score sort, promoted-baked cap, and tier-neutral eviction
    // hysteresis now live in `postretro_lighting::shadow_ranking` — their
    // regression tests (cap-full static swap, dynamic⇄static eviction, the 1.25x
    // margin) moved there with the code. This module keeps the renderer-owned
    // state tests below.

    #[test]
    fn zero_weight_promoted_static_assignment_is_cleared_before_occupancy() {
        let selection_indices = [Some(0), None, Some(1)];
        let weights = [0.0, 0.25];
        let mut assignment = [2, 3, 4];

        clear_zero_weight_promoted_assignments(
            &selection_indices,
            &weights,
            &[None, None, None],
            &[],
            &mut assignment,
        );

        assert_eq!(assignment[0], postretro_lighting::NO_SHADOW_SLOT);
        assert_eq!(assignment[1], 3, "dynamic assignments are not touched");
        assert_eq!(assignment[2], 4, "nonzero promoted assignments survive");
    }

    #[test]
    fn animated_baked_state_holds_a_short_dark_strobe_then_releases_a_long_one() {
        let mut state = PromotedBakedLightState::default();
        let spot = Some((PromotedShadowPoolKind::Spot, 0, 1.0, true));

        // While lookahead sees the imminent bright interval, a single frame
        // ramp reaches full weight and arms the sticky hold.
        advance_promoted_baked_state(&mut state, spot, PROMOTE_SECONDS);
        assert_eq!(state.weight, 1.0);
        assert_eq!(state.sticky_remaining, STICKY_SECONDS);

        // A dark trough shorter than STICKY_SECONDS holds the existing slot
        // and fades neither side of the baked/runtime handoff.
        let dark = Some((PromotedShadowPoolKind::Spot, 0, 1.0, false));
        advance_promoted_baked_state(&mut state, dark, STICKY_SECONDS - 0.01);
        assert_eq!(state.weight, 1.0);
        advance_promoted_baked_state(&mut state, dark, 0.01);
        assert_eq!(state.weight, 1.0);

        // P6b: a sustained dark pulse exhausts sticky time then demotes all
        // the way to zero, returning the shared-pool budget to challengers.
        advance_promoted_baked_state(&mut state, dark, DEMOTE_SECONDS);
        assert_eq!(state.weight, 0.0);
        let mut assignment = [0];
        clear_zero_weight_promoted_assignments(&[None], &[], &[Some(0)], &[state], &mut assignment);
        assert_eq!(assignment, [postretro_lighting::NO_SHADOW_SLOT]);

        // Under a free budget the next bright window can claim a slot and
        // restart its ramp, rather than leaving the animated state latched off.
        advance_promoted_baked_state(&mut state, spot, PROMOTE_SECONDS);
        assert_eq!(state.weight, 1.0);
        assert_eq!(state.pool_kind, Some(PromotedShadowPoolKind::Spot));
    }

    #[test]
    fn released_animated_candidate_can_lose_the_shared_pool_to_a_higher_score_dynamic() {
        // `is_promoted_baked` is only the shared cap accounting flag. After a
        // release it does not reserve the slot ahead of a stronger
        // dynamic candidate.
        let candidates = [
            postretro_lighting::shadow_ranking::SlotCandidate {
                candidate_index: 0,
                score: 1.0,
                is_promoted_baked: true,
                mirror_only: false,
            },
            postretro_lighting::shadow_ranking::SlotCandidate {
                candidate_index: 1,
                score: 3.0,
                is_promoted_baked: false,
                mirror_only: false,
            },
        ];
        let assignment = postretro_lighting::shadow_ranking::assign_slots_with_hysteresis(
            &candidates,
            &[],
            1,
            1,
            2,
            EVICTION_MARGIN,
        );
        assert_eq!(assignment[0], postretro_lighting::NO_SHADOW_SLOT);
        assert_eq!(assignment[1], 0);
    }

    #[test]
    fn animated_candidates_share_budget_with_deterministic_ties_including_empty_roster() {
        // Candidate index is the deterministic final tie-break, including
        // animated roster index order. The shared promoted cap applies before
        // any distinct animated reservation could be created.
        let candidates = (0..3)
            .map(
                |candidate_index| postretro_lighting::shadow_ranking::SlotCandidate {
                    candidate_index,
                    score: 1.0,
                    is_promoted_baked: true,
                    mirror_only: false,
                },
            )
            .collect::<Vec<_>>();
        let assignment = postretro_lighting::shadow_ranking::assign_slots_with_hysteresis(
            &candidates,
            &[],
            2,
            2,
            3,
            EVICTION_MARGIN,
        );
        assert_eq!(assignment, vec![0, 1, postretro_lighting::NO_SHADOW_SLOT]);

        let empty = postretro_lighting::shadow_ranking::assign_slots_with_hysteresis(
            &[],
            &[],
            2,
            2,
            0,
            EVICTION_MARGIN,
        );
        assert!(empty.is_empty());
    }

    #[test]
    fn animated_candidate_gate_reads_its_own_roster_brightness_not_dynamic_space() {
        // The dynamic prefix deliberately has a conflicting value at index 0.
        // Only the AnimatedBakedLights roster value at index 1 may gate the
        // animated candidate; a short/missing animated vector fails closed.
        assert_eq!(
            candidate_gate_brightness(
                &[10, 11],
                &[None, Some(1)],
                1,
                &[Some(0), Some(1)],
                &[0.95, 0.25],
                &[0.1, 0.8],
            ),
            0.8
        );
        assert_eq!(
            candidate_gate_brightness(
                &[10, 11],
                &[None, Some(1)],
                1,
                &[Some(0), Some(1)],
                &[0.95, 0.25],
                &[0.1],
            ),
            0.0
        );
    }

    #[test]
    fn selected_static_entity_gate_uses_planned_instances_only() {
        use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
        use postretro_model::ModelHandle;
        use postretro_model::sample_params::MeshSampleParams;
        use postretro_render_cpu::mesh_instances::{
            MeshFramePlan, ModelDrawGroup, PlannedInstance,
        };
        use postretro_render_data::cone_frustum::Aabb;
        use postretro_render_data::influence::LightInfluence;

        let light = MapLight {
            origin: [0.0, 0.0, 0.0],
            light_type: LightType::Spot,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 4.0,
            cone_angle_inner: 0.3,
            cone_angle_outer: 0.4,
            cone_direction: [0.0, 0.0, -1.0],
            is_dynamic: false,
            casts_entity_shadows: true,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: ShadowType::StaticLightMap,
        };
        let influence = LightInfluence {
            center: Vec3::ZERO,
            radius: 4.0,
        };
        let planned_inside = PlannedInstance {
            transform: glam::Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)),
            shadow_bias_scale: 1.0,
            palette_base: 0,
            fade_owner: postretro_model::fade_store::FadeOwner::Entity(1),
            palette_cache_key: postretro_render_cpu::mesh_instances::MeshPaletteCacheKey::Entity(1),
            bounds: Aabb {
                min: Vec3::splat(-0.5),
                max: Vec3::splat(0.5),
            },
            sample: MeshSampleParams::stateless(0.0),
            pose_inputs: None,
            resample: true,
            forward_visible: false,
            dynamic_shadow_visible: false,
            mirror: postretro_render_cpu::mesh_instances::MirrorReach::Hidden,
            ghost_look: None,
            glow: None,
            skips_near_dissolve: false,
        };
        let planned_outside = PlannedInstance {
            transform: glam::Mat4::from_translation(Vec3::new(20.0, 0.0, 0.0)),
            fade_owner: postretro_model::fade_store::FadeOwner::Entity(2),
            palette_cache_key: postretro_render_cpu::mesh_instances::MeshPaletteCacheKey::Entity(2),
            ..planned_inside.clone()
        };
        let plan = MeshFramePlan {
            groups: vec![ModelDrawGroup {
                model: ModelHandle::from("grunt"),
                instance_offset: 0,
                instances: vec![planned_outside, planned_inside],
            }],
            instance_count: 2,
            dropped: 0,
        };

        assert!(
            !selected_static_light_has_shadow_entity(&light, Some(&influence), None),
            "without a planned/renderable mesh set, raw mesh inputs must not promote a static light",
        );
        assert!(
            selected_static_light_has_shadow_entity(&light, Some(&influence), Some(&plan)),
            "planned shadow-only instances may promote selected static lights",
        );
    }

    #[test]
    fn selected_static_mover_gate_uses_active_mover_aabbs() {
        use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
        use postretro_render_data::cone_frustum::Aabb;
        use postretro_render_data::influence::LightInfluence;

        let light = MapLight {
            origin: [0.0, 0.0, 0.0],
            light_type: LightType::Spot,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 4.0,
            cone_angle_inner: 0.3,
            cone_angle_outer: 0.4,
            cone_direction: [0.0, 0.0, -1.0],
            is_dynamic: false,
            casts_entity_shadows: true,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: ShadowType::StaticLightMap,
        };
        let influence = LightInfluence {
            center: Vec3::ZERO,
            radius: 4.0,
        };
        let inside = rigid_occluder_depth::MoverOccluderAabb {
            mover_id: 7,
            world_aabb: Aabb {
                min: Vec3::new(3.5, -0.5, -0.5),
                max: Vec3::new(4.5, 0.5, 0.5),
            },
        };
        let outside = rigid_occluder_depth::MoverOccluderAabb {
            mover_id: 8,
            world_aabb: Aabb {
                min: Vec3::new(5.0, -0.5, -0.5),
                max: Vec3::new(6.0, 0.5, 0.5),
            },
        };

        assert!(
            !selected_static_light_has_mover_occluder(&light, Some(&influence), &[]),
            "an empty per-frame mover set preserves the prior mesh-only result",
        );
        assert!(
            !selected_static_light_has_mover_occluder(&light, Some(&influence), &[outside]),
            "a mover beyond the influence radius cannot promote the static light",
        );
        assert!(
            selected_static_light_has_mover_occluder(&light, Some(&influence), &[inside]),
            "an active mover alone makes the static light promotion-relevant",
        );
    }
}
