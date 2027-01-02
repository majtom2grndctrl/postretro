// One frame of the slot pick, owned, and the steps the pick is checked against.
// See: context/lib/rendering_pipeline.md §4 (Dynamic direct), §7.3a (Pool rank)

use glam::Vec3;
use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
use postretro_lighting::NO_SHADOW_SLOT;
use postretro_render_cpu::mesh_instances::MeshFramePlan;
use postretro_render_data::cone_frustum::Aabb;
use postretro_render_data::influence::LightInfluence;

use super::promotion_lifecycle::{
    advance_animated_promoted_baked_state, advance_selected_static_promoted_baked_state,
    release_promoted_baked_incumbents_before_ranking, reset_animated_promotion_without_receiver,
};
use super::promotion_pick::*;
use super::promotion_prediction::advance_predicted_states;
use super::renderer_lighting::{
    build_level_light_index_lookup, shadow_candidate_is_promoted_baked,
    shadow_candidate_reaches_visible_cell,
};
use super::renderer_mirror_lights::AdmissionTags;
use super::renderer_types::{
    MAX_ANIMATED_BAKED_LIGHTS, PromotedBakedLightState, PromotedShadowPoolKind,
};
use super::rigid_occluder_depth::MoverOccluderAabb;

pub(super) const NEAR: f32 = 0.1;
pub(super) const FRAME: f32 = 1.0 / 60.0;

pub(super) type Cells = Vec<(Vec3, Vec3)>;

/// Which list a candidate comes from. A baked one carries its row there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Role {
    Dynamic,
    Selected(usize),
    Animated(usize),
    /// Baked, in neither list.
    Plain,
}

/// One frame's inputs, owned.
#[derive(Clone, Debug)]
pub(super) struct Frame {
    pub(super) lights: Vec<MapLight>,
    pub(super) influences: Vec<LightInfluence>,
    pub(super) source_indices: Vec<usize>,
    pub(super) selection_indices: Vec<Option<usize>>,
    pub(super) animated_baked_indices: Vec<Option<usize>>,
    pub(super) level_light_source_indices: Vec<usize>,
    pub(super) static_states: Vec<PromotedBakedLightState>,
    pub(super) animated_states: Vec<PromotedBakedLightState>,
    pub(super) reach: Cells,
    pub(super) mirror: Cells,
    pub(super) plan: Option<MeshFramePlan>,
    pub(super) movers: Vec<MoverOccluderAabb>,
    pub(super) effective_brightness: Vec<f32>,
    pub(super) animated_window_brightness: Vec<f32>,
    pub(super) frame_dt: f32,
    pub(super) spot: Pool,
    pub(super) cube: Pool,
    pub(super) held_mirror_only: Vec<bool>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Pool {
    pub(super) capacity: usize,
    pub(super) promoted_cap: usize,
    pub(super) prior: Vec<u32>,
}

/// What a frame decides: the slots, the gates, and every promotion's state
/// after the lifecycle step the slots lead to.
#[derive(Debug, PartialEq)]
pub(super) struct Decided {
    pub(super) spot: Vec<u32>,
    pub(super) cube: Vec<u32>,
    pub(super) eligible: Vec<bool>,
    pub(super) mirror_only: Vec<bool>,
    pub(super) has_receiver: Vec<bool>,
    /// Printed, which keeps every bit of a float's value.
    pub(super) states: String,
}

impl Frame {
    /// The camera at the origin, no cell bounds, both pools empty and roomy.
    pub(super) fn new() -> Self {
        Self {
            lights: Vec::new(),
            influences: Vec::new(),
            source_indices: Vec::new(),
            selection_indices: Vec::new(),
            animated_baked_indices: Vec::new(),
            level_light_source_indices: Vec::new(),
            static_states: Vec::new(),
            animated_states: Vec::new(),
            reach: Vec::new(),
            mirror: Vec::new(),
            plan: None,
            movers: Vec::new(),
            effective_brightness: Vec::new(),
            animated_window_brightness: Vec::new(),
            frame_dt: FRAME,
            spot: Pool {
                capacity: 4,
                promoted_cap: 4,
                prior: Vec::new(),
            },
            cube: Pool {
                capacity: 4,
                promoted_cap: 4,
                prior: Vec::new(),
            },
            held_mirror_only: Vec::new(),
        }
    }

