//! A commit in a swap's three parts over a published set: the models two sweeps
//! install, and the sprites and lights each part registers.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use postretro_entities::ComponentKind;
use postretro_level_loader::LevelWorld;
use postretro_model::ModelHandle;
use postretro_render_cpu::seam_window::SeamWindowCells;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_commit_run_fixtures::*;
use super::lifecycle_commit_run_tests::{
    checked_run, spawning_level_load, sprite_registered, stage_case,
};
use super::lifecycle_commit_tests::{CommitCase, MODEL, dev_content_root, gpu_app};
use super::lifecycle_test_fixtures::script_ctx;
use super::*;
use crate::level_load::ArrivalCells;
use crate::level_load::model_tests::{record, write_level_with_entities};
use crate::level_load::test_support::retire_app_load;
use crate::render::ModelEntryIdentity;
use crate::sound_events::DescriptorSoundTable;

/// A skinned model whose clip `slash` marks the span a hit lands in.
const CLAWED: &str = "models/blade/view.gltf";
/// Drawn by a prop far from where the players arrive.
const FAR: &str = "models/ar_4/limitator.gltf";
/// Predicted, and drawn by nothing.
const UNDRAWN: &str = "models/scripted-run/slab.gltf";

/// Arrival in `cell` of `case`'s level, whose cells are each 1 m along x.
fn arriving_in(case: &CommitCase, cell: u32) -> ArrivalCells {
    let window = SeamWindowCells {
        seam: vec![cell],
        ..Default::default()
    };
    ArrivalCells::at_seam(&case.oracle_world(), &window)
}

/// A prop in the first cell and one in the last, and a third the load reads and
/// the level does not hold.
fn two_props_and_one_undrawn() -> CommitCase {
    let prop = |model, x| {
        let mut prop = record("prop_mesh", &[("model", model)], 0);
        prop.origin = [x, 0.25, 0.5];
        prop
    };
    let level =
        write_level_with_entities(vec![prop(MODEL, 0.5), prop(FAR, 4.5), prop(UNDRAWN, 4.5)]);
    let content_root = dev_content_root();
    CommitCase {
        label: "two sweeps",
        map: level.path().to_path_buf(),
        prm_root: crate::startup::worker::derive_prm_root_dev_layout(&content_root),
        content_root,
        edit_world: Some(|world: &mut LevelWorld| {
            world.map_entities.pop();
        }),
        edit_hand_out: None,
        models: &[],
        frame: false,
        _keep: Box::new(level),
    }
}

fn installed(app: &App, model: &str) -> bool {
    let tables = &app.session.as_ref().unwrap().mesh_clip_tables;
    tables.get(&ModelHandle::from(model.to_string())).is_some()
}

/// `model`'s entry in the published set.
fn published(app: &App, model: &str) -> Option<ModelEntryIdentity> {
    let renderer = app.renderer.as_ref().unwrap();
    let set = renderer.active_level_set().expect("the set is published");
    renderer.level_set_model_identity(set, model)
}

// The swap frame's sweep installs what it draws and leaves the others
// published; the stepper's finds its own there, loads nothing, and only then
// releases what neither listed.
#[test]
fn two_sweeps_install_each_prepared_model_once_and_release_the_rest_last() {
    let test = "two_sweeps_install_each_prepared_model_once_and_release_the_rest_last";
    let case = two_props_and_one_undrawn();
    let Some(mut app) = gpu_app(test, &case.content_root) else {
        return;
    };
    let log = LogCapture::start();
    let (stages, run) = checked_run(&mut app, &case);
    let mut run = run.swapping_in(arriving_in(&case, 0));

    run.run_swap_frame(&mut app);
    assert!(installed(&app, MODEL));
    assert!(!installed(&app, FAR), "its prop has not spawned");
    let near = published(&app, MODEL).expect("published");
    let far = published(&app, FAR).expect("published for the next sweep");
    assert!(published(&app, UNDRAWN).is_some(), "not released yet");
    assert_eq!(run.report().model_over_predictions, 0);

    run.run_all(&mut app);
    retire_app_load(stages, &mut app);
    assert!(installed(&app, MODEL), "the second sweep clears nothing");
    assert!(installed(&app, FAR));
    assert_eq!(published(&app, MODEL), Some(near), "nor reloads it");
    assert_eq!(published(&app, FAR), Some(far));
    assert_eq!(published(&app, UNDRAWN), None);
    let report = run.report();
    assert_eq!(report.model_misses, 0, "{report:?}");
    assert_eq!(report.model_miss_created.total(), 0, "{report:?}");
    assert_eq!(report.model_over_predictions, 1, "{report:?}");
    assert_eq!(report.uncounted_creations().total(), 0, "{report:?}");
    log.assert_logged_once(
        log::Level::Info,
        "installed 2 distinct mesh model(s) for this level, 0 missed",
    );
}

// Production change this catches: a swap whose sounds register after its
// players can fire.
#[test]
fn a_first_shots_sounds_are_there_on_the_swap_frame() {
    let test = "a_first_shots_sounds_are_there_on_the_swap_frame";
    let case = stage_case(spawning_level_load);
    let Some(mut app) = gpu_app(test, &case.content_root) else {
        return;
    };
    prepare_host(&mut app);
    arm_players(&app);
    // A machine with no audio device checks the weapon's keys alone.
    app.session.as_mut().unwrap().audio = postretro_audio::Audio::new().ok();
    let log = LogCapture::start();
    let (stages, run) = checked_run(&mut app, &case);
    let mut run = run.swapping_in(arriving_in(&case, 0));

    run.run_swap_frame(&mut app);
    let keys = DescriptorSoundTable::build(&script_ctx(&app).data_registry.borrow().entities);
    assert_ne!(keys, DescriptorSoundTable::default());
    let session = app.session.as_ref().unwrap();
    assert_eq!(session.scripting.descriptor_sounds, keys);
    if let Some(audio) = &session.audio {
        assert!(audio.has_sound(SHOT_SOUND));
        log.assert_not_logged(log::Level::Warn, SHOT_SOUND);
    }

    run.run_all(&mut app);
    retire_app_load(stages, &mut app);
}

