//! The commit frame's order past the commit: what `levelLoad` queued or
//! changed is dispatched, then the light bridge uploads it, then the settled
//! SH composes, all before the level first draws.
//! See: context/lib/boot_sequence.md §1 (Commit edge) · context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use postretro_entities::SystemReactionCommand;
use postretro_level_loader::{LevelWorld, MapLight};

use super::super::super::lifecycle_commit_run_fixtures::data_script;
use super::super::super::lifecycle_swap_test_fixtures::{pace, redraw};
use super::sh::{rows_composed, settle_beside, sh_state};
use super::*;
use crate::level_load::SeamLoad;
use crate::sh_streaming::sync_manifest_test_fixture::write_animated_one_cluster_prl;

const LAMP: &str = "lamp";

/// The one-cluster level under its one animated baked light.
fn lit_world(world: &mut LevelWorld) {
    world.cells[0].is_drawable = true;
    world.lights = vec![MapLight {
        animated_slot: Some(0),
        ..map_light(LAMP, [0.0; 3])
    }];
    world.light_influences = vec![postretro_render_data::influence::LightInfluence {
        center: glam::Vec3::ZERO,
        radius: world.lights[0].falloff_range,
    }];
}

/// [`lit_world`] whose `levelLoad` holds its light at a quarter brightness.
fn dimmed_world(world: &mut LevelWorld) {
    lit_world(world);
    world.data_script = Some(data_script(serde_json::json!([{
        "name": "levelLoad",
        "primitive": "setLightAnimation",
        "tag": LAMP,
        "args": { "periodMs": 1000, "brightness": [0.25, 0.25] },
    }])));
}

fn lit_case(edit: fn(&mut LevelWorld)) -> CommitCase {
    let (dir, map) = write_animated_one_cluster_prl();
    CommitCase {
        label: "animated-sh",
        map,
        content_root: dir.path().to_path_buf(),
        edit_world: Some(edit),
        _keep: Box::new(dir),
        ..CommitCase::streamed_sh()
    }
}

/// The light bridge's part of one Running frame, as `redraw` runs it between
/// its command dispatch and its draw.
fn run_light_bridge(app: &mut App) {
    let ctx = script_ctx(app);
    let presentation = &mut app.presentation;
    let script_time = presentation.script_time as f32;
    let update = presentation
        .light_bridge
        .update(&mut ctx.registry.borrow_mut(), script_time, 0.0)
        .expect("the level has a light");
    if !update.has_dirty_data {
        return;
    }
    assert!(app.renderer.as_mut().unwrap().upload_light_bridge_snapshot(
        update.lights_bytes,
        update.influence_bytes,
        update.descriptor_bytes,
        update.samples_bytes,
        update.effective_brightness,
        update.animated_window_brightness,
        update.compose_descriptor_writes,
    ));
}

fn composed_rows(app: &App) -> Vec<u8> {
    app.renderer.as_ref().unwrap().read_streamed_sh_indirect()
}

/// `case`'s composed indirect rows after its commit frame, and after `later`
/// more frames.
fn rows_of(test: &str, case: &CommitCase, later: usize) -> Option<[Vec<u8>; 2]> {
    let mut app = gpu_app(test, case)?;
    crate::scripting::primitives::light::register_light_reaction_primitives(
        &mut app.session.as_mut().unwrap().scripting.reaction_registry,
    );
    use_case(&mut app, case, |_| {});
    let exit = TestExit::default();
    request_path(&mut app, &case.map);
    run_to_commit(&mut app, &exit, case.label);
    retire_all(&mut app);
    let set = active_set(&app).unwrap();
    assert_eq!(rows_composed(&app, set), 0, "the hold composed nothing");
    let mut draw = || {
        run_light_bridge(&mut app);
        assert!(running_frame(&mut app, &exit).expect("Running").composed);
        composed_rows(&app)
    };
    let first = draw();
    let mut last = first.clone();
    for _ in 0..later {
        last = draw();
    }
    Some([first, last])
}

/// P21.
#[test]
fn the_commit_frame_composes_the_light_its_level_load_changed() {
    let test = "the_commit_frame_composes_the_light_its_level_load_changed";
    let Some([baked, _]) = rows_of(test, &lit_case(lit_world), 0) else {
        return;
    };
    let [first, warm] = rows_of(test, &lit_case(dimmed_world), 3).expect("the adapter is here");
    assert!(baked.iter().any(|&byte| byte != 0), "the light composes");
    assert!(first != baked, "the first draw follows `levelLoad`");
    assert!(first == warm, "and needs no later frame to catch up");
}

/// `case` held beside the running level, its light settled, as a load through
/// the seam `gate` in its one cell leaves it.
fn hold_past_a_gate(app: &mut App, exit: &TestExit, case: &CommitCase) -> LevelSetId {
    let set = settle_beside(app, exit, case);
    let loads = &mut app.level_loads;
    let bundle = loads.held_bundle_mut().expect("a held bundle");
    let seam = SeamLoad::arriving_in(&bundle.world, &[0]);
    bundle.seam = Some(std::sync::Arc::new(seam));
    loads.active_mut().unwrap().set_build = SetBuild::ThroughSeam("gate".into());
    set
}

