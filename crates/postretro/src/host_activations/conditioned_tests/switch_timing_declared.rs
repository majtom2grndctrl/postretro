// The host times a remote switch from what the client declared, never from its own rows.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)
use super::*;
use postretro_entities::components::wieldable_state::WieldableState;
use sim::EquipDurations;

const PRESS: u32 = 90;

fn equip(lower_ms: u32, raise_ms: u32) -> EquipDurations {
    EquipDurations { lower_ms, raise_ms }
}

/// The client ticks on which its own machine ends the lower and the raise.
fn owner_equip_ticks(fixture: &mut Fixture, slot: usize, until: u32) -> (u32, u32) {
    let (mut repoint, mut raised) = (None, None);
    for tick in PRESS..until {
        let command = if tick == PRESS {
            selecting(slot)
        } else {
            neutral()
        };
        fixture.step(tick, command);
        let registry = fixture.local.borrow();
        let inventory = registry
            .get_component::<Inventory>(fixture.local_actors.pawn)
            .unwrap();
        if inventory.active_slot != slot {
            continue;
        }
        repoint.get_or_insert(tick);
        let held = inventory.active_wieldable().unwrap();
        if registry
            .get_component::<WeaponComponent>(held)
            .unwrap()
            .state
            == WieldableState::Idle
        {
            raised.get_or_insert(tick);
        }
    }
    (repoint.unwrap(), raised.unwrap())
}

fn host_weapon(fixture: &Fixture, slot: usize) -> EntityId {
    fixture
        .host
        .borrow()
        .get_component::<Inventory>(fixture.host_actors.pawn)
        .unwrap()
        .wieldables[slot]
        .unwrap()
}

fn start_refused(fixture: &Fixture, slot: usize, tick: u32) -> bool {
    fixture
        .queues
        .switch_start_refused(CLIENT, host_weapon(fixture, slot), tick)
}

fn reload_refused(fixture: &Fixture, slot: usize, tick: u32) -> bool {
    fixture
        .queues
        .remote_equip_gate(CLIENT, host_weapon(fixture, slot), tick)
        .reload_refused
}

#[test]
fn host_times_a_switch_from_the_declared_pair() {
    for client in [
        equip(600, 200),
        equip(50, 1200),
        equip(0, 200),
        equip(600, 0),
        equip(0, 0),
    ] {
        for host in [equip(1500, 900), equip(17, 1), equip(0, 0)] {
            let mut fixture = Fixture::with_host_timed_apart(client, host, mandated_link());
            let (repoint, raised) = owner_equip_ticks(&mut fixture, 1, 220);
            fixture.idle(220, 100);
            let case = format!("client {client:?}, host {host:?}");
            assert_eq!(fixture.host_selection_changes(), [(repoint, 1)], "{case}");
            if raised > repoint {
                assert!(start_refused(&fixture, 1, raised - 1), "{case}");
            }
            assert!(!start_refused(&fixture, 1, raised), "{case}");
            assert!(reload_refused(&fixture, 1, raised), "{case}");
            assert!(!reload_refused(&fixture, 1, raised + 1), "{case}");
            fixture.assert_settled_selection(1, &["switch-origin", "switch-target"]);
            assert!(matches!(
                fixture
                    .switch_receive
                    .as_ref()
                    .unwrap()
                    .resolutions
                    .as_slice(),
                [netcode::CurrentSwitchResolution::Accepted { .. }]
            ));
        }
    }
}

