//! What a held level is lit for against what its first frame lights, from the
//! real load, swap and frame: the same receivers, and the same baked lights
//! promoted, for players who arrive in the seam and for one who starts apart.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Held compose)

use postretro_entities::components::mesh::{MeshComponent, player_capsule_feet_origin_offset};
use postretro_foundation::{PlayerMovementComponent, Seat};
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_level_loader::{HandOut, LevelWorld, LightType, MapLight};
use postretro_render_data::cone_frustum::Aabb;
use postretro_render_data::influence::LightInfluence;

use super::super::super::super::super::seam_test_fixtures::trigger_tick;
use super::level::middle_of;
use super::prefetch::settled;
use super::walk::lit;
use super::*;
use crate::frame_loop::offscreen_frame::{DrawInstead, OffscreenFrame};
use crate::level_load::model_tests::record;
use crate::seam_transition::Holder;
use crate::spawn_pose::tests::movement_descriptor;
use crate::startup::lifecycle::lifecycle_commit_tests::MODEL;

const RADIUS: f32 = 0.3;
const HALF_HEIGHT: f32 = 0.5;
const EYE_HEIGHT: f32 = 0.3;
/// The start of the level entered, in the cell past its seam's.
const START: Vec3 = Vec3::new(22.0, 1.0, 1.5);
/// Turned, so that a body's bounds are not those of its model.
const HOST_YAW: f32 = 0.6;
/// Where a player in the seam stands from its middle.
const OFF_MIDDLE: Vec3 = Vec3::new(0.3, 0.2, 0.1);
/// How far a player's first tick may carry them from where they arrive.
const FIRST_TICK: f32 = 0.05;

fn standing(classname: &str, at: Vec3) -> MapEntityRecord {
    let keys: &[(&str, &str)] = match classname {
        "prop_mesh" => &[("model", MODEL)],
        _ => &[],
    };
    MapEntityRecord {
        origin: at.to_array(),
        ..record(classname, keys, 0)
    }
}

/// A prop in the seam's cell, one by the start, and one far from both.
fn placements() -> Vec<MapEntityRecord> {
    vec![
        standing("prop_mesh", Vec3::new(11.0, 0.5, 2.0)),
        standing("prop_mesh", Vec3::new(20.5, 0.5, 2.0)),
        standing("prop_mesh", Vec3::new(middle_of(6), 0.5, 2.0)),
        standing("player_spawn", START),
    ]
}

/// The level left: its props alone.
fn with_props(world: &mut LevelWorld) {
    lit(world);
    world.map_entities = placements();
}

/// The level entered: a door stands in its seam's cell.
fn with_a_door(world: &mut LevelWorld) {
    furnished(world);
    world.kinematic_geometry = crate::runtime_movers::spawn_state_tests::door(
        Vec3::new(9.0, 1.0, 1.0),
        Vec3::new(9.0, 9.0, 1.0),
    );
}

/// More baked lights along the level than either pool promotes, at uneven
/// steps so that no two score alike.
fn furnished(world: &mut LevelWorld) {
    lit(world);
    world.map_entities = placements();
    for (at, light_type) in (0..36).zip(
        [LightType::Spot, LightType::Spot, LightType::Point]
            .iter()
            .cycle(),
    ) {
        let origin = Vec3::new(1.0 + 0.83 * at as f32, 2.0, 0.7);
        let index = world.lights.len() as u32;
        world.lights.push(MapLight {
            light_type: *light_type,
            falloff_range: 4.0,
            cone_angle_inner: 0.3,
            cone_angle_outer: 0.6,
            cone_direction: [0.0, -1.0, 0.0],
            casts_entity_shadows: true,
            ..map_light("lamp", origin.as_dvec3().to_array())
        });
        world.light_influences.push(LightInfluence {
            center: origin,
            radius: 4.0,
        });
        world.entity_shadow_lights.push(index);
    }
}

