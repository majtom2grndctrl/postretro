// Tests: a pawn's mount names the weapon it came from, so a switch between two
// weapons that share a socket and model still recomposes it.
// See: context/lib/entity_model.md §2 (Weapon mounts)

use postretro_entities::components::mesh::{AttachmentBinding, MeshComponent};
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{EntityId, EntityRegistry};

use super::synchronize_weapon_attachment_for_pawn;
use super::tests::{descriptors, equip, mounted, spawn_pawn, store};

fn weapons(registry: &EntityRegistry, pawn: EntityId) -> Vec<Option<String>> {
    let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
    mesh.attachments
        .iter()
        .map(|attachment| attachment.weapon.clone())
        .collect()
}

#[test]
fn a_switch_between_weapons_sharing_a_mount_renames_it_and_keeps_its_binding() {
    let (mut descriptors, store) = (descriptors(), store());
    // The carbine mounts what the rifle does, at the same two sockets.
    let player = descriptors[0].mesh.as_mut().unwrap();
    let table = player.mounts.as_mut().unwrap();
    table[2].attachments = table[0].attachments.clone();

    let mut registry = EntityRegistry::new();
    let path = DescriptorSpawnPath::PlayerSpawn;
    let (pawn, _) = spawn_pawn(
        &mut registry,
        &descriptors,
        "player",
        path,
        &["rifle"],
        Some(0),
    );
    let synchronize = |registry: &mut EntityRegistry| {
        let changed = synchronize_weapon_attachment_for_pawn(registry, pawn, &descriptors, &store);
        crate::sim::resolve_mesh_entity_bindings_for_entities(
            registry,
            &Default::default(),
            &store,
            [pawn],
        );
        changed
    };
    assert!(synchronize(&mut registry));
    let models = mounted(&registry, pawn);
    assert_eq!(weapons(&registry, pawn), vec![Some("rifle".to_owned()); 2]);
    assert!(!synchronize(&mut registry), "nothing changed");

    equip(&mut registry, pawn, &["carbine"], Some(0));
    assert!(synchronize_weapon_attachment_for_pawn(
        &mut registry,
        pawn,
        &descriptors,
        &store
    ));
    assert_eq!(mounted(&registry, pawn), models);
    assert_eq!(
        weapons(&registry, pawn),
        vec![Some("carbine".to_owned()); 2]
    );
    let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
    for attachment in &mesh.attachments {
        assert_ne!(attachment.binding, AttachmentBinding::Unresolved);
    }
}

#[test]
fn a_base_attachment_names_no_weapon() {
    let (descriptors, store) = (descriptors(), store());
    let mut registry = EntityRegistry::new();
    let path = DescriptorSpawnPath::PlayerSpawn;
    let (pawn, _) = spawn_pawn(
        &mut registry,
        &descriptors,
        "player",
        path,
        &["pistol"],
        Some(0),
    );
    synchronize_weapon_attachment_for_pawn(&mut registry, pawn, &descriptors, &store);
    // `back` keeps its base prop; the pistol covers `hand_r`.
    assert_eq!(weapons(&registry, pawn), [None, Some("pistol".to_owned())]);
}
