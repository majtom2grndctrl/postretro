//! One run of the commit's stages against another: taken one at a time it is
//! the run taken whole, sprites register around `levelLoad`, and a run dropped
//! part-way unloads clean.
//! See: context/lib/boot_sequence.md §3

use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{ComponentKind, ComponentValue, EntityId};
use postretro_level_loader::LevelWorld;

use super::lifecycle_commit_run::StageRun;
use super::lifecycle_commit_run_fixtures::*;
use super::lifecycle_commit_stages::COMMIT_STAGES;
use super::lifecycle_commit_tests::{
    CommitCase, MODEL, add_model_and_entities, gpu_app, host_level_change, load_case,
};
use super::lifecycle_test_fixtures::script_ctx;
use super::*;
use crate::level_load::test_support::{retire_app_load, test_pool};
use crate::level_load::{BundleSet, LevelLoadStages};
use crate::session::level_streaming::prepare_level_streaming;
use crate::streaming::load::LoadRank;

/// `levelLoad` fires the spawner, then spawns a puff nothing on the map names.
fn spawning_level_load(world: &mut LevelWorld) {
    add_model_and_entities(world);
    furnish(world);
    world.data_script = Some(data_script(serde_json::json!([spawn_the_wave(), puff()])));
}

/// A level that names no sprite until `levelLoad` spawns the puff.
fn puff_only(world: &mut LevelWorld) {
    add_model_and_entities(world);
    world.data_script = Some(data_script(serde_json::json!([puff()])));
}

fn puff() -> serde_json::Value {
    serde_json::json!({ "name": "levelLoad", "primitive": "stagePuff", "tag": "gate" })
}

fn stage_case(edit_world: fn(&mut LevelWorld)) -> CommitCase {
    CommitCase {
        label: "commit stages",
        edit_world: Some(edit_world),
        ..CommitCase::textured_with_model()
    }
}

/// Bind and drop everything a frame between two stages may.
fn borrow_everything(app: &mut App) {
    let ctx = script_ctx(app);
    drop(ctx.registry.borrow_mut());
    drop(ctx.data_registry.borrow_mut());
    drop(ctx.slot_table.borrow_mut());
    drop(ctx.presentation_overrides.borrow_mut());
    let session = app.session.as_mut().expect("the session stays installed");
    session.streaming.advance_clock(1.0 / 60.0);
    assert!(app.renderer.as_mut().is_some());
}

const ALL_KINDS: [ComponentKind; ComponentKind::COUNT] = [
    ComponentKind::Transform,
    ComponentKind::Light,
    ComponentKind::BillboardEmitter,
    ComponentKind::SpriteVisual,
    ComponentKind::FogVolume,
    ComponentKind::PlayerMovement,
    ComponentKind::Weapon,
    ComponentKind::DescriptorProvenance,
    ComponentKind::Mesh,
    ComponentKind::Health,
    ComponentKind::Agent,
    ComponentKind::Brain,
    ComponentKind::KinematicMover,
    ComponentKind::TriggerVolume,
    ComponentKind::AmmoReserve,
    ComponentKind::Spawner,
    ComponentKind::EntityState,
    ComponentKind::DeferredEffect,
    ComponentKind::Inventory,
    ComponentKind::Touchable,
    ComponentKind::Projectile,
    ComponentKind::HitVolume,
    ComponentKind::MapOrdinal,
    ComponentKind::Immersion,
    ComponentKind::Teleporter,
    ComponentKind::ProjectileTrap,
    ComponentKind::GhostLink,
    ComponentKind::DefenseLayers,
    ComponentKind::AttackPool,
    ComponentKind::Seam,
    ComponentKind::StatusPresence,
    ComponentKind::EmissiveVolume,
];

/// Every component of every entity, ids included.
fn registry_dump(app: &App) -> Vec<(EntityId, ComponentValue)> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    ALL_KINDS
        .into_iter()
        .flat_map(|kind| registry.iter_with_kind(kind))
        .map(|(id, value)| (id, value.clone()))
        .collect()
}

/// What a level leaves behind besides its registry, as comparable text.
fn install_dump(app: &App) -> Vec<(&'static str, String)> {
    let session = app.session.as_ref().unwrap();
    let model = postretro_model::ModelHandle::from(MODEL.to_string());
    let mut bound: Vec<String> = app
        .trigger_bindings
        .bound_edges()
        .iter()
        .map(|(trigger, edge)| format!("{trigger} {edge:?}"))
        .collect();
    bound.sort_unstable();
    assert_eq!(bound.len(), 2, "both gates are bound");
    vec![
        ("network ids", format!("{:?}", registered(app))),
        ("bindings", format!("{bound:?}")),
        (
            "clip table",
            format!(
                "{} {:?}",
                session.mesh_clip_tables.get(&model).is_some(),
                session.mesh_clip_tables.model_bounds(&model)
            ),
        ),
        (
            "hit zones",
            format!("{}", session.hit_zone_store.get(&model).is_some()),
        ),
        (
            "camera",
            format!("{:?} {:?}", app.camera.position, app.boot_state),
        ),
        (
            "resources",
            format!(
                "{:?}",
                app.renderer
                    .as_ref()
                    .and_then(|renderer| renderer.active_level_resource_summary())
            ),
        ),
        (
            "marks",
            format!(
                "{:?}",
                app.level_timings
                    .entries
                    .iter()
                    .map(|(mark, _)| *mark)
                    .collect::<Vec<_>>()
            ),
        ),
    ]
}

