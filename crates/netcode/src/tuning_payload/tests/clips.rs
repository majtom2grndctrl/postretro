// Tests: a weapon's clips and a player's arms never ride the tuning payload.
// See: context/lib/entity_model.md §Components (Weapon clips)

use super::*;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::{ArmsDescriptor, WeaponDescriptor};

fn descriptor(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(name.to_string()),
        inventory: None,
        light: None,
        emitter: None,
        movement: None,
        npc_movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

/// The payload a host sends for a pawn holding a rifle, encoded.
fn encoded(clips: Option<serde_json::Value>, arms: Option<ArmsDescriptor>) -> Vec<u8> {
    let mut weapon = serde_json::json!({
        "damage": 1.0, "range": 64.0, "resolution": "hitscan",
        "primary": {"trigger": "press", "recoveryMs": 100.0, "steps": [{"kind": "shot"}]},
        "viewmodel": "models/rifle/view.gltf",
    });
    let clipped = clips.is_some();
    if let Some(clips) = clips {
        weapon["clips"] = clips;
    }
    let weapon: WeaponDescriptor = serde_json::from_value(weapon).unwrap();
    assert_eq!(weapon.clips.is_some(), clipped);

    let mut registry = EntityRegistry::new();
    let mut spawn = |name: &str| {
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                DescriptorProvenance {
                    canonical_name: name.to_string(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        id
    };
    let (pawn, held) = (spawn("player"), spawn("rifle"));
    registry
        .set_component(held, WeaponComponent::from_descriptor(&weapon))
        .unwrap();
    let mut inventory = Inventory::default();
    inventory.wieldables[0] = Some(held);
    registry.set_component(pawn, inventory).unwrap();

    let mut player = descriptor("player");
    player.movement = Some(movement_descriptor());
    player.arms = arms;
    let mut rifle = descriptor("rifle");
    rifle.weapon = Some(weapon);
    let payload = crate::tuning_payload_for_pawn(
        &registry,
        pawn,
        &[player, rifle],
        None,
        &host_environment(),
        &[],
        0,
    );
    let row = payload.wieldables[0].as_ref().expect("the rifle has a row");
    assert_eq!(row.canonical_name, "rifle");
    encode_tuning_payload(&payload)
}

// The bytes decide a resend, so a host's clip edit resends no tuning and a
// client keeps the clips of its own content.
#[test]
fn tuning_payload_carries_no_clips() {
    let bare = encoded(None, None);
    let payload: serde_json::Value = serde_json::from_slice(&bare).unwrap();
    assert_eq!(payload["epoch"], 22, "clips and arms opened no new epoch");
    let clips = serde_json::json!({
        "view": { "reload": {
            "clip": "reload", "crossfadeMs": 40.0,
            "events": { "mag_in": { "sound": "weapons/mag_in", "emits": "magSeated" } },
        } },
        "body": { "reload": { "state": "rifle_reload" } },
    });
    let arms = ArmsDescriptor {
        model: "models/arms.gltf".to_string(),
        placement: Default::default(),
    };
    assert_eq!(encoded(Some(clips.clone()), None), bare, "clips");
    assert_eq!(encoded(None, Some(arms.clone())), bare, "arms");
    assert_eq!(encoded(Some(clips), Some(arms)), bare, "both");
}
