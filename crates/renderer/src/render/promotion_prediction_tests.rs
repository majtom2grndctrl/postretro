use glam::Vec3;
use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
use postretro_lighting::NO_SHADOW_SLOT;
use postretro_render_data::influence::LightInfluence;
use postretro_render_data::material::TextureMaterial;
use postretro_sim::alloc_probe::AllocSnapshot;

use super::*;
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::renderer_held_compose::HeldFrame;
use crate::render::{LevelGeometry, MoverOccluderAabb, PreviousLevelSet, level_world_to_geometry};

/// Every light's reach.
const RANGE: f32 = 6.0;
const FRAME: f64 = 1.0 / 60.0;

fn light(light_type: LightType, x: f32, is_dynamic: bool) -> MapLight {
    MapLight {
        origin: [f64::from(x), 0.0, 0.0],
        light_type,
        intensity: 1.0,
        color: [1.0; 3],
        falloff_model: FalloffModel::Linear,
        falloff_range: RANGE,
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

/// `spots` then `points`, a light every two metres down +x from each run's
/// start: more than either pool promotes.
fn baked(spots: usize, points: usize) -> Vec<MapLight> {
    let run =
        |light_type, count| (0..count).map(move |at| light(light_type, 2.0 * at as f32, false));
    run(LightType::Spot, spots)
        .chain(run(LightType::Point, points))
        .collect()
}

/// An unpublished set lit by `lights`, the baked ones selected for promotion.
fn build(renderer: &mut Renderer, lights: &[MapLight]) -> LevelSetId {
    let influences: Vec<LightInfluence> = lights
        .iter()
        .map(|light| LightInfluence {
            center: Vec3::new(light.origin[0] as f32, 0.0, 0.0),
            radius: RANGE,
        })
        .collect();
    let selected: Vec<u32> = (0..lights.len() as u32)
        .filter(|&at| !lights[at as usize].is_dynamic)
        .collect();
    build_selecting(renderer, lights, &influences, &selected)
}

fn build_selecting(
    renderer: &mut Renderer,
    lights: &[MapLight],
    influences: &[LightInfluence],
    selected: &[u32],
) -> LevelSetId {
    let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
    let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let payloads = world.take_gpu_lighting_payloads();
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    let geometry = LevelGeometry {
        lights,
        light_influences: influences,
        entity_shadow_lights: selected,
        ..level_world_to_geometry(&world, &materials)
    };
    let set = renderer.build_level_set(&geometry, payloads);
    set.expect("the set builds")
}

/// One viewer's frame: where it looks from, what it lights, and what it reaches.
struct Seen {
    eye: Vec3,
    receivers: Vec<Aabb>,
    reach: Vec<(Vec3, Vec3)>,
}

impl Seen {
    /// From `x`, a player standing there.
    fn at(x: f32) -> Self {
        let eye = Vec3::new(x, 0.0, 0.0);
        Self {
            eye,
            receivers: vec![Aabb {
                min: eye - 0.5,
                max: eye + 0.5,
            }],
            reach: Vec::new(),
        }
    }

    fn predict(&self, renderer: &mut Renderer, set: LevelSetId, now_seconds: f64) {
        let facts = HeldPromotionFacts {
            eye: self.eye,
            reachable_cell_aabbs: &self.reach,
            receivers: &self.receivers,
            animated_window_brightness: &[],
            now_seconds,
        };
        renderer
            .predict_held_promotions(set, &facts)
            .expect("the set is resident");
    }

    /// The published level's light slots for a frame at `now_seconds`.
    fn draw(&self, renderer: &mut Renderer, now_seconds: f64) {
        let movers: Vec<MoverOccluderAabb> = (0..)
            .zip(&self.receivers)
            .map(|(mover_id, &world_aabb)| MoverOccluderAabb {
                mover_id,
                world_aabb,
            })
            .collect();
        renderer.set_mover_aabbs(&movers);
        renderer.update_dynamic_light_slots(
            self.eye,
            SHADOW_NEAR_CLIP,
            &[],
            &[],
            &self.reach,
            now_seconds,
            None,
        );
        renderer.queue.flush_skipped_frame();
    }
}

fn publish(renderer: &mut Renderer, set: LevelSetId) {
    renderer.publish_level_set(set, PreviousLevelSet::Retire);
    renderer.start_next_promotions_whole();
    renderer.queue.flush_skipped_frame();
}

fn states(renderer: &Renderer, set: LevelSetId) -> Vec<PromotedBakedLightState> {
    renderer
        .level_set(set)
        .unwrap()
        .promoted_static_states
        .clone()
}

/// The lights at full weight, and none at any other but zero.
fn promoted(renderer: &Renderer, set: LevelSetId) -> Vec<usize> {
    let states = states(renderer, set);
    assert!(
        states
            .iter()
            .all(|state| [0.0, 1.0].contains(&state.weight))
    );
    (0..states.len())
        .filter(|&at| states[at].weight > 0.0)
        .collect()
}

/// The slot each candidate holds in either pool.
fn slots(renderer: &Renderer) -> [Vec<u32>; 2] {
    let full = renderer.full();
    let cube = full.cube_shadow_pool.as_ref();
    [
        full.spot_shadow_pool.slot_assignment.clone(),
        cube.map_or_else(Vec::new, |pool| pool.slot_assignment.clone()),
    ]
}

/// The pick a held level makes for a pose is the one the same level's first
/// frame makes there, whichever of the two ran first; and that frame, over the
/// prediction, keeps it.
#[test]
fn a_held_level_promotes_what_its_first_frame_would() {
    let test = "a_held_level_promotes_what_its_first_frame_would";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let lights = baked(16, 8);
    let mut far_reach = Seen::at(9.0);
    far_reach.reach = vec![(Vec3::new(14.0, -1.0, -1.0), Vec3::new(15.0, 1.0, 1.0))];
    for seen in [Seen::at(0.0), Seen::at(13.0), far_reach] {
        let fresh = build(&mut renderer, &lights);
        publish(&mut renderer, fresh);
        seen.draw(&mut renderer, 1.0);
        let first_frame = promoted(&renderer, fresh);
        assert!(first_frame.len() > 2, "{first_frame:?}");

        let held = build(&mut renderer, &lights);
        for frame in 0..4 {
            seen.predict(&mut renderer, held, 1.0 + f64::from(frame) * FRAME);
            assert_eq!(promoted(&renderer, held), first_frame, "held frame {frame}");
        }
        publish(&mut renderer, held);
        seen.draw(&mut renderer, 1.1);
        assert_eq!(promoted(&renderer, held), first_frame);
        for &at in &first_frame {
            assert!(
                states(&renderer, held)[at].pool_kind.is_some(),
                "light {at} is seated"
            );
        }
    }
    renderer.release_level_resources();
}

/// A level held beside one that runs changes nothing of it, and takes no slot
/// before it is published.
#[test]
fn a_prediction_leaves_the_running_levels_promotions_and_pools_alone() {
    let test = "a_prediction_leaves_the_running_levels_promotions_and_pools_alone";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let mut lights = baked(6, 4);
    lights.push(light(LightType::Spot, 3.0, true));
    lights.push(light(LightType::Point, 3.0, true));
    let running = build(&mut renderer, &lights);
    let held = build(&mut renderer, &lights);
    publish(&mut renderer, running);
    let seen = Seen::at(4.0);
    seen.draw(&mut renderer, 1.0);
    let before = (
        format!("{:?}", states(&renderer, running)),
        slots(&renderer),
    );
    assert!(before.1[0].iter().any(|&slot| slot != NO_SHADOW_SLOT));

    // An answer about the held level is asked for with no compose in between.
    let counted = |renderer: &Renderer| {
        let level = renderer.level_set(held).unwrap();
        let streaming = level.sh_streaming.as_ref().unwrap();
        streaming.counts_rows_stale_by(&level.promoted_static_weights)
    };
    for (frame, x) in (0..8).zip([0.0, 4.0].iter().cycle()) {
        Seen::at(*x).predict(&mut renderer, held, 1.0 + f64::from(frame) * FRAME);
        assert!(!promoted(&renderer, held).is_empty());
        let held = states(&renderer, held);
        assert!(held.iter().all(|state| state.pool_kind.is_none()));
        let after = (
            format!("{:?}", states(&renderer, running)),
            slots(&renderer),
        );
        assert_eq!(after, before, "frame {frame}");
        assert!(counted(&renderer), "frame {frame}");
    }
    // It ignores the level that runs.
    Seen::at(0.0).predict(&mut renderer, running, 2.0);
    assert_eq!(format!("{:?}", states(&renderer, running)), before.0);

    // Forgotten, the held level's lights go dark in what it composes from too.
    let lit = |renderer: &Renderer| {
        let weights = &renderer.level_set(held).unwrap().promoted_static_weights;
        weights.iter().any(|&weight| weight > 0.0)
    };
    assert!(lit(&renderer));
    renderer.forget_predicted_promotions(held);
    assert_eq!(promoted(&renderer, held), [0usize; 0]);
    assert!(!lit(&renderer));
    assert!(counted(&renderer));
    assert_eq!(format!("{:?}", states(&renderer, running)), before.0);
    renderer.release_level_resources();
}

/// Which dynamic lights shine as a held level is entered is not known, and a
/// frame that finds a slot taken only lets go of a promotion.
#[test]
fn a_prediction_gives_no_slot_to_a_dynamic_light() {
    let test = "a_prediction_gives_no_slot_to_a_dynamic_light";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let spots = renderer.full().spot_shadow_pool.textures.slots + 2;
    let mut lights = baked(1, 0);
    lights.extend((0..spots).map(|_| light(LightType::Spot, 4.0, true)));
    let held = build(&mut renderer, &lights);
    Seen::at(4.0).predict(&mut renderer, held, 1.0);
    assert_eq!(promoted(&renderer, held), [0]);
    renderer.release_level_resources();
}

/// It is promoted while it shines within a promotion of now, and loses its
/// weight at once with the last thing it lights, where a steady one lingers.
#[test]
fn a_prediction_promotes_an_animated_light_as_it_shines_on_something() {
    let test = "a_prediction_promotes_an_animated_light_as_it_shines_on_something";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let held = build(&mut renderer, &baked(2, 0));
    // The first of the two is the level's one animated light.
    let level = renderer.level_set_mut(held).unwrap();
    level.shadow_candidate_selection_indices[0] = None;
    level.shadow_candidate_animated_baked_indices[0] = Some(0);
    level.promoted_animated_states = vec![Default::default()];
    let mut now_seconds = 1.0;
    let mut weights = |brightness: f32, receivers: &[Aabb]| {
        now_seconds += FRAME;
        let facts = HeldPromotionFacts {
            eye: Vec3::ZERO,
            reachable_cell_aabbs: &[],
            receivers,
            animated_window_brightness: &[brightness],
            now_seconds,
        };
        renderer.predict_held_promotions(held, &facts).unwrap();
        let level = renderer.level_set(held).unwrap();
        let steady = level.promoted_static_states[1].weight;
        (level.promoted_animated_states[0].weight, steady)
    };
    let lit = Seen::at(1.0).receivers;
    assert_eq!(weights(0.0, &lit), (0.0, 1.0), "dark");
    assert_eq!(weights(0.5, &lit), (1.0, 1.0));
    assert_eq!(weights(0.5, &[]), (0.0, 1.0), "nothing to light");

    assert_eq!(weights(0.5, &lit), (1.0, 1.0));
    renderer.forget_predicted_promotions(held);
    let level = renderer.level_set(held).unwrap();
    assert_eq!(level.promoted_animated_states[0].weight, 0.0);
    renderer.release_level_resources();
}

/// A frame may let go of the held level after it predicted for it, and nothing
/// may wait to be written to a level that is released.
#[test]
fn predicted_weights_go_to_the_gpu_with_a_compose_that_reads_them() {
    let test = "predicted_weights_go_to_the_gpu_with_a_compose_that_reads_them";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let held = build(&mut renderer, &baked(6, 4));
    renderer.set_held_level_light(held, 0.0, &[]).unwrap();
    let compose = |renderer: &mut Renderer| {
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        renderer.record_held_sh_compose(&mut encoder, HeldFrame::WorldLess);
        renderer.queue.submit([encoder.finish()]);
        let level = renderer.level_set(held).unwrap();
        let sent: Vec<f32> = level
            .promoted_static_weight_scratch
            .as_chunks()
            .0
            .iter()
            .map(|bytes| f32::from_ne_bytes(*bytes))
            .collect();
        assert_eq!(sent, level.promoted_static_weights);
        sent.iter().any(|&weight| weight > 0.0)
    };

    Seen::at(4.0).predict(&mut renderer, held, 1.0);
    renderer.queue.assert_empty("a prediction");
    assert!(compose(&mut renderer));
    renderer.forget_predicted_promotions(held);
    renderer.queue.assert_empty("a prediction taken back");
    assert!(!compose(&mut renderer));

    Seen::at(4.0).predict(&mut renderer, held, 2.0);
    assert!(renderer.release_level_set(held));
}

/// Lights' slots go by index, and the next level's lights are others.
#[test]
fn no_slot_of_the_replaced_level_reaches_the_next_ones_first_pick() {
    let test = "no_slot_of_the_replaced_level_reaches_the_next_ones_first_pick";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    if renderer.full().cube_shadow_pool.is_none() {
        return;
    }
    // More of each type than its pool seats, so a kept slot shuts one out.
    let spots = renderer.full().spot_shadow_pool.textures.slots + 2;
    let lights: Vec<MapLight> = (0..spots)
        .map(|at| light(LightType::Spot, 0.25 * at as f32, true))
        .chain((0..CUBE_COUNT + 2).map(|at| light(LightType::Point, 0.25 * at as f32, true)))
        .collect();
    let near_the_first = Seen::at(-20.0);
    let near_the_last = Seen::at(20.0);

    let alone = build(&mut renderer, &lights);
    publish(&mut renderer, alone);
    near_the_first.draw(&mut renderer, 1.0);
    let expected = slots(&renderer);
    renderer.release_level_resources();

    let replaced = build(&mut renderer, &lights);
    publish(&mut renderer, replaced);
    near_the_last.draw(&mut renderer, 1.0);
    assert_ne!(
        slots(&renderer),
        expected,
        "control: the levels seat others"
    );
    let next = build(&mut renderer, &lights);
    publish(&mut renderer, next);
    assert_eq!(slots(&renderer), [const { Vec::<u32>::new() }; 2]);
    near_the_first.draw(&mut renderer, 1.0);
    assert_eq!(slots(&renderer), expected);
    renderer.release_level_resources();
}

/// It runs on frames another level is played on.
#[test]
fn a_warm_prediction_allocates_nothing() {
    let test = "a_warm_prediction_allocates_nothing";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let held = build(&mut renderer, &baked(24, 12));
    let poses: Vec<Seen> = (0..8).map(|at| Seen::at(4.0 * at as f32)).collect();
    let mut now = 1.0;
    for warm in [true, false] {
        for (at, seen) in poses.iter().enumerate() {
            now += FRAME;
            let probe = AllocSnapshot::arm();
            seen.predict(&mut renderer, held, now);
            let ready = renderer.held_promotions_composed(held);
            assert!(warm || probe.allocs_since() == 0, "pose {at}");
            assert!(ready, "nothing of it is composed yet");
            renderer.queue.flush_skipped_frame();
        }
    }
    renderer.release_level_resources();
}

/// Measurement: what one prediction costs under a baked map's own lights, seen
/// from the middle of each of its open cells in turn, with every cell in reach
/// and a receiver in each. The map is read on the CPU alone; its lights go to a
/// small level. In release:
///
/// ```text
/// POSTRETRO_PREDICTION_COST_MAP=content/dev/maps/horde-seam-b.prl \
///   cargo test --release -p postretro-renderer --lib \
///   prediction_cost_under_a_maps_lights -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement over a baked map, named by the environment"]
fn prediction_cost_under_a_maps_lights() {
    let map = std::env::var("POSTRETRO_PREDICTION_COST_MAP").expect("it names a map");
    let world = postretro_level_loader::load_prl(&map).expect("the map loads");
    let mut renderer =
        offscreen_renderer_or_skip("prediction_cost", 16, 16).expect("a renderer to measure");
    let selected = world.entity_shadow_lights();
    let held = build_selecting(
        &mut renderer,
        &world.lights,
        &world.light_influences,
        selected,
    );
    let open = world.cells.iter().filter(|cell| cell.is_drawable);
    let reach: Vec<(Vec3, Vec3)> = open
        .map(|cell| (cell.bounds_min, cell.bounds_max))
        .collect();
    let middles = reach.iter().map(|&(min, max)| (min + max) / 2.0);
    let receivers: Vec<Aabb> = middles
        .clone()
        .map(|at| Aabb {
            min: at - 0.5,
            max: at + 0.5,
        })
        .collect();
    let mut costs = Vec::new();
    for (frame, eye) in (0..2000).zip(middles.collect::<Vec<_>>().into_iter().cycle()) {
        let facts = HeldPromotionFacts {
            eye,
            reachable_cell_aabbs: &reach,
            receivers: &receivers,
            animated_window_brightness: &[],
            now_seconds: 1.0 + f64::from(frame) * FRAME,
        };
        let started = std::time::Instant::now();
        renderer.predict_held_promotions(held, &facts).unwrap();
        costs.push(started.elapsed());
        renderer.queue.flush_skipped_frame();
    }
    costs.sort_unstable();
    println!(
        "{map}: {} selected lights, {} cells and receivers: median {:?}, 99th {:?}, worst {:?}",
        selected.len(),
        reach.len(),
        costs[costs.len() / 2],
        costs[costs.len() * 99 / 100],
        costs[costs.len() - 1],
    );
    renderer.release_level_resources();
}