// The swap frame registers every sprite the mod's effects draw, once each; what
// `levelLoad` spawned draws, is lit and reaches peers on the frame it ran; and
// the level is the one a loading screen installs.
#[test]
fn a_swaps_sprites_are_there_on_its_frame_and_each_part_lights_what_it_spawned() {
    let test = "a_swaps_sprites_are_there_on_its_frame_and_each_part_lights_what_it_spawned";
    let case = stage_case(spawning_level_load);
    let Some(mut app) = gpu_app(test, &case.content_root) else {
        return;
    };
    prepare_host(&mut app);
    let (stages, mut run) = checked_run(&mut app, &case);
    run.run_all(&mut app);
    retire_app_load(stages, &mut app);
    let loaded = (registry_dump(&app), registered(&app));
    drop(app);

    // The lamp stands in the last cell.
    for cell in [4, 0] {
        let mut app = gpu_app(test, &case.content_root).expect("one came before");
        prepare_host(&mut app);
        let log = LogCapture::start();
        let (stages, run) = checked_run(&mut app, &case);
        let mut run = run.swapping_in(arriving_in(&case, cell));

        run.run_swap_frame(&mut app);
        for sprite in [LAMP_SPRITE, RAIDER_SPRITE, PUFF_SPRITE] {
            assert!(sprite_registered(&app, sprite), "{cell} {sprite}");
        }
        let created = run.report().sprite_created.total();
        assert_eq!(created, 0, "{cell}: the load made them");

        run.run_all(&mut app);
        retire_app_load(stages, &mut app);
        log.assert_not_logged(log::Level::Warn, "duplicate collection id");
        assert_eq!((registry_dump(&app), registered(&app)), loaded, "{cell}");
        let ctx = script_ctx(&app);
        let registry = ctx.registry.borrow();
        assert_eq!(
            app.presentation.light_bridge.light_count(),
            registry.iter_with_kind(ComponentKind::Light).count()
        );
    }
}

/// An NPC that claws by its own model's clip, standing in the last cell.
fn a_clawing_npc_far_off() -> CommitCase {
    let mut npc = record("clawer", &[], 0);
    npc.origin = [4.5, 0.25, 0.5];
    let level = write_level_with_entities(vec![npc]);
    CommitCase {
        label: "a clawing NPC",
        map: level.path().to_path_buf(),
        edit_world: None,
        models: &[],
        _keep: Box::new(level),
        ..two_props_and_one_undrawn()
    }
}

fn clawer() -> postretro_entities::EntityTypeDescriptor {
    use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
    let mut clawer = behavior_enemy_descriptor("clawer");
    let mesh = clawer.mesh.as_mut().unwrap();
    mesh.model = CLAWED.to_string();
    for state in mesh.animations.values_mut() {
        state.clip = "slash".to_string();
    }
    let graph: postretro_foundation::BehaviorGraphDescriptor =
        serde_json::from_value(serde_json::json!({
            "initial": "idle", "moveSpeed": 3.0,
            "attacks": { "claw": {
                "cooldownMs": 900,
                "strike": { "name": "rake", "arc": 90, "reach": 2, "damage": 8 },
            } },
            "activities": {
                "idle": { "animation": "idle", "motion": "hold" },
                "release": {
                    "animation": "attack", "motion": "hold", "attackTurn": "claw",
                    "action": { "attack": "claw", "at": "hit" },
                },
            },
            "transitions": {},
        }))
        .unwrap();
    clawer.behavior = Some(graph.into());
    clawer
}

// Production change this catches: strikes timed on the swap frame alone, which
// has the models of the arrival cells and no others.
#[test]
fn a_swap_times_an_npcs_strike_once_its_model_is_in() {
    let test = "a_swap_times_an_npcs_strike_once_its_model_is_in";
    let case = a_clawing_npc_far_off();
    let Some(mut app) = gpu_app(test, &case.content_root) else {
        return;
    };
    prepare_host(&mut app);
    let ctx = script_ctx(&app);
    ctx.data_registry.borrow_mut().entities.push(clawer());
    let source = || {
        let registry = ctx.registry.borrow();
        let rows = registry.strike_timings().rows();
        let claw = rows.iter().find(|row| &*row.strike == "rake");
        claw.map(|row| (row.source.as_str(), row.timing.window_ms))
    };
    let (stages, run) = checked_run(&mut app, &case);
    let mut run = run.swapping_in(arriving_in(&case, 0));

    run.run_swap_frame(&mut app);
    assert!(!installed(&app, CLAWED), "the NPC has not spawned");
    assert_ne!(source().expect("the attack has a row").0, "clip");

    run.run_all(&mut app);
    retire_app_load(stages, &mut app);
    assert!(installed(&app, CLAWED));
    // An NPC's window counts from its clip's mark, which spans 80 ms.
    assert_eq!(source(), Some(("clip", (0, 80))));
}
