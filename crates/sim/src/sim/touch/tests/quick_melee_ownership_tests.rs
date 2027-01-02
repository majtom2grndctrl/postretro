use glam::Vec3;
use postretro_entities::ComponentKind;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::data_descriptors::WhenFull;

use super::dropped_scene::{Press, Scene};
use crate::scripting::builtins::world_attachments::remove_world_attachments;

const HERE: Vec3 = Vec3::new(0.0, 1.0, 0.5);

/// A player with one slot whose quick melee is a pistol-whip.
fn with_quick_melee() -> (Scene, postretro_entities::EntityId) {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    let pawn = scene.pawns[0];
    let blade = scene.place("rifle", Vec3::new(50.0, 1.0, 50.0));
    let mut registry = scene.ctx.registry.borrow_mut();
    remove_world_attachments(&mut registry, blade);
    let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
    inventory.own_quick_melee = Some(blade);
    registry.set_component(pawn, inventory).unwrap();
    drop(registry);
    (scene, blade)
}

#[test]
fn fills_no_slot_never_drops_or_trades_and_does_not_count_as_owned() {
    let (mut scene, blade) = with_quick_melee();
    let pawn = scene.pawns[0];

    // Nothing in hand: neither press lets go of it.
    scene.tick(&[(pawn, Press::Drop), (pawn, Press::Trade)]);
    assert!(!scene.has(blade, ComponentKind::Touchable));

    // The one slot is free, and a second blade is no copy of it.
    let on_floor = scene.place("rifle", HERE);
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.carried(pawn), [on_floor]);

    // A trade gives up what is in the slot.
    let shotgun = scene.place("shotgun", HERE);
    scene.tick(&[(pawn, Press::Trade)]);
    assert_eq!(scene.in_hand(pawn), Some(shotgun));
    assert!(scene.on_floor(on_floor));
    let registry = scene.ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    assert_eq!(inventory.own_quick_melee, Some(blade));
}
