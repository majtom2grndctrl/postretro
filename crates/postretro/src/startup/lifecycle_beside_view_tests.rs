//! A held bundle's pose and view walked beside a running level: the running
//! level's next frame is the one it drew before.
//! See: context/lib/boot_sequence.md §1 (Presented pose)

use glam::Vec3;
use postretro_level_loader::LevelWorld;

use super::*;
use crate::app::world_less_frame::HeldLevelView;
use crate::camera::RenderCamera;
use crate::options::ReflectionQuality;
use crate::render_preparation::planar_test_fixtures::{
    BEHIND_POOL, WaterRect, camera_aimed, fill_with_water, play_frame_walk,
};
use crate::runtime_movers::spawn_state_tests::door;
use crate::startup::lifecycle::lifecycle_commit_tests::add_entities;
use crate::startup::lifecycle::tests::{declare_fluids, load_entry};

/// Cell 0's pool, and the rest of its plane out of sight.
const POOL: [WaterRect; 2] = [([0.0, 0.0], [1.0, 1.0]), BEHIND_POOL];

/// The textured level's cell 0 as a room with entities, a mirror and a door:
/// a pool, and a door over part of the wall that seals the way to cell 1.
fn mirror_and_door(world: &mut LevelWorld) {
    add_entities(world);
    fill_with_water(world, &[(0.2, &POOL)]);
    // A light over the pool, so the wall is bright enough to see mirrored.
    let over = Vec3::new(0.5, 0.6, 0.9);
    world.lights[0].is_dynamic = true;
    world.lights[0].origin = over.as_dvec3().to_array();
    world.light_influences[0].center = over;
    world.kinematic_geometry = door(Vec3::new(2.3, 0.0, 0.6), Vec3::new(2.3, 9.0, 0.6));
    world.kinematic_geometry.movers[0].sealed_portal_ids = vec![0];
}

/// Low in cell 0, looking down at the pool and the foot of the wall.
fn over_the_pool() -> HeldLevelView {
    HeldLevelView {
        camera: camera_aimed(Vec3::new(0.3, 0.35, 0.95), Vec3::new(0.3, -0.74, -0.05)),
    }
}

/// What a drawn frame leaves out, for the controls.
#[derive(Clone, Copy, PartialEq)]
enum Without {
    Nothing,
    TheMirror,
    TheDoor,
}

/// The running level from [`over_the_pool`], drawn with its mirror and its
/// movers handed over as `redraw` hands them: the frame's pixels.
fn drawn(app: &mut App, without: Without) -> Vec<u8> {
    let RenderCamera {
        eye_position: eye,
        view_projection,
        ..
    } = over_the_pool().camera;
    let preset = app.renderer.as_ref().unwrap().planar_reflection_preset();
    let main = play_frame_walk(app, &over_the_pool().camera, preset);
    let ctx = script_ctx(app);
    let (registry, data) = (ctx.registry.borrow(), ctx.data_registry.borrow());
    let App {
        renderer,
        level,
        presentation,
        environment_volumes,
        environment_fluids,
        ..
    } = app;
    let crate::scene_presentation::PresentationState {
        planar_render,
        kinematic_mover_render: movers,
        fluid_surface_render,
        ..
    } = presentation;
    let (renderer, world) = (renderer.as_mut().unwrap(), level.as_ref().unwrap());
    movers.hand_over_mover_travel(&registry, Some(world), Some(renderer));
    let visible = &main.visible_cells;
    let cells = planar_render.drawn_cells(visible);
    // At the latest tick, where a move of this frame shows.
    movers.collect_with_mirror(&registry, world, visible, cells, 1.0);
    let mirror = planar_render.camera();
    assert!(mirror.is_some(), "the pool mirrors");
    assert_eq!(movers.instances().len(), 1, "the door draws");
    renderer.set_planar_reflection_view(
        mirror.filter(|_| without != Without::TheMirror),
        planar_render.visible(),
    );
    match without {
        Without::TheDoor => renderer.set_kinematic_mover_draws(&[], &[]),
        _ => renderer.set_kinematic_mover_draws(movers.instances(), movers.shadow_instances()),
    }
    renderer.set_fluid_surface_draws(crate::fluid_presentation::collect_fluid_surface_draws(
        fluid_surface_render,
        world,
        visible,
        eye,
        environment_volumes,
        environment_fluids,
        &data.fluids,
    ));
    let result = renderer.capture_frame_indirect(
        main.camera_cull(),
        &main.light_reachable_cell_mask,
        &main.reachable_cell_aabbs,
        &main.fog_reachable,
        ShSampleRegionSets {
            visible_cells: cells,
            fog_cells: planar_render.sample_fog_cells(&main.fog_reachable),
            movers: movers.sh_sample_regions(),
        },
        Some(main.stats.camera_cell),
        view_projection,
        eye,
        &[],
        &[],
        1.0,
        crate::render::SPLASH_CLEAR_COLOR,
        crate::render::FrameScene::World(&Default::default()),
        crate::render::FirstPersonPass::Omit,
    );
    result.frame.expect("the frame records")
}

