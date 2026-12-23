// Both peers end every lower and raise on the same client tick while the
// owner's switch speed changes around the press.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)
use super::fixture::SlotTimings;
use super::speed_fixture::{SpeedJoin, equip};
use super::*;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::WeaponResource;

/// 300 ms down and 200 ms up: 18 ticks and 12 at speed 1, 9 and 6 at speed 2.
const TIMINGS: SlotTimings = [equip(300, 200); 4];
/// Ticks before the press and after its raise the sweep still changes the
/// stat on. Longer than either link holds a packet, so on both peers the
/// change lands everywhere from before the press to after the raise.
const MARGIN: u32 = 12;
/// Ticks for the change, the declaration and the reload to finish everywhere.
const SETTLE: u32 = 24;

/// What the player does as the raise ends.
#[derive(Clone, Copy, PartialEq)]
enum After {
    /// Shoots on the raise's expiry tick, the first that admits a start.
    Shoot,
    /// Reloads on the expiry tick, which still refuses one.
    ReloadOnExpiry,
    /// Reloads on the next tick, the first that admits one.
    ReloadNext,
}

fn delayed_link() -> LinkConfig {
    LinkConfig {
        delay: 75,
        ..LinkConfig::perfect()
    }
}

fn deep_quick_magazines(descriptors: &mut [EntityTypeDescriptor]) {
    for descriptor in descriptors {
        let Some(weapon) = descriptor.weapon.as_mut() else {
            continue;
        };
        let Some(WeaponResource::Ammo(ammo)) = weapon.resource.as_mut() else {
            panic!("the fixture's weapons hold ammo")
        };
        ammo.magazine = 500;
        ammo.reserve = 5000;
        ammo.reload_ms = 50;
    }
}

/// One switch pressed on `press`, with the stat written before the host tick
/// that steps `change`.
struct Case {
    press: u32,
    change: u32,
    slot: usize,
    to: f32,
    after: After,
}

/// What one case showed on the client: the speed it pressed at, and the tick
/// whose frame first held the changed one.
struct Seen {
    pressed_at: f32,
    landed: u32,
}

impl Fixture {
    fn held_in(&self, slot: usize) -> EntityId {
        self.host
            .borrow()
            .get_component::<Inventory>(self.host_actors.pawn)
            .unwrap()
            .wieldables[slot]
            .unwrap()
    }

    fn client_active(&self) -> (usize, WieldableState) {
        let registry = self.local.borrow();
        let inventory = registry
            .get_component::<Inventory>(self.local_actors.pawn)
            .unwrap();
        let weapon = registry
            .get_component::<WeaponComponent>(inventory.active_wieldable().unwrap())
            .unwrap();
        (inventory.active_slot, weapon.state)
    }

