// A press latches both durations at the speed the client held then, whatever
// speed or baseline either peer holds afterwards.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)
use super::fixture::SlotTimings;
use super::latched::{
    OwnerSwitch, assert_host_raise_ends, owner, press_until_ready, wait_until_ready,
};
use super::speed_fixture::equip;
use super::*;
use postretro_entities::components::wieldable_state::WieldableState;

impl Fixture {
    /// Step until the host evaluates `value`'s speed while the client keeps
    /// the one it holds: the resend stays in flight.
    fn hold_client_behind_stat(&mut self, value: f32, next: u32) -> u32 {
        let held = self.client_switch_speed();
        self.hold_tuning_updates();
        self.set_switch_stat(value);
        self.idle(next, 20);
        assert_eq!(self.host_switch_speed(), value + 1.0);
        assert_eq!(self.client_switch_speed(), held);
        next + 20
    }
}

#[test]
fn host_times_a_switch_from_a_pair_declared_at_the_clients_speed() {
    // (client speed, host speed, the client's lower and raise ticks). The
    // weapons' own 600 and 200 ms are the same on both peers.
    for (client, host, lower, raise) in [
        (1.0, 2.0, 36, 12),
        (2.0, 1.0, 18, 6),
        (4.0, 0.5, 9, 3),
        (0.5, 4.0, 72, 24),
    ] {
        let mut fixture = Fixture::with_switch_stat([equip(600, 200); 4], mandated_link());
        let next = fixture.settle_switch_stat(client - 1.0, 90);
        let press = fixture.hold_client_behind_stat(host - 1.0, next);
        let switch = press_until_ready(&mut fixture, 1, press);
        let case = format!("client {client}, host {host}");
        assert_eq!(switch.repoint, press + lower - 1, "{case}");
        assert_eq!(switch.raised, switch.repoint + raise, "{case}");
        fixture.idle(switch.raised + 1, 60);
        let [sent] = fixture.sent_switches[..] else {
            panic!("one press declares once")
        };
        assert_eq!(sent.lower_ms, (600.0 / client) as u32, "{case}");
        assert_eq!(sent.raise_ms, (200.0 / client) as u32, "{case}");
        assert_eq!(
            fixture.host_selection_changes(),
            [(switch.repoint, 1)],
            "{case}"
        );
        assert_host_raise_ends(&fixture, 1, switch.raised);
        fixture.assert_settled_selection(1, &["switch-origin", "switch-target"]);
    }
}

