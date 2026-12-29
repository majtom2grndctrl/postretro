//! The commit frame's order past the commit: what `levelLoad` queued or
//! changed is dispatched, then the light bridge uploads it, then the rows it
//! changed compose, all before the level first draws.
//! See: context/lib/boot_sequence.md §1 (Commit edge) · context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use postretro_entities::SystemReactionCommand;
use postretro_level_loader::{LevelWorld, MapLight};

use super::super::super::lifecycle_commit_run_fixtures::data_script;
use super::super::super::lifecycle_swap_test_fixtures::{pace, redraw};
use super::sh::{assert_nothing_left_to_compose, settle_beside, sh_state};
use super::*;
use crate::level_load::SeamLoad;
use crate::sh_streaming::sync_manifest_test_fixture::{
    LIGHT_PERIOD_SECONDS, write_animated_one_cluster_prl,
};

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
    lit_case_with(edit, &[1.0])
}

/// [`lit_case`], the light's `brightness` curve its own.
fn lit_case_with(edit: fn(&mut LevelWorld), brightness: &[f32]) -> CommitCase {
    let (dir, map) = write_animated_one_cluster_prl(brightness);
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
    let mut draw = || {
        run_light_bridge(&mut app);
        assert!(running_frame(&mut app, &exit).expect("Running").composed);
        assert_nothing_left_to_compose(&app, set, "a frame past the hold");
        composed_rows(&app)
    };
    let first = draw();
    let mut last = first.clone();
    for _ in 0..later {
        last = draw();
    }
    Some([first, last])
}

/// The composed rows a commit frame draws under each light, made once.
struct DrawnRows {
    /// [`lit_world`]'s.
    baked: Vec<u8>,
    /// [`dimmed_world`]'s, then those three frames later.
    dimmed: [Vec<u8>; 2],
}

fn drawn_rows(test: &str) -> Option<&'static DrawnRows> {
    static ROWS: std::sync::OnceLock<Option<DrawnRows>> = std::sync::OnceLock::new();
    let rows = ROWS.get_or_init(|| {
        let [baked, _] = rows_of(test, &lit_case(lit_world), 0)?;
        let dimmed = rows_of(test, &lit_case(dimmed_world), 3)?;
        Some(DrawnRows { baked, dimmed })
    });
    rows.as_ref()
}

/// P21.
#[test]
fn the_commit_frame_composes_the_light_its_level_load_changed() {
    let test = "the_commit_frame_composes_the_light_its_level_load_changed";
    let Some(DrawnRows { baked, dimmed }) = drawn_rows(test) else {
        return;
    };
    let [first, warm] = dimmed;
    assert!(baked.iter().any(|&byte| byte != 0), "the light composes");
    assert!(first != baked, "the first draw follows `levelLoad`");
    assert!(first == warm, "and needs no later frame to catch up");
}

// A held level's animated light composes at the clock's current value: dark at
// the start of its curve, lit halfway through.
#[test]
fn a_held_levels_animated_light_composes_at_the_clocks_value() {
    let test = "a_held_levels_animated_light_composes_at_the_clocks_value";
    let Some((mut app, exit)) = running_level(test, &CommitCase::streamed_sh()) else {
        return;
    };
    let mut held_at = |script_time: f64| {
        app.presentation.script_time = script_time;
        let case = lit_case_with(lit_world, &[0.0, 1.0]);
        let set = settle_beside(&mut app, &exit, &case);
        let renderer = app.renderer.as_ref().unwrap();
        let tiles = renderer.read_sampled_sh_tiles(set).unwrap();
        assert!(app.cancel_beside_level_load());
        assert_eq!(tiles.len(), 1, "its one probe");
        tiles[&0].texels.clone()
    };
    let dark = held_at(0.0);
    let lit = held_at(f64::from(LIGHT_PERIOD_SECONDS) / 2.0);
    assert!(dark != lit, "the clock reaches the held compose");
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
    let Some(DrawnRows {
        baked,
        dimmed: [dimmed, _],
    }) = drawn_rows(test)
    else {
        return;
    };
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
    assert!(composed_rows(&app) == *baked, "the settled light");

    while app.swap_under_way().is_some() {
        redraw(&mut app);
    }
    run_light_bridge(&mut app);
    running_frame(&mut app, &exit).expect("Running");
    assert!(composed_rows(&app) == *dimmed, "on the frame it fired");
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
