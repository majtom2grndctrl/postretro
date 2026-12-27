// What a runspec parses to, and every document its checks refuse by name.
// See: context/lib/testing_guide.md

use super::*;

fn sample_runspec() -> RunSpec {
    RunSpec {
        map: "content/dev/maps/campaign-test.prl".to_string(),
        ticks: 300,
        commands: vec![
            CommandEntry {
                tick: 0,
                movement: MovementCommand {
                    wish_dir: [0.0, 1.0],
                    jump_pressed: false,
                    dash_pressed: false,
                    running: true,
                    crouch_intent: false,
                },
                aim: Some(AimCommand {
                    yaw_deg: 90.0,
                    pitch_deg: -10.0,
                }),
                fire: false,
                alt_fire: false,
                reload: false,
                select_slot: None,
                quick_melee: false,
            },
            CommandEntry {
                tick: 30,
                movement: MovementCommand::default(),
                aim: None,
                fire: true,
                alt_fire: true,
                reload: true,
                select_slot: Some(5),
                quick_melee: true,
            },
        ],
        dump: DumpSpec {
            cpu_timing: false,
            memory: false,
            component: Some("health".to_string()),
            tag: None,
            entities: None,
            cap: 500,
            events: true,
            slots: false,
            cell_visibility: true,
            strikes: false,
        },
        capture: None,
    }
}

#[test]
fn runspec_round_trips_through_json() {
    let original = sample_runspec();
    let json = serde_json::to_string(&original).unwrap();
    let parsed = parse_runspec(&json).unwrap();
    assert_eq!(parsed, original);
}

#[test]
fn parse_runspec_rejects_unknown_top_level_field() {
    let json = r#"{ "map": "m.prl", "ticks": 10, "bogus": 1 }"#;
    let err = parse_runspec(json).unwrap_err();
    assert!(
        err.to_string().contains("bogus"),
        "diagnostic should name the offending field, got: {err}"
    );
}

#[test]
fn parse_runspec_rejects_unknown_movement_field() {
    let json = r#"{
        "map": "m.prl", "ticks": 10,
        "commands": [ { "tick": 0, "movement": { "sprint": true } } ]
    }"#;
    assert!(parse_runspec(json).is_err());
}

#[test]
fn parse_runspec_rejects_malformed_json() {
    assert!(parse_runspec("{ not json").is_err());
}

#[test]
fn minimal_runspec_defaults_commands_and_dump() {
    let spec = parse_runspec(r#"{ "map": "m.prl", "ticks": 5 }"#).unwrap();
    assert!(spec.commands.is_empty());
    assert_eq!(spec.dump, DumpSpec::default());
    assert_eq!(spec.dump.cap, DEFAULT_DUMP_CAP);
    assert!(spec.dump.events, "events default on");
    assert!(
        !spec.dump.cell_visibility,
        "cell-visibility dumping defaults off"
    );
    assert!(spec.dump.strikes, "strike timing defaults on");
}

#[test]
fn cell_visibility_flag_passes_through_parse() {
    let spec = parse_runspec(
        r#"{ "map": "m.prl", "ticks": 1,
             "dump": { "cell_visibility": true } }"#,
    )
    .unwrap();

    assert!(spec.dump.cell_visibility);
}

#[test]
fn absent_command_fields_read_as_neutral_input() {
    let spec =
        parse_runspec(r#"{ "map": "m.prl", "ticks": 1, "commands": [ { "tick": 0 } ] }"#).unwrap();
    let entry = &spec.commands[0];
    assert_eq!(entry.movement, MovementCommand::default());
    assert!(entry.aim.is_none());
    assert!(!entry.fire);
    assert!(!entry.alt_fire);
    assert!(!entry.quick_melee);
    assert!(!entry.reload);
    assert!(entry.select_slot.is_none());

    let input = entry.movement_input((-0.5, 0.25));
    assert_eq!(input.wish_dir, Vec2::ZERO);
    assert!(!input.jump_pressed);
    assert_eq!(
        (input.facing_pitch, input.facing_yaw),
        (-0.5, 0.25),
        "driver-supplied facing threads through"
    );
}

#[test]
fn reload_flag_passes_through_parse() {
    let spec = parse_runspec(
        r#"{ "map": "m.prl", "ticks": 1,
             "commands": [ { "tick": 0, "reload": true } ] }"#,
    )
    .unwrap();
    assert!(spec.commands[0].reload, "reload must survive the parse");
}

