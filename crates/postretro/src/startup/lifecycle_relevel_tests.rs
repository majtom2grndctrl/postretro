// Host same-map restart followed through the client lifecycle.
// See: context/lib/networking.md §Slot lifecycle

use super::lifecycle_test_fixtures::{
    catalog_map, connect_test_app_as_client, drop_in_flight_load, install_capture_world,
    level_world, script_ctx, test_app,
};
use super::*;
use crate::scripting_systems::reaction_scheduler::SchedulerRole;
use crate::startup::LevelRequest;
use crate::startup::settle_test_fixtures::{SETTLED, hold_level, load};
use postretro_entities::{
    NamedReaction, ReactionDescriptor, ScopedReaction, SequenceStep, SequenceTarget,
    SystemReactionCommand,
};
use postretro_net::wire::RevealedLevel;
use serde_json::json;
use std::collections::VecDeque;
use std::time::Instant;

fn played(app: &App) -> Vec<String> {
    script_ctx(app)
        .system_commands
        .take()
        .into_iter()
        .filter_map(|command| match command {
            SystemReactionCommand::PlaySound { sound, .. } => Some(sound),
            _ => None,
        })
        .collect()
}

/// The client installs the catalog map its host's relevel loaded, as the
/// production install does: the in-flight host-named entry becomes the active
/// source, then segment B fires `levelLoad`. The commit edge follows: Running,
/// and the reveal declared to the host.
fn install_and_reveal_e1m1(app: &mut App) {
    app.active_level_source = Some(LevelSource::Catalog("e1m1".to_string()));
    app.active_level_host_named = true;
    install_capture_world(app, &level_world("e1m1", 1));
    app.published_level_identity = Some("e1m1".to_string());
    app.boot_state = BootState::Running;
    app.publish_net_reveal();
}

/// The level install this client declares revealed to the host.
fn declared_reveal(app: &App) -> Option<RevealedLevel> {
    match app.session.as_ref()?.net_endpoint.as_ref()? {
        crate::netcode::NetEndpoint::Client { client, .. } => client.revealed_level().cloned(),
        crate::netcode::NetEndpoint::Host { .. } => None,
    }
}

