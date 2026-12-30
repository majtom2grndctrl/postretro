// Who stands in for whom past a seam, and what of the player each keeps.

use postretro_entities::{ComponentKind, Transform};

use super::*;

/// What a player and a weapon are made of.
const PARTS: [ComponentKind; 8] = [
    ComponentKind::Transform,
    ComponentKind::PlayerMovement,
    ComponentKind::Health,
    ComponentKind::Mesh,
    ComponentKind::AmmoReserve,
    ComponentKind::WeaponSpeed,
    ComponentKind::Weapon,
    ComponentKind::DescriptorProvenance,
];

/// `pawn` and its weapons made again as other entities, and the first ones gone,
/// as a swap leaves them. For tests that hold a view that crossed against one that
/// did not.
pub(crate) fn cross(registry: &mut EntityRegistry, pawn: EntityId) -> Heirs {
    let mut carry = SwapCarry::default();
    registry.mark_local_player_pawn(pawn).unwrap();
    carry.take_weapons(registry);
    carry.take_numbers(registry);
    carry.take_statuses(registry);
    let left: Vec<_> = std::iter::once(pawn)
        .chain(carry.weapons.iter().map(|weapon| weapon.entity))
        .collect();
    let again = left.iter().map(|&left| (left, copy(registry, left)));
    let again = Heirs(again.collect());
    let heir = again.of(pawn).unwrap();
    let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
    for slot in &mut inventory.wieldables {
        *slot = again.passed(*slot);
    }
    inventory.own_quick_melee = again.passed(inventory.own_quick_melee);
    inventory.hand_quick_melee = Inventory::default().hand_quick_melee;
    // Its weapons go with it.
    registry.despawn(pawn).unwrap();
    assert!(left.iter().all(|left| !registry.exists(*left)));
    // A weapon has one holder.
    registry.set_component(heir, inventory).unwrap();
    registry.mark_local_player_pawn(heir).unwrap();
    carry.hand_over_numbers(registry);
    let heirs = carry.hand_over(registry);
    assert_eq!(heirs, again, "each stands in for the one it was made from");
    heirs
}

fn copy(registry: &mut EntityRegistry, entity: EntityId) -> EntityId {
    let parts: Vec<_> = PARTS
        .iter()
        .filter_map(|kind| {
            let mut of_kind = registry.iter_with_kind(*kind);
            of_kind.find(|(id, _)| *id == entity)
        })
        .map(|(_, value)| value.clone())
        .collect();
    let copy = registry.spawn(Transform::default());
    for part in parts {
        registry.set_component_value(copy, part).unwrap();
    }
    copy
}
