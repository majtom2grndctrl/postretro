// What a refused switch leaves of the raise the host was holding for its owner.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)
use super::latched::owner;
use super::speed_fixture::equip;
use super::*;
use postretro_entities::components::wieldable_state::WieldableState;

/// Every raise here is 1500 ms, 90 ticks: far longer than an answer takes.
const RAISE_TICKS: u32 = 90;

/// The host loses the weapon in `slot`; the client has not heard yet.
fn lose_on_host(fixture: &Fixture, slot: usize) {
    let gone = fixture.host_weapon(slot);
    fixture.host.borrow_mut().despawn(gone).unwrap();
}

fn resolutions(fixture: &Fixture) -> &[netcode::CurrentSwitchResolution] {
    &fixture.switch_receive.as_ref().unwrap().resolutions
}

/// Switch to slot 1, whose own lower is `lower_ms`, and press each of `presses`
/// in turn under its raise. Steps until the client holds slot 1 ready again,
/// with the raise the host was gating still far from over. Returns the next
/// client tick.
fn refuse_mid_raise(fixture: &mut Fixture, presses: &[usize]) -> u32 {
    fixture.step(90, selecting(1));
    fixture.idle(91, 29);
    // 100 ms lowers slot 0 on ticks 90..=95.
    assert_eq!(fixture.host_selection_changes(), [(95, 1)]);
    let raised = 95 + RAISE_TICKS;
    assert!(fixture.host_refuses_start(1, raised - 1));
    assert_eq!(owner(fixture).1, WieldableState::Raising);

    let mut next = 120;
    for &slot in presses {
        fixture.step(next, selecting(slot));
        fixture.step(next + 1, neutral());
        next += 2;
    }
    while !matches!(
        resolutions(fixture).last(),
        Some(netcode::CurrentSwitchResolution::Refused { .. })
    ) {
        assert!(next < 160, "the refusal never lands");
        fixture.step(next, neutral());
        next += 1;
    }
    let (inventory, state, _) = owner(fixture);
    assert_eq!((inventory.active_slot, state), (1, WieldableState::Idle));
    assert!(next + 1 < raised);
    next
}

/// Slot 1's own lower, the slots the host lost and the presses made under slot
/// 1's raise, ending in a refusal. 600 ms is still lowering slot 1 as the
/// answer lands; 50 ms has already repointed.
type RefusedCase = (u32, &'static [usize], &'static [usize]);
const REFUSED: [RefusedCase; 5] = [
    (600, &[2], &[2]),
    (50, &[2], &[2]),
    // The host refuses both of a chain.
    (600, &[2, 3], &[2, 3]),
    // It runs the first press's lower, then refuses the re-target of it.
    (600, &[3], &[2, 3]),
    (50, &[3], &[2, 3]),
];

fn refused_fixture((lower_ms, lost, _): RefusedCase, link: LinkConfig) -> Fixture {
    let timings = [
        equip(100, 1500),
        equip(lower_ms, 1500),
        equip(600, 1500),
        equip(600, 1500),
    ];
    let mut fixture = Fixture::with_slot_timings(timings, link);
    for &slot in lost {
        lose_on_host(&fixture, slot);
    }
    // The client still composes the weapons the host lost: the resend that
    // drops them stays in flight past the press.
    fixture.hold_tuning_updates();
    fixture
}

// Regression: the host kept gating a raise its owner had ended by a press the
// host then refused, so it rejected every shot until the old expiry.
#[test]
fn first_shot_after_a_switch_refused_mid_raise_is_admitted_on_its_tick() {
    for link in [LinkConfig::perfect(), mandated_link()] {
        for case in REFUSED {
            let mut fixture = refused_fixture(case, link);
            let shot = refuse_mid_raise(&mut fixture, case.2);
            fixture.step(shot, stamped_start(shot));
            assert_eq!(
                fixture.snapshot_ticks,
                [shot],
                "the client shoots, {case:?}"
            );
            fixture.idle(shot + 1, 30);
            assert_eq!(fixture.lane_refusals, [], "{case:?}");
            let start = token(shot, ActivationLane::Primary);
            assert_eq!(fixture.accepted(start), 1, "{case:?}");
            let authorized: Vec<_> = fixture
                .authorized
                .iter()
                .map(|shot| (shot.weapon, shot.shot_id))
                .collect();
            let expected = (fixture.host_weapon(1), fixture.shot_id(start, 0));
            assert_eq!(authorized, [expected], "{case:?}");
        }
    }
}

