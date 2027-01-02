// Component-only switches compared with the client equip pass
// (`commands::run_client_weapon_equip`, the equip-only machine phases), and the
// local command's switch timing for script-authored weapons.
// See: context/lib/entity_model.md §2 (Weapon state, Equipment sets)

use super::tests::{fire_command, set_vault, spawn_switch_pair};
use super::{
    advance_wieldable_switch, begin_wieldable_lower, begin_wieldable_raise,
    cancel_wieldable_switch, finish_wieldable_lower, wieldable_switch_request,
};
use crate::collision::CollisionWorld;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::tests::{run_local_only_tick, sim_command_at, trigger_movement};
use crate::weapon::FireButtonState;
use postretro_entities::components::{
    inventory::Inventory, weapon::WeaponComponent, wieldable_state::WieldableState,
};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use std::{cell::RefCell, rc::Rc};

const DT: f32 = 1.0 / 60.0;
const NAMES: [&str; 3] = ["rifle", "plasma", "pistol"];

fn begin_authored_lower(weapon: &mut WeaponComponent) {
    let lower_ms = weapon.lower_ms;
    begin_wieldable_lower(weapon, lower_ms);
}

fn begin_authored_raise(weapon: &mut WeaponComponent) {
    let raise_ms = weapon.raise_ms;
    begin_wieldable_raise(weapon, raise_ms);
}

// This holder has no Inventory, registry, or per-weapon entity. Names alone
// select its retained components through the same request policy and machine.
struct ComponentHolder {
    hand: &'static str,
    target: Option<&'static str>,
    weapons: [WeaponComponent; 3],
}

impl ComponentHolder {
    fn tick(&mut self, request: Option<usize>) {
        let hand = NAMES.iter().position(|name| *name == self.hand).unwrap();
        if let Some(request) =
            wieldable_switch_request(self.hand, self.target, request.map(|index| NAMES[index]))
        {
            self.target = Some(request.target);
            begin_authored_lower(&mut self.weapons[hand]);
        }
        if advance_wieldable_switch(&mut self.weapons[hand], DT) {
            finish_wieldable_lower(&mut self.weapons[hand]);
            self.hand = self.target.take().expect("an expired lower has a target");
            let incoming = NAMES.iter().position(|name| *name == self.hand).unwrap();
            begin_authored_raise(&mut self.weapons[incoming]);
        }
    }
}

fn compare_switch(lower_ms: u32, raise_ms: u32, requests: &[(usize, usize)]) {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, ids, mut holder) = {
        let mut registry = registry.borrow_mut();
        let (pawn, outgoing, incoming) =
            spawn_switch_pair(&mut registry, lower_ms, 75, 35, raise_ms);
        let mut third = registry
            .get_component::<WeaponComponent>(incoming)
            .unwrap()
            .clone();
        third.lower_ms = 33;
        third.raise_ms = 67;
        let third_id = registry.spawn(Transform::default());
        registry.set_component(third_id, third.clone()).unwrap();
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.wieldables[2] = Some(third_id);
        registry.set_component(pawn, inventory).unwrap();
        let holder = ComponentHolder {
            hand: NAMES[0],
            target: None,
            weapons: [
                registry
                    .get_component::<WeaponComponent>(outgoing)
                    .unwrap()
                    .clone(),
                registry
                    .get_component::<WeaponComponent>(incoming)
                    .unwrap()
                    .clone(),
                third,
            ],
        };
        (pawn, [outgoing, incoming, third_id], holder)
    };
    for tick in 0..40 {
        let request = requests
            .iter()
            .find_map(|&(at, slot)| (at == tick).then_some(slot));
        holder.tick(request);
        super::commands::run_client_weapon_equip(
            &registry,
            Some(pawn),
            false,
            request,
            &fire_command(false, false),
            &CollisionWorld::default(),
            &HitZoneStore::new(),
            0.0,
            DT,
            postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
        );
        let registry = registry.borrow();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(
            holder.hand, NAMES[inventory.active_slot],
            "hand on tick {tick}"
        );
        assert_eq!(
            holder.target,
            inventory.switch_target.map(|slot| NAMES[slot]),
            "target on tick {tick}"
        );
        for (index, id) in ids.into_iter().enumerate() {
            let pawn = registry.get_component::<WeaponComponent>(id).unwrap();
            let component = &holder.weapons[index];
            assert_eq!(
                component.state, pawn.state,
                "{} state on tick {tick}",
                NAMES[index]
            );
            assert_eq!(
                component.state_remaining_ms, pawn.state_remaining_ms,
                "{} timer on tick {tick}",
                NAMES[index]
            );
            assert_eq!(component.state_total_ms, pawn.state_total_ms);
            assert_eq!(component.state_elapsed_sub_ms, pawn.state_elapsed_sub_ms);
        }
    }
}

#[test]
fn component_switch_swap_and_ready_ticks_match_the_client_equip_pass_without_inventory() {
    for lower_ms in [0, 1, 16, 17, 50, 51] {
        for raise_ms in [0, 1, 16, 17, 50, 51] {
            compare_switch(lower_ms, raise_ms, &[(0, 1)]);
        }
    }
}

