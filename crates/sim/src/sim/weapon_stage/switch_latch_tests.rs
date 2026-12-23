// A switch's durations from the press that latched them to the tick its weapon
// fires, and what a raise that ends early leaves on the weapon.
// See: context/lib/entity_model.md §2 (Weapon state)

use super::commands::{
    normalize_inventory_liveness, refuse_local_switch, run_local_weapon_command,
};
use super::tests::fire_command;
use super::{AcceptedSwitch, EquipDurations};
use crate::collision::CollisionWorld;
use crate::scripting::builtins::wieldable_inventory::{acquire_wieldable_at, release_wieldable};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::wieldable_equip_ticks;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::WeaponDescriptor;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

const DT: f32 = 1.0 / 60.0;

fn equip(lower_ms: u32, raise_ms: u32) -> EquipDurations {
    EquipDurations { lower_ms, raise_ms }
}

/// A rifle that fires every `recovery_ms` while the trigger is held.
fn descriptor(authored: EquipDurations, recovery_ms: f32) -> WeaponDescriptor {
    let descriptor: WeaponDescriptor = serde_json::from_value(json!({
        "damage": 10.0,
        "range": 100.0,
        "resolution": "hitscan",
        "primary": {"trigger": "hold", "recoveryMs": recovery_ms, "steps": [{"kind": "shot"}]},
        "lowerMs": authored.lower_ms,
        "raiseMs": authored.raise_ms,
    }))
    .unwrap();
    descriptor.validate().unwrap()
}

/// A single-player pawn whose slots 0, 1 and 2 hold weapons of their own
/// timings, driven through the local weapon command.
struct Rig {
    registry: Rc<RefCell<EntityRegistry>>,
    pawn: EntityId,
    weapons: [EntityId; 3],
    dt: f32,
}

impl Rig {
    fn new(authored: [EquipDurations; 3]) -> Self {
        Self::with(authored, 100.0, DT)
    }

    fn with(authored: [EquipDurations; 3], recovery_ms: f32, dt: f32) -> Self {
        let mut registry = EntityRegistry::new();
        let weapons = authored.map(|authored| {
            let weapon = registry.spawn(Transform::default());
            let component = WeaponComponent::from_descriptor(&descriptor(authored, recovery_ms));
            registry.set_component(weapon, component).unwrap();
            weapon
        });
        let pawn = registry.spawn(Transform::default());
        let mut inventory = Inventory::default();
        for (slot, weapon) in weapons.into_iter().enumerate() {
            inventory.wieldables[slot] = Some(weapon);
        }
        registry.set_component(pawn, inventory).unwrap();
        Self {
            registry: Rc::new(RefCell::new(registry)),
            pawn,
            weapons,
            dt,
        }
    }

    /// One tick of `pawn`'s weapon command.
    fn tick_pawn(
        &self,
        pawn: EntityId,
        select: Option<usize>,
        fire: bool,
    ) -> Option<AcceptedSwitch> {
        run_local_weapon_command(
            &self.registry,
            Some(pawn),
            false,
            select,
            &fire_command(false, fire),
            false,
            &CollisionWorld::default(),
            &HitZoneStore::new(),
            0.0,
            self.dt,
            &mut |_| {},
        )
        .accepted_switch
    }

    fn press(&self, slot: usize) -> Option<AcceptedSwitch> {
        self.tick_pawn(self.pawn, Some(slot), false)
    }

    fn idle(&self, ticks: u32) {
        for _ in 0..ticks {
            self.tick_pawn(self.pawn, None, false);
        }
    }

    fn inventory(&self) -> Inventory {
        self.registry
            .borrow()
            .get_component::<Inventory>(self.pawn)
            .unwrap()
            .clone()
    }

    fn weapon(&self, slot: usize) -> WeaponComponent {
        self.registry
            .borrow()
            .get_component::<WeaponComponent>(self.weapons[slot])
            .unwrap()
            .clone()
    }

    /// Refresh one weapon from a hot-reloaded descriptor.
    fn reload_baseline(&self, slot: usize, authored: EquipDurations) {
        let mut weapon = self.weapon(slot);
        weapon.refresh_from_descriptor(&descriptor(authored, 100.0));
        self.registry
            .borrow_mut()
            .set_component(self.weapons[slot], weapon)
            .unwrap();
    }

    /// Ticks, the first being 0, until `pawn`'s held trigger fires `slot`.
    fn ticks_until_shot(&self, pawn: EntityId, slot: usize) -> u32 {
        let fired = self.weapon(slot).shells_fired;
        for tick in 0..2000 {
            self.tick_pawn(pawn, None, true);
            if self.weapon(slot).shells_fired != fired {
                return tick;
            }
        }
        panic!("slot {slot} never fires");
    }

