//! A held bundle's pose and view walked beside a running level: the running
//! level's next frame is the one it drew before.
//! See: context/lib/boot_sequence.md §1 (Presented pose)

use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::planar_reflection::planar_preset;

use super::*;
use crate::app::world_less_frame::HeldLevelView;
use crate::render_preparation::planar_test_fixtures::camera;

// The renderer's half of `held_bundle_view_tests`' running level: walking a
// bundle with a door and entities of its own writes nothing the running
// level's next frame draws from.
#[test]
fn walking_a_held_bundle_leaves_the_running_levels_next_frame_as_it_was() {
    let test = "walking_a_held_bundle_leaves_the_running_levels_next_frame_as_it_was";
    let mut running = CommitCase::textured();
    running.edit_world = Some(super::super::lifecycle_commit_tests::add_entities);
    let mut beside = CommitCase::textured();
    beside.edit_world = Some(|world| {
        super::super::lifecycle_commit_tests::add_entities(world);
        world.kinematic_geometry =
            crate::runtime_movers::spawn_state_tests::door(Vec3::ZERO, Vec3::Y);
    });
    let Some((mut app, exit)) = running_level(test, &running) else {
        return;
    };
    begin_beside(&mut app, &beside, |_| {});
    run_running_until(&mut app, &exit, "the held bundle", held, |_, _| {});
    let hash = settled_hash(&mut app, &exit);

    let load = crate::startup::lifecycle::tests::load_entry("beside");
    let view = HeldLevelView { camera: camera() };
    let preset = planar_preset(FluidReflectionQuality::VeryHigh);
    let mut kept = std::mem::take(&mut app.level_loads.held_bundle_mut().unwrap().view);
    for _ in 0..2 {
        let level = app.level_loads.held_bundle().unwrap().level(&load);
        app.bundle_presented_pose(level);
        app.held_bundle_visibility(level, &mut kept, &view, preset);
    }
    app.level_loads.held_bundle_mut().unwrap().view = kept;

    assert_eq!(running_frame(&mut app, &exit).expect("Running").hash, hash);
    assert!(app.cancel_beside_level_load());
    retire_on_running_frames(&mut app, &exit, |_, _| {});
}