// The gate alone could agree while the start and reload lanes still read host rows.
#[test]
fn first_shot_and_reload_after_the_declared_raise_are_the_owners() {
    for host in [equip(1500, 900), equip(0, 0)] {
        let mut fixture =
            Fixture::with_host_timed_apart(equip(600, 200), host, LinkConfig::perfect());
        let target = host_weapon(&fixture, 1);
        if let Ok(ComponentValue::Weapon(weapon)) = fixture
            .host
            .borrow_mut()
            .get_component_value_mut(target, ComponentKind::Weapon)
        {
            weapon.magazine -= 1;
        }
        // Lower 90..=125, raise ends on 137.
        let reload_at = |tick: u32| {
            let mut command = neutral();
            command.reload = tick == 137 || tick == 139;
            command
        };
        for tick in PRESS..200 {
            let command = if tick == PRESS {
                selecting(1)
            } else {
                reload_at(tick)
            };
            fixture.step(tick, command);
        }
        let started: Vec<_> = fixture
            .reloads
            .iter()
            .filter(|(_, _, outcome)| *outcome == sim::ReloadOutcome::Started)
            .map(|(host_tick, weapon, _)| {
                let (_, resolved) = fixture
                    .resolved_commands
                    .iter()
                    .find(|(tick, _)| tick == host_tick)
                    .unwrap();
                (*weapon, resolved.client_tick)
            })
            .collect();
        assert_eq!(started, [(target, 139)], "host {host:?}");

        let mut fixture =
            Fixture::with_host_timed_apart(equip(600, 200), host, LinkConfig::perfect());
        for tick in PRESS..200 {
            let command = match tick {
                PRESS => selecting(1),
                137 => stamped_start(137),
                _ => neutral(),
            };
            fixture.step(tick, command);
        }
        assert!(
            fixture.lane_refusals.is_empty(),
            "host {host:?}: {:?}",
            fixture.lane_refusals
        );
        assert_eq!(
            fixture.accepted(token(137, ActivationLane::Primary)),
            1,
            "host {host:?}"
        );
    }
}

#[test]
fn retargets_under_a_host_timed_apart_keep_the_owners_ticks() {
    for host in [equip(1500, 900), equip(0, 0)] {
        let mut fixture = Fixture::with_host_timed_apart(equip(600, 100), host, mandated_link());
        for tick in PRESS..160 {
            fixture.step(
                tick,
                match tick {
                    PRESS => selecting(1),
                    95 => selecting(2),
                    _ => neutral(),
                },
            );
        }
        fixture.idle(160, 100);
        assert_eq!(fixture.host_selection_changes(), [(125, 2)], "{host:?}");
        assert!(start_refused(&fixture, 2, 130), "{host:?}");
        assert!(!start_refused(&fixture, 2, 131), "{host:?}");
        fixture.assert_settled_selection(2, &["switch-origin", "switch-third"]);
    }
}

fn send(fixture: &mut Fixture, tick: u32, kind: wire::SwitchDeclarationKind, pair: EquipDurations) {
    fixture.register_switch_pending(1, 0);
    let declaration_id = fixture.next_switch_id;
    fixture.next_switch_id += 1;
    fixture.send_switch_declaration(wire::ClientSwitchDeclaration {
        declaration_id,
        slot: 1,
        client_tick: tick,
        kind,
        lower_ms: pair.lower_ms,
        raise_ms: pair.raise_ms,
    });
}

#[test]
fn declared_durations_past_the_range_clamp_and_still_switch() {
    let mut fixture = Fixture::with_switch_timing(600, 200, LinkConfig::perfect());
    let bound = sim::wieldable_equip_ticks(postretro_foundation::MAX_EQUIP_MS, DT);
    send(
        &mut fixture,
        PRESS,
        wire::SwitchDeclarationKind::Switch,
        equip(u32::MAX, 0),
    );
    fixture.idle(PRESS, 20);
    assert_eq!(
        fixture
            .queues
            .queue_state_for_test(CLIENT)
            .unwrap()
            .lower_repoint_tick,
        Some(PRESS + bound - 1)
    );
    assert!(
        fixture.switch_outcomes.is_empty(),
        "a long lower is no refusal"
    );

    let mut fixture = Fixture::with_switch_timing(600, 200, LinkConfig::perfect());
    send(
        &mut fixture,
        PRESS,
        wire::SwitchDeclarationKind::Switch,
        equip(0, u32::MAX),
    );
    fixture.idle(PRESS, 20);
    assert_eq!(fixture.host_selection_changes(), [(PRESS, 1)]);
    assert!(start_refused(&fixture, 1, PRESS + bound - 1));
    assert!(!start_refused(&fixture, 1, PRESS + bound));
}

#[test]
fn resync_reads_no_durations() {
    for pair in [equip(0, 0), equip(600, 200), equip(u32::MAX, u32::MAX)] {
        let mut fixture = Fixture::with_switch_timing(600, 200, LinkConfig::perfect());
        send(
            &mut fixture,
            PRESS,
            wire::SwitchDeclarationKind::Resync,
            pair,
        );
        fixture.idle(PRESS, 20);
        assert_eq!(fixture.host_selection_changes(), [(PRESS, 1)], "{pair:?}");
        assert!(!start_refused(&fixture, 1, PRESS), "{pair:?}");
        assert!(!reload_refused(&fixture, 1, PRESS), "{pair:?}");
    }
}
