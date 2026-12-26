// Sky controls through the app: script's calls, a level's load, restart and end, and a client's place.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Control) · research.md (pin K5)

use postretro_entities::{
    NamedReaction, ReactionDescriptor, SequenceStep, SequenceTarget, SystemReactionCommand,
};
use postretro_foundation::{SkyControlMove, SkyControlPath, SkyControlSet};
use postretro_net::wire::{DivergenceReason, HoldingCause, ServerControlMessage};
use serde_json::json;

use super::app_test_fixtures::HostApp;
use super::test_fixtures::{close, level};
use crate::startup::lifecycle::tests::{connect_test_app_as_client, script_ctx};

const START: [(&str, f32); 2] = [("power", 1.0), ("strike", 0.0)];

fn step(id: SequenceTarget, primitive: &str, args: serde_json::Value) -> SequenceStep {
    SequenceStep {
        id,
        primitive: primitive.to_owned(),
        args,
    }
}

fn fade(value: f32, period_ms: u32) -> SequenceStep {
    let args = json!({ "control": "power", "value": value, "periodMs": period_ms });
    step(SequenceTarget::System, "setSkyControl", args)
}

/// Fades the power out at once, and lights it again after a wait.
fn flicker() -> Vec<NamedReaction> {
    let wait = json!({ "durationMs": 1000, "interruptible": false });
    vec![NamedReaction {
        name: "flicker".to_owned(),
        unnamed: false,
        descriptor: ReactionDescriptor::Sequence(vec![
            fade(0.0, 500),
            step(SequenceTarget::Wait, "wait", wait),
            fade(0.5, 0),
        ]),
    }]
}

fn set_power(value: f32) -> SkyControlSet {
    SkyControlSet {
        control: "power".to_owned(),
        value,
        period_ms: 0.0,
    }
}

#[test]
fn a_reaction_moves_the_control_at_the_next_tick_and_again_after_its_wait() {
    let mut host = HostApp::new();
    host.load(Some(level(&START)), flicker());
    host.fire("flicker");
    host.app.dispatch_system_commands();
    assert!(host.record().is_empty(), "queued for the tick");
    host.frame();
    let [(name, moved)] = host.record() else {
        panic!("one control moved: {:?}", host.record());
    };
    assert_eq!((name.as_str(), moved.start_time), ("power", host.time()));
    host.frames(0.75);
    assert_eq!(host.value("power"), 0.0);
    host.frames(0.5);
    assert!(close(host.value("power"), 0.5));
}

// Pin K5: a restart, with one set queued and another behind a wait.
#[test]
fn a_restart_returns_every_control_and_neither_open_call_lands_after_it() {
    let mut host = HostApp::new();
    host.load(Some(level(&START)), flicker());
    host.fire("flicker");
    host.frames(0.3);
    assert!(host.value("power") < 0.9, "a ramp is under way");
    let ctx = script_ctx(&host.app);
    ctx.system_commands
        .push(SystemReactionCommand::SetSkyControl(set_power(0.2)));
    host.app.dispatch_system_commands();
    ctx.system_commands
        .push(SystemReactionCommand::SetSkyControl(set_power(0.3)));

    host.app.unload_level();
    assert!(host.app.presentation.sky_controls.controls.is_empty());
    host.load(Some(level(&START)), flicker());
    for _ in 0..120 {
        assert_eq!(host.value("power"), 1.0);
        assert_eq!(host.value("strike"), 0.0);
        assert!(host.record().is_empty());
        host.frame();
    }
}

#[test]
fn a_plain_load_carries_nothing_and_a_level_with_no_sky_holds_nothing() {
    let mut host = HostApp::new();
    host.load(Some(level(&START)), Vec::new());
    host.app.queue_sky_control(set_power(0.0));
    host.frame();
    assert_eq!(host.value("power"), 0.0);
    host.app.unload_level();

    host.load(None, Vec::new());
    host.app.queue_sky_control(set_power(0.0));
    host.frame();
    let controls = &host.app.presentation.sky_controls;
    assert!(controls.controls.is_empty() && controls.record().is_empty());
    host.app.unload_level();

    host.load(Some(level(&START)), Vec::new());
    host.frame();
    assert_eq!(host.value("power"), 1.0);
}

// Only the host applies.
#[test]
fn a_clients_own_call_changes_nothing() {
    let mut client = HostApp::new();
    client.load(Some(level(&START)), Vec::new());
    connect_test_app_as_client(&mut client.app);
    script_ctx(&client.app)
        .system_commands
        .push(SystemReactionCommand::SetSkyControl(set_power(0.0)));
    client.app.dispatch_system_commands();
    assert!(client.app.presentation.sky_controls.pending.is_empty());
    client.frame();
    assert_eq!(client.value("power"), 1.0);
}

#[test]
fn a_demoted_client_returns_every_control_to_its_start() {
    let mut client = HostApp::new();
    client.load(Some(level(&START)), Vec::new());
    connect_test_app_as_client(&mut client.app);
    let dark = SkyControlMove {
        path: SkyControlPath::Set { from: 1.0, to: 0.0 },
        start_time: 0.0,
        period_ms: 0.0,
    };
    let record = vec![("power".to_owned(), dark)];
    client
        .app
        .presentation
        .sky_controls
        .intake_received(Some(record), Some(0.0), 0.0);
    assert_eq!(client.value("power"), 0.0);
    let held = DivergenceReason::Holding(HoldingCause::HostLevelAbsent);
    crate::client_drain_control(
        &mut client.app,
        vec![ServerControlMessage::Divergence(held)],
    );
    assert_eq!(client.value("power"), 1.0);
}