// The chain's first answer names a slot the player already left.
#[test]
fn superseded_refusal_keeps_the_retarget_latched_at_the_clients_speed() {
    let timings: SlotTimings = [
        equip(1200, 50),
        equip(1200, 200),
        equip(0, 1000),
        equip(0, 0),
    ];
    let mut fixture = Fixture::with_switch_stat(timings, mandated_link());
    let next = fixture.settle_switch_stat(1.0, 90);
    let press = fixture.hold_client_behind_stat(9.0, next);
    // The host no longer has the first choice; the client has not heard yet.
    let gone = fixture
        .host
        .borrow()
        .get_component::<Inventory>(fixture.host_actors.pawn)
        .unwrap()
        .wieldables[1]
        .unwrap();
    fixture.host.borrow_mut().despawn(gone).unwrap();
    fixture.step(press, selecting(1));
    fixture.step(press + 1, neutral());
    fixture.step(press + 2, selecting(2));
    let mut refused_at = None;
    let switch = wait_until_ready(&mut fixture, 2, press + 3, |fixture, tick| {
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
    assert!(refused_at > press + 2 && refused_at < switch.repoint);
    assert_eq!(
        switch,
        OwnerSwitch {
            repoint: press + 35,
            raise_ms: 500,
            raised: press + 65,
        }
    );
    fixture.idle(press + 66, 100);
    let retarget = fixture.sent_switches[1];
    assert_eq!((retarget.lower_ms, retarget.raise_ms), (600, 500));
    // The host refused the first choice, so it began this lower at the
    // re-target, two ticks after the client did.
    assert_eq!(fixture.host_selection_changes(), [(switch.repoint + 2, 2)]);
    assert_host_raise_ends(&fixture, 2, switch.raised + 2);
}

// The speed doubles between the press and the re-target, and the host had to
// repoint to the first choice before the re-target reached it.
#[test]
fn late_retarget_takes_its_raise_at_the_speed_it_was_pressed_at() {
    let timings: SlotTimings = [equip(600, 50), equip(600, 100), equip(0, 1000), equip(0, 0)];
    for extra_delay in [0, 20] {
        let mut fixture = Fixture::with_switch_stat(timings, mandated_link());
        fixture.step(90, selecting(1));
        let settled = fixture.settle_switch_stat(1.0, 91);
        fixture.idle(settled, 110 - settled);
        fixture.switch_receive.as_mut().unwrap().hold_declarations = true;
        let mut owned = None;
        fixture.step(110, selecting(2));
        let mut next = 111;
        while next < 220 {
            fixture.step(next, neutral());
            let (inventory, state, total_ms) = owner(&fixture);
            if inventory.active_slot == 2 {
                let (_, _, raised) = owned.get_or_insert((next, total_ms, None));
                if state == WieldableState::Idle {
                    raised.get_or_insert(next);
                }
            }
            next += 1;
            let released = !fixture.switch_receive.as_ref().unwrap().hold_declarations;
            if !released
                && let Some((forced, _)) = fixture.host_selection_changes().first()
                && next > forced + 1 + extra_delay
            {
                fixture.release_switch_declarations();
            }
        }
        fixture.idle(next, 60);

        // The client's own lower keeps its 36 ticks from the first press; its
        // 1000 ms raise runs as 500, 30 ticks from there.
        assert_eq!(owned, Some((125, 500, Some(155))));
        let sent = &fixture.sent_switches;
        assert_eq!((sent[0].lower_ms, sent[0].raise_ms), (600, 100));
        assert_eq!((sent[1].lower_ms, sent[1].raise_ms), (600, 500));
        let changes = fixture.host_selection_changes();
        assert_eq!(changes[0], (125, 1), "the forced repoint");
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[1].1, 2);
        // The re-target's own 600 ms from tick 110 is due on 145.
        assert!(changes[1].0 >= 145, "{changes:?}");
        assert_host_raise_ends(&fixture, 2, 175);
        fixture.assert_settled_selection(2, &["switch-origin", "switch-target", "switch-third"]);
    }
}

#[test]
fn baseline_and_speed_change_mid_lower_keep_the_latched_pair() {
    let old: SlotTimings = [equip(1200, 200), equip(800, 400), equip(0, 0), equip(0, 0)];
    let new: SlotTimings = [
        equip(300, 2000),
        equip(1200, 1800),
        equip(0, 0),
        equip(0, 0),
    ];
    for link in [LinkConfig::perfect(), mandated_link()] {
        let mut fixture = Fixture::with_switch_stat(old, link);
        let settled = fixture.settle_switch_stat(1.0, 90);
        let press = 150;
        fixture.idle(settled, press - settled);
        fixture.step(press, selecting(1));
        fixture.hot_reload_host_timings(new);
        fixture.set_switch_stat(3.0);
        // The client learns the new baselines and speed under its own lower.
        let mut learned_mid_lower = false;
        let first = wait_until_ready(&mut fixture, 1, press + 1, |fixture, _| {
            let (inventory, state, total_ms) = owner(fixture);
            assert_eq!((state, total_ms), (WieldableState::Lowering, 600));
            assert_eq!(inventory.switch_raise_ms, Some(200));
            let registry = fixture.local.borrow();
            let target = inventory.target_wieldable().unwrap();
            let raise_ms = registry
                .get_component::<WeaponComponent>(target)
                .unwrap()
                .raise_ms;
            learned_mid_lower |= raise_ms == 1800 && fixture.client_switch_speed() == 4.0;
        });
        assert!(learned_mid_lower, "the resend landed before the repoint");
        assert_eq!(
            first,
            OwnerSwitch {
                repoint: press + 35,
                raise_ms: 200,
                raised: press + 47,
            }
        );
        fixture.idle(press + 48, 52);
        assert_eq!(fixture.host_selection_changes(), [(first.repoint, 1)]);
        assert_host_raise_ends(&fixture, 1, first.raised);

        // The next switch takes the new baselines at speed 4: 300 ms down,
        // 500 ms up.
        let press = press + 100;
        let second = press_until_ready(&mut fixture, 0, press);
        assert_eq!(
            second,
            OwnerSwitch {
                repoint: press + 17,
                raise_ms: 500,
                raised: press + 47,
            }
        );
        fixture.idle(press + 48, 60);
        assert_eq!(
            fixture.host_selection_changes(),
            [(first.repoint, 1), (second.repoint, 0)]
        );
        assert_host_raise_ends(&fixture, 0, second.raised);
        fixture.assert_settled_selection(0, &["switch-origin", "switch-target", "switch-origin"]);
    }
}
