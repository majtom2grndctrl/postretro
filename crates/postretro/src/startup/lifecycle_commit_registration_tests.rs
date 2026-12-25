//! What a host registers around `levelLoad`, through the stages that need no
//! renderer: network ids, the snapshot a joiner gets, placement overrides, and
//! the level life.
//! See: context/lib/boot_sequence.md §3 · context/lib/networking.md

use postretro_entities::ComponentKind;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::components::light::LightComponent;
use postretro_entities::presentation_overrides::PresentationComponent;
use postretro_level_loader::LevelWorld;
use postretro_net::replication::ServerReplication;
use postretro_net::wire::{MAX_WIRE_CURVE_KEYS, RawSnapshotMessage};
use postretro_scripting_core::data_descriptors::LightDescriptor;
use postretro_test_log_capture::LogCapture;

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
    renderer_free_run_of(app, |_| {}, reactions)
}

/// [`renderer_free_run`] on an already prepared host, `edit` applied to the
/// world.
fn renderer_free_run_of(
    app: &mut App,
    edit: impl FnOnce(&mut LevelWorld),
    reactions: Vec<serde_json::Value>,
) -> StageRun {
    let mut world = level_world("commit_stages", 1);
    furnish(&mut world);
    edit(&mut world);
    world.data_script = Some(data_script(reactions.into()));
    StageRun::without_renderer(app, world)
}

/// The first snapshot a client that joins now is sent.
fn joiners_snapshot(app: &mut App) -> RawSnapshotMessage {
    let ctx = script_ctx(app);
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
    tracker
        .encode_for_client(9, 1)
        .expect("a joiner's snapshot")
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

    let raiders: Vec<u32> = registered(&app)
        .into_iter()
        .filter(|(_, what)| what == RAIDER)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(raiders.len(), 2);
    for (id, what) in placed {
        assert_eq!(registered(&app).get(&id), Some(&what), "a kept id");
    }
    let snapshot = joiners_snapshot(&mut app);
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

/// The placed lamp's authored light.
const LAMP_INTENSITY: f32 = 5.5;
/// One key more than a peer accepts in a curve.
const KEYS_NO_PEER_TAKES: usize = MAX_WIRE_CURVE_KEYS + 1;

// A curve too long for the wire is refused as an override, not as a write: the
// host's level ends with it, and a joiner is sent the placement as authored,
// captured before `levelLoad`.
#[test]
fn a_level_load_write_no_peer_can_take_runs_on_the_host_and_a_joiner_gets_the_placement() {
    let mut app = test_app();
    prepare_host(&mut app);
    crate::scripting::primitives::light::register_light_reaction_primitives(
        &mut app.session.as_mut().unwrap().scripting.reaction_registry,
    );
    for descriptor in &mut script_ctx(&app).data_registry.borrow_mut().entities {
        if descriptor.canonical_name.as_deref() == Some(LAMP) {
            descriptor.light = Some(LightDescriptor {
                color: [1.0; 3],
                intensity: 2.0,
                range: 4.0,
                is_dynamic: true,
            });
        }
    }
    let curve = vec![0.5; KEYS_NO_PEER_TAKES];
    let reactions = vec![
        serde_json::json!({
            "name": "levelLoad", "primitive": "setLightAnimation", "tag": "lamp",
            "args": { "periodMs": 1000, "brightness": curve },
        }),
        serde_json::json!({
            "name": "levelLoad", "primitive": "setSpinRate", "tag": "lamp",
            "args": { "animation": { "duration": 1.0, "rate_curve": curve } },
        }),
    ];
    let author_light = |world: &mut LevelWorld| {
        let mut placed = world.map_entities.iter_mut();
        let lamp = placed.find(|entity| entity.classname == LAMP);
        let intensity = ("initial_intensity".to_string(), LAMP_INTENSITY.to_string());
        lamp.expect("a placed lamp").key_values.push(intensity);
    };
    let capture = LogCapture::start();
    renderer_free_run_of(&mut app, author_light, reactions).run_all(&mut app);

    let refused = capture.records();
    let refused = refused
        .iter()
        .filter(|r| r.message.contains("cannot be encoded"));
    assert_eq!(refused.count(), 2, "one a write");
    let ctx = script_ctx(&app);
    let lamp = {
        let registry = ctx.registry.borrow();
        let (lamp, _) = registry
            .iter_with_kind(ComponentKind::Light)
            .find(|(id, _)| network_id(&app, *id).is_some())
            .expect("a replicating light");
        let light = registry.get_component::<LightComponent>(lamp).unwrap();
        let emitter = registry
            .get_component::<BillboardEmitterComponent>(lamp)
            .unwrap();
        let brightness = light.animation.as_ref().unwrap().brightness.as_ref();
        assert_eq!(brightness.unwrap().len(), KEYS_NO_PEER_TAKES);
        let spin = emitter.spin_animation.as_ref().unwrap();
        assert_eq!(spin.rate_curve.len(), KEYS_NO_PEER_TAKES);
        network_id(&app, lamp).unwrap()
    };

    let snapshot = joiners_snapshot(&mut app);
    let mut records = snapshot.records.iter().filter(|r| r.network_id == lamp);
    let sent = records.next().expect("the lamp");
    assert!(records.next().is_none());
    let light = sent.components.iter().find_map(|raw| raw.light.as_ref());
    let light = light.expect("the authored light");
    assert_eq!(light.intensity, LAMP_INTENSITY);
    assert_eq!(light.animation, None);
    let emitter = sent.components.iter().find_map(|raw| raw.emitter.as_ref());
    let emitter = emitter.expect("the authored emitter");
    assert_eq!(emitter.rate, LAMP_RATE);
    assert_eq!(emitter.spin_animation, None);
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
