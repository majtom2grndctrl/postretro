// Authoritative passive heat cooling. Carried counts refill in `resource_parameters`.
// See: context/lib/entity_model.md §Components (Weapon resources)

use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::registry::{ComponentKind, ComponentValue, EntityRegistry};

/// Advance every heat weapon instance by one fixed tick, but a held one's:
/// wielded, holstered and unowned alike, so swapping away to cool a gun is a real
/// tactic. Runs on the authoritative path only, once per tick, before any fire
/// gate; connected clients read the replicated values instead.
/// `cooldown_remaining_ms` is not touched here — inactive instances keep freezing it.
pub(in crate::sim) fn tick_weapon_resources(registry: &mut EntityRegistry, tick_dt: f32) {
    let dt_ms = tick_dt.max(0.0) * 1000.0;
    registry.for_each_acting_with_kind_mut(ComponentKind::Weapon, |_, value| {
        if let ComponentValue::Weapon(weapon) = value {
            advance_weapon_resource(weapon, dt_ms);
        }
    });
}

/// Idle-then-apply, the `tick_bloom` shape: the whole `dt` applies once the
/// delay is met, with no partial-tick splitting.
pub(crate) fn advance_weapon_resource(weapon: &mut WeaponComponent, dt_ms: f32) {
    let heat_stats = weapon.effective().heat;
    if let (Some(heat), Some(stats)) = (weapon.heat.as_mut(), heat_stats) {
        heat.idle_ms += dt_ms;
        // Lockout ignores the delay: the punish window is overheatAt / coolPerSecond.
        if heat.overheated || heat.idle_ms >= stats.cool_delay_ms {
            heat.heat = (heat.heat - stats.cool_per_second * (dt_ms / 1000.0)).max(0.0);
            if heat.heat == 0.0 {
                heat.overheated = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use postretro_entities::components::inventory::Inventory;
    use postretro_entities::components::weapon::WeaponComponent;
    use postretro_entities::components::wieldable_state::WieldableState;
    use postretro_entities::data_descriptors::WeaponDescriptor;
    use postretro_entities::{EntityId, EntityRegistry, Transform};

    use crate::collision::CollisionWorld;
    use crate::scripting_systems::hit_zones::HitZoneStore;
    use crate::sim::tests::{
        remote_command, run_local_only_tick, run_remote_only_tick, sim_command, trigger_movement,
    };
    use crate::sim::{TickEvents, simulate_client_wieldable_tick};
    use crate::weapon::FireButtonState;

    // Binary-exact tick so per-tick rates accumulate without float residue.
    const DT: f32 = 0.125;

    /// Switches instantly: these tests time resources, not switches.
    fn weapon(fire_mode: &str, heat_block: serde_json::Value) -> WeaponComponent {
        let mut descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 1.0,
            "range": 64.0,
            "primary": { "trigger": if fire_mode == "auto" { "hold" } else { "press" }, "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },

            "resolution": "hitscan",
            "lowerMs": 0, "raiseMs": 0,
        }))
        .unwrap();
        descriptor.heat =
            (!heat_block.is_null()).then(|| serde_json::from_value(heat_block).unwrap());
        WeaponComponent::from_descriptor(&descriptor.validate().unwrap())
    }

    fn direct_weapon(fire_mode: &str, resource_name: &str, cost: u32) -> WeaponComponent {
        let descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 1.0,
            "range": 64.0,
            "primary": { "trigger": if fire_mode == "auto" { "hold" } else { "press" }, "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
            "resolution": "hitscan",
            "lowerMs": 0, "raiseMs": 0,
            "ammo": {
                "resource": { "kind": "resource", "name": resource_name },
                "costPerShot": cost,
            },
        }))
        .unwrap();
        WeaponComponent::from_descriptor(&descriptor.validate().unwrap())
    }

    fn heat(per_shot: f32, cool_per_second: f32, cool_delay_ms: f32) -> serde_json::Value {
        serde_json::json!({
            "perShot": per_shot,
            "overheatAt": 100.0,
            "coolPerSecond": cool_per_second,
            "coolDelayMs": cool_delay_ms,
        })
    }

    fn seed_carrier_resource(
        loadout: &Loadout,
        name: &str,
        max: u32,
        initial: u32,
        per_second: Option<f32>,
        delay_ms: f32,
    ) {
        use postretro_entities::components::ammo_reserve::AmmoReserve;
        use postretro_foundation::NumberOrIr;
        use postretro_foundation::resources::{
            ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
        };
        let vocab = ResourceVocabulary {
            resources: vec![ResourceDeclaration {
                name: name.to_string(),
                max: NumberOrIr::Literal(max as f32),
                refill: per_second.filter(|rate| *rate > 0.0).map(|rate| {
                    ResourceRefillDeclaration {
                        per_second: NumberOrIr::Literal(rate),
                        delay_ms: NumberOrIr::Literal(delay_ms),
                    }
                }),
            }],
        };
        let mut reserve = AmmoReserve::from_vocabulary(&vocab);
        reserve.settle(loadout.pawn);
        reserve.set_exact(name, initial);
        let mut reg = loadout.registry.borrow_mut();
        reg.set_resource_vocabulary(std::sync::Arc::new(vocab));
        reg.set_component(loadout.pawn, reserve).unwrap();
    }

    /// A local player pawn holding `weapons` in slots 0.., slot 0 active.
    struct Loadout {
        registry: Rc<RefCell<EntityRegistry>>,
        pawn: EntityId,
        slots: Vec<EntityId>,
        input_tick: std::cell::Cell<u32>,
    }

    impl Loadout {
        fn new(weapons: Vec<WeaponComponent>) -> Self {
            let registry = Rc::new(RefCell::new(EntityRegistry::new()));
            let (pawn, slots) = {
                let mut registry = registry.borrow_mut();
                let pawn = registry.spawn(Transform::default());
                registry.set_component(pawn, trigger_movement()).unwrap();
                registry.mark_local_player_pawn(pawn).unwrap();
                let mut inventory = Inventory::default();
                let mut slots = Vec::new();
                for (slot, component) in weapons.into_iter().enumerate() {
                    let id = registry.spawn(Transform::default());
                    registry.set_component(id, component).unwrap();
                    inventory.wieldables[slot] = Some(id);
                    slots.push(id);
                }
                registry.set_component(pawn, inventory).unwrap();
                (pawn, slots)
            };
            Self {
                registry,
                pawn,
                slots,
                input_tick: std::cell::Cell::new(0),
            }
        }

        fn tick(&self, fire: bool, select_slot: Option<usize>) -> TickEvents {
            let mut command = sim_command(fire, false);
            command.input_tick = self.input_tick.get();
            self.input_tick.set(command.input_tick.wrapping_add(1));
            command.select_slot = select_slot;
            run_local_only_tick(self.registry.clone(), self.slots[0], &command, DT)
        }

        fn weapon(&self, slot: usize) -> WeaponComponent {
            self.registry
                .borrow()
                .get_component::<WeaponComponent>(self.slots[slot])
                .unwrap()
                .clone()
        }

        fn edit(&self, slot: usize, edit: impl FnOnce(&mut WeaponComponent)) {
            let mut component = self.weapon(slot);
            edit(&mut component);
            self.registry
                .borrow_mut()
                .set_component(self.slots[slot], component)
                .unwrap();
        }

        fn active_slot(&self) -> usize {
            self.registry
                .borrow()
                .get_component::<Inventory>(self.pawn)
                .unwrap()
                .active_slot
        }
    }

    fn addresses(events: &TickEvents) -> Vec<&'static str> {
        events.weapon.iter().map(|event| event.address).collect()
    }

    fn live_heat(loadout: &Loadout, slot: usize) -> (f32, bool) {
        let heat = loadout.weapon(slot).heat.unwrap();
        (heat.heat, heat.overheated)
    }

    /// Production change this catches: a held weapon that cools or recharges
    /// before its level is let go.
    #[test]
    fn a_held_weapon_keeps_its_heat_until_the_level_is_let_go() {
        let mut hot = weapon("semi", heat(40.0, 8.0, 0.0));
        hot.heat.as_mut().unwrap().heat = 50.0;
        let mut registry = EntityRegistry::new();
        registry.hold_level();
        let placed = registry.spawn(Transform::default());
        registry.set_component(placed, hot.clone()).unwrap();
        registry.set_players_spawn(true);
        let carried = registry.spawn(Transform::default());
        registry.set_component(carried, hot).unwrap();
        let tick = |registry: &mut EntityRegistry| {
            super::tick_weapon_resources(registry, DT);
            [placed, carried].map(|id| {
                let weapon = registry.get_component::<WeaponComponent>(id).unwrap();
                weapon.heat.as_ref().unwrap().heat
            })
        };

        // 8/s at 125 ms is 1 heat a tick.
        assert_eq!(tick(&mut registry), [50.0, 49.0]);
        registry.release_level_hold();
        assert_eq!(tick(&mut registry), [49.0, 48.0]);
    }

    #[test]
    fn heat_crossing_shot_fires_then_latches_and_emits_overheat_once() {
        let loadout = Loadout::new(vec![weapon("auto", heat(40.0, 40.0, 250.0))]);

        assert_eq!(addresses(&loadout.tick(true, None)), vec!["activate"]);
        assert_eq!(live_heat(&loadout, 0), (40.0, false));
        assert_eq!(addresses(&loadout.tick(true, None)), vec!["activate"]);
        assert_eq!(live_heat(&loadout, 0), (80.0, false));

        // 80 + 40 overshoots 100: the shot still fires, then the weapon latches.
        let crossing = addresses(&loadout.tick(true, None));
        assert_eq!(crossing, vec!["activate", "overheat"]);
        assert_eq!(live_heat(&loadout, 0), (100.0, true));
    }

    #[test]
    fn heat_lockout_pulls_are_silent_never_dry_fire() {
        for fire_mode in ["auto", "semi"] {
            let loadout = Loadout::new(vec![weapon(fire_mode, heat(40.0, 8.0, 0.0))]);
            loadout.edit(0, |weapon| {
                let heat = weapon.heat.as_mut().unwrap();
                heat.heat = 100.0;
                heat.overheated = true;
            });
            for tick in 0..6 {
                // Alternate press/release so a semi weapon sees fresh presses.
                let events = loadout.tick(tick % 2 == 0, None);
                assert!(
                    addresses(&events).is_empty(),
                    "{fire_mode} tick {tick}: {:?}",
                    addresses(&events)
                );
                assert!(loadout.weapon(0).heat.unwrap().overheated);
            }
            assert!(
                loadout.weapon(0).cooldown_remaining_ms <= 0.0,
                "{fire_mode}: a silent refusal never re-arms the cooldown"
            );
        }
    }

    #[test]
    fn heat_lockout_cools_through_the_delay_and_clears_only_at_zero() {
        // A 10 s cool delay would hold ordinary cooling for 80 ticks; lockout ignores it.
        let loadout = Loadout::new(vec![weapon("auto", heat(40.0, 40.0, 10_000.0))]);
        loadout.edit(0, |weapon| {
            let heat = weapon.heat.as_mut().unwrap();
            heat.heat = 100.0;
            heat.overheated = true;
        });

        // 40/s at 125 ms is 5 heat per tick: 19 ticks leave 5 heat and the latch.
        for _ in 0..19 {
            assert!(addresses(&loadout.tick(true, None)).is_empty());
        }
        assert_eq!(live_heat(&loadout, 0), (5.0, true));

        // The 20th update reaches exactly 0, clears the latch, and the same tick's
        // gate accepts the held trigger.
        assert_eq!(addresses(&loadout.tick(true, None)), vec!["activate"]);
        assert_eq!(live_heat(&loadout, 0), (40.0, false));

        // Unlatched, ordinary cooling waits out the delay again.
        for _ in 0..10 {
            let _ = loadout.tick(false, None);
        }
        assert_eq!(live_heat(&loadout, 0), (40.0, false));
    }

    #[test]
    fn heat_cools_only_after_the_delay_when_not_overheated() {
        let loadout = Loadout::new(vec![weapon("semi", heat(40.0, 40.0, 250.0))]);
        let _ = loadout.tick(true, None);
        assert_eq!(live_heat(&loadout, 0), (40.0, false));
        // idle 125 ms: held.
        let _ = loadout.tick(false, None);
        assert_eq!(live_heat(&loadout, 0), (40.0, false));
        // idle 250 ms meets the delay: the whole tick applies.
        let _ = loadout.tick(false, None);
        assert_eq!(live_heat(&loadout, 0), (35.0, false));
    }

    #[test]
    fn heat_updates_exactly_once_per_simulated_tick() {
        let loadout = Loadout::new(vec![weapon("auto", heat(40.0, 40.0, 0.0))]);
        loadout.edit(0, |weapon| weapon.heat.as_mut().unwrap().heat = 50.0);
        let _ = loadout.tick(false, None);
        assert_eq!(live_heat(&loadout, 0), (45.0, false));
        assert!((loadout.weapon(0).heat.unwrap().idle_ms - 125.0).abs() < f32::EPSILON);
    }

    #[test]
    fn heat_holstered_instances_cool_and_carrier_refill_runs_while_another_is_active() {
        use postretro_entities::components::ammo_reserve::AmmoReserve;
        let loadout = Loadout::new(vec![
            weapon("auto", serde_json::Value::Null),
            weapon("auto", heat(40.0, 40.0, 0.0)),
            direct_weapon("auto", "plasma", 4),
        ]);
        seed_carrier_resource(&loadout, "plasma", 40, 0, Some(8.0), 0.0);
        loadout.edit(1, |weapon| {
            let heat = weapon.heat.as_mut().unwrap();
            heat.heat = 100.0;
            heat.overheated = true;
            weapon.cooldown_remaining_ms = 60.0;
        });
        loadout.edit(2, |weapon| {
            weapon.cooldown_remaining_ms = 60.0;
        });

        for _ in 0..4 {
            let _ = loadout.tick(true, None);
        }

        assert_eq!(loadout.active_slot(), 0);
        assert_eq!(live_heat(&loadout, 1), (80.0, true));
        assert_eq!(
            loadout
                .registry
                .borrow()
                .get_component::<AmmoReserve>(loadout.pawn)
                .unwrap()
                .available("plasma"),
            4
        );
        // Only the resource advances on a holstered instance; its cooldown stays frozen.
        assert!((loadout.weapon(1).cooldown_remaining_ms - 60.0).abs() < f32::EPSILON);
        assert!((loadout.weapon(2).cooldown_remaining_ms - 60.0).abs() < f32::EPSILON);
    }

    #[test]
    fn heat_latch_survives_switching_away_and_back() {
        let loadout = Loadout::new(vec![
            weapon("auto", heat(40.0, 8.0, 0.0)),
            weapon("auto", serde_json::Value::Null),
        ]);
        loadout.edit(0, |weapon| {
            let heat = weapon.heat.as_mut().unwrap();
            heat.heat = 100.0;
            heat.overheated = true;
        });

        let _ = loadout.tick(false, Some(1));
        let _ = loadout.tick(false, None);
        assert_eq!(loadout.active_slot(), 1);
        assert_eq!(loadout.weapon(0).state, WieldableState::Idle);
        let _ = loadout.tick(false, Some(0));
        let _ = loadout.tick(false, None);
        assert_eq!(loadout.active_slot(), 0);

        let (heat, overheated) = live_heat(&loadout, 0);
        assert!(
            overheated,
            "lowering and raising must not clear an overheat"
        );
        assert!(
            heat > 0.0 && heat < 100.0,
            "it kept cooling throughout: {heat}"
        );
        assert!(addresses(&loadout.tick(true, None)).is_empty());
    }

    #[test]
    fn direct_ammo_below_cost_dry_fires_and_resets_the_cooldown() {
        use postretro_entities::components::ammo_reserve::AmmoReserve;
        let loadout = Loadout::new(vec![direct_weapon("auto", "plasma", 4)]);
        seed_carrier_resource(&loadout, "plasma", 8, 8, None, 0.0);
        assert_eq!(addresses(&loadout.tick(true, None)), vec!["activate"]);
        assert_eq!(addresses(&loadout.tick(true, None)), vec!["activate"]);
        assert_eq!(
            loadout
                .registry
                .borrow()
                .get_component::<AmmoReserve>(loadout.pawn)
                .unwrap()
                .available("plasma"),
            0
        );

        assert_eq!(addresses(&loadout.tick(true, None)), vec!["dry_fire"]);
        let component = loadout.weapon(0);
        assert!(
            (component.cooldown_remaining_ms - component.primary.recovery_ms).abs() < f32::EPSILON
        );
        assert_eq!(
            loadout
                .registry
                .borrow()
                .get_component::<AmmoReserve>(loadout.pawn)
                .unwrap()
                .available("plasma"),
            0
        );
    }

    #[test]
    fn direct_ammo_refill_waits_for_the_delay_then_refills_to_max() {
        use postretro_entities::components::ammo_reserve::AmmoReserve;
        // 40/s at 125 ms is 5 charge per tick; the delay is four ticks.
        let loadout = Loadout::new(vec![direct_weapon("semi", "plasma", 10)]);
        seed_carrier_resource(&loadout, "plasma", 40, 40, Some(40.0), 500.0);
        let _ = loadout.tick(true, None);
        let charge = |loadout: &Loadout| {
            loadout
                .registry
                .borrow()
                .get_component::<AmmoReserve>(loadout.pawn)
                .unwrap()
                .available("plasma")
        };
        assert_eq!(charge(&loadout), 30);

        for _ in 0..3 {
            let _ = loadout.tick(false, None);
            assert_eq!(charge(&loadout), 30);
        }
        let _ = loadout.tick(false, None);
        assert_eq!(charge(&loadout), 35);
        for _ in 0..3 {
            let _ = loadout.tick(false, None);
        }
        assert_eq!(charge(&loadout), 40);
    }

    #[test]
    fn heat_remote_crossing_shot_emits_overheat_through_the_host_route() {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let (pawn, weapon_id) = {
            let mut registry = registry.borrow_mut();
            let pawn = registry.spawn(Transform::default());
            let weapon_id = registry.spawn(Transform::default());
            let mut component = weapon("auto", heat(40.0, 40.0, 10_000.0));
            component.heat.as_mut().unwrap().heat = 80.0;
            registry.set_component(weapon_id, component).unwrap();
            (pawn, weapon_id)
        };

        let events = run_remote_only_tick(
            registry.clone(),
            &[remote_command(pawn, Some(weapon_id), 1, 1, true, false)],
        );
        assert_eq!(addresses(&events), vec!["activate", "overheat"]);

        let events = run_remote_only_tick(
            registry.clone(),
            &[remote_command(pawn, Some(weapon_id), 1, 2, true, false)],
        );
        assert!(
            addresses(&events).is_empty(),
            "lockout is silent on the host too"
        );
        assert!(
            registry
                .borrow()
                .get_component::<WeaponComponent>(weapon_id)
                .unwrap()
                .heat
                .unwrap()
                .overheated
        );
    }

    #[test]
    fn heat_and_carrier_refill_never_advance_on_the_connected_client_wieldable_pass() {
        use postretro_entities::components::ammo_reserve::AmmoReserve;
        let loadout = Loadout::new(vec![
            weapon("auto", heat(40.0, 40.0, 0.0)),
            direct_weapon("auto", "plasma", 4),
        ]);
        seed_carrier_resource(&loadout, "plasma", 40, 10, Some(8.0), 0.0);
        loadout.edit(0, |weapon| weapon.heat.as_mut().unwrap().heat = 50.0);
        let before = (
            loadout.weapon(0).heat,
            loadout
                .registry
                .borrow()
                .get_component::<AmmoReserve>(loadout.pawn)
                .unwrap()
                .available("plasma"),
        );

        for select_slot in [None, Some(1), None] {
            let _ = simulate_client_wieldable_tick(
                loadout.registry.clone(),
                &CollisionWorld::default(),
                &HitZoneStore::new(),
                Some(loadout.pawn),
                false,
                select_slot,
                FireButtonState {
                    pressed: true,
                    active: true,
                },
                false,
                0.0,
                DT,
                postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
            );
        }

        assert_eq!(
            (
                loadout.weapon(0).heat,
                loadout
                    .registry
                    .borrow()
                    .get_component::<AmmoReserve>(loadout.pawn)
                    .unwrap()
                    .available("plasma"),
            ),
            before
        );
    }
}