    fn assert_raising(&self, slot: usize, raise_ms: u32) {
        let inventory = self.inventory();
        assert_eq!(inventory.active_slot, slot);
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_raise_ms, None);
        let weapon = self.weapon(slot);
        assert_eq!(weapon.state, WieldableState::Raising);
        assert_eq!(weapon.state_total_ms, raise_ms);
    }

    fn assert_latched(&self, target: usize, raise_ms: u32) {
        let inventory = self.inventory();
        assert_eq!(inventory.switch_target, Some(target));
        assert_eq!(inventory.switch_raise_ms, Some(raise_ms));
    }
}

// Regression: a raise maxed the weapon's own recovery, so one cut short left a
// share that froze with the holstered weapon and refused its next holder's fire.
#[test]
fn cut_short_raise_owes_nothing_to_the_next() {
    let authored = [equip(0, 0), equip(0, 1000), equip(0, 0)];
    // By switch, back to a weapon with no raise and then to this one again,
    // hot-reloaded to raise at once.
    let rig = Rig::new(authored);
    rig.press(1);
    rig.idle(3);
    assert!(rig.weapon(1).shown_cooldown_ms() > 900.0, "still raising");
    rig.press(0);
    assert_eq!(rig.weapon(1).shown_cooldown_ms(), 0.0);
    rig.reload_baseline(1, equip(0, 0));
    rig.press(1);
    assert_eq!(rig.ticks_until_shot(rig.pawn, 1), 0);

    // By drop, for the holder who takes it back and for the next one. A pickup
    // into the hand has no raise.
    for next_holder in [false, true] {
        let rig = Rig::new(authored);
        rig.press(1);
        rig.idle(3);
        let holder = {
            let mut registry = rig.registry.borrow_mut();
            let dropped = release_wieldable(&mut registry, rig.pawn, 1).unwrap();
            let holder = if next_holder {
                let holder = registry.spawn(Transform::default());
                registry
                    .set_component(holder, Inventory::default())
                    .unwrap();
                holder
            } else {
                for slot in [0, 2] {
                    release_wieldable(&mut registry, rig.pawn, slot).unwrap();
                }
                rig.pawn
            };
            assert!(acquire_wieldable_at(&mut registry, holder, 0, dropped));
            holder
        };
        assert_eq!(rig.weapon(1).shown_cooldown_ms(), 0.0);
        assert_eq!(
            rig.ticks_until_shot(holder, 1),
            0,
            "next holder: {next_holder}"
        );
    }
}

/// Ticks a held trigger waits between two shots of one weapon.
fn cadence_ticks(recovery_ms: f32) -> u32 {
    let rig = Rig::with([equip(0, 0); 3], recovery_ms, DT);
    assert_eq!(rig.ticks_until_shot(rig.pawn, 0), 0);
    rig.ticks_until_shot(rig.pawn, 0) + 1
}

#[test]
fn own_shot_recovery_outlasts_a_raise() {
    const RECOVERY_MS: f32 = 1000.0;
    let rig = Rig::with([equip(50, 100), equip(0, 0), equip(0, 0)], RECOVERY_MS, DT);
    assert_eq!(rig.ticks_until_shot(rig.pawn, 0), 0);
    // Recovery runs only while the weapon is in hand, so count those ticks.
    let mut held = 0;
    let mut raised_owing = false;
    for (tick, select) in [Some(1), None, None, None, None, Some(0)]
        .into_iter()
        .chain(std::iter::repeat(None))
        .enumerate()
    {
        assert!(tick < 200, "the owed recovery ends");
        let fired = rig.weapon(0).shells_fired;
        let in_hand = rig.inventory().active_slot == 0;
        rig.tick_pawn(rig.pawn, select, true);
        held += u32::from(in_hand);
        let weapon = rig.weapon(0);
        if weapon.shells_fired != fired {
            break;
        }
        if weapon.state == WieldableState::Raising {
            assert_eq!(
                weapon.shown_cooldown_ms(),
                weapon.cooldown_remaining_ms,
                "the longer of the two shows"
            );
        }
        raised_owing |= in_hand && tick > 5 && weapon.state == WieldableState::Idle;
    }
    assert!(raised_owing, "the raise ended first and fire still waited");
    assert_eq!(
        held,
        cadence_ticks(RECOVERY_MS),
        "the raise neither pays nor adds to the recovery"
    );
}