    /// Step the case from `next` to its end and check both peers on it.
    fn run_speed_case(&mut self, next: u32, end: u32, case: &Case) -> Seen {
        let weapon = self.held_in(case.slot);
        if let Ok(ComponentValue::Weapon(weapon)) = self
            .host
            .borrow_mut()
            .get_component_value_mut(weapon, ComponentKind::Weapon)
        {
            weapon.magazine = 499;
        }
        self.authorized.clear();
        self.reloads.clear();
        self.outcomes.clear();
        self.resolved_commands.clear();
        let active = self.host_active.last().unwrap().1;
        self.host_active.clear();
        self.host_active.push((self.tick.wrapping_sub(1), active));

        let from = self.client_switch_speed();
        assert_ne!(from, case.to);
        let (mut pressed_at, mut landed) = (None, None);
        let (mut repoint, mut raised) = (0, 0);
        let (mut seen_repoint, mut seen_raised) = (None, None);
        for tick in next..end {
            if tick == case.change {
                self.set_switch_stat(case.to - 1.0);
            }
            if landed.is_none() && self.client_switch_speed() == case.to {
                landed = Some(tick);
            }
            let mut command = neutral();
            if tick == case.press {
                let speed = self.client_switch_speed();
                pressed_at = Some(speed);
                // The press tick is the lower's first; the raise counts from
                // the repoint tick.
                let (lower, raise) = if speed == 1.0 { (18, 12) } else { (9, 6) };
                (repoint, raised) = (tick + lower - 1, tick + lower - 1 + raise);
                command = selecting(case.slot);
            } else if tick > case.press {
                match case.after {
                    After::Shoot if tick == raised => command = stamped_start(tick),
                    After::ReloadOnExpiry => command.reload = tick == raised,
                    After::ReloadNext => command.reload = tick == raised + 1,
                    After::Shoot => {}
                }
            }
            self.step(tick, command);
            if tick < case.press {
                continue;
            }
            let (slot, state) = self.client_active();
            if slot == case.slot {
                seen_repoint.get_or_insert(tick);
                if state != WieldableState::Raising {
                    seen_raised.get_or_insert(tick);
                }
            }
        }

        let pressed_at = pressed_at.unwrap();
        let named = format!(
            "speed {from} to {} written {} ticks from the press, pressed at {pressed_at}",
            case.to,
            i64::from(case.change) - i64::from(case.press),
        );
        assert_eq!(self.host_switch_speed(), case.to, "{named}");
        assert_eq!(seen_repoint, Some(repoint), "the client's repoint, {named}");
        assert_eq!(seen_raised, Some(raised), "the client's raise end, {named}");
        assert_eq!(
            self.host_selection_changes(),
            [(repoint, case.slot)],
            "the host's repoint, {named}"
        );
        let refused = |tick| self.queues.switch_start_refused(CLIENT, weapon, tick);
        assert!(refused(raised - 1), "{named}");
        assert!(!refused(raised), "{named}");
        match case.after {
            After::Shoot => {
                let shots: Vec<_> = self
                    .authorized
                    .iter()
                    .map(|shot| (shot.weapon, shot.shot_id))
                    .collect();
                let start = token(raised, ActivationLane::Primary);
                assert_eq!(shots, [(weapon, self.shot_id(start, 0))], "{named}");
            }
            After::ReloadOnExpiry | After::ReloadNext => {
                let pressed: Vec<_> = self
                    .resolved_commands
                    .iter()
                    .filter_map(|(host_tick, resolved)| {
                        Some((*host_tick, resolved.reload_press_tick?))
                    })
                    .collect();
                let [(delivered, stamped)] = pressed[..] else {
                    panic!("one reload press reaches the host: {pressed:?}, {named}")
                };
                let started: Vec<_> = self
                    .reloads
                    .iter()
                    .filter(|(_, _, outcome)| *outcome == sim::ReloadOutcome::Started)
                    .map(|(host_tick, weapon, _)| (*host_tick, *weapon))
                    .collect();
                if case.after == After::ReloadNext {
                    assert_eq!(stamped, raised + 1, "{named}");
                    assert_eq!(started, [(delivered, weapon)], "{named}");
                } else {
                    assert_eq!(stamped, raised, "{named}");
                    assert!(started.is_empty(), "{started:?}, {named}");
                }
            }
        }
        Seen {
            pressed_at,
            landed: landed.expect("the changed speed reaches the client"),
        }
    }
}

/// Write the stat on every tick from [`MARGIN`] before the press to
/// [`MARGIN`] after a speed-1 raise, once speeding up and once slowing down.
fn sweep(link: LinkConfig, after: After) {
    let join = SpeedJoin {
        edit: Some(deep_quick_magazines),
        ..Default::default()
    };
    let mut fixture = Fixture::with_switch_stat_join(TIMINGS, link, join);
    let mut next = 90;
    let mut landings = [BTreeSet::new(), BTreeSet::new()];
    let mut latched = BTreeSet::new();
    for change in 0..=MARGIN + 30 + MARGIN {
        for (direction, to) in [2.0, 1.0].into_iter().enumerate() {
            let press = next + MARGIN;
            let end = press + 30 + MARGIN + SETTLE;
            let case = Case {
                press,
                change: next + change,
                slot: 1 - direction,
                to,
                after,
            };
            let seen = fixture.run_speed_case(next, end, &case);
            landings[direction].insert(i64::from(seen.landed) - i64::from(press));
            latched.insert((direction, seen.pressed_at == to));
            next = end;
        }
    }
    // Each direction pressed both before and after its change landed, and the
    // changes landed all through the lower and the raise.
    assert_eq!(latched.len(), 4, "{latched:?}");
    for landings in landings {
        let missing: Vec<_> = (-1..=30).filter(|at| !landings.contains(at)).collect();
        if link.jitter == 0 {
            assert!(missing.is_empty(), "no change landed at {missing:?}");
        } else {
            assert!(landings.len() > 24, "{landings:?}");
        }
    }
}

#[test]
fn peers_agree_across_a_stat_change_on_every_tick_delayed_shot() {
    sweep(delayed_link(), After::Shoot);
}

#[test]
fn peers_agree_across_a_stat_change_on_every_tick_delayed_expiry_reload() {
    sweep(delayed_link(), After::ReloadOnExpiry);
}

#[test]
fn peers_agree_across_a_stat_change_on_every_tick_delayed_next_reload() {
    sweep(delayed_link(), After::ReloadNext);
}

#[test]
fn peers_agree_across_a_stat_change_on_every_tick_lossy_shot() {
    sweep(mandated_link(), After::Shoot);
}

#[test]
fn peers_agree_across_a_stat_change_on_every_tick_lossy_expiry_reload() {
    sweep(mandated_link(), After::ReloadOnExpiry);
}

#[test]
fn peers_agree_across_a_stat_change_on_every_tick_lossy_next_reload() {
    sweep(mandated_link(), After::ReloadNext);
}
