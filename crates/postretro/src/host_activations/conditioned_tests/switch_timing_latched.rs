// Both peers run a switch on the durations its press latched, whatever happens
// to the weapons or to an earlier declaration before the repoint.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)
use super::fixture::SlotTimings;
use super::*;
use postretro_entities::components::wieldable_state::WieldableState;
use sim::EquipDurations;

const PRESS: u32 = 90;

fn equip(lower_ms: u32, raise_ms: u32) -> EquipDurations {
    EquipDurations { lower_ms, raise_ms }
}

/// The client's hand and the state and total of the weapon in it.
pub(super) fn owner(fixture: &Fixture) -> (Inventory, WieldableState, u32) {
    let registry = fixture.local.borrow();
    let inventory = registry
        .get_component::<Inventory>(fixture.local_actors.pawn)
        .unwrap()
        .clone();
    let weapon = registry
        .get_component::<WeaponComponent>(inventory.active_wieldable().unwrap())
        .unwrap();
    (inventory, weapon.state, weapon.state_total_ms)
}

/// What the client's own machine did with one switch: the tick it repointed,
/// the raise it then began and the tick that raise ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct OwnerSwitch {
    pub(super) repoint: u32,
    pub(super) raise_ms: u32,
    pub(super) raised: u32,
}

/// Step until the client holds `slot` ready, pressing it on the first tick.
pub(super) fn press_until_ready(fixture: &mut Fixture, slot: usize, from: u32) -> OwnerSwitch {
    fixture.step(from, selecting(slot));
    wait_until_ready(fixture, slot, from + 1, |_, _| {})
}

/// Step from `next` until the client holds `slot` ready. `observe` sees each
/// tick before the repoint.
pub(super) fn wait_until_ready(
    fixture: &mut Fixture,
    slot: usize,
    next: u32,
    mut observe: impl FnMut(&Fixture, u32),
) -> OwnerSwitch {
    let mut repoint = None;
    for tick in next..next + 200 {
        fixture.step(tick, neutral());
        let (inventory, state, total_ms) = owner(fixture);
        if inventory.active_slot != slot {
            observe(fixture, tick);
            continue;
        }
        let (repoint, raise_ms) = *repoint.get_or_insert((tick, total_ms));
        if state == WieldableState::Idle {
            return OwnerSwitch {
                repoint,
                raise_ms,
                raised: tick,
            };
        }
    }
    panic!("the client never readied slot {slot}");
}

/// The host admits the first start and reload exactly where the owner's raise
/// of `slot` ended.
pub(super) fn assert_host_raise_ends(fixture: &Fixture, slot: usize, raised: u32) {
    let weapon = fixture
        .host
        .borrow()
        .get_component::<Inventory>(fixture.host_actors.pawn)
        .unwrap()
        .wieldables[slot]
        .unwrap();
    assert!(
        fixture
            .queues
            .switch_start_refused(CLIENT, weapon, raised - 1)
    );
    assert!(!fixture.queues.switch_start_refused(CLIENT, weapon, raised));
}

#[test]
fn baseline_reload_mid_lower_keeps_the_latched_pair() {
    let old: SlotTimings = [equip(600, 100), equip(400, 200), equip(0, 0), equip(0, 0)];
    let new: SlotTimings = [equip(150, 500), equip(300, 900), equip(0, 0), equip(0, 0)];
    for link in [LinkConfig::perfect(), mandated_link()] {
        let mut fixture = Fixture::with_slot_timings(old, link);
        fixture.step(PRESS, selecting(1));
        fixture.hot_reload_host_timings(new);
        // The client learns the new baselines under its own running lower.
        let mut learned_mid_lower = false;
        let first = wait_until_ready(&mut fixture, 1, PRESS + 1, |fixture, _| {
            let (inventory, state, total_ms) = owner(fixture);
            assert_eq!((state, total_ms), (WieldableState::Lowering, 600));
            assert_eq!(inventory.switch_raise_ms, Some(200));
            let registry = fixture.local.borrow();
            let target = inventory.target_wieldable().unwrap();
            learned_mid_lower |= registry
                .get_component::<WeaponComponent>(target)
                .unwrap()
                .raise_ms
                == 900;
        });
        assert!(learned_mid_lower, "the resend landed before the repoint");
        // 600 ms lowers on ticks 90..=125; the 200 ms raise ends 12 later.
        assert_eq!(
            first,
            OwnerSwitch {
                repoint: 125,
                raise_ms: 200,
                raised: 137,
            }
        );
        fixture.idle(138, 62);
        assert_eq!(fixture.host_selection_changes(), [(first.repoint, 1)]);
        assert_host_raise_ends(&fixture, 1, first.raised);

        // The next switch takes both new baselines: 300 ms down, 500 ms up.
        let second = press_until_ready(&mut fixture, 0, 200);
        assert_eq!(
            second,
            OwnerSwitch {
                repoint: 217,
                raise_ms: 500,
                raised: 247,
            }
        );
        fixture.idle(248, 60);
        assert_eq!(
            fixture.host_selection_changes(),
            [(first.repoint, 1), (second.repoint, 0)]
        );
        assert_host_raise_ends(&fixture, 0, second.raised);
        fixture.assert_settled_selection(0, &["switch-origin", "switch-target", "switch-origin"]);
    }
}

/// Every weapon raises differently, on each peer and from the other peer.
fn apart() -> (SlotTimings, SlotTimings) {
    (
        [equip(600, 50), equip(600, 100), equip(0, 500), equip(0, 0)],
        [equip(1500, 900), equip(17, 700), equip(17, 33), equip(0, 0)],
    )
}