#[test]
fn retarget_keeps_the_lower_and_relatches_the_raise() {
    // The host player's command and the connected client's equip pass share this
    // path; the re-target reports the lower it kept.
    let rig = Rig::new([equip(100, 0), equip(700, 50), equip(900, 300)]);
    assert_eq!(
        rig.press(1),
        Some(AcceptedSwitch {
            origin: 0,
            target: 1,
            durations: equip(100, 50),
        })
    );
    rig.assert_latched(1, 50);
    rig.idle(2);
    assert_eq!(
        rig.press(2),
        Some(AcceptedSwitch {
            origin: 0,
            target: 2,
            durations: equip(100, 300),
        })
    );
    rig.assert_latched(2, 300);
    rig.idle(1);
    assert_eq!(rig.inventory().active_slot, 0);
    rig.idle(1);
    // Six ticks from the first press, as a 100 ms lower always takes.
    rig.assert_raising(2, 300);

    // On the expiry tick the lower's own total is already gone when the pass
    // ends, and the re-target still reports it.
    let rig = Rig::new([equip(100, 0), equip(700, 50), equip(900, 300)]);
    rig.press(1);
    rig.idle(4);
    assert_eq!(rig.press(2).unwrap().durations, equip(100, 300));
    rig.assert_raising(2, 300);
}

#[test]
fn player_cooldown_slot_shows_the_running_raise() {
    use postretro_entities::SlotValue;
    use postretro_scripting_core::player_slots::{PlayerSlot, player_slot_value};
    let shown = |rig: &Rig| match player_slot_value(
        &rig.registry.borrow(),
        PlayerSlot::WeaponCooldownMs,
        rig.pawn,
    ) {
        Some(SlotValue::Number(shown)) => shown,
        other => panic!("the cooldown is a number, not {other:?}"),
    };
    let rig = Rig::new([equip(0, 0), equip(0, 300), equip(0, 0)]);
    rig.press(1);
    assert_eq!(shown(&rig), 300.0);
    rig.idle(1);
    assert!((shown(&rig) - (300.0 - 1000.0 / 60.0)).abs() < 1.0e-3);
    let mut weapon = rig.weapon(1);
    weapon.cooldown_remaining_ms = 500.0;
    rig.registry
        .borrow_mut()
        .set_component(rig.weapons[1], weapon)
        .unwrap();
    assert_eq!(shown(&rig), 500.0, "the longer recovery shows");
}

#[test]
fn a_lower_that_ends_on_its_press_reports_its_whole_duration() {
    for lower_ms in [0, 9] {
        let rig = Rig::new([equip(lower_ms, 0), equip(700, 50), equip(0, 0)]);
        assert_eq!(rig.press(1).unwrap().durations, equip(lower_ms, 50));
        rig.assert_raising(1, 50);
        assert_eq!(rig.weapon(0).state_total_ms, 0);
    }
}

#[test]
fn reselecting_changes_no_latch() {
    let rig = Rig::new([equip(100, 0), equip(0, 50), equip(0, 0)]);
    rig.press(1);
    // A relatch would read these.
    rig.reload_baseline(0, equip(900, 900));
    rig.reload_baseline(1, equip(900, 900));
    for slot in [1, 0, 1] {
        assert_eq!(rig.press(slot), None);
        rig.assert_latched(1, 50);
        assert_eq!(rig.weapon(0).state_total_ms, 100);
    }
    rig.idle(2);
    rig.assert_raising(1, 50);
    assert_eq!(rig.press(1), None);
    rig.assert_raising(1, 50);
}

#[test]
fn press_mid_raise_latches_a_fresh_lower() {
    let rig = Rig::new([equip(0, 0), equip(100, 500), equip(700, 300)]);
    rig.press(1);
    rig.idle(3);
    rig.assert_raising(1, 500);
    assert_eq!(
        rig.press(2),
        Some(AcceptedSwitch {
            origin: 1,
            target: 2,
            durations: equip(100, 300),
        })
    );
    rig.assert_latched(2, 300);
    assert_eq!(rig.weapon(1).state, WieldableState::Lowering);
    assert_eq!(rig.weapon(1).state_total_ms, 100);
    rig.idle(5);
    rig.assert_raising(2, 300);
}

#[test]
fn baseline_reload_mid_lower_keeps_the_latched_pair() {
    let rig = Rig::new([equip(100, 40), equip(0, 50), equip(0, 0)]);
    rig.press(1);
    rig.reload_baseline(0, equip(300, 400));
    rig.reload_baseline(1, equip(200, 600));
    rig.idle(4);
    assert_eq!(rig.inventory().active_slot, 0);
    rig.idle(1);
    rig.assert_raising(1, 50);
    rig.idle(3);
    assert_eq!(rig.weapon(1).state, WieldableState::Idle);
    assert_eq!(rig.press(0).unwrap().durations, equip(200, 400));
    rig.idle(11);
    rig.assert_raising(0, 400);
}