#[test]
fn resolve_component_maps_snake_string_to_kind() {
    let spec = DumpSpec {
        component: Some("kinematic_mover".to_string()),
        ..DumpSpec::default()
    };
    assert_eq!(
        spec.resolve_component(),
        Ok(Some(ComponentKind::KinematicMover))
    );
}

#[test]
fn resolve_component_none_means_all_kinds() {
    assert_eq!(DumpSpec::default().resolve_component(), Ok(None));
}

#[test]
fn resolve_component_rejects_unknown_kind() {
    let spec = DumpSpec {
        component: Some("shields".to_string()),
        ..DumpSpec::default()
    };
    assert_eq!(
        spec.resolve_component(),
        Err(DumpError::UnknownComponentKind("shields".to_string()))
    );
}

// Regression: active_command_at (commands.rs) selects the active entry via a
// reverse scan that assumes ascending ticks; an out-of-order entry was silently
// shadowed instead of rejected.
#[test]
fn parse_runspec_rejects_out_of_order_command_ticks() {
    let json = r#"{
        "map": "m.prl", "ticks": 20,
        "commands": [ { "tick": 10 }, { "tick": 0 } ]
    }"#;
    let err = parse_runspec(json).unwrap_err();
    assert!(
        err.to_string().contains("commands[1]") && err.to_string().contains("10"),
        "diagnostic should name the offending index and previous tick, got: {err}"
    );
}

#[test]
fn parse_runspec_rejects_duplicate_command_ticks() {
    let json = r#"{
        "map": "m.prl", "ticks": 20,
        "commands": [ { "tick": 5 }, { "tick": 5 } ]
    }"#;
    let err = parse_runspec(json).unwrap_err();
    assert!(
        err.to_string().contains("commands[1]"),
        "diagnostic should name the offending index, got: {err}"
    );
}

#[test]
fn parse_runspec_accepts_strictly_ascending_command_ticks() {
    let json = r#"{
        "map": "m.prl", "ticks": 20,
        "commands": [ { "tick": 0 }, { "tick": 5 }, { "tick": 30 } ]
    }"#;
    let spec = parse_runspec(json).unwrap();
    assert_eq!(spec.commands.len(), 3);
}

// Regression: a huge wish_dir magnitude overflows to inf, then normalizes
// to NaN downstream, producing a NaN pawn position serialized as `null`.
#[test]
fn parse_runspec_rejects_non_finite_wish_dir() {
    let json = r#"{
        "map": "m.prl", "ticks": 1,
        "commands": [ { "tick": 0, "movement": { "wish_dir": [1e40, 0.0] } } ]
    }"#;
    let err = parse_runspec(json).unwrap_err();
    assert!(
        err.to_string().contains("wish_dir"),
        "diagnostic should name wish_dir, got: {err}"
    );
}

#[test]
fn parse_runspec_accepts_normal_wish_dir() {
    let json = r#"{
        "map": "m.prl", "ticks": 1,
        "commands": [ { "tick": 0, "movement": { "wish_dir": [0.5, -1.0] } } ]
    }"#;
    let spec = parse_runspec(json).unwrap();
    assert_eq!(spec.commands[0].movement.wish_dir, [0.5, -1.0]);
}

// Regression: a finite-but-out-of-range wish_dir (e.g. 1.5) passes the
// is_finite check but still overflows to inf during downstream
// normalization, silently becoming a no-op movement.
#[test]
fn parse_runspec_rejects_wish_dir_component_over_one() {
    let json = r#"{
        "map": "m.prl", "ticks": 1,
        "commands": [ { "tick": 0, "movement": { "wish_dir": [1.5, 0.0] } } ]
    }"#;
    let err = parse_runspec(json).unwrap_err();
    assert!(
        err.to_string().contains("wish_dir"),
        "diagnostic should name wish_dir, got: {err}"
    );
}