// The host had begun the first choice when the re-target reached it: it keeps
// that lower's end, takes the re-target's own raise and refuses the first
// choice while the client is still lowering.
#[test]
fn retarget_keeps_the_hosts_repoint_and_raises_by_its_own_declared_raise() {
    let (client, host) = apart();
    let mut fixture = Fixture::with_host_slots_timed_apart(client, host, mandated_link());
    fixture.step(PRESS, selecting(1));
    for tick in 91..95 {
        fixture.step(tick, neutral());
    }
    fixture.step(95, selecting(2));
    let mut refused_at = None;
    let switch = wait_until_ready(&mut fixture, 2, 96, |fixture, tick| {
        let (inventory, state, total_ms) = owner(fixture);
        assert_eq!((state, total_ms), (WieldableState::Lowering, 600));
        assert_eq!(inventory.switch_target, Some(2));
        assert_eq!(inventory.switch_raise_ms, Some(500));
        let outcomes = &fixture.switch_receive.as_ref().unwrap().raw_outcomes;
        if let Some(&(_, id, accepted)) = outcomes.first() {
            assert_eq!((id, accepted), (0, false));
            refused_at.get_or_insert(tick);
        }
    });
    let refused_at = refused_at.expect("the refusal lands before the repoint");
    assert!(refused_at > 95 && refused_at < switch.repoint);
    assert_eq!(
        switch,
        OwnerSwitch {
            repoint: 125,
            raise_ms: 500,
            raised: 155,
        }
    );
    fixture.idle(156, 100);
    assert_eq!(fixture.host_selection_changes(), [(switch.repoint, 2)]);
    assert_host_raise_ends(&fixture, 2, switch.raised);
    fixture.assert_settled_selection(2, &["switch-origin", "switch-third"]);
}

// The chain's first answer names a slot the player already left. Rolling back
// on it, or dropping the latch with it, would lose the re-target.
#[test]
fn superseded_refusal_keeps_the_retarget_latch() {
    let (client, host) = apart();
    let mut fixture = Fixture::with_host_slots_timed_apart(client, host, mandated_link());
    // The host no longer has the first choice; the client has not heard yet.
    let gone = fixture
        .host
        .borrow()
        .get_component::<Inventory>(fixture.host_actors.pawn)
        .unwrap()
        .wieldables[1]
        .unwrap();
    fixture.host.borrow_mut().despawn(gone).unwrap();
    fixture.step(PRESS, selecting(1));
    fixture.step(91, neutral());
    fixture.step(92, selecting(2));
    let mut refused_at = None;
    let switch = wait_until_ready(&mut fixture, 2, 93, |fixture, tick| {
        let (inventory, state, total_ms) = owner(fixture);
        assert_eq!((state, total_ms), (WieldableState::Lowering, 600));
        assert_eq!(inventory.switch_target, Some(2));
        assert_eq!(inventory.switch_raise_ms, Some(500));
        let outcomes = &fixture.switch_receive.as_ref().unwrap().raw_outcomes;
        if let Some(&(_, id, accepted)) = outcomes.first() {
            assert_eq!((id, accepted), (0, false));
            refused_at.get_or_insert(tick);
        }
    });
    let refused_at = refused_at.expect("the refusal lands before the repoint");
    assert!(refused_at > 92 && refused_at < switch.repoint);
    assert_eq!(
        switch,
        OwnerSwitch {
            repoint: 125,
            raise_ms: 500,
            raised: 155,
        }
    );
    fixture.idle(156, 100);
    assert_eq!(fixture.sent_switches[1].lower_ms, 600);
    assert_eq!(fixture.sent_switches[1].raise_ms, 500);
    fixture.assert_settled_selection(2, &["switch-origin", "switch-third"]);
}

// The host had to repoint to the first choice before the re-target reached it.
#[test]
fn late_retarget_runs_its_own_declared_lower_and_raise() {
    let (client, host) = apart();
    for extra_delay in [0, 20] {
        let mut fixture = Fixture::with_host_slots_timed_apart(client, host, mandated_link());
        fixture.step(PRESS, selecting(1));
        fixture.idle(91, 4);
        fixture.switch_receive.as_mut().unwrap().hold_declarations = true;
        fixture.step(95, selecting(2));
        let mut next = 96;
        while fixture.host_selection_changes().is_empty() && next < 200 {
            fixture.step(next, neutral());
            next += 1;
        }
        fixture.idle(next, extra_delay);
        fixture.release_switch_declarations();
        fixture.idle(next + extra_delay, 160);

        let sent = &fixture.sent_switches;
        assert_eq!((sent[0].lower_ms, sent[0].raise_ms), (600, 100));
        assert_eq!((sent[1].lower_ms, sent[1].raise_ms), (600, 500));
        // The re-target's own 600 ms from tick 95 ends on 130 at the earliest;
        // a declaration that lands after it repoints where it is applied.
        let changes = fixture.host_selection_changes();
        assert_eq!(changes[0], (125, 1), "the forced repoint");
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[1].1, 2);
        assert!(changes[1].0 >= 130, "{changes:?}");
        // Its 500 ms raise is 30 ticks from the tick the lower was due.
        assert_host_raise_ends(&fixture, 2, 160);
        fixture.assert_settled_selection(2, &["switch-origin", "switch-target", "switch-third"]);
    }
}