#[test]
fn refused_or_dropped_switch_leaves_no_latched_raise() {
    type Ending = (&'static str, fn(&Rig));
    let endings: [Ending; 6] = [
        ("refused in flight", |rig| {
            assert!(refuse_local_switch(
                &mut rig.registry.borrow_mut(),
                rig.pawn,
                1,
                0
            ));
        }),
        ("refused after the repoint", |rig| {
            rig.idle(10);
            rig.assert_raising(1, 500);
            assert!(refuse_local_switch(
                &mut rig.registry.borrow_mut(),
                rig.pawn,
                1,
                0
            ));
        }),
        ("target dropped", |rig| {
            release_wieldable(&mut rig.registry.borrow_mut(), rig.pawn, 1).unwrap();
        }),
        ("weapon in hand dropped", |rig| {
            release_wieldable(&mut rig.registry.borrow_mut(), rig.pawn, 0).unwrap();
        }),
        ("target despawned", |rig| {
            let mut registry = rig.registry.borrow_mut();
            registry.despawn(rig.weapons[1]).unwrap();
            normalize_inventory_liveness(&mut registry, rig.pawn).unwrap();
        }),
        ("weapon in hand despawned", |rig| {
            let mut registry = rig.registry.borrow_mut();
            registry.despawn(rig.weapons[0]).unwrap();
            normalize_inventory_liveness(&mut registry, rig.pawn).unwrap();
        }),
    ];
    for (ending, end) in endings {
        let rig = Rig::new([equip(100, 0), equip(0, 500), equip(0, 50)]);
        rig.press(1);
        rig.assert_latched(1, 500);
        end(&rig);
        let inventory = rig.inventory();
        assert_eq!(inventory.switch_target, None, "{ending}");
        assert_eq!(inventory.switch_raise_ms, None, "{ending}");
        for (slot, &weapon) in rig.weapons.iter().enumerate() {
            let registry = rig.registry.borrow();
            if let Ok(weapon) = registry.get_component::<WeaponComponent>(weapon) {
                assert_eq!(weapon.state, WieldableState::Idle, "{ending}: slot {slot}");
                assert_eq!(weapon.state_total_ms, 0, "{ending}: slot {slot}");
                assert_eq!(weapon.shown_cooldown_ms(), 0.0, "{ending}: slot {slot}");
            }
        }
        assert_eq!(rig.press(2).unwrap().durations.raise_ms, 50, "{ending}");
        rig.idle(10);
        assert_eq!(rig.inventory().active_slot, 2, "{ending}");
    }
}

/// Ticks from the repoint until fire was admitted while a raise also ran down
/// the weapon's recovery: a second countdown, in `f32`, beside the state's.
fn ticks_with_a_counted_raise(raise_ms: u32, dt: f32) -> u32 {
    let step_ms = dt * 1000.0;
    let mut cooldown_ms = raise_ms as f32;
    let mut ticks = 0;
    while cooldown_ms > 0.0 {
        cooldown_ms = (cooldown_ms - step_ms).max(0.0);
        ticks += 1;
    }
    ticks.max(wieldable_equip_ticks(raise_ms, dt))
}

/// Ticks from the repoint until a held trigger fires the raised weapon.
fn ticks_to_fire(raise_ms: u32, dt: f32) -> u32 {
    let rig = Rig::with([equip(0, 0), equip(0, raise_ms), equip(0, 0)], 100.0, dt);
    rig.press(1);
    rig.assert_raising(1, raise_ms);
    rig.ticks_until_shot(rig.pawn, 1) + 1
}

// Regression: residue in that countdown refused fire one tick past the raise.
#[test]
fn fire_is_admitted_on_the_tick_a_raise_ends() {
    for raise_ms in [0, 1, 16, 17, 100, 250, 400, 450, 500, 1000, 1500] {
        assert_eq!(
            ticks_to_fire(raise_ms, DT),
            wieldable_equip_ticks(raise_ms, DT),
            "raiseMs={raise_ms}"
        );
    }
    for raise_ms in [400, 450, 500] {
        assert_eq!(
            ticks_with_a_counted_raise(raise_ms, DT),
            wieldable_equip_ticks(raise_ms, DT) + 1,
            "raiseMs={raise_ms} is one the residue delayed"
        );
    }
}

#[test]
fn shipped_tick_admits_fire_after_a_raise_where_it_always_did() {
    let dt = postretro_foundation::TICK_DURATION.as_secs_f32();
    for raise_ms in [0, 1, 16, 17, 100, 250, 400, 450, 500, 1000, 1500] {
        assert_eq!(
            ticks_to_fire(raise_ms, dt),
            ticks_with_a_counted_raise(raise_ms, dt),
            "raiseMs={raise_ms}"
        );
    }
    // Every raise a weapon can author ends no earlier than its old countdown.
    for raise_ms in 0..=postretro_foundation::MAX_EQUIP_MS {
        assert_eq!(
            ticks_with_a_counted_raise(raise_ms, dt),
            wieldable_equip_ticks(raise_ms, dt),
            "raiseMs={raise_ms}"
        );
    }
}