#[test]
fn component_switch_retargets_and_refuses_the_same_requests_as_the_client_equip_pass() {
    for (lower_ms, raise_ms) in [(0, 200), (200, 0), (50, 100)] {
        for requests in [
            vec![(0, 1), (1, 2), (2, 0)],
            vec![(0, 1), (1, 0), (2, 1)],
            vec![(0, 1), (4, 2), (5, 1)],
            vec![(0, 1), (4, 0), (5, 2)],
        ] {
            compare_switch(lower_ms, raise_ms, &requests);
        }
    }
}

#[test]
fn component_switch_cancel_keeps_resources_and_recovery_then_starts_a_full_lower() {
    let mut registry = EntityRegistry::new();
    let (_, outgoing, _) = spawn_switch_pair(&mut registry, 200, 150, 0, 0);
    for raising in [false, true] {
        let mut weapon = registry
            .get_component::<WeaponComponent>(outgoing)
            .unwrap()
            .clone();
        weapon.magazine = 2;
        weapon.cooldown_remaining_ms = 300.0;
        if raising {
            begin_authored_raise(&mut weapon);
        } else {
            begin_authored_lower(&mut weapon);
        }
        assert!(!advance_wieldable_switch(&mut weapon, DT));
        cancel_wieldable_switch(&mut weapon);
        assert_eq!(weapon.state, WieldableState::Idle);
        assert_eq!(weapon.state_remaining_ms, 0);
        assert_eq!(weapon.state_total_ms, 0);
        assert_eq!(weapon.state_elapsed_sub_ms, 0.0);
        assert_eq!(weapon.magazine, 2);
        assert_eq!(weapon.cooldown_remaining_ms, 300.0);
        begin_authored_lower(&mut weapon);
        assert_eq!(weapon.state_remaining_ms, 200);
        assert_eq!(weapon.state_total_ms, 200);
        cancel_wieldable_switch(&mut weapon);
        assert!(!advance_wieldable_switch(&mut weapon, DT));
    }
}

#[test]
fn component_switch_raise_keeps_the_larger_of_owed_recovery_and_the_raise_duration() {
    let mut registry = EntityRegistry::new();
    let (_, outgoing, _) = spawn_switch_pair(&mut registry, 200, 150, 0, 0);
    for (owed, expected) in [(300.0, 300.0), (10.0, 150.0)] {
        let mut weapon = registry
            .get_component::<WeaponComponent>(outgoing)
            .unwrap()
            .clone();
        weapon.cooldown_remaining_ms = owed;
        begin_authored_raise(&mut weapon);
        assert_eq!(weapon.state, WieldableState::Raising);
        assert_eq!(weapon.shown_cooldown_ms(), expected, "owed {owed}");
    }
}

#[test]
fn component_switch_expired_lower_stays_parked_and_keeps_reporting_expiry() {
    let mut registry = EntityRegistry::new();
    let (_, outgoing, _) = spawn_switch_pair(&mut registry, 50, 150, 0, 0);
    let mut weapon = registry
        .get_component::<WeaponComponent>(outgoing)
        .unwrap()
        .clone();
    begin_authored_lower(&mut weapon);
    let mut ticks = 0;
    while !advance_wieldable_switch(&mut weapon, DT) {
        ticks += 1;
        assert!(ticks < 10, "a 50 ms lower expires within a few ticks");
    }
    for _ in 0..3 {
        assert_eq!(weapon.state, WieldableState::Lowering);
        assert!(advance_wieldable_switch(&mut weapon, DT));
    }
}

/// Two weapons read from Luau source, `fields` spliced into each. Returns the
/// pawn holding the first, then both weapons.
fn spawn_script_pair(registry: &mut EntityRegistry, fields: &str) -> (EntityId, [EntityId; 2]) {
    let lua = mlua::Lua::new();
    let value: mlua::Value = lua
        .load(format!(
            r#"return {{ components = {{ weapon = {{
                damage = 10, range = 64, resolution = "hitscan",
                primary = {{ trigger = "press", recoveryMs = 100, steps = {{ {{ kind = "shot" }} }} }},
                {fields}
            }} }} }}"#
        ))
        .eval()
        .unwrap();
    let descriptor = postretro_scripting_core::data_descriptors::entity_descriptor_from_lua(value)
        .unwrap()
        .weapon
        .unwrap();
    let weapons = [(); 2].map(|()| {
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(weapon, WeaponComponent::from_descriptor(&descriptor))
            .unwrap();
        weapon
    });
    let pawn = registry.spawn(Transform::default());
    let mut inventory = Inventory::default();
    inventory.wieldables[0] = Some(weapons[0]);
    inventory.wieldables[1] = Some(weapons[1]);
    registry.set_component(pawn, inventory).unwrap();
    (pawn, weapons)
}