/// `case`, `edit` making its world, its models read as its entities name them.
fn placed(case: CommitCase, edit: fn(&mut LevelWorld)) -> CommitCase {
    CommitCase {
        edit_world: Some(edit),
        edit_hand_out: Some(|hand_out| {
            if let HandOut::Entities(entities) = hand_out {
                Arc::make_mut(entities).map_entities = placements();
            }
        }),
        ..case
    }
}

/// The mod's player, who wears a body.
fn a_player_with_a_body(app: &mut App) {
    use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
    let mut player = movement_descriptor("player", RADIUS, HALF_HEIGHT, EYE_HEIGHT);
    player.mesh = behavior_enemy_descriptor("body").mesh;
    player.mesh.as_mut().unwrap().model = MODEL.to_string();
    script_ctx(app).data_registry.borrow_mut().entities = vec![player];
    app.session.as_mut().unwrap().seat_table = Some(crate::netcode::SeatTable::local_only());
}

/// A pawn of [`a_player_with_a_body`]'s for `seat`, standing at `at`.
fn stand(app: &mut App, seat: Seat, at: Vec3) {
    let ctx = script_ctx(app);
    let player = ctx.data_registry.borrow().entities[0].movement.clone();
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.spawn(Transform {
        position: at,
        ..Transform::default()
    });
    let movement = PlayerMovementComponent::from_descriptor(&player.unwrap());
    registry.set_component(pawn, movement).unwrap();
    let body = MeshComponent::stateless(MODEL.to_string())
        .with_origin_offset(player_capsule_feet_origin_offset(RADIUS, HALF_HEIGHT));
    registry.set_component(pawn, body).unwrap();
    let seats = app.session.as_mut().unwrap().seat_table.as_mut().unwrap();
    seats.bind_pawn(&mut registry, seat, pawn);
    if seat == Seat(0) {
        registry.mark_local_player_pawn(pawn).unwrap();
    }
}

/// World bounds of all the frame about to be drawn could shadow, as the
/// renderer is told them.
fn receivers_of_the_frame(app: &App) -> Vec<Aabb> {
    let presentation = &app.presentation;
    let tables = &app.session.as_ref().unwrap().mesh_clip_tables;
    let movers = presentation.kinematic_mover_render.occluder_aabbs().iter();
    let meshes = presentation.mesh_render.instances().iter();
    movers
        .map(|mover| mover.world_aabb)
        .chain(meshes.map(|mesh| {
            tables
                .model_bounds(&mesh.model)
                .transformed(&mesh.transform)
        }))
        .collect()
}

fn near(left: &Aabb, right: &Aabb) -> bool {
    left.min.abs_diff_eq(right.min, FIRST_TICK) && left.max.abs_diff_eq(right.max, FIRST_TICK)
}