    /// Add a light `distance` metres down +x. Returns its candidate index.
    pub(super) fn push(
        &mut self,
        role: Role,
        light_type: LightType,
        distance: f32,
        range: f32,
    ) -> usize {
        let index = self.lights.len();
        // Source indices run apart from candidate ones, as a level's do.
        let source = 3 * index + 1;
        let dynamic = role == Role::Dynamic;
        self.lights
            .push(light(light_type, distance, range, dynamic));
        self.influences.push(LightInfluence {
            center: Vec3::new(distance, 0.0, 0.0),
            radius: range,
        });
        self.source_indices.push(source);
        let (selection, animated) = match role {
            Role::Selected(row) => (Some(row), None),
            Role::Animated(row) => (None, Some(row)),
            Role::Dynamic | Role::Plain => (None, None),
        };
        self.selection_indices.push(selection);
        self.animated_baked_indices.push(animated);
        if dynamic {
            self.level_light_source_indices.push(source);
        }
        let grow = |states: &mut Vec<_>, row: Option<usize>| {
            let len = states.len().max(row.map_or(0, |row| row + 1));
            states.resize(len, PromotedBakedLightState::default());
        };
        grow(&mut self.static_states, selection);
        grow(&mut self.animated_states, animated);
        index
    }

    /// A mover with unit bounds `distance` metres down +x.
    pub(super) fn push_mover(&mut self, distance: f32) {
        let at = Vec3::new(distance, 0.0, 0.0);
        self.movers.push(MoverOccluderAabb {
            mover_id: self.movers.len() as u32,
            world_aabb: Aabb {
                min: at - 0.5,
                max: at + 0.5,
            },
        });
    }

    pub(super) fn pick(&self) -> PromotionPick {
        let mut pick = PromotionPick::default();
        self.pick_into(&mut pick);
        pick
    }

    pub(super) fn pick_into(&self, pick: &mut PromotionPick) {
        let movers = self.movers.iter().map(|mover| mover.world_aabb);
        let meshes = mesh_receiver_bounds(self.plan.as_ref());
        let receivers: Vec<Aabb> = meshes.chain(movers).collect();
        self.pick_for(&receivers, pick);
    }

    /// The held frame that predicts this one, a frame of `dt` on: its level's
    /// states after.
    pub(super) fn predict(&mut self, dt: f32) {
        let mut pick = PromotionPick::default();
        let held = Self {
            frame_dt: dt,
            held_mirror_only: Vec::new(),
            ..self.clone()
        };
        held.pick_into(&mut pick);
        advance_predicted_states(
            &pick,
            &mut self.static_states,
            &mut self.animated_states,
            dt,
        );
    }

    /// Draw the frame, so that its states are the next one's: each baked
    /// light's weight, and whether it holds a slot.
    pub(super) fn draw(&mut self) -> Vec<(f32, bool)> {
        let pick = self.pick();
        let (static_states, animated_states) = self.advanced(
            self.static_states.clone(),
            self.animated_states.clone(),
            &pick,
        );
        (self.static_states, self.animated_states) = (static_states, animated_states);
        (self.spot.prior, self.cube.prior) = (pick.spot, pick.cube);
        self.weights()
    }

    pub(super) fn weights(&self) -> Vec<(f32, bool)> {
        let states = self.static_states.iter().chain(&self.animated_states);
        states
            .map(|state| (state.weight, state.pool_kind.is_some()))
            .collect()
    }

    pub(super) fn pick_for(&self, receivers: &[Aabb], pick: &mut PromotionPick) {
        pick_promotions(
            &ShadowCandidates {
                lights: &self.lights,
                influences: &self.influences,
                source_indices: &self.source_indices,
                selection_indices: &self.selection_indices,
                animated_baked_indices: &self.animated_baked_indices,
                level_light_source_indices: &self.level_light_source_indices,
            },
            &PromotionFacts {
                camera_position: Vec3::ZERO,
                camera_near_clip: NEAR,
                reachable_cell_aabbs: &self.reach,
                mirror_reach: &self.mirror,
                receivers,
                dynamic_lights: true,
                effective_brightness: &self.effective_brightness,
                animated_window_brightness: &self.animated_window_brightness,
                static_states: &self.static_states,
                animated_states: &self.animated_states,
                frame_dt: self.frame_dt,
                spot_capacity: self.spot.capacity,
                spot_promoted_cap: self.spot.promoted_cap,
                cube_capacity: self.cube.capacity,
                cube_promoted_cap: self.cube.promoted_cap,
                held_mirror_only: &self.held_mirror_only,
                prior_spot: &self.spot.prior,
                prior_cube: &self.cube.prior,
            },
            pick,
        );
    }

