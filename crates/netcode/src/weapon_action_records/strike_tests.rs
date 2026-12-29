// Which swing the host records of a pawn, for how long, and from which tick.
// See: context/lib/networking.md §Combat authority

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::ShownSwing;
use postretro_entities::registry::Transform;
use postretro_foundation::{
    ActivationLane, ActivationStepDescriptor, CompiledStrike, LiveStrike, fists_weapon,
};

use super::*;

pub(super) const HAND: usize = 0;
pub(super) const QUICK: usize = 1;
pub(super) const TICK_MS: f32 = 1000.0 / 60.0;

/// A pawn of the host's own unless `clients` owns it, a weapon in its hand and another
/// for quick melee.
pub(super) struct Host {
    pub(super) registry: EntityRegistry,
    pub(super) pawn: EntityId,
    pub(super) weapons: [EntityId; 2],
    pub(super) clients: MovementOwners,
    records: ReplicableSet,
    tick: u32,
}

impl Host {
    pub(super) fn new() -> Self {
        let mut registry = EntityRegistry::new();
        let mut spawn = || registry.spawn(Transform::default());
        let (pawn, weapons) = (spawn(), [spawn(), spawn()]);
        for weapon in weapons {
            let component = WeaponComponent::from_descriptor(&fists_weapon());
            registry.set_component(weapon, component).unwrap();
        }
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapons[HAND]);
        inventory.own_quick_melee = Some(weapons[QUICK]);
        registry.set_component(pawn, inventory).unwrap();
        Self {
            registry,
            pawn,
            weapons,
            clients: MovementOwners::default(),
            records: ReplicableSet::default(),
            tick: 100,
        }
    }

    pub(super) fn edit(&mut self, weapon: usize, edit: impl FnOnce(&mut WeaponComponent)) {
        let weapon = self.weapons[weapon];
        let mut component = self
            .registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        edit(&mut component);
        self.registry.set_component(weapon, component).unwrap();
    }

    /// One tick, on which `swing` begins of the strike at that index and length.
    /// Returns the pawn's record.
    fn tick(&mut self, swing: Option<(usize, u8, u32)>) -> Option<WireWeaponAction> {
        self.tick_by(1, swing)
    }

    /// [`Self::tick`], on which the pawn runs `commands` commands.
    fn tick_by(
        &mut self,
        commands: u32,
        swing: Option<(usize, u8, u32)>,
    ) -> Option<WireWeaponAction> {
        for weapon in [HAND, QUICK] {
            self.edit(weapon, |weapon| weapon.activation_clock += commands);
        }
        if let Some((weapon, index, length_ms)) = swing {
            let lane = [ActivationLane::Primary, ActivationLane::Quick][weapon];
            let token = ActivationToken {
                start_tick: self.tick,
                lane,
            };
            self.edit(weapon, |weapon| {
                let strike = strike(length_ms);
                let clock = weapon.activation_clock;
                let live = LiveStrike {
                    index,
                    speed_thousandths: 1000,
                    ticks: strike.timing.ticks(1000, 60, false),
                    base_tick: token.start_tick,
                    combo_start: token.start_tick,
                };
                let swing = ShownSwing::new(token, Some(1), &strike, live, clock);
                weapon.swing = Some(swing);
            });
        }
        self.record()
    }

    /// Close the tick with its record of the pawn, which this returns.
    pub(super) fn record(&mut self) -> Option<WireWeaponAction> {
        let own = self.clients.owner_of(self.pawn).is_none();
        host_record_weapon_actions(
            &self.registry,
            &self.clients,
            &HostCommandQueues::default(),
            own.then_some(self.pawn),
            &mut self.records,
            self.tick,
            TICK_MS / 1000.0,
        );
        self.tick += 1;
        self.records.weapon_actions_mut().of(self.pawn)
    }

    /// The stamp of the last tick run.
    pub(super) fn stamp(&self) -> u32 {
        crate::stamp_of_running_tick(self.tick - 1)
    }
}

/// The fists' punch, `length_ms` long.
pub(super) fn strike(length_ms: u32) -> CompiledStrike {
    let fists = fists_weapon();
    let ActivationStepDescriptor::Strike(punch) = &fists.primary.steps[0] else {
        panic!("fists strike");
    };
    let mut strike = CompiledStrike::compile(punch, "punch", true).unwrap();
    strike.timing.swing_ms = length_ms;
    strike
}

