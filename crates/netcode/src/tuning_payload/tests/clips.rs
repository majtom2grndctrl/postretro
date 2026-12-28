// Tests: a weapon's clips and impact, and a player's arms, never ride the tuning
// payload.
// See: context/lib/entity_model.md §Components (Weapon clips)

use super::*;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::{
    ArmsDescriptor, WeaponDescriptor, WeaponImpactBlock, WeaponImpactThrow,
};

pub(super) fn descriptor(name: &str) -> EntityTypeDescriptor {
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

/// A rifle's descriptor with `clips`.
fn rifle(clips: Option<serde_json::Value>) -> WeaponDescriptor {
    rifle_in_mode(clips, None)
}

/// [`rifle`], whose one mode has `pose`.
fn rifle_in_mode(
    clips: Option<serde_json::Value>,
    pose: Option<serde_json::Value>,
) -> WeaponDescriptor {
    let mut weapon = serde_json::json!({
        "damage": 1.0, "range": 64.0, "resolution": "hitscan",
        "primary": {"trigger": "press", "recoveryMs": 100.0, "steps": [{"kind": "shot"}]},
        "viewmodel": "models/rifle/view.gltf",
    });
    let clipped = clips.is_some();
    if let Some(clips) = clips {
        weapon["clips"] = clips;
    }
    let posed = pose.is_some();
    weapon["modes"] = serde_json::json!([{ "name": "braced", "rangeScale": 1.5 }]);
    if let Some(pose) = pose {
        weapon["modes"][0]["clips"] = pose;
    }
    let weapon: WeaponDescriptor = serde_json::from_value(weapon).unwrap();
    assert_eq!(weapon.clips.is_some(), clipped);
    assert_eq!(weapon.modes[0].clips.is_some(), posed);
    weapon
}

/// The payload a host sends for a pawn holding `weapon`, encoded.
fn encoded(weapon: WeaponDescriptor, arms: Option<ArmsDescriptor>) -> Vec<u8> {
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
    let bare = encoded(rifle(None), None);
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
    assert_eq!(encoded(rifle(Some(clips.clone())), None), bare, "clips");
    assert_eq!(encoded(rifle(None), Some(arms.clone())), bare, "arms");
    assert_eq!(encoded(rifle(Some(clips)), Some(arms)), bare, "both");
}

// Each client throws a weapon's effect from its own content.
#[test]
fn tuning_payload_carries_no_weapon_impact() {
    let mut throwing = rifle(None);
    throwing.impact = Some(WeaponImpactBlock {
        particles: WeaponImpactThrow::Add("blast".to_string()),
    });
    assert_eq!(encoded(throwing, None), encoded(rifle(None), None));
}

// The same bytes again, so an edit to a mode's pose resends nothing either.
#[test]
fn tuning_payload_names_no_pose_of_an_attack_mode() {
    let pose = |clip: &str, state: &str| {
        Some(serde_json::json!({
            "view": { "idle": { "clip": clip, "crossfadeMs": 90.0 } },
            "body": { "idle": { "state": state } },
        }))
    };
    let bare = encoded(rifle(None), None);
    let braced = encoded(rifle_in_mode(None, pose("braced", "rifle_braced")), None);
    assert_eq!(braced, bare, "a pose");
    let edited = encoded(rifle_in_mode(None, pose("crouched", "rifle_low")), None);
    assert_eq!(edited, bare, "an edited pose");
    let json = String::from_utf8(bare).unwrap();
    assert!(
        json.contains("\"braced\""),
        "the mode itself travels: {json}"
    );
}