    pub(super) fn decided(&self) -> Decided {
        self.decided_over(&mut PromotionPick::default())
    }

    /// [`Self::decided`] into the lists an earlier frame's pick filled.
    pub(super) fn decided_over(&self, pick: &mut PromotionPick) -> Decided {
        self.pick_into(pick);
        let states = self.advanced(
            self.static_states.clone(),
            self.animated_states.clone(),
            pick,
        );
        Decided {
            spot: pick.spot.clone(),
            cube: pick.cube.clone(),
            eligible: pick.eligible.clone(),
            mirror_only: pick.mirror_only.clone(),
            has_receiver: pick.has_receiver.clone(),
            states: format!("{states:?}"),
        }
    }

    /// The same frame, one step at a time on the level's own state: the gates
    /// from the planned instances and movers themselves, the release written
    /// into the states, then a ranking of each pool.
    pub(super) fn decided_in_steps(&self) -> Decided {
        let count = self.lights.len();
        let mut eligible = vec![false; count];
        let mut mirror_only = vec![false; count];
        let mut has_receiver = vec![false; count];
        let brightness_lookup = build_level_light_index_lookup(&self.level_light_source_indices);
        for (i, light) in self.lights.iter().enumerate() {
            if self.animated_baked_indices[i].is_some_and(|row| row >= MAX_ANIMATED_BAKED_LIGHTS) {
                continue;
            }
            let influence = self.influences.get(i);
            let baked = shadow_candidate_is_promoted_baked(
                &self.selection_indices,
                &self.animated_baked_indices,
                i,
            );
            if baked {
                let mesh = self.plan.iter().flat_map(|plan| &plan.groups).any(|group| {
                    group.instances.iter().any(|instance| {
                        !instance.mirror.is_only()
                            && baked_light_reaches_receiver(
                                light,
                                influence,
                                &[instance.bounds.transformed(&instance.transform)],
                            )
                    })
                });
                let mover = self.movers.iter().any(|mover| {
                    baked_light_reaches_receiver(light, influence, &[mover.world_aabb])
                });
                has_receiver[i] = mesh || mover;
                if !has_receiver[i] {
                    continue;
                }
            }
            let in_view = shadow_candidate_reaches_visible_cell(light, influence, &self.reach);
            let in_mirror = !in_view
                && !self.mirror.is_empty()
                && shadow_candidate_reaches_visible_cell(light, influence, &self.mirror);
            let brightness = candidate_gate_brightness(
                &self.source_indices,
                &self.animated_baked_indices,
                i,
                &brightness_lookup,
                &self.effective_brightness,
                &self.animated_window_brightness,
            );
            if (in_view || in_mirror) && brightness >= 0.01 {
                eligible[i] = true;
                mirror_only[i] = in_mirror;
            }
        }

        let mut static_states = self.static_states.clone();
        let mut animated_states = self.animated_states.clone();
        let lookup = build_promotion_candidate_lookup(
            &self.selection_indices,
            &self.animated_baked_indices,
            static_states.len(),
            animated_states.len(),
        );
        release_promoted_baked_incumbents_before_ranking(
            &mut static_states,
            &mut animated_states,
            &lookup,
            &eligible,
            &has_receiver,
            self.frame_dt,
        );
        let rank = |pool_kind, pool: &Pool| {
            assign_shadow_pool_slots_with_promoted_baked(
                ShadowRankingState {
                    candidate_lights: &self.lights,
                    selection_indices: &self.selection_indices,
                    animated_baked_indices: &self.animated_baked_indices,
                    promoted_static_states: &static_states,
                    promoted_animated_states: &animated_states,
                    prior_assignment: &pool.prior,
                },
                ShadowPoolSlotAssignmentInputs {
                    pool_kind,
                    camera_position: Vec3::ZERO,
                    camera_near_clip: NEAR,
                    eligible_lights: &eligible,
                    capacity: pool.capacity,
                    promoted_cap: pool.promoted_cap,
                    promotion_candidate_lookup: &lookup,
                    admission: AdmissionTags {
                        mirror_present: !self.mirror.is_empty(),
                        mirror_only: &mirror_only,
                        held_mirror_only: &self.held_mirror_only,
                    },
                },
            )
        };
        let mut pick = PromotionPick::default();
        pick.spot = rank(PromotedShadowPoolKind::Spot, &self.spot);
        if self.cube.capacity > 0 {
            pick.cube = rank(PromotedShadowPoolKind::Cube, &self.cube);
        }
        pick.eligible = eligible.clone();
        pick.mirror_only = mirror_only.clone();
        pick.has_receiver = has_receiver.clone();
        pick.lookup = lookup;
        let states = self.advanced(static_states, animated_states, &pick);
        Decided {
            spot: pick.spot,
            cube: pick.cube,
            eligible,
            mirror_only,
            has_receiver,
            states: format!("{states:?}"),
        }
    }

