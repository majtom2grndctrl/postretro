//! What a host registers around `levelLoad`, through the stages that need no
//! renderer: network ids, the snapshot a joiner gets, placement overrides, and
//! the level life.
//! See: context/lib/boot_sequence.md §3 · context/lib/networking.md

use postretro_entities::presentation_overrides::PresentationComponent;
use postretro_net::replication::ServerReplication;

use super::lifecycle_commit_run::StageRun;
use super::lifecycle_commit_run_fixtures::*;
use super::lifecycle_test_fixtures::{level_world, script_ctx, test_app};
use super::*;
use crate::netcode::NetEndpoint;
use crate::startup::settle_hold::SettleHold;

/// The rate `levelLoad` gives the placed lamp.
const LEVEL_LOAD_RATE: f32 = 7.0;

/// `furnish`ed world with `reactions`, run on a host with no renderer.
fn renderer_free_run(app: &mut App, reactions: Vec<serde_json::Value>) -> StageRun {
    prepare_host(app);
    let mut world = level_world("commit_stages", 1);
    furnish(&mut world);
    world.data_script = Some(data_script(reactions.into()));
    StageRun::without_renderer(app, world)
}

// Network ids follow registration order: placements, then movers, teleporters
// and ghost links, then the host's own pawn. What `levelLoad` spawns takes ids
// after the level's own and before the pawn's.
#[test]
fn network_ids_number_level_load_spawns_after_the_level_and_before_the_own_pawn() {
    let level = [GRUNT, LAMP, "mover", "teleporter", "ghost link"];
    for (reactions, spawned) in [(vec![], 0), (vec![spawn_the_wave()], 2)] {
        let mut app = test_app();
        renderer_free_run(&mut app, reactions)
            .settled_by(SettleHold::new(std::time::Instant::now()))
            .run_all(&mut app);
        let expected: Vec<String> = level
            .into_iter()
            .chain(std::iter::repeat_n(RAIDER, spawned))
            .chain(["player"])
            .map(str::to_string)
            .collect();
        let registered = registered(&app);
        assert_eq!(registered.values().cloned().collect::<Vec<_>>(), expected);
        assert_eq!(
            registered.into_keys().collect::<Vec<_>>(),
            (0..expected.len() as u32).collect::<Vec<_>>(),
            "nothing takes a second id"
        );
    }
}

// What `levelLoad` spawns is registered in the same commit and reaches a
// client as one entity, once.
#[test]
fn a_client_sees_what_level_load_spawned_once() {
    let mut app = test_app();
    let mut run = renderer_free_run(&mut app, vec![spawn_the_wave()]);
    run.run_to(&mut app, "level_load");
    let placed = registered(&app);
    assert_eq!(placed.len(), 5, "every replicating placement: {placed:?}");
    run.run_all(&mut app);

    let ctx = script_ctx(&app);
    let raiders: Vec<u32> = registered(&app)
        .into_iter()
        .filter(|(_, what)| what == RAIDER)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(raiders.len(), 2);
    for (id, what) in placed {
        assert_eq!(registered(&app).get(&id), Some(&what), "a kept id");
    }
    let Some(NetEndpoint::Host {
        allocator,
        replicable,
        owners,
        command_queues,
        ..
    }) = app.session.as_mut().unwrap().net_endpoint.as_mut()
    else {
        panic!("a host endpoint");
    };
    let mut tracker = ServerReplication::new();
    tracker.ingest_tick(postretro_netcode::produce_owned_snapshots_with_host_aim(
        &ctx.registry.borrow(),
        replicable,
        allocator,
        owners,
        command_queues,
        None,
        &ctx.presentation_overrides.borrow(),
    ));
    tracker.register_client(9);
    let snapshot = tracker
        .encode_for_client(9, 1)
        .expect("a joiner's snapshot");
    for raider in raiders {
        let records: Vec<_> = snapshot
            .records
            .iter()
            .filter(|record| record.network_id == raider)
            .collect();
        assert_eq!(records.len(), 1, "raider {raider}");
    }
}

// The authored rate is captured before `levelLoad`; the write `levelLoad` makes
// still is the one peers get.
#[test]
fn a_level_load_write_replaces_the_captured_placement_override() {
    let mut app = test_app();
    let mut run = renderer_free_run(
        &mut app,
        vec![serde_json::json!({
            "name": "levelLoad", "primitive": "setEmitterRate", "tag": "lamp",
            "args": { "rate": LEVEL_LOAD_RATE },
        })],
    );
    let recorded_rate = |app: &App| {
        let ctx = script_ctx(app);
        let overrides = ctx.presentation_overrides.borrow();
        let rates: Vec<f32> = overrides
            .records
            .values()
            .filter_map(|record| match &record.component {
                PresentationComponent::Emitter(emitter) => Some(emitter.rate),
                _ => None,
            })
            .collect();
        rates
    };
    run.run_to(&mut app, "level_load");
    assert_eq!(recorded_rate(&app), [LAMP_RATE]);
    run.run_all(&mut app);
    assert_eq!(recorded_rate(&app), [LEVEL_LOAD_RATE]);
}

// `set_relevel_catalog_id` mints a level life per call.
#[test]
fn a_commit_mints_one_level_life() {
    let mut app = test_app();
    let life = |app: &App| match app.session.as_ref().unwrap().net_endpoint.as_ref() {
        Some(NetEndpoint::Host { server, .. }) => server.installed_level_life(),
        _ => panic!("a host endpoint"),
    };
    let mut run = renderer_free_run(&mut app, vec![spawn_the_wave()]);
    let Some(NetEndpoint::Host { server, .. }) =
        app.session.as_mut().unwrap().net_endpoint.as_mut()
    else {
        panic!("a host endpoint");
    };
    server.set_relevel_catalog_id(Some("before".to_string()));
    let before = life(&app).unwrap();
    run.run_all(&mut app);
    assert_eq!(life(&app), Some(before + 1));
}
