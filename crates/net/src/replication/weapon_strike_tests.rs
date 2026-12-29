//! A pawn's strike or charge and its weapon's applied mode through the real tracker and codec.

use super::weapon_action_tests::{OBSERVER, OWNER, SHELL, pawn, receive};
use crate::replication::{EntitySnapshot, ServerReplication};
use crate::wire::{
    self, EntityRecord, QUICK_ACTIVATION_LANE, RawEntityRecord, ValidationError, WireCharge,
    WireStrike, WireWeaponAction, WireWeaponActionKind, weapon_mode_at, weapon_mode_position,
};

const PRIMARY: u8 = 0;
const QUICK: u8 = QUICK_ACTIVATION_LANE;

fn strike(lane: u8, index: u8, mode: u8) -> WireWeaponAction {
    WireWeaponAction {
        kind: WireWeaponActionKind::Strike(WireStrike { lane, index, mode }),
        start_tick: 40,
        duration_ms: 450,
    }
}

fn charge(lane: u8, mode: u8) -> WireWeaponAction {
    WireWeaponAction {
        kind: WireWeaponActionKind::Charge(WireCharge { lane, mode }),
        ..strike(lane, 0, mode)
    }
}

fn armed(weapon: Option<&str>, action: Option<WireWeaponAction>, mode: u8) -> EntitySnapshot {
    EntitySnapshot {
        weapon_mode: mode,
        ..pawn(weapon, action, 1.0)
    }
}

/// Whether `record` is a delta, its action and its weapon's applied mode.
fn carried(record: &EntityRecord) -> (bool, Option<WireWeaponAction>, u8) {
    match record {
        EntityRecord::FullBaseline {
            weapon_action,
            weapon_mode,
            ..
        } => (false, *weapon_action, *weapon_mode),
        EntityRecord::Delta {
            weapon_action,
            weapon_mode,
            ..
        } => (true, *weapon_action, *weapon_mode),
        EntityRecord::Despawn { .. } => panic!("the pawn is live"),
    }
}

#[test]
fn each_change_of_a_strike_a_charge_or_the_applied_mode_alone_reaches_every_peer() {
    let mut server = ServerReplication::new();
    server.register_client(OWNER);
    server.register_client(OBSERVER);
    let steps = [
        (Some(strike(PRIMARY, 0, 1)), 1),
        (Some(strike(PRIMARY, 0, 1)), 2),
        (Some(strike(PRIMARY, 1, 1)), 2),
        (Some(strike(PRIMARY, 1, 2)), 2),
        (Some(strike(1, 1, 2)), 2),
        (Some(charge(1, 2)), 2),
        (Some(charge(PRIMARY, 2)), 2),
        (Some(charge(PRIMARY, 1)), 2),
        (None, 2),
        (None, 0),
        // Past any weapon's list: the reader's content decides what that draws.
        (None, u8::MAX),
    ];
    for (step, (action, mode)) in steps.into_iter().enumerate() {
        server.ingest_tick(vec![armed(Some("blade"), action, mode)]);
        for client in [OWNER, OBSERVER] {
            let record = receive(&mut server, client, 40 + step as u32)
                .unwrap_or_else(|| panic!("step {step} reaches client {client}"));
            assert_eq!(carried(&record), (step > 0, action, mode), "step {step}");
        }
    }
}

#[test]
fn an_unchanged_action_and_mode_send_an_observer_nothing() {
    for action in [strike(PRIMARY, 1, 2), charge(PRIMARY, 2)] {
        let mut server = ServerReplication::new();
        server.register_client(OBSERVER);
        let still = || vec![armed(Some("blade"), Some(action), 2)];
        server.ingest_tick(still());
        assert!(receive(&mut server, OBSERVER, 40).is_some());
        server.ingest_tick(still());
        assert_eq!(receive(&mut server, OBSERVER, 41), None);
    }
}