/// `case`'s bundle, checked, and a run over it.
fn checked_run(app: &mut App, case: &CommitCase) -> (LevelLoadStages, StageRun) {
    let pool = test_pool();
    let (stages, bundle) = load_case(app, &pool, case, |_| {});
    let checked = app
        .check_level_bundle(bundle)
        .unwrap_or_else(|failure| panic!("the checks pass: {failure}"));
    app.level_timings = StartupTimings::new();
    let run = StageRun::of_bundle(app, checked);
    (stages, run)
}

// A run taken one stage at a time, with unrelated borrows between each, is the
// run taken whole.
#[test]
fn stage_by_stage_equals_one_whole_run() {
    let test = "stage_by_stage_equals_one_whole_run";
    let case = stage_case(spawning_level_load);
    let model = postretro_model::ModelHandle::from(MODEL.to_string());
    let install = |stepped: bool| {
        let mut app = gpu_app(test, &case.content_root)?;
        prepare_host(&mut app);
        let (stages, mut run) = checked_run(&mut app, &case);
        let mut ran = Vec::new();
        if stepped {
            while let Some(stage) = run.run_next(&mut app) {
                ran.push(stage);
                borrow_everything(&mut app);
            }
        } else {
            run.run_all(&mut app);
        }
        let timed: Vec<&str> = run.stage_times().iter().map(|(name, _)| *name).collect();
        if stepped {
            assert_eq!(timed, ran);
        }
        retire_app_load(stages, &mut app);
        let clips = app
            .session
            .as_ref()
            .unwrap()
            .mesh_clip_tables
            .get(&model)
            .cloned();
        assert!(clips.is_some(), "the model's clip table");
        Some((
            registry_dump(&app),
            install_dump(&app),
            timed,
            run.report(),
            clips,
        ))
    };
    let (Some(stepped), Some(whole)) = (install(true), install(false)) else {
        return;
    };
    assert_eq!(stepped.0.len(), whole.0.len());
    for (stepped, whole) in stepped.0.iter().zip(&whole.0) {
        assert_eq!(stepped, whole);
    }
    assert!(
        whole.0.iter().any(|(_, value)| matches!(
            value,
            ComponentValue::BillboardEmitter(emitter) if emitter.sprite == PUFF_SPRITE
        )),
        "levelLoad ran"
    );
    for ((what, stepped), (_, whole)) in stepped.1.iter().zip(&whole.1) {
        assert_eq!(stepped, whole, "{what}");
    }
    assert_eq!(
        whole.2,
        COMMIT_STAGES
            .iter()
            .map(|stage| stage.name)
            .collect::<Vec<_>>()
    );
    assert!(stepped.4 == whole.4, "clip table");
    assert_eq!(stepped.3.uncounted_creations().total(), 0);
    assert_eq!(whole.3.uncounted_creations().total(), 0);
    assert!(whole.3.sprite_created.total() > 0);
}

fn sprite_registered(app: &App, sprite: &str) -> bool {
    app.session
        .as_ref()
        .unwrap()
        .particle_render
        .is_registered(&collection_id(sprite))
}

// At `levelLoad` every placement's sprite is registered; what `levelLoad`
// spawned has its sprite, light and network id by the commit's end, and no
// collection registers twice.
#[test]
fn sprites_and_lights_cover_placements_before_level_load_and_its_spawns_after() {
    let test = "sprites_and_lights_cover_placements_before_level_load_and_its_spawns_after";
    let case = stage_case(spawning_level_load);
    let Some(mut app) = gpu_app(test, &case.content_root) else {
        return;
    };
    prepare_host(&mut app);
    let log = postretro_test_log_capture::LogCapture::start();
    let (stages, mut run) = checked_run(&mut app, &case);
    run.run_to(&mut app, "level_load");
    assert!(sprite_registered(&app, LAMP_SPRITE));
    assert!(!sprite_registered(&app, PUFF_SPRITE));
    run.run_all(&mut app);
    retire_app_load(stages, &mut app);
    for sprite in [LAMP_SPRITE, RAIDER_SPRITE, PUFF_SPRITE] {
        assert!(sprite_registered(&app, sprite), "{sprite}");
    }
    log.assert_not_logged(log::Level::Warn, "duplicate collection id");
    assert_eq!(
        registered(&app)
            .values()
            .filter(|what| *what == RAIDER)
            .count(),
        2
    );
    let ctx = script_ctx(&app);
    let registry = ctx.registry.borrow();
    let lights: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::Light)
        .map(|(id, _)| id)
        .collect();
    let spawned = lights
        .iter()
        .filter(|id| {
            registry
                .get_component::<DescriptorProvenance>(**id)
                .is_ok_and(|provenance| provenance.canonical_name == RAIDER)
        })
        .count();
    assert_eq!(spawned, 2, "each raider carries its light");
    // The bridge counts the lights it holds, the map's included.
    assert_eq!(
        app.session.as_ref().unwrap().light_bridge.light_count(),
        lights.len()
    );
}