/// Selects slot 1 on tick 0 of the local command. Returns, per tick, the active
/// slot and the state of the weapon in it.
fn script_pair_switch(durations: &str, ticks: usize) -> Vec<(usize, WieldableState)> {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, weapons) = spawn_script_pair(&mut registry.borrow_mut(), durations);
    (0..ticks)
        .map(|tick| {
            let _ = super::run_local_weapon_command(
                &registry,
                Some(pawn),
                false,
                (tick == 0).then_some(1),
                &fire_command(false, false),
                false,
                &CollisionWorld::default(),
                &HitZoneStore::new(),
                0.0,
                DT,
                &mut |_| {},
            );
            let registry = registry.borrow();
            let slot = registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .active_slot;
            let weapon = registry
                .get_component::<WeaponComponent>(weapons[slot])
                .unwrap();
            (slot, weapon.state)
        })
        .collect()
}

#[test]
fn script_weapon_omitting_durations_lowers_then_raises_for_the_defaults() {
    // 150 ms is 9 ticks, the select tick included; 200 ms is 12 from the next.
    const REPOINT: usize = 8;
    const READY: usize = REPOINT + 12;
    for (tick, observed) in script_pair_switch("", READY + 3).into_iter().enumerate() {
        let expected = if tick < REPOINT {
            (0, WieldableState::Lowering)
        } else if tick < READY {
            (1, WieldableState::Raising)
        } else {
            (1, WieldableState::Idle)
        };
        assert_eq!(observed, expected, "tick {tick}");
    }
}

#[test]
fn script_weapon_authoring_zero_durations_switches_in_the_select_tick() {
    // A zero raise still ends on the incoming weapon's own first tick.
    assert_eq!(
        script_pair_switch("lowerMs = 0, raiseMs = 0", 3),
        [
            (1, WieldableState::Raising),
            (1, WieldableState::Idle),
            (1, WieldableState::Idle),
        ]
    );
}

/// Holds the trigger of a hold-fire, magazine-fed pair from tick 1 with the
/// given weapon fields authored, selecting slot 1 on tick 1 or keeping the pawn
/// mid-vault through tick `vaulting`. Returns, per tick, the active slot, its
/// weapon's state, and whether that weapon has fired.
fn lockout_trace(
    fields: &str,
    select: bool,
    vaulting: u32,
    ticks: u32,
) -> Vec<(usize, WieldableState, bool)> {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let fields = format!(
        r#"ammo = {{ resource = {{ kind = "resource", name = "rounds" }}, magazine = 10, reserve = 0 }},
        primary = {{ trigger = "hold", recoveryMs = 100, steps = {{ {{ kind = "shot" }} }} }},
        {fields}"#
    );
    let (pawn, weapons) = spawn_script_pair(&mut registry.borrow_mut(), &fields);
    {
        let mut registry = registry.borrow_mut();
        registry.set_component(pawn, trigger_movement()).unwrap();
        registry.mark_local_player_pawn(pawn).unwrap();
    }
    let active = |registry: &Rc<RefCell<EntityRegistry>>| {
        registry
            .borrow()
            .get_component::<Inventory>(pawn)
            .unwrap()
            .active_slot
    };
    (1..=ticks)
        .map(|tick| {
            set_vault(
                &registry,
                pawn,
                (tick <= vaulting).then_some((16.0 * tick as f32, false)),
            );
            let mut command = sim_command_at(tick, false, false);
            command.fire_button = FireButtonState {
                pressed: tick == 1,
                active: true,
            };
            command.select_slot = (select && tick == 1).then_some(1);
            run_local_only_tick(registry.clone(), weapons[active(&registry)], &command, DT);
            let slot = active(&registry);
            let registry = registry.borrow();
            let weapon = registry
                .get_component::<WeaponComponent>(weapons[slot])
                .unwrap();
            (slot, weapon.state, weapon.magazine < 10)
        })
        .collect()
}

#[test]
fn motion_groups_set_to_false_leave_the_switch_and_vault_fire_lockouts_unchanged() {
    const OFF: &str = "viewmodelMotion = { lowered = false, vault = false },";

    // 150 ms down and 200 ms up; the first shot leaves the raised weapon.
    let switch = lockout_trace(OFF, true, 0, 26);
    assert_eq!(switch, lockout_trace("", true, 0, 26));
    let first_shot = switch.iter().position(|(_, _, fired)| *fired);
    let last_raise = switch
        .iter()
        .rposition(|(_, state, _)| *state == WieldableState::Raising);
    assert!(
        switch
            .iter()
            .any(|(_, state, _)| *state == WieldableState::Lowering),
        "{switch:?}"
    );
    assert!(
        last_raise.is_some() && first_shot > last_raise,
        "fire stays refused through the lower and the raise: {switch:?}"
    );

    let vault = lockout_trace(OFF, false, 5, 8);
    assert_eq!(vault, lockout_trace("", false, 5, 8));
    assert!(
        vault[..5].iter().all(|(_, _, fired)| !fired),
        "fire stays refused through the vault: {vault:?}"
    );
    assert!(vault[5].2, "and returns with its end: {vault:?}");
}