#[test]
fn an_empty_hand_sends_a_quick_strike_or_charge_and_no_other_action_or_mode() {
    let sent = |action| {
        let mut server = ServerReplication::new();
        server.register_client(OBSERVER);
        server.ingest_tick(vec![armed(None, Some(action), 2)]);
        carried(&receive(&mut server, OBSERVER, 40).unwrap())
    };
    for quick in [strike(QUICK, 0, 1), charge(QUICK, 1)] {
        assert_eq!(sent(quick), (false, Some(quick), 0));
    }
    for of_the_hand in [strike(PRIMARY, 0, 1), charge(PRIMARY, 1), SHELL] {
        assert_eq!(sent(of_the_hand), (false, None, 0));
    }
}

/// One real baseline record of a pawn that swings, for `edit` to break.
fn validate_edited(
    action: WireWeaponAction,
    edit: impl FnOnce(&mut RawEntityRecord),
) -> Result<EntityRecord, ValidationError> {
    let mut server = ServerReplication::new();
    server.register_client(OBSERVER);
    server.ingest_tick(vec![armed(Some("blade"), Some(action), 2)]);
    let mut raw = server.encode_for_client(OBSERVER, 40).unwrap();
    let mut record = raw.records.remove(0);
    edit(&mut record);
    record.validate()
}

fn empty_the_hand(record: &mut RawEntityRecord) {
    record.has_active_weapon_archetype = false;
    record.active_weapon_archetype.clear();
    record.weapon_mode = 0;
}

#[test]
fn a_reader_takes_an_activation_with_an_empty_hand_from_the_quick_lane_alone() {
    // An entity that is no pawn swings nothing, whatever the lane.
    let of_no_pawn = |record: &mut RawEntityRecord| {
        empty_the_hand(record);
        let components = &mut record.components;
        components.retain(|component| component.player_movement.is_none());
    };
    let refused = Err(ValidationError::WeaponActionWithoutActiveWeapon);
    for on in [|lane| strike(lane, 0, 0), |lane| charge(lane, 0)] {
        assert!(validate_edited(on(QUICK), empty_the_hand).is_ok());
        assert_eq!(validate_edited(on(PRIMARY), empty_the_hand), refused);
        assert_eq!(validate_edited(on(QUICK), of_no_pawn), refused);
    }
}

#[test]
fn a_strike_or_charge_on_an_unknown_lane_or_of_no_length_is_refused() {
    let with = |action| validate_edited(SHELL, |record| record.weapon_action = Some(action));
    for on in [|lane| strike(lane, 0, 0), |lane| charge(lane, 0)] {
        assert!(with(on(QUICK)).is_ok());
        for lane in [QUICK + 1, u8::MAX] {
            assert_eq!(
                with(on(lane)),
                Err(ValidationError::UnknownWeaponActionLane(lane))
            );
        }
        let instant = WireWeaponAction {
            duration_ms: 0,
            ..on(PRIMARY)
        };
        assert_eq!(
            with(instant),
            Err(ValidationError::ZeroWeaponActionDuration)
        );
    }
}

#[test]
fn a_mode_beside_no_weapon_is_refused() {
    let refused = validate_edited(strike(QUICK, 0, 0), |record| {
        empty_the_hand(record);
        record.weapon_mode = 1;
    });
    assert_eq!(refused, Err(ValidationError::WeaponModeWithoutActiveWeapon));
    let on_a_tombstone = |mode| {
        validate_edited(SHELL, |record| {
            record.record_kind = wire::RECORD_KIND_DESPAWN;
            record.components.clear();
            record.weapon_action = None;
            empty_the_hand(record);
            record.weapon_mode = mode;
        })
    };
    assert!(on_a_tombstone(0).is_ok());
    assert!(on_a_tombstone(1).is_err());
}

#[test]
fn a_mode_position_counts_from_one_and_leaves_zero_for_none() {
    for mode in [None, Some(0), Some(9)] {
        assert_eq!(weapon_mode_at(weapon_mode_position(mode)), mode);
    }
    assert_eq!(weapon_mode_position(None), 0);
    assert_eq!(weapon_mode_position(Some(0)), 1);
}
