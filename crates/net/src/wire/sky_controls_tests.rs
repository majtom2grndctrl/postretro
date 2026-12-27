// The sky-control record: what rides the envelope whole, and what refuses it.
// See: context/lib/networking.md §Current contract

use super::*;
use crate::wire::{
    RawSnapshotMessage, SNAPSHOT_VERSION, ValidationError, WireGhostAudioState, decode, encode,
};

fn set(name: &str) -> WireSkyControl {
    WireSkyControl {
        name: name.to_owned(),
        kind: SKY_CONTROL_SET,
        from: 1.0,
        to: 0.25,
        start_time: 8.25,
        period_ms: 6000.0,
    }
}

fn play(name: &str) -> WireSkyControl {
    WireSkyControl {
        kind: SKY_CONTROL_PLAY,
        from: 0.0,
        to: 1.0,
        period_ms: 400.0,
        ..set(name)
    }
}

fn envelope(controls: Option<Vec<WireSkyControl>>) -> RawSnapshotMessage {
    RawSnapshotMessage {
        version: SNAPSHOT_VERSION,
        sequence: 1,
        server_tick: 2,
        records: Vec::new(),
        state_schema_fingerprint: [0; 32],
        state_records: Vec::new(),
        faction_sentiment_record: None,
        friendly_fire_record: None,
        ghost_audio: Some(WireGhostAudioState::default()),
        sky_controls: controls.map(|controls| WireSkyControls { controls }),
        input_playout: None,
        quick_melee: None,
        server_script_time: 9.0,
        level_tick: 0,
    }
}

#[test]
fn the_record_rides_the_envelope_absent_empty_and_full() {
    const { assert!(SNAPSHOT_VERSION >= 34) };
    let longest = "n".repeat(MAX_WIRE_SKY_CONTROL_NAME_BYTES);
    let full = (0..MAX_WIRE_SKY_CONTROLS)
        .map(|index| match index {
            0 => play(&longest),
            _ => set(&format!("control.{index}")),
        })
        .collect();
    for controls in [None, Some(Vec::new()), Some(vec![set("power")]), Some(full)] {
        let raw = envelope(controls);
        let decoded: RawSnapshotMessage = decode(&encode(&raw)).expect("the envelope decodes");
        assert_eq!(decoded, raw);
        let typed = decoded.validate().expect("the envelope validates");
        assert_eq!(typed.sky_controls, raw.sky_controls);
    }
}

// A level that moves no control pays for an empty list, whatever its skies hold.
#[test]
fn an_empty_record_costs_at_most_four_bytes_more_than_none() {
    let bytes = |controls| encode(&envelope(controls)).len();
    assert!(bytes(Some(Vec::new())) <= bytes(None) + 4);
}

#[test]
fn each_forbidden_record_refuses_the_whole_envelope() {
    let with = |change: fn(&mut WireSkyControl)| {
        let mut control = set("power");
        change(&mut control);
        vec![set("clouds"), control]
    };
    let cases: Vec<(&str, Vec<WireSkyControl>, SkyControlFault)> = vec![
        (
            "no name",
            with(|control| control.name.clear()),
            SkyControlFault::InvalidName,
        ),
        (
            "65 bytes of name",
            with(|control| control.name = "n".repeat(MAX_WIRE_SKY_CONTROL_NAME_BYTES + 1)),
            SkyControlFault::InvalidName,
        ),
        (
            "a megabyte of name",
            with(|control| control.name = "n".repeat(1 << 20)),
            SkyControlFault::InvalidName,
        ),
        (
            "a name past ASCII",
            with(|control| control.name = "éclair".to_owned()),
            SkyControlFault::InvalidName,
        ),
        (
            "one name twice",
            with(|control| control.name = "clouds".to_owned()),
            SkyControlFault::RepeatedName,
        ),
        (
            "kind 2",
            with(|control| control.kind = 2),
            SkyControlFault::UnknownKind,
        ),
        (
            "from below 0",
            with(|control| control.from = -0.01),
            SkyControlFault::ValueOutOfRange,
        ),
        (
            "to above 1",
            with(|control| control.to = 1.01),
            SkyControlFault::ValueOutOfRange,
        ),
        (
            "to NaN",
            with(|control| control.to = f32::NAN),
            SkyControlFault::ValueOutOfRange,
        ),
        (
            "start never",
            with(|control| control.start_time = f64::INFINITY),
            SkyControlFault::NonFiniteStart,
        ),
        (
            "negative period",
            with(|control| control.period_ms = -1.0),
            SkyControlFault::InvalidPeriod,
        ),
        (
            "endless period",
            with(|control| control.period_ms = f32::INFINITY),
            SkyControlFault::InvalidPeriod,
        ),
        (
            "17 controls",
            (0..=MAX_WIRE_SKY_CONTROLS)
                .map(|index| set(&index.to_string()))
                .collect(),
            SkyControlFault::TooManyControls,
        ),
        (
            "ten thousand controls",
            (0..10_000).map(|index| set(&index.to_string())).collect(),
            SkyControlFault::TooManyControls,
        ),
    ];
    for (name, controls, fault) in cases {
        let decoded: RawSnapshotMessage =
            decode(&encode(&envelope(Some(controls)))).expect("the envelope decodes");
        assert_eq!(
            decoded.validate(),
            Err(ValidationError::InvalidSkyControls(fault)),
            "{name}"
        );
    }
}

// A length the bytes do not hold fails the decode, before any list is built.
#[test]
fn a_cut_off_record_never_decodes() {
    let whole = encode(&WireSkyControls {
        controls: vec![set("power"), play("strike")],
    });
    for length in 0..whole.len() {
        assert!(
            decode::<WireSkyControls>(&whole[..length]).is_err(),
            "{length} of {} bytes",
            whole.len()
        );
    }
}
