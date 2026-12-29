// The slot pick as a pure function: named cases, and agreement with its own steps written out.
// See: context/lib/rendering_pipeline.md §4 (Dynamic direct), §7.3a (Pool rank)

use std::cell::Cell;

use glam::Vec3;
use postretro_level_format::alpha_lights::ALPHA_LIGHT_LEAF_UNASSIGNED;
use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
use postretro_lighting::NO_SHADOW_SLOT;
use postretro_render_cpu::mesh_instances::{MeshFramePlan, MirrorReach};
use postretro_render_data::cone_frustum::Aabb;
use postretro_render_data::influence::LightInfluence;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

use super::promotion_lifecycle::{
    DEMOTE_SECONDS, STICKY_SECONDS, advance_animated_promoted_baked_state,
    advance_selected_static_promoted_baked_state, release_promoted_baked_incumbents_before_ranking,
    reset_animated_promotion_without_receiver,
};
use super::promotion_pick::*;
use super::promotion_pick_test_fixtures::{planned_instance, world_plan};
use super::renderer_lighting::{
    build_level_light_index_lookup, shadow_candidate_is_promoted_baked,
    shadow_candidate_reaches_visible_cell,
};
use super::renderer_mirror_lights::AdmissionTags;
use super::renderer_types::{
    MAX_ANIMATED_BAKED_LIGHTS, PromotedBakedLightState, PromotedShadowPoolKind,
};
use super::rigid_occluder_depth::MoverOccluderAabb;

const NEAR: f32 = 0.1;
const FRAME: f32 = 1.0 / 60.0;

type Cells = Vec<(Vec3, Vec3)>;

/// Which list a candidate comes from. A baked one carries its row there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Dynamic,
    Selected(usize),
    Animated(usize),
    /// Baked, in neither list.
    Plain,
}

/// One frame's inputs, owned.
#[derive(Clone, Debug)]
struct Frame {
    lights: Vec<MapLight>,
    influences: Vec<LightInfluence>,
    source_indices: Vec<usize>,
    selection_indices: Vec<Option<usize>>,
    animated_baked_indices: Vec<Option<usize>>,
    level_light_source_indices: Vec<usize>,
    static_states: Vec<PromotedBakedLightState>,
    animated_states: Vec<PromotedBakedLightState>,
    reach: Cells,
    mirror: Cells,
    plan: Option<MeshFramePlan>,
    movers: Vec<MoverOccluderAabb>,
    effective_brightness: Vec<f32>,
    animated_window_brightness: Vec<f32>,
    frame_dt: f32,
    spot: Pool,
    cube: Pool,
    held_mirror_only: Vec<bool>,
}

#[derive(Clone, Debug, Default)]
struct Pool {
    capacity: usize,
    promoted_cap: usize,
    prior: Vec<u32>,
}

/// What a frame decides: the slots, the gates, and every promotion's state
/// after the lifecycle step the slots lead to.
#[derive(Debug, PartialEq)]
struct Decided {
    spot: Vec<u32>,
    cube: Vec<u32>,
    eligible: Vec<bool>,
    mirror_only: Vec<bool>,
    has_receiver: Vec<bool>,
    /// Printed, which keeps every bit of a float's value.
    states: String,
}

