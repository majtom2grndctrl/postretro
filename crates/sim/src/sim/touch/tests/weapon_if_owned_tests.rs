use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::{AmmoReserve, ComponentKind, EntityRegistry, TouchMode};
use postretro_foundation::GiveDescriptor;

use super::*;

/// Touch a second shotgun, holding one and `shells`. Returns the shells held
/// afterwards, and whether the item was consumed.
fn touch_owned_shotgun(if_owned: Option<Vec<GiveDescriptor>>, shells: u32) -> (u32, bool) {
    let mut shotgun = drop_descriptor("shotgun", TouchMode::Auto, 1.0);
    shotgun.touchable.as_mut().unwrap().if_owned = if_owned;
    let mut registry = EntityRegistry::new();
    install_resource_limits(&mut registry, &[("shells", 50.0)]);
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let held = spawn_item(&mut registry, "shotgun", Vec3::ZERO, TouchMode::Auto, 8);
    held_item(&mut registry, pawn, held);
    let mut reserve = AmmoReserve::default();
    reserve.set_exact("shells", shells);
    registry.set_component(pawn, reserve).unwrap();
    let item = spawn_item(&mut registry, "shotgun", Vec3::ZERO, TouchMode::Auto, 8);

    tick_with_edges(
        &mut TouchSystem::default(),
        &mut registry,
        &floor_world(),
        &[shotgun],
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[],
        &[],
    );

    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    assert_eq!(
        inventory.wieldables.iter().flatten().collect::<Vec<_>>(),
        [&held],
        "an owner never gets a second one"
    );
    let gone = registry.is_marked_for_end_of_frame_removal(item).unwrap();
    assert_eq!(
        registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap(),
        !gone
    );
    let after = registry
        .get_component::<AmmoReserve>(pawn)
        .unwrap()
        .available("shells");
    (after, gone)
}

#[test]
fn owned_weapon_grants_if_owned_until_full_and_stays_without_if_owned() {
    let shells = || Some(vec![resource_give("shells", 8.0)]);
    assert_eq!(touch_owned_shotgun(shells(), 0), (8, true));
    assert_eq!(touch_owned_shotgun(shells(), 49), (50, true));
    assert_eq!(touch_owned_shotgun(shells(), 50), (50, false));
    assert_eq!(touch_owned_shotgun(None, 0), (0, false));
}

#[test]
fn an_item_that_lists_a_weapon_gives_a_fresh_one_and_an_owner_its_if_owned() {
    let mut shotgun = drop_descriptor("shotgun", TouchMode::Auto, 1.0);
    shotgun.touchable.as_mut().unwrap().if_owned = Some(vec![resource_give("shells", 8.0)]);
    let crate_descriptor = non_weapon_descriptor(
        "crate",
        TouchMode::Auto,
        1.0,
        vec![GiveDescriptor::Weapon {
            weapon: "shotgun".to_string(),
        }],
    );
    let descriptors = [shotgun, crate_descriptor.clone()];
    let mut registry = EntityRegistry::new();
    install_resource_limits(&mut registry, &[("shells", 50.0)]);
    let pawn = spawn_player(&mut registry, Vec3::ZERO);

    for (shells, repointed) in [(0, vec![pawn]), (8, Vec::new())] {
        let item = spawn_give_item(&mut registry, &crate_descriptor, Vec3::ZERO);
        let events = tick_with_edges(
            &mut TouchSystem::default(),
            &mut registry,
            &floor_world(),
            &descriptors,
            &players(&[(PlayerId::Local(pawn), pawn)]),
            &[],
            &[],
        );
        assert!(registry.is_marked_for_end_of_frame_removal(item).unwrap());
        assert_eq!(events.repointed_pawns, repointed);
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.occupied_wieldable_count(), 1);
        let reserve = registry.get_component::<AmmoReserve>(pawn).unwrap();
        assert_eq!(reserve.available("shells"), shells);
    }
}