// An unregistered id draws from the level's first discovered collection. That
// stays the case when only `levelLoad` named one, after the impact collection
// registered.
#[test]
fn the_fallback_sprite_collection_is_the_first_one_the_level_names() {
    let test = "the_fallback_sprite_collection_is_the_first_one_the_level_names";
    for (edit, first) in [
        (spawning_level_load as fn(&mut LevelWorld), LAMP_SPRITE),
        (puff_only, PUFF_SPRITE),
        (add_model_and_entities, ""),
    ] {
        let case = stage_case(edit);
        let Some(mut app) = gpu_app(test, &case.content_root) else {
            return;
        };
        prepare_host(&mut app);
        let (stages, mut run) = checked_run(&mut app, &case);
        run.run_all(&mut app);
        retire_app_load(stages, &mut app);
        let sprites = &mut app.session.as_mut().unwrap().particle_render;
        let fallback = sprites.resolve_collection("no such sprite").unwrap();
        let expected = if first.is_empty() {
            crate::weapon::impact_collection_id().to_string()
        } else {
            collection_id(first)
        };
        assert_eq!(
            sprites.registered_collection_name(fallback),
            Some(expected.as_str())
        );
    }
}

/// How a run's streaming load gets to the commit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Streaming {
    /// Built by the checks, installed by its stage.
    Installs,
    /// Already streaming beside the running level.
    Promotes,
}

fn assert_nothing_left(app: &App, dropped_at: &str) {
    let ctx = script_ctx(app);
    assert_eq!(
        ctx.registry
            .borrow()
            .iter_with_kind(ComponentKind::Transform)
            .count(),
        0,
        "{dropped_at}: entities"
    );
    let renderer = app.renderer.as_ref().unwrap();
    assert_eq!(renderer.active_level_set(), None, "{dropped_at}");
    assert_eq!(renderer.resident_level_sets(), [], "{dropped_at}");
    assert_eq!(app.committing_set, None, "{dropped_at}");
    assert!(app.level.is_none(), "{dropped_at}: level");
    assert!(
        app.published_level_identity.is_none(),
        "{dropped_at}: parity"
    );
    let session = app.session.as_ref().unwrap();
    assert!(
        session.streaming.running().is_none(),
        "{dropped_at}: a load"
    );
    for sprite in [LAMP_SPRITE, RAIDER_SPRITE, PUFF_SPRITE] {
        assert!(!sprite_registered(app, sprite), "{dropped_at}: {sprite}");
    }
}

// One app takes every drop in turn, so what one left would also meet the next.
#[test]
fn a_run_dropped_after_any_stage_unloads_clean() {
    let test = "a_run_dropped_after_any_stage_unloads_clean";
    let streamed = CommitCase {
        edit_world: Some(spawning_level_load),
        ..CommitCase::streamed_sh()
    };
    let Some(mut app) = gpu_app(test, &streamed.content_root) else {
        return;
    };
    prepare_host(&mut app);
    let pool = test_pool();
    for streaming in [Streaming::Installs, Streaming::Promotes] {
        for ran in 0..=COMMIT_STAGES.len() {
            let at = match ran.checked_sub(1) {
                Some(last) => format!("{streaming:?} after {}", COMMIT_STAGES[last].name),
                None => format!("{streaming:?} before any stage"),
            };
            host_level_change(&mut app, &streamed.map);
            let (stages, mut bundle) = load_case(&mut app, &pool, &streamed, |_| {});
            let BundleSet::Resident(set) = bundle.set else {
                panic!("a resident set");
            };
            if streaming == Streaming::Promotes {
                let data = std::mem::take(&mut bundle.streaming);
                let renderer = app.renderer.as_ref().unwrap();
                let prepared = prepare_level_streaming(&bundle.world, data, renderer, set)
                    .expect("the level streams beside");
                app.session
                    .as_mut()
                    .unwrap()
                    .install_prepared_level_streaming(LoadRank::Beside, &bundle.world, prepared);
            }
            let checked = app
                .check_level_bundle(bundle)
                .unwrap_or_else(|failure| panic!("{at}: {failure}"));
            let mut run = StageRun::of_bundle(&mut app, checked);
            for _ in 0..ran {
                run.run_next(&mut app).expect("a stage left");
            }
            drop(run);
            app.unload_level();
            assert_nothing_left(&app, &at);
            assert!(
                app.session.as_ref().unwrap().streaming.load(set).is_none(),
                "{at}: the set's load"
            );
            retire_app_load(stages, &mut app);
        }
    }
}