#[test]
fn parse_runspec_accepts_wish_dir_at_unit_bounds() {
    let json = r#"{
        "map": "m.prl", "ticks": 1,
        "commands": [ { "tick": 0, "movement": { "wish_dir": [1.0, -1.0] } } ]
    }"#;
    let spec = parse_runspec(json).unwrap();
    assert_eq!(spec.commands[0].movement.wish_dir, [1.0, -1.0]);
}

// Regression: NaN.abs() > 1.0 is false, so the range check alone would let
// a NaN wish_dir through; the is_finite check must remain. JSON has no NaN
// literal, so this exercises validate_commands directly rather than
// through parse_runspec's JSON layer.
#[test]
fn validate_commands_rejects_nan_wish_dir() {
    let commands = vec![CommandEntry {
        tick: 0,
        movement: MovementCommand {
            wish_dir: [f32::NAN, 0.0],
            ..MovementCommand::default()
        },
        aim: None,
        fire: false,
        alt_fire: false,
        reload: false,
        select_slot: None,
        quick_melee: false,
    }];
    let err = validate_commands(&commands).unwrap_err();
    assert!(
        matches!(err, RunSpecError::NonFiniteWishDir { index: 0, .. }),
        "NaN must still be caught as non-finite, got: {err:?}"
    );
}

fn one_command(keys: &str) -> Result<RunSpec, RunSpecError> {
    parse_runspec(&format!(
        r#"{{ "map": "m.prl", "ticks": 1, "commands": [ {{ "tick": 0, {keys} }} ] }}"#
    ))
}