// The renderer's half of `held_bundle_view_tests`' running level: with a mirror
// and a door in view it draws the same frame while a level with its own of each
// loads, holds and settles beside it, and after that one is cancelled.
#[test]
fn a_level_held_beside_leaves_the_running_levels_mirror_and_door_as_they_drew() {
    let test = "a_level_held_beside_leaves_the_running_levels_mirror_and_door_as_they_drew";
    let mut running = CommitCase::textured();
    running.edit_world = Some(mirror_and_door);
    let mut beside = CommitCase::textured();
    beside.edit_world = Some(|world| {
        add_entities(world);
        fill_with_water(world, &[(0.1, &POOL)]);
        world.kinematic_geometry = door(Vec3::new(0.4, 0.0, 0.8), Vec3::new(0.4, 9.0, 0.8));
    });
    let Some(mut app) = gpu_app(test, &running) else {
        return;
    };
    declare_fluids(&app, &["water"]);
    app.apply_player_reflection_quality(ReflectionQuality::VeryHigh);
    use_case(&mut app, &running, |_| {});
    let exit = TestExit::default();
    request_path(&mut app, &running.map);
    run_to_commit(&mut app, &exit, "the running level");
    retire_all(&mut app);
    settled_hash(&mut app, &exit);
    let before = drawn(&mut app, Without::Nothing);
    assert!(drawn(&mut app, Without::Nothing) == before, "a still scene");
    assert!(drawn(&mut app, Without::TheMirror) != before, "it mirrors");
    assert!(drawn(&mut app, Without::TheDoor) != before, "a door shows");

    begin_beside(&mut app, &beside, |_| {});
    let deadline = Instant::now() + APP_LOAD_TIMEOUT;
    while !held(&app) {
        assert!(Instant::now() < deadline, "the bundle never got ready");
        running_frame(&mut app, &exit).expect("Running");
        assert!(drawn(&mut app, Without::Nothing) == before, "it loads");
        std::thread::sleep(Duration::from_millis(1));
    }
    let load = load_entry("beside");
    let preset = app.renderer.as_ref().unwrap().planar_reflection_preset();
    for _ in 0..3 {
        let bundle = app.level_loads.held_bundle_mut().unwrap();
        let mut kept = std::mem::take(&mut bundle.view);
        let level = app.level_loads.held_bundle().unwrap().level(&load);
        app.bundle_presented_pose(level);
        let main = app.held_bundle_visibility(level, &mut kept, &over_the_pool(), preset);
        assert!(kept.planar().camera().is_some(), "it mirrors its own pool");
        app.level_loads.held_bundle_mut().unwrap().view = kept;
        running_frame_beside(&mut app, &exit, Some(&main.visible_cells)).expect("Running");
        assert!(drawn(&mut app, Without::Nothing) == before, "it settles");
    }
    assert!(app.cancel_beside_level_load());
    retire_on_running_frames(&mut app, &exit, |_, _| {});
    assert!(drawn(&mut app, Without::Nothing) == before, "it went");
}
