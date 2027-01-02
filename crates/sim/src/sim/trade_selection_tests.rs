// An attack-mode selection pressed on the tick that trades its weapon away.
// See: context/lib/entity_model.md §Components (Attack modes)

use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::{InventoryDescriptor, WhenFull};
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{EntityId, EntityRegistry, TouchMode, Transform};

use super::attack_mode_lifetime_tests::{
    CLIENT, World, cues, held, mode, remote_command, select, spawn_pawn, spawn_rifle,
};
use super::tests::sim_command;
use super::touch::TouchPresses;
use crate::trigger_system::PlayerId;
use crate::weapon::mode_selection::AttackModePress;

struct Scene {
    world: World,
    pawn: EntityId,
    rifle: EntityId,
    carbine: EntityId,
}

fn name(registry: &mut EntityRegistry, entity: EntityId, canonical_name: &str) {
    let provenance = DescriptorProvenance {
        canonical_name: canonical_name.to_string(),
        owned_components: Default::default(),
        map_overrides: Default::default(),
        spawn_path: DescriptorSpawnPath::MapPlacement,
    };
    registry.set_component(entity, provenance).unwrap();
}

/// A player with one slot, a rifle in it, and a carbine at their feet.
fn scene(when_full: WhenFull) -> Scene {
    let mut world = World::new(200);
    let mut carbine_type = world.descriptors[0].clone();
    carbine_type.canonical_name = Some("carbine".to_string());
    let mut player = world.descriptors[0].clone();
    player.canonical_name = Some("player".to_string());
    player.weapon = None;
    player.touchable = None;
    player.inventory = Some(InventoryDescriptor {
        when_full,
        ..InventoryDescriptor::default()
    });
    world.descriptors.extend([carbine_type, player]);

    let mut registry = world.registry.borrow_mut();
    let rifle = spawn_rifle(&mut registry, 200);
    let pawn = spawn_pawn(&mut registry, 0.0, &[rifle]);
    name(&mut registry, pawn, "player");
    let inventory = Inventory {
        max_slots: 1,
        ..registry.get_component::<Inventory>(pawn).unwrap().clone()
    };
    registry.set_component(pawn, inventory).unwrap();
    let carbine = spawn_rifle(&mut registry, 200);
    name(&mut registry, carbine, "carbine");
    let at = Transform {
        position: Vec3::Y,
        ..Transform::default()
    };
    registry.set_component(carbine, at).unwrap();
    let touchable = TouchableComponent {
        mode: TouchMode::Press,
        radius: 2.0,
    };
    registry.set_component(carbine, touchable).unwrap();
    drop(registry);
    Scene {
        world,
        pawn,
        rifle,
        carbine,
    }
}

#[test]
fn a_selection_on_a_trade_tick_reaches_the_weapon_given_up_and_not_the_one_taken() {
    for by_use in [false, true] {
        let Scene {
            mut world,
            pawn,
            rifle,
            carbine,
        } = scene(if by_use {
            WhenFull::Trade
        } else {
            WhenFull::Leave
        });
        world
            .registry
            .borrow_mut()
            .mark_local_player_pawn(pawn)
            .unwrap();
        let mut presses = TouchPresses::default();
        presses.press(PlayerId::Local(pawn), by_use, false, !by_use);
        let events = world.tick_pressing(&select(1), &[], &presses);

        let registry = world.registry.borrow();
        assert_eq!(held(&registry, pawn, 0), Some(carbine));
        assert_eq!(mode(&registry, rifle).as_deref(), Some("burst"));
        assert_eq!(mode(&registry, carbine).as_deref(), Some("semi"));
        assert_eq!(cues(&events), 1, "one selection, one cue");
    }
}

#[test]
fn a_remote_players_selection_on_a_trade_tick_reaches_the_weapon_given_up() {
    let Scene {
        mut world,
        pawn,
        rifle,
        carbine,
    } = scene(WhenFull::Leave);
    let remote = {
        let registry = world.registry.borrow();
        let weapon = registry.get_component::<WeaponComponent>(rifle).unwrap();
        let press = AttackModePress {
            tick: 40,
            mode: weapon.attack_modes[1].number,
        };
        remote_command(&registry, pawn, Some(press))
    };
    let mut presses = TouchPresses::default();
    presses.press(PlayerId::Remote(CLIENT), false, false, true);
    world.tick_pressing(&sim_command(false, false), &[remote], &presses);

    let registry = world.registry.borrow();
    assert_eq!(held(&registry, pawn, 0), Some(carbine));
    assert_eq!(mode(&registry, rifle).as_deref(), Some("burst"));
    assert_eq!(mode(&registry, carbine).as_deref(), Some("semi"));
}