// Regression: the same stale gate dropped a reload pressed after the refusal.
#[test]
fn first_reload_after_a_switch_refused_mid_raise_starts() {
    for link in [LinkConfig::perfect(), mandated_link()] {
        for case in REFUSED {
            let mut fixture = refused_fixture(case, link);
            let weapon = fixture.host_weapon(1);
            if let Ok(ComponentValue::Weapon(weapon)) = fixture
                .host
                .borrow_mut()
                .get_component_value_mut(weapon, ComponentKind::Weapon)
            {
                weapon.magazine -= 1;
            }
            let press = refuse_mid_raise(&mut fixture, case.2);
            let mut reload = neutral();
            reload.reload = true;
            fixture.step(press, reload);
            fixture.idle(press + 1, 30);
            let started: Vec<_> = fixture
                .reloads
                .iter()
                .filter(|(_, _, outcome)| *outcome == sim::ReloadOutcome::Started)
                .map(|(host_tick, weapon, _)| {
                    let resolved = fixture
                        .resolved_commands
                        .iter()
                        .find(|(tick, _)| tick == host_tick);
                    (*weapon, resolved.unwrap().1.reload_press_tick)
                })
                .collect();
            assert_eq!(started, [(weapon, Some(press))], "{case:?}");
        }
    }
}

// The host never could begin the first choice, but it begins the second: its
// raise is the new target's, gated from its own repoint.
#[test]
fn a_refused_press_leaves_the_retarget_after_it_its_own_raise() {
    let timings = [
        equip(100, 1500),
        equip(600, 1500),
        equip(600, 1500),
        equip(600, 200),
    ];
    let mut fixture = Fixture::with_slot_timings(timings, mandated_link());
    lose_on_host(&fixture, 2);
    fixture.hold_tuning_updates();
    fixture.step(90, selecting(1));
    fixture.idle(91, 29);
    fixture.step(120, selecting(2));
    fixture.step(121, neutral());
    fixture.step(122, selecting(3));
    fixture.idle(123, 100);
    assert!(matches!(
        resolutions(&fixture),
        [
            netcode::CurrentSwitchResolution::Accepted { .. },
            netcode::CurrentSwitchResolution::None,
            netcode::CurrentSwitchResolution::Accepted { .. }
        ]
    ));
    let changes = fixture.host_selection_changes();
    let [(95, 1), (repoint, 3)] = changes[..] else {
        panic!("the host follows both switches it could: {changes:?}")
    };
    // 200 ms is 12 ticks.
    assert!(fixture.host_refuses_start(3, repoint + 11));
    assert!(!fixture.host_refuses_start(3, repoint + 12));
}

/// Put one declaration for the weapon the host lost in slot 2 on the wire.
fn declare_lost(fixture: &mut Fixture, client_tick: u32, kind: wire::SwitchDeclarationKind) {
    let declaration_id = fixture.next_switch_id;
    fixture.next_switch_id += 1;
    fixture.send_switch_declaration(wire::ClientSwitchDeclaration {
        declaration_id,
        slot: 2,
        client_tick,
        kind,
        lower_ms: 600,
        raise_ms: 1500,
    });
}

// Only a press that began a lower of the gated weapon ended its raise. One
// stamped before the repoint re-targeted the lower ahead of that raise, and a
// re-sync begins nothing.
#[test]
fn a_refusal_that_ended_no_raise_keeps_the_hosts_gate() {
    use wire::SwitchDeclarationKind::{Resync, Switch};
    // 100 ms from tick 90 repoints on 95.
    for (stamp, kind, keeps) in [
        (94, Switch, true),
        (95, Switch, false),
        (130, Switch, false),
        // Too far ahead of its command: refused on its stamp alone.
        (400, Switch, false),
        (95, Resync, true),
        (130, Resync, true),
    ] {
        let mut fixture = Fixture::with_switch_timing(100, 1500, LinkConfig::perfect());
        lose_on_host(&fixture, 2);
        fixture.step(90, selecting(1));
        fixture.idle(91, 39);
        assert_eq!(fixture.host_selection_changes(), [(95, 1)]);
        declare_lost(&mut fixture, stamp, kind);
        fixture.idle(130, 20);
        assert_eq!(
            fixture
                .switch_receive
                .as_ref()
                .unwrap()
                .raw_outcomes
                .last()
                .map(|(_, id, accepted)| (*id, *accepted)),
            Some((1, false)),
            "the host refuses it"
        );
        let case = format!("{kind:?} stamped {stamp}");
        let raised = 95 + RAISE_TICKS;
        assert_eq!(fixture.host_refuses_start(1, raised - 1), keeps, "{case}");
        assert_eq!(fixture.host_refuses_reload(1, raised), keeps, "{case}");
        assert!(!fixture.host_refuses_start(1, raised), "{case}");
    }
}
