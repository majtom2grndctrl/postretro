// The owner's selection prediction against the host's acknowledgements: kept
// until the host has processed the newest press, then settled on the host.
// See: context/lib/networking.md §Combat authority

use super::*;
use postretro_entities::Transform;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::{AttackModeNumbers, WeaponDescriptor};

/// A local movement pawn holding a semi / burst / auto rifle in slot 1, in
/// `mode`, numbered by a table that interned `auto` first.
fn owner(mode: u8) -> (EntityRegistry, postretro_entities::EntityId) {
    let mut descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0, "range": 100.0, "resolution": "hitscan",
        "primary": {"trigger":"press","recoveryMs":0.0,"steps":[{"kind":"shot"}]},
        "modes": [{"name":"semi"}, {"name":"burst"}, {"name":"auto"}],
    }))
    .unwrap();
    let mut numbers = AttackModeNumbers::default();
    numbers.intern("auto");
    numbers.stamp(&mut descriptor);
    let mut weapon = WeaponComponent::from_descriptor_with_canonical(
        &descriptor.validate().unwrap(),
        Some("rifle"),
    );
    weapon.applied_mode = Some(mode);
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform::default());
    registry
        .set_component(
            pawn,
            crate::predict_reconcile_harness_test_fixtures::component(),
        )
        .unwrap();
    let weapon_id = registry.spawn(Transform::default());
    registry.set_component(weapon_id, weapon).unwrap();
    let mut inventory = Inventory::default();
    inventory.wieldables[1] = Some(weapon_id);
    inventory.active_slot = 1;
    registry.set_component(pawn, inventory).unwrap();
    (registry, weapon_id)
}

fn mode(registry: &EntityRegistry, weapon: postretro_entities::EntityId) -> Option<u8> {
    registry
        .get_component::<WeaponComponent>(weapon)
        .unwrap()
        .applied_mode
}

fn number(registry: &EntityRegistry, weapon: postretro_entities::EntityId, name: &str) -> u32 {
    registry
        .get_component::<WeaponComponent>(weapon)
        .unwrap()
        .attack_modes
        .iter()
        .find(|mode| &*mode.name == name)
        .unwrap()
        .number
}

fn acknowledged(client_tick: u32, mode: u32) -> ServerAttackModeAcknowledged {
    ServerAttackModeAcknowledged {
        client_tick,
        slot: 1,
        mode,
    }
}

// A host value from before it processed the owner's newest press never
// rewinds the owner: several presses in flight, a late burst on the host
// answering only the first, keep the owner's mode until the newest is
// answered (research O1).
#[test]
fn late_applied_selection_never_rewinds_the_owner() {
    let (mut registry, weapon) = owner(2);
    let semi = number(&registry, weapon, "semi");
    let auto = number(&registry, weapon, "auto");
    let mut selections = ClientAttackModeSelections::default();
    selections.record_press(10);
    selections.record_press(11);
    // The host answers tick 10 with the mode that press left it in.
    selections.retain(acknowledged(10, semi));
    assert!(!selections.resolve(&mut registry));
    assert_eq!(mode(&registry, weapon), Some(2), "the owner keeps auto");
    assert!(selections.is_pending());
    // The newest press is answered with the owner's own mode: nothing moves.
    selections.retain(acknowledged(11, auto));
    assert!(!selections.resolve(&mut registry));
    assert_eq!(mode(&registry, weapon), Some(2));
    assert!(!selections.is_pending());
}

// After a press the host ignores (its instance no longer listing the mode,
// or the bound dropping it), the answer through the newest press carries the
// host's mode, and the owner settles on it with no hold.
#[test]
fn after_an_ignored_press_the_owner_settles_on_the_hosts_mode() {
    let (mut registry, weapon) = owner(1);
    let semi = number(&registry, weapon, "semi");
    let mut selections = ClientAttackModeSelections::default();
    selections.record_press(20);
    selections.retain(acknowledged(25, semi));
    assert!(selections.resolve(&mut registry));
    assert_eq!(mode(&registry, weapon), Some(0));
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .mode_switch_hold_until,
        None,
        "convergence holds nothing"
    );
    // Wrap: a press stamped just below the wrap is answered past it.
    selections.record_press(u32::MAX);
    selections.retain(acknowledged(2, number(&registry, weapon, "burst")));
    assert!(selections.resolve(&mut registry));
    assert_eq!(mode(&registry, weapon), Some(1));
    // A participation change drops what was pending.
    selections.record_press(40);
    selections.clear();
    assert!(!selections.is_pending());
}

// O6, O20: a level unload and a demotion end the participation an owner's
// press belongs to. Neither leaves a press pending into the next level, where
// the owner then settles on the host's carried mode.
#[test]
fn participation_change_drops_pending_selections() {
    use std::net::{Ipv4Addr, SocketAddr};

    use crate::{NetEndpoint, NetRole};

    for demote in [false, true] {
        let mut endpoint = NetEndpoint::from_role(
            &NetRole::Connect {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .unwrap()
        .unwrap();
        let mut registry = EntityRegistry::new();
        let NetEndpoint::Client { time_sync, .. } = &mut endpoint else {
            unreachable!("a connecting role builds a client endpoint");
        };
        time_sync.attack_mode_selections.record_press(40);
        assert!(time_sync.attack_mode_selections.is_pending());
        if demote {
            endpoint.demote_client_state(&mut registry);
        } else {
            endpoint.reset_level_scoped_client_state(&mut registry);
        }
        let NetEndpoint::Client { time_sync, .. } = &endpoint else {
            unreachable!();
        };
        assert!(
            !time_sync.attack_mode_selections.is_pending(),
            "demote {demote}: no press outlives its participation"
        );
    }
}