// Regression: a client treated the host's same-map restart as a duplicate
// relevel, so it kept the previous life: `levelLoad` never re-fired and the
// scheduler kept that life's parked tails and join tick.
#[test]
fn host_restart_relevel_reinstalls_the_client_and_refires_level_load() {
    let mut app = test_app();
    connect_test_app_as_client(&mut app);
    let ctx = script_ctx(&app);
    ctx.data_registry
        .borrow_mut()
        .replace_maps(vec![catalog_map("e1m1", "maps/e1m1.prl", "Entryway", &[])]);
    // An every-machine intro cue, then a klaxon a minute later.
    let play = |sound: &str| SequenceStep {
        id: SequenceTarget::System,
        primitive: "playSound".into(),
        args: json!({ "sound": sound }),
    };
    ctx.data_registry
        .borrow_mut()
        .replace_global_reactions(vec![ScopedReaction {
            reaction: NamedReaction {
                name: "levelLoad".into(),
                unnamed: false,
                descriptor: ReactionDescriptor::Sequence(vec![
                    play("intro"),
                    SequenceStep {
                        id: SequenceTarget::Wait,
                        primitive: "wait".into(),
                        args: json!({ "durationMs": 60_000.0 }),
                    },
                    play("klaxon"),
                ]),
            },
            levels: Vec::new(),
        }]);
    let scheduler = {
        let scripting = &mut app.session.as_mut().unwrap().scripting;
        crate::scripting_systems::system_reactions::register_system_reaction_primitives(
            &mut scripting.system_registry,
        );
        crate::scripting_systems::reaction_scheduler::register_reaction_control_primitives(
            &mut scripting.sequence_registry,
            scripting.scheduler.clone(),
        );
        scripting.scheduler.set_role(SchedulerRole::Client);
        scripting.scheduler.clone()
    };

    // Admission names the life the client joins; the client loads it.
    app.follow_relevel_catalog("e1m1".to_string(), 1, false);
    assert_eq!(
        app.level_requests,
        VecDeque::from([LevelRequest::HostLevel {
            catalog_id: "e1m1".to_string(),
            through_seam: false
        }]),
    );
    app.drain_level_requests();
    // The load cannot read a fixture path; install its payload directly.
    drop_in_flight_load(&mut app);
    install_and_reveal_e1m1(&mut app);
    assert_eq!(played(&app), ["intro"], "the first life's levelLoad");
    assert_eq!(
        declared_reveal(&app),
        Some(RevealedLevel::new("e1m1", Some(1))),
        "the reveal names the life the client followed"
    );
    assert_eq!(scheduler.pending_len(), 1, "the klaxon tail parks");
    for _ in 0..3 {
        scheduler.evaluate(&[]);
    }
    scheduler.advance_host_clock(Some(100.0), 0.0);
    assert_eq!(scheduler.level_tick(), 3);
    assert_eq!(scheduler.join_host_tick(), Some(100));

    app.follow_relevel_catalog("e1m1".to_string(), 1, false);
    assert!(
        app.level_requests.is_empty(),
        "a duplicate of the joined life keeps the active map"
    );

    // The host restarts the same map: a new life of it.
    app.follow_relevel_catalog("e1m1".to_string(), 2, false);
    assert_eq!(
        app.level_requests,
        VecDeque::from([LevelRequest::HostLevel {
            catalog_id: "e1m1".to_string(),
            through_seam: false
        }]),
        "a host restart reloads the active map"
    );
    app.drain_level_requests();
    assert_eq!(
        app.boot_state,
        BootState::Loading,
        "torn down and reloading"
    );
    assert_eq!(
        app.level_load
            .as_ref()
            .and_then(|load| load.entry.catalog_id.as_deref()),
        Some("e1m1")
    );
    assert_eq!(scheduler.pending_len(), 0, "the old life's tail is gone");
    assert_eq!(scheduler.level_tick(), 0, "the level clock restarts");
    assert_eq!(scheduler.join_host_tick(), None, "the join tick refixes");
    assert_eq!(declared_reveal(&app), None, "teardown retracts the reveal");
    app.follow_relevel_catalog("e1m1".to_string(), 2, false);
    assert!(
        app.level_requests.is_empty(),
        "a duplicate of the restart does not restart the reload"
    );

    // The load cannot read a fixture path; install its payload directly.
    drop_in_flight_load(&mut app);
    install_and_reveal_e1m1(&mut app);
    assert_eq!(played(&app), ["intro"], "levelLoad fires for the new life");
    assert_eq!(
        scheduler.pending_len(),
        1,
        "only the new life's tail is parked"
    );
    assert_eq!(scheduler.join_host_tick(), None);
    assert_eq!(
        declared_reveal(&app),
        Some(RevealedLevel::new("e1m1", Some(2))),
        "the reveal names the restart's life, so only it promotes"
    );
}

// A restart can land while the client still holds the previous life's load: the
// load has installed nothing and serves any life, so it is adopted, not
// restarted, and its commit names the latest life.
#[test]
fn host_restart_while_the_level_is_held_is_served_by_the_held_load() {
    let mut app = test_app();
    connect_test_app_as_client(&mut app);
    script_ctx(&app)
        .data_registry
        .borrow_mut()
        .replace_maps(vec![catalog_map("e1m1", "maps/e1m1.prl", "Entryway", &[])]);
    app.follow_relevel_catalog("e1m1".to_string(), 1, false);
    app.level_requests.clear();
    let started = Instant::now();
    let world = crate::runtime_movers::tests::single_cell_world(Default::default());
    hold_level(&mut app, load(), world, started);

    app.follow_relevel_catalog("e1m1".to_string(), 2, false);
    assert!(app.level_requests.is_empty(), "nothing to cancel it with");
    assert!(app.level_loads.held_bundle().is_some());
    app.advance_settle(SETTLED, started);
    app.commit_settled_load();
    assert_eq!(
        declared_reveal(&app),
        Some(RevealedLevel::new("e1m1", Some(2)))
    );
}