fn recorded(lane: u8, index: u8, start_tick: u32, duration_ms: u32) -> Option<WireWeaponAction> {
    Some(WireWeaponAction {
        kind: WireWeaponActionKind::Strike(WireStrike {
            lane,
            index,
            mode: 2,
        }),
        start_tick,
        duration_ms,
    })
}

#[test]
fn a_strike_is_recorded_from_its_first_tick_to_the_last_its_swing_touches() {
    let mut host = Host::new();
    assert_eq!(host.tick(None), None);
    let first = host.tick(Some((HAND, 1, 100)));
    let slash = recorded(0, 1, host.stamp(), 100);
    assert_eq!(first, slash);
    // The weapon itself stands idle, as it does once a strike's chain is open.
    for tick in 2..=6 {
        assert_eq!(host.tick(None), slash, "tick {tick}");
    }
    assert_eq!(host.tick(None), None);
}

// The weapon counts its pawn's commands, which starve and then come at once.
#[test]
fn a_strike_runs_from_and_to_the_hosts_own_ticks_as_its_pawns_commands_slip() {
    for (weapon, lane) in [(HAND, 0), (QUICK, 2)] {
        for slips in [[0; 5], [2; 5], [0, 0, 3, 0, 2]] {
            let mut host = Host::new();
            host.tick(Some((weapon, 0, 100)));
            let slash = recorded(lane, 0, host.stamp(), 100);
            for commands in slips {
                assert_eq!(host.tick_by(commands, None), slash, "{slips:?}");
            }
            for commands in slips {
                assert_eq!(host.tick_by(commands, None), None, "{slips:?}");
            }
        }
    }
}

#[test]
fn a_strike_after_its_like_is_recorded_from_its_own_first_tick() {
    let mut host = Host::new();
    for _ in 0..2 {
        host.tick(Some((HAND, 0, 200)));
        let slash = recorded(0, 0, host.stamp(), 200);
        assert_eq!(host.tick(None), slash);
        assert_eq!(host.tick(None), slash);
    }
}

#[test]
fn a_swing_that_something_cuts_is_recorded_no_longer() {
    for weapon in [HAND, QUICK] {
        let mut host = Host::new();
        assert!(host.tick(Some((weapon, 0, 200))).is_some());
        host.edit(weapon, |weapon| weapon.swing = None);
        assert_eq!(host.tick(None), None);
    }
}

#[test]
fn a_swing_of_no_length_is_never_recorded() {
    let mut host = Host::new();
    assert_eq!(host.tick(Some((HAND, 0, 0))), None);
    assert_eq!(host.tick(None), None);
}

#[test]
fn a_quick_strike_is_recorded_on_its_own_lane_with_a_weapon_in_hand_or_none() {
    for empty in [false, true] {
        let mut host = Host::new();
        if empty {
            let mut inventory = host
                .registry
                .get_component::<Inventory>(host.pawn)
                .unwrap()
                .clone();
            inventory.wieldables[0] = None;
            host.registry.set_component(host.pawn, inventory).unwrap();
        }
        assert_eq!(
            host.tick(Some((QUICK, 0, 100))),
            recorded(2, 0, host.stamp(), 100),
            "empty hand: {empty}"
        );
    }
}

#[test]
fn a_reload_and_a_change_of_weapon_are_recorded_over_the_swing_they_cover() {
    for (state, kind) in [
        (WieldableState::Reloading, WireWeaponActionKind::Reload),
        (WieldableState::Lowering, WireWeaponActionKind::PutAway),
        (WieldableState::Raising, WireWeaponActionKind::Draw),
    ] {
        let mut host = Host::new();
        host.tick(Some((HAND, 0, 400)));
        host.edit(HAND, |weapon| {
            weapon.state = state;
            weapon.state_total_ms = 500;
            weapon.state_remaining_ms = 483;
        });
        let action = host.tick(None).expect("the pawn acts");
        assert_eq!((action.kind, action.duration_ms), (kind, 500));
    }
}