// A swap's first frame draws the light that settled beside the level left, whose
// streaming goes on as it stood; the stepper's last frame composes what
// `levelLoad` changed. The level left keeps its bytes in the ledger until its
// last frame is drawn and they are freed.
#[test]
fn a_swap_composes_its_settled_light_then_what_its_level_load_changed() {
    let test = "a_swap_composes_its_settled_light_then_what_its_level_load_changed";
    let Some([baked, _]) = rows_of(test, &lit_case(lit_world), 0) else {
        return;
    };
    let [dimmed, _] = rows_of(test, &lit_case(dimmed_world), 0).expect("the adapter is here");
    let (first, second) = (lit_case(lit_world), lit_case(dimmed_world));
    let (mut app, exit) = running_level(test, &first).expect("the adapter is here");
    crate::scripting::primitives::light::register_light_reaction_primitives(
        &mut app.session.as_mut().unwrap().scripting.reaction_registry,
    );
    let left = active_set(&app).unwrap();
    let set = hold_past_a_gate(&mut app, &exit, &second);
    let checks = app.level_loads.test.commit_checks;

    pace(&mut app, |_| Duration::from_millis(5));
    assert!(app.swap_through_seam("gate"));
    assert_eq!(active_set(&app), Some(set));
    let renderer = app.renderer.as_ref().unwrap();
    assert!(
        renderer.next_promotions_start_whole(),
        "no crossfade from the lights of the level left"
    );
    assert_eq!(sh_state(&app, set).sampleable_clusters, 1, "as it settled");
    let has_left = |app: &App| app.renderer.as_ref().unwrap().level_set_has_left(left);
    assert!(!has_left(&app), "a frame that draws it is still to finish");

    // One more unit of the commit runs, short of `levelLoad`, and a frame draws.
    run_light_bridge(&mut app);
    assert!(running_frame(&mut app, &exit).expect("Running").composed);
    assert!(app.swap_under_way().is_some());
    assert!(composed_rows(&app) == baked, "the settled light");

    while app.swap_under_way().is_some() {
        redraw(&mut app);
    }
    run_light_bridge(&mut app);
    running_frame(&mut app, &exit).expect("Running");
    assert!(composed_rows(&app) == dimmed, "on the frame it fired");
    assert_eq!(app.level_loads.test.commit_checks, checks);

    let freed = |app: &App| app.stage_retirements.leaving_levels() == 0 && has_left(app);
    run_running_until(&mut app, &exit, "the level left freed", freed, |_, _| {});
    retire_all(&mut app);
}

// What `levelLoad` queued is still queued when the commit ends, for the
// Running frame that goes on to dispatch it.
#[test]
fn a_command_level_load_queued_outlives_the_commit() {
    let test = "a_command_level_load_queued_outlives_the_commit";
    let case = lit_case(|world| {
        lit_world(world);
        world.data_script = Some(data_script(serde_json::json!([{
            "name": "levelLoad",
            "primitive": "playSound",
            "args": { "sound": "intro" },
        }])));
    });
    let Some(mut app) = gpu_app(test, &case) else {
        return;
    };
    crate::scripting_systems::system_reactions::register_system_reaction_primitives(
        &mut app.session.as_mut().unwrap().scripting.system_registry,
    );
    use_case(&mut app, &case, |_| {});
    let exit = TestExit::default();
    request_path(&mut app, &case.map);
    run_to_undecided_hold(&mut app, &exit, "the hold");
    let queued = |app: &App| {
        let mut commands = script_ctx(app).system_commands.take().into_iter();
        commands.any(|command| matches!(command, SystemReactionCommand::PlaySound { .. }))
    };
    assert!(!queued(&app), "the hold fires no `levelLoad`");
    run_to_commit(&mut app, &exit, case.label);
    assert!(queued(&app));
    retire_all(&mut app);
}

// `redraw` needs an event loop, so its order past the commit is read off it:
// dispatch, then the light bridge's upload, then the draw that composes; and
// the commit frame's drained look turns nothing.
#[test]
fn redraw_dispatches_then_uploads_lights_then_draws() {
    let redraw: String = crate::frame_loop::source::redraw_in_execution_order()
        .split_whitespace()
        .collect();
    let at = |needle: &str| {
        redraw
            .find(needle)
            .unwrap_or_else(|| panic!("redraw has no `{needle}`"))
    };
    let order = [
        "prologue::run_boot_dispatch(",
        "app.dispatch_system_commands();",
        ".light_bridge.update(",
        "renderer.upload_light_bridge_snapshot(",
        ".render_frame_indirect(",
    ]
    .map(at);
    assert!(order.is_sorted(), "{order:?}");
    assert!(redraw.contains("letlook=ifui_captures_gameplay||commit_frame{"));
}