impl Frame {
    /// The camera at the origin, no cell bounds, both pools empty and roomy.
    fn new() -> Self {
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
    fn push(&mut self, role: Role, light_type: LightType, distance: f32, range: f32) -> usize {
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
    fn push_mover(&mut self, distance: f32) {
        let at = Vec3::new(distance, 0.0, 0.0);
        self.movers.push(MoverOccluderAabb {
            mover_id: self.movers.len() as u32,
            world_aabb: Aabb {
                min: at - 0.5,
                max: at + 0.5,
            },
        });
    }

    fn pick(&self) -> PromotionPick {
        let movers: Vec<Aabb> = self.movers.iter().map(|mover| mover.world_aabb).collect();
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
                mesh_receivers: &mesh_receiver_bounds(self.plan.as_ref()),
                mover_receivers: &movers,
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
        )
    }

    fn decided(&self) -> Decided {
        let pick = self.pick();
        let states = self.advanced(
            self.static_states.clone(),
            self.animated_states.clone(),
            &pick,
        );
        Decided {
            spot: pick.spot,
            cube: pick.cube,
            eligible: pick.eligible,
            mirror_only: pick.mirror_only,
            has_receiver: pick.has_receiver,
            states,
        }
    }

    /// The same frame, one step at a time on the level's own state: the gates
    /// from the planned instances and movers themselves, the release written
    /// into the states, then a ranking of each pool.
    fn decided_in_steps(&self) -> Decided {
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
        let pick = PromotionPick {
            spot: rank(PromotedShadowPoolKind::Spot, &self.spot),
            cube: if self.cube.capacity > 0 {
                rank(PromotedShadowPoolKind::Cube, &self.cube)
            } else {
                Vec::new()
            },
            eligible: eligible.clone(),
            mirror_only: mirror_only.clone(),
            has_receiver: has_receiver.clone(),
            lookup,
        };
        let states = self.advanced(static_states, animated_states, &pick);
        Decided {
            spot: pick.spot,
            cube: pick.cube,
            eligible,
            mirror_only,
            has_receiver,
            states,
        }
    }

    /// Every promotion's state after the slots in `pick`, as the renderer's
    /// record pass steps them.
    fn advanced(
        &self,
        mut static_states: Vec<PromotedBakedLightState>,
        mut animated_states: Vec<PromotedBakedLightState>,
        pick: &PromotionPick,
    ) -> String {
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
        format!("{static_states:?} {animated_states:?}")
    }

    /// The pick's answer, once it agrees with the steps.
    fn agreed(&self) -> Decided {
        let decided = self.decided();
        assert_eq!(decided, self.decided_in_steps(), "{self:#?}");
        decided
    }
}

fn light(light_type: LightType, distance: f32, range: f32, is_dynamic: bool) -> MapLight {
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
fn cell(from: f32, to: f32) -> (Vec3, Vec3) {
    (Vec3::new(from, -1.0, -1.0), Vec3::new(to, 1.0, 1.0))
}

/// A promotion that holds `slot`, whose sticky time has run out.
fn holding(kind: PromotedShadowPoolKind, slot: u32, weight: f32) -> PromotedBakedLightState {
    PromotedBakedLightState {
        weight,
        pool_kind: Some(kind),
        slot,
        ..PromotedBakedLightState::default()
    }
}

// Each gate alone keeps a baked light out; with all open it takes a slot in
// its type's pool. A mesh and a mover each serve as the receiver.
#[test]
fn a_baked_light_takes_a_slot_only_with_every_gate_open() {
    for (light_type, role) in [
        (LightType::Spot, Role::Selected(0)),
        (LightType::Point, Role::Selected(0)),
        (LightType::Spot, Role::Animated(0)),
        (LightType::Point, Role::Animated(0)),
    ] {
        let mut open = Frame::new();
        open.push(role, light_type, 4.0, 3.0);
        open.reach = vec![cell(2.0, 6.0)];
        open.animated_window_brightness = vec![1.0];
        open.push_mover(5.0);
        let seated = |frame: &Frame| {
            let decided = frame.agreed();
            let (own, other) = match light_type {
                LightType::Spot => (decided.spot[0], decided.cube[0]),
                _ => (decided.cube[0], decided.spot[0]),
            };
            assert_eq!(other, NO_SHADOW_SLOT, "{role:?} {light_type:?}: wrong pool");
            own != NO_SHADOW_SLOT
        };
        assert!(seated(&open), "{role:?} {light_type:?}");

        let mut by_mesh = open.clone();
        by_mesh.movers.clear();
        by_mesh.plan = Some(world_plan(vec![planned_instance(
            Vec3::new(5.0, 0.0, 0.0),
            MirrorReach::Hidden,
        )]));
        assert!(seated(&by_mesh), "{role:?} {light_type:?}: a mesh receiver");

        let mut no_receiver = open.clone();
        no_receiver.movers.clear();
        no_receiver.push_mover(20.0);
        let mut out_of_reach = open.clone();
        out_of_reach.reach = vec![cell(20.0, 24.0)];
        let mut in_no_cell = open.clone();
        in_no_cell.lights[0].cell_index = ALPHA_LIGHT_LEAF_UNASSIGNED;
        for (closed, frame) in [
            ("receiver", no_receiver),
            ("reach", out_of_reach),
            ("cell", in_no_cell),
        ] {
            assert!(!seated(&frame), "{role:?} {light_type:?}: {closed}");
        }
        if matches!(role, Role::Animated(_)) {
            let mut dark = open.clone();
            dark.animated_window_brightness = vec![0.0];
            assert!(!seated(&dark), "{role:?} {light_type:?}: dark");
        }
    }
}

// A light whose fade ends within the frame gives its slot to a challenger on
// that frame; one with weight left keeps it, though it scores less.
#[test]
fn a_fade_that_ends_this_frame_frees_its_slot_for_this_frames_ranking() {
    for role in [Role::Selected(0), Role::Animated(0)] {
        let mut frame = Frame::new();
        let fading = frame.push(role, LightType::Spot, 30.0, 40.0);
        let challenger = frame.push(Role::Dynamic, LightType::Spot, 32.0, 40.0);
        // The fading light's receiver stays, but its reach is gone.
        frame.lights[fading].cell_index = ALPHA_LIGHT_LEAF_UNASSIGNED;
        frame.push_mover(30.0);
        frame.spot.capacity = 1;
        let weight = 0.5;
        let states = match role {
            Role::Animated(_) => &mut frame.animated_states,
            _ => &mut frame.static_states,
        };
        states[0] = holding(PromotedShadowPoolKind::Spot, 0, weight);

        let kept = frame.agreed();
        assert_eq!(kept.spot[fading], 0, "{role:?}");
        assert_eq!(kept.spot[challenger], NO_SHADOW_SLOT, "{role:?}");

        frame.frame_dt = weight * DEMOTE_SECONDS;
        let freed = frame.agreed();
        assert_eq!(freed.spot[fading], NO_SHADOW_SLOT, "{role:?}");
        assert_eq!(freed.spot[challenger], 0, "{role:?}");
    }
}

// The mirror's lights are eligible only through the mirror's cells, and take
// what the main view leaves.
#[test]
fn a_light_only_the_mirror_reaches_ranks_after_the_main_views() {
    let mut frame = Frame::new();
    let mirrored = frame.push(Role::Dynamic, LightType::Spot, 2.0, 1.0);
    let main = frame.push(Role::Dynamic, LightType::Spot, 20.0, 1.0);
    frame.reach = vec![cell(19.0, 21.0)];
    frame.mirror = vec![cell(1.0, 3.0)];
    frame.spot.capacity = 1;
    let decided = frame.agreed();
    assert_eq!(decided.mirror_only, [true, false]);
    assert_eq!(decided.spot[mirrored], NO_SHADOW_SLOT);
    assert_eq!(decided.spot[main], 0);

    frame.mirror.clear();
    assert_eq!(frame.agreed().eligible, [false, true]);
}

#[test]
fn without_a_cube_pool_no_point_light_is_assigned() {
    let mut frame = Frame::new();
    frame.push(Role::Dynamic, LightType::Point, 2.0, 4.0);
    assert_eq!(frame.agreed().cube, [0]);
    frame.cube.capacity = 0;
    let decided = frame.agreed();
    assert!(decided.cube.is_empty());
    assert_eq!(decided.eligible, [true]);
}

/// One generated light: its role and type, where it is, and what it held.
type LightSeed = (
    (u8, bool, bool, bool),
    (f32, f32, f32),
    (bool, bool, u32, f32, f32),
    (bool, (u32, u32), f32),
);

fn light_seed() -> impl Strategy<Value = LightSeed> {
    (
        // Role, spot or point, a row left empty before its own, in no cell.
        (
            0u8..12,
            any::<bool>(),
            any::<bool>(),
            proptest::bool::weighted(0.1),
        ),
        // Distance, falloff range, influence radius over it.
        (
            -12.0f32..12.0,
            1.0f32..8.0,
            prop_oneof![Just(1.0f32), 0.2f32..1.5],
        ),
        // A held promotion: any, in the spot pool, its slot, weight, sticky time.
        (
            any::<bool>(),
            any::<bool>(),
            0u32..5,
            prop_oneof![Just(1.0f32), Just(0.05), 0.0f32..1.0],
            prop_oneof![Just(0.0f32), 0.0f32..STICKY_SECONDS],
        ),
        // Held as the mirror's, last frame's slot in each pool, brightness.
        (
            any::<bool>(),
            (prior_slot(), prior_slot()),
            prop_oneof![Just(1.0f32), Just(0.0), Just(0.01)],
        ),
    )
}

fn prior_slot() -> impl Strategy<Value = u32> {
    prop_oneof![Just(NO_SHADOW_SLOT), 0u32..5]
}

fn cells(most: usize) -> impl Strategy<Value = Cells> {
    proptest::collection::vec((-12.0f32..12.0, 0.5f32..6.0), 0..=most).prop_map(|cells| {
        cells
            .iter()
            .map(|&(at, size)| cell(at, at + size))
            .collect()
    })
}

fn pool() -> impl Strategy<Value = Pool> {
    (0usize..5, 0usize..4).prop_map(|(capacity, promoted_cap)| Pool {
        capacity,
        promoted_cap,
        prior: Vec::new(),
    })
}

fn frame() -> impl Strategy<Value = Frame> {
    let instances = proptest::option::of(proptest::collection::vec((-12.0f32..12.0, 0u8..3), 0..4));
    (
        proptest::collection::vec(light_seed(), 1..10),
        (cells(3), cells(2)),
        (instances, proptest::collection::vec(-12.0f32..12.0, 0..3)),
        (pool(), pool()),
        prop_oneof![Just(0.0f32), Just(FRAME), Just(0.25), Just(0.3)],
        // How much of each brightness list the bridge has sent.
        (0usize..10, 0usize..20),
    )
        .prop_map(
            |(seeds, (reach, mirror), (instances, movers), (spot, cube), frame_dt, sent)| {
                let mut frame = Frame::new();
                (frame.reach, frame.mirror) = (reach, mirror);
                (frame.spot, frame.cube) = (spot, cube);
                frame.frame_dt = frame_dt;
                frame.plan = instances.map(|instances| {
                    world_plan(
                        instances
                            .into_iter()
                            .map(|(at, mirror)| {
                                let mirror = match mirror {
                                    0 => MirrorReach::Hidden,
                                    1 => MirrorReach::AlsoMain,
                                    _ => MirrorReach::Only,
                                };
                                planned_instance(Vec3::new(at, 0.0, 0.0), mirror)
                            })
                            .collect(),
                    )
                });
                for at in movers {
                    frame.push_mover(at);
                }
                for seed in seeds {
                    push_seed(&mut frame, seed);
                }
                frame.effective_brightness.truncate(sent.0);
                frame.animated_window_brightness.truncate(sent.1);
                frame
            },
        )
}

fn push_seed(frame: &mut Frame, seed: LightSeed) {
    let (
        (role, is_spot, skips_row, in_no_cell),
        (distance, range, influence),
        (promoted, in_spot, slot, weight, sticky_remaining),
        (held, (prior_spot, prior_cube), brightness),
    ) = seed;
    let state = PromotedBakedLightState {
        weight,
        sticky_remaining,
        last_score: 1.0,
        ..holding(
            if in_spot {
                PromotedShadowPoolKind::Spot
            } else {
                PromotedShadowPoolKind::Cube
            },
            slot,
            weight,
        )
    };
    let role = match role {
        0..4 => Role::Dynamic,
        4..7 => Role::Selected(frame.static_states.len() + usize::from(skips_row)),
        7..10 => Role::Animated(frame.animated_states.len() + usize::from(skips_row)),
        10 => Role::Animated(frame.animated_states.len().max(MAX_ANIMATED_BAKED_LIGHTS)),
        _ => Role::Plain,
    };
    let light_type = if is_spot {
        LightType::Spot
    } else {
        LightType::Point
    };
    let index = frame.push(role, light_type, distance, range);
    frame.influences[index].radius = range * influence;
    if in_no_cell {
        frame.lights[index].cell_index = ALPHA_LIGHT_LEAF_UNASSIGNED;
    }
    frame.held_mirror_only.push(held);
    frame.spot.prior.push(prior_spot);
    frame.cube.prior.push(prior_cube);
    match role {
        Role::Dynamic => frame.effective_brightness.push(brightness),
        Role::Selected(row) if promoted => frame.static_states[row] = state,
        Role::Animated(row) => {
            frame.animated_window_brightness.resize(row + 1, brightness);
            if promoted {
                frame.animated_states[row] = state;
            }
        }
        Role::Selected(_) | Role::Plain => {}
    }
}

// Over generated frames the pick agrees with its steps in every slot, gate and
// promotion state. The counts show the frames reach the cases that matter.
#[test]
fn the_pick_agrees_with_its_steps_over_generated_frames() {
    let config = Config {
        cases: 20_000,
        failure_persistence: None,
        ..Config::default()
    };
    let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
    let mut runner = TestRunner::new_with_rng(config, rng);
    let [promoted, mirrored, refused, released] = [const { Cell::new(0u32) }; 4];
    let bump = |count: &Cell<u32>, seen: bool| count.set(count.get() + u32::from(seen));
    runner
        .run(&frame(), |frame| {
            let decided = frame.decided();
            prop_assert_eq!(&decided, &frame.decided_in_steps());
            let count = frame.lights.len();
            let seated = |i: usize| {
                let holds =
                    |slots: &[u32]| slots.get(i).is_some_and(|&slot| slot != NO_SHADOW_SLOT);
                holds(&decided.spot) || holds(&decided.cube)
            };
            let baked = |i: usize| {
                shadow_candidate_is_promoted_baked(
                    &frame.selection_indices,
                    &frame.animated_baked_indices,
                    i,
                )
            };
            bump(&promoted, (0..count).any(|i| baked(i) && seated(i)));
            bump(
                &mirrored,
                (0..count).any(|i| decided.mirror_only[i] && seated(i)),
            );
            bump(
                &refused,
                (0..count).any(|i| baked(i) && decided.eligible[i] && !seated(i)),
            );
            let mut one_step_shorter = frame.clone();
            one_step_shorter.frame_dt = 0.0;
            bump(&released, one_step_shorter.pick().spot != decided.spot);
            Ok(())
        })
        .unwrap();
    for (case, count) in [
        ("a baked light seated", promoted),
        ("a mirror-only light seated", mirrored),
        ("a baked light refused by a full pool", refused),
        ("a fade's last step changing the slots", released),
    ] {
        assert!(count.get() > 200, "{case}: {} frames", count.get());
    }
}