// The limits a capture's camera is held to.
#[test]
fn aim_takes_every_look_a_camera_can_and_no_other() {
    for (yaw, pitch) in [(0.0, 89.0), (-450.5, -89.0)] {
        let spec = one_command(&format!(
            r#""aim": {{ "yaw_deg": {yaw}, "pitch_deg": {pitch} }}"#
        ))
        .expect("a camera can look there");
        let aim = spec.commands[0].aim.clone().expect("an aim");
        assert_eq!((aim.yaw_deg, aim.pitch_deg), (yaw, pitch));
    }
    for (aim, named) in [
        (r#"{ "yaw_deg": 1e40, "pitch_deg": 0 }"#, "aim.yaw_deg"),
        (r#"{ "yaw_deg": 0, "pitch_deg": 89.5 }"#, "aim.pitch_deg"),
        (r#"{ "yaw_deg": 0, "pitch_deg": -90 }"#, "aim.pitch_deg"),
        (r#"{ "yaw_deg": 0, "pitch_deg": 1e40 }"#, "aim.pitch_deg"),
    ] {
        let error = one_command(&format!(r#""aim": {aim}"#)).expect_err("no camera looks there");
        let named = format!("commands[0].{named}");
        assert!(error.to_string().contains(&named), "{aim}: {error}");
    }
}

// An aim needs both angles, and the origin and direction it once took are gone.
#[test]
fn aim_refuses_a_missing_key_and_the_retired_ones_by_name() {
    for (keys, named) in [
        (r#""yaw_deg": 0"#, "pitch_deg"),
        (r#""pitch_deg": 0"#, "yaw_deg"),
        (r#""origin": [0, 1, 0]"#, "origin"),
        (r#""direction": [0, 0, -1]"#, "direction"),
        (
            r#""yaw_deg": 0, "pitch_deg": 0, "origin": [0, 1, 0]"#,
            "origin",
        ),
        (
            r#""yaw_deg": 0, "pitch_deg": 0, "direction": [0, 0, -1]"#,
            "direction",
        ),
        (r#""yaw_deg": "left", "pitch_deg": 0"#, "yaw_deg"),
        (r#""yaw_deg": 0, "pitch_deg": null"#, "pitch_deg"),
    ] {
        let error = one_command(&format!(r#""aim": {{ {keys} }}"#)).expect_err("it is refused");
        let error = error.to_string();
        assert!(
            error.contains("commands[].aim") && error.contains(named),
            "{keys}: {error}"
        );
    }
}

#[test]
fn select_slot_takes_the_slots_a_number_key_names() {
    for (slot, index) in [(1, 0), (5, 4), (10, 9)] {
        let spec = one_command(&format!(r#""select_slot": {slot}"#)).expect("a slot");
        assert_eq!(spec.commands[0].selected_slot_index(), Some(index));
    }
    for (slot, named) in [
        ("0", "commands[0].select_slot"),
        ("11", "commands[0].select_slot"),
        ("-1", "commands[].select_slot"),
        ("2.5", "commands[].select_slot"),
        (r#""two""#, "commands[].select_slot"),
    ] {
        let error = one_command(&format!(r#""select_slot": {slot}"#)).expect_err("no such slot");
        assert!(error.to_string().contains(named), "{slot}: {error}");
    }
}

#[test]
fn quick_melee_takes_a_bool_and_names_itself_otherwise() {
    let spec = one_command(r#""quick_melee": true"#).expect("a press");
    assert!(spec.commands[0].quick_melee);
    for value in ["1", r#""yes""#, "null"] {
        let error = one_command(&format!(r#""quick_melee": {value}"#)).expect_err("not a bool");
        let error = error.to_string();
        assert!(error.contains("commands[].quick_melee"), "{value}: {error}");
    }
}

// Regression: an unbounded ticks value (e.g. a fat-fingered extra digit)
// buffers unbounded per-tick state / spins for a very long time.
#[test]
fn parse_runspec_rejects_ticks_over_cap() {
    let json = r#"{ "map": "m.prl", "ticks": 72001 }"#;
    let err = parse_runspec(json).unwrap_err();
    assert!(
        err.to_string().contains("72001") && err.to_string().contains("72000"),
        "diagnostic should name both the offending ticks and the cap, got: {err}"
    );
}

#[test]
fn parse_runspec_accepts_ticks_at_cap() {
    let json = r#"{ "map": "m.prl", "ticks": 72000 }"#;
    let spec = parse_runspec(json).unwrap();
    assert_eq!(spec.ticks, MAX_TICKS);
}

#[test]
fn batch_runspec_rejects_the_live_only_cpu_timing_section_by_name() {
    let err =
        parse_runspec(r#"{ "map": "maps/x.prl", "ticks": 1, "dump": { "cpu_timing": true } }"#)
            .expect_err("cpu_timing is live-only");
    assert!(matches!(
        err,
        RunSpecError::LiveOnlySection {
            field: "dump.cpu_timing"
        }
    ));
    assert!(err.to_string().contains("dump.cpu_timing"));
}

// The memory section reads the device's ledger, which a batch run has no
// meaning for: a batch runspec asking for it is refused by name, and one
// that leaves it unset still parses.
#[test]
fn batch_runspec_rejects_the_live_only_memory_section_by_name() {
    let err = parse_runspec(r#"{ "map": "maps/x.prl", "ticks": 1, "dump": { "memory": true } }"#)
        .expect_err("memory is live-only");
    assert!(matches!(
        err,
        RunSpecError::LiveOnlySection {
            field: "dump.memory"
        }
    ));
    assert!(err.to_string().contains("dump.memory"));
    assert!(err.to_string().contains("live-only"));
    let unset =
        parse_runspec(r#"{ "map": "maps/x.prl", "ticks": 1, "dump": { "memory": false } }"#)
            .expect("an unset memory section parses");
    assert!(!unset.dump.memory);
}

#[cfg(not(feature = "capture"))]
#[test]
fn capture_section_without_the_feature_is_refused_whatever_it_holds() {
    for section in [
        r#"{ "frames": [{ "tick": 0, "output": "a.png", "resolution": [64, 64] }] }"#,
        r#"{ "video": { "output": "a.mp4", "resolution": [64, 64] } }"#,
        r#"{ "bogus": [1, "x"] }"#,
        "3",
        "null",
    ] {
        let error = parse_runspec(&format!(
            r#"{{ "map": "m.prl", "ticks": 1, "capture": {section} }}"#
        ))
        .expect_err("this build draws no capture");
        assert!(
            matches!(error, RunSpecError::CaptureWithoutFeature),
            "{section}: {error}"
        );
        let message = error.to_string();
        assert!(message.contains("`capture` section"), "{message}");
        assert!(message.contains("`capture` feature"), "{message}");
    }
    let batch = parse_runspec(r#"{ "map": "m.prl", "ticks": 1 }"#).expect("a batch runspec");
    assert!(batch.capture.is_none());
}