#[test]
fn a_held_level_is_lit_for_the_lights_its_first_frame_promotes() {
    let test = "a_held_level_is_lit_for_the_lights_its_first_frame_promotes";
    let left = placed(left_case_at(REGION), with_props);
    let entered = placed(entered_case(SEAM), with_a_door);
    let in_the_seam = Vec3::new(middle_of(REGION), 1.0, 0.5) + OFF_MIDDLE;
    let clear_of_it = Vec3::new(middle_of(OUTSIDE), 1.0, 0.5);
    let arrives = Vec3::new(middle_of(ENTRY_REGION), 1.0, 0.5) + OFF_MIDDLE;
    // The host in the seam alone, then a guest there and the host left out.
    for (host, guest, body) in [
        (in_the_seam, None, arrives),
        (
            clear_of_it,
            Some(in_the_seam),
            START + Vec3::Y * (RADIUS + HALF_HEIGHT),
        ),
    ] {
        let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
            return;
        };
        a_player_with_a_body(&mut walk.pair.app);
        stand(&mut walk.pair.app, Seat(0), host);
        walk.pair.app.camera.yaw = HOST_YAW;
        if let Some(at) = guest {
            let seats = walk.pair.app.session.as_mut().unwrap().seat_table.as_mut();
            let seat = seats
                .unwrap()
                .admit_or_reclaim(7, None, false)
                .unwrap()
                .seat;
            stand(&mut walk.pair.app, seat, at);
        }
        walk.pair.play_toward(&entered);
        walk.look_from(REGION);
        walk.until("the next level settled", settled);
        let held = walk.beside().expect("a held level");
        let app = &mut walk.pair.app;
        let running = active_set(app).expect("a level runs");

        let predicted = app.renderer.as_ref().unwrap().promoted_static_lights(held);
        assert!(predicted.len() > 4, "{predicted:?}");
        let ahead = |&(_, weight, seated): &(usize, f32, bool)| weight == 1.0 && !seated;
        assert!(predicted.iter().all(ahead), "{predicted:?}");
        let bundle = app.level_loads.held().expect("it is held");
        let target = bundle.settle_target.as_ref().expect("it settles");
        let expected = target.promotions.receivers().to_vec();

        let eye = body + Vec3::Y * EYE_HEIGHT;
        let mut frame = OffscreenFrame::owing(app, 1);
        assert!(app.swap_through_seam(SEAM));
        frame.play(app, &TestExit::default());
        frame.size_pools(app);
        frame.prepare(app);
        assert!(
            app.camera.position.abs_diff_eq(eye, FIRST_TICK),
            "{:?}",
            app.camera.position
        );
        let receivers = receivers_of_the_frame(app);
        for bounds in &receivers {
            let foreseen = expected.iter().any(|receiver| near(receiver, bounds));
            assert!(foreseen, "{bounds:?} is none of {expected:?}");
        }
        // A guest where the host does not look is foreseen all the same.
        let unseen = usize::from(guest.is_some());
        assert_eq!(
            receivers.len() + unseen,
            expected.len(),
            "{receivers:?} {expected:?}"
        );
        // The frame's own choice, none of the prediction left to keep to.
        let renderer = app.renderer.as_mut().unwrap();
        renderer.forget_predicted_promotions(held);
        frame.draw(app, DrawInstead::default());
        let renderer = app.renderer.as_ref().unwrap();
        assert_eq!(renderer.active_level_set(), Some(held));
        assert_ne!(running, held);
        let first: Vec<_> = predicted
            .iter()
            .map(|&(at, weight, _)| (at, weight, true))
            .collect();
        assert_eq!(renderer.promoted_static_lights(held), first);
        frame.close(app);
    }
}

// No frame comes between the tick that takes a player into the seam and the
// answer for them, which must count the rows their lights change.
#[test]
fn a_seam_stepped_into_answers_for_its_players_lights_and_a_loading_screen_forgets_them() {
    let test =
        "a_seam_stepped_into_answers_for_its_players_lights_and_a_loading_screen_forgets_them";
    let left = placed(left_case_at(REGION), with_props);
    let entered = placed(entered_case(SEAM), with_a_door);
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    a_player_with_a_body(&mut walk.pair.app);
    let clear_of_it = Vec3::new(middle_of(OUTSIDE), 1.0, 0.5);
    stand(&mut walk.pair.app, Seat(0), clear_of_it);
    walk.pair.play_toward(&entered);
    walk.look_from(REGION);
    walk.until("the next level settled", settled);
    let held = walk.beside().expect("a held level");
    let promoted = |app: &App| {
        let renderer = app.renderer.as_ref().unwrap();
        renderer.promoted_static_lights(held)
    };
    assert_eq!(promoted(&walk.pair.app), [], "they only walk up to it");

    walk.stand_host(Vec3::new(middle_of(REGION), 1.0, 0.5) + OFF_MIDDLE);
    let app = &mut walk.pair.app;
    trigger_tick(app);
    let _ = app.evaluate_seams(Instant::now());
    assert!(promoted(app).len() > 4, "{:?}", promoted(app));
    let composed = app
        .renderer
        .as_ref()
        .unwrap()
        .held_promotions_composed(held);
    let holders = app.seam_transition.wait_holders();
    assert_eq!(holders.contains(&Holder::NotReady), !composed);

    app.seam_transition.clear_crossing();
    let generation = app.level_loads.active_generation();
    app.request_seam_change(0, generation);
    app.drain_level_requests();
    assert_eq!(app.boot_state, BootState::Loading);
    assert_eq!(promoted(app), []);
}