    /// Every promotion's state after the slots in `pick`, as the renderer's
    /// record pass steps them.
    pub(super) fn advanced(
        &self,
        mut static_states: Vec<PromotedBakedLightState>,
        mut animated_states: Vec<PromotedBakedLightState>,
        pick: &PromotionPick,
    ) -> (Vec<PromotedBakedLightState>, Vec<PromotedBakedLightState>) {
        let assigned = |candidate: Option<usize>| {
            let candidate = candidate?;
            let slot = |assignment: &[u32]| {
                let slot = assignment.get(candidate).copied();
                slot.filter(|&slot| slot != NO_SHADOW_SLOT)
            };
            let (kind, slot) = slot(&pick.spot)
                .map(|slot| (PromotedShadowPoolKind::Spot, slot))
                .or_else(|| slot(&pick.cube).map(|slot| (PromotedShadowPoolKind::Cube, slot)))?;
            let score = candidate_slot_score(&self.lights[candidate], Vec3::ZERO, NEAR);
            Some((kind, slot, score, pick.eligible[candidate]))
        };
        for (row, state) in static_states.iter_mut().enumerate() {
            let holds = assigned(pick.lookup.selected_static[row]);
            advance_selected_static_promoted_baked_state(state, holds, self.frame_dt);
        }
        for (row, state) in animated_states.iter_mut().enumerate() {
            let candidate = pick.lookup.animated_baked[row];
            let receiver = candidate.is_some_and(|candidate| pick.has_receiver[candidate]);
            if !reset_animated_promotion_without_receiver(state, receiver) {
                advance_animated_promoted_baked_state(state, assigned(candidate), self.frame_dt);
            }
        }
        (static_states, animated_states)
    }

    /// The pick's answer, once it agrees with the steps.
    pub(super) fn agreed(&self) -> Decided {
        let decided = self.decided();
        assert_eq!(decided, self.decided_in_steps(), "{self:#?}");
        decided
    }
}

pub(super) fn light(
    light_type: LightType,
    distance: f32,
    range: f32,
    is_dynamic: bool,
) -> MapLight {
    MapLight {
        origin: [f64::from(distance), 0.0, 0.0],
        light_type,
        intensity: 1.0,
        color: [1.0; 3],
        falloff_model: FalloffModel::Linear,
        falloff_range: range,
        cone_angle_inner: 0.3,
        cone_angle_outer: 0.4,
        cone_direction: [0.0, 0.0, -1.0],
        is_dynamic,
        casts_entity_shadows: true,
        animated_slot: None,
        tags: vec![],
        cell_index: 0,
        shadow_type: ShadowType::StaticLightMap,
    }
}

/// A cell from `from` to `to` metres down x, holding the x axis.
pub(super) fn cell(from: f32, to: f32) -> (Vec3, Vec3) {
    (Vec3::new(from, -1.0, -1.0), Vec3::new(to, 1.0, 1.0))
}

/// A promotion that holds `slot`, whose sticky time has run out.
pub(super) fn holding(
    kind: PromotedShadowPoolKind,
    slot: u32,
    weight: f32,
) -> PromotedBakedLightState {
    PromotedBakedLightState {
        weight,
        pool_kind: Some(kind),
        slot,
        ..PromotedBakedLightState::default()
    }
}
