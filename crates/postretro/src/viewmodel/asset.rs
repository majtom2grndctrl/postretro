// Which first-person model and authored placement the held weapon draws.
// See: context/lib/entity_model.md §Components

use postretro_entities::components::inventory::Inventory;
use postretro_foundation::WeaponPlacementDescriptor;

/// Resolve a local first-person asset strictly through the pawn's live weapon
/// ownership relationship. Model selection remains local descriptor content;
/// connected-client placement is replaced with host tuning at the caller.
pub(crate) fn local_viewmodel_asset<'a>(
    registry: &postretro_entities::EntityRegistry,
    local_pawn: postretro_entities::EntityId,
    descriptors: &'a [postretro_entities::EntityTypeDescriptor],
) -> Option<(
    postretro_entities::EntityId,
    &'a str,
    Option<WeaponPlacementDescriptor>,
    usize,
)> {
    let inventory = registry.get_component::<Inventory>(local_pawn).ok()?;
    let active_slot = inventory.active_slot;
    let weapon = inventory.active_wieldable()?;
    let provenance = registry
        .get_component::<postretro_entities::provenance::DescriptorProvenance>(weapon)
        .ok()?;
    let archetype = provenance.canonical_name.as_str();
    let (viewmodel, placement) = viewmodel_asset_for_archetype(archetype, descriptors)?;
    Some((weapon, viewmodel, placement, active_slot))
}

/// Resolve optional first-person presentation from a shared weapon archetype.
/// Connected clients use this without constructing a host-only weapon entity.
pub(crate) fn viewmodel_asset_for_archetype<'a>(
    archetype: &str,
    descriptors: &'a [postretro_entities::EntityTypeDescriptor],
) -> Option<(&'a str, Option<WeaponPlacementDescriptor>)> {
    let weapon = descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(archetype))?
        .weapon
        .as_ref()?;
    let viewmodel = weapon.viewmodel.as_deref()?.trim();
    (!viewmodel.is_empty()).then_some((viewmodel, weapon.placement.clone()))
}

#[cfg(test)]
mod tests {
    use postretro_foundation::resolve_weapon_placement;

    use super::*;
    use crate::viewmodel::test_support::{placement, weapon_viewmodel_descriptor};

    #[test]
    fn local_viewmodel_paths_resolve_live_mod_default_and_weapon_placement() {
        let default_a = placement(0.15, -0.25, 0.55, 5.0);
        let default_b = placement(0.45, -0.35, 0.75, -5.0);
        let shared_weapon_placement = placement(0.25, -0.15, 0.65, 12.0);
        let unauthored = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            None,
        )];
        let authored = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            Some(shared_weapon_placement.clone()),
        )];

        let local_raw = viewmodel_asset_for_archetype("reference_pistol", &unauthored)
            .expect("local archetype lookup must find the viewmodel")
            .1;
        assert_eq!(
            resolve_weapon_placement(Some(&default_a), None, local_raw.as_ref(), None),
            default_a,
            "a mod default applies when the archetype omits placement"
        );

        let host_raw = viewmodel_asset_for_archetype("reference_pistol", &authored)
            .expect("local archetype lookup must find the viewmodel")
            .1;
        assert_eq!(
            resolve_weapon_placement(Some(&default_a), None, host_raw.as_ref(), None),
            shared_weapon_placement,
            "the shared per-weapon placement wholly overrides the mod default"
        );

        let mut data_registry = postretro_entities::DataRegistry::new();
        data_registry.set_default_weapon_placement(Some(default_a));
        let first_frame = resolve_weapon_placement(
            data_registry.default_weapon_placement.as_ref(),
            None,
            None,
            None,
        );
        data_registry.set_default_weapon_placement(Some(default_b.clone()));
        let next_frame = resolve_weapon_placement(
            data_registry.default_weapon_placement.as_ref(),
            None,
            None,
            None,
        );
        assert_ne!(first_frame, next_frame);
        assert_eq!(
            next_frame, default_b,
            "the next render lookup sees a re-drained default"
        );
    }

    #[test]
    fn local_viewmodel_asset_uses_inventory_weapon_and_weapon_provenance() {
        use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
        use postretro_entities::{EntityRegistry, Transform};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(
                weapon,
                DescriptorProvenance {
                    canonical_name: "reference_pistol".to_owned(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();
        let descriptors = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            Some(WeaponPlacementDescriptor {
                offset: postretro_foundation::PlacementOffset {
                    right: 0.4,
                    up: -0.2,
                    forward: 0.7,
                },
                rotation: postretro_foundation::PlacementRotation {
                    yaw: 15.0,
                    pitch: 0.0,
                    roll: 0.0,
                },
            }),
        )];

        let local = local_viewmodel_asset(&registry, pawn, &descriptors)
            .expect("host inventory lookup must find the viewmodel");
        assert_eq!(local.0, weapon);
        assert_eq!(local.1, "models/pistol/view.gltf");
        assert_eq!(local.3, 0);
        assert_eq!(
            local.2,
            Some(WeaponPlacementDescriptor {
                offset: postretro_foundation::PlacementOffset {
                    right: 0.4,
                    up: -0.2,
                    forward: 0.7,
                },
                rotation: postretro_foundation::PlacementRotation {
                    yaw: 15.0,
                    pitch: 0.0,
                    roll: 0.0,
                },
            }),
        );

        let client = viewmodel_asset_for_archetype("reference_pistol", &descriptors)
            .expect("client archetype lookup must find the same descriptor");
        let mod_default = placement(0.3, -0.1, 0.5, 2.0);
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), None, local.2.as_ref(), None),
            resolve_weapon_placement(Some(&mod_default), None, client.1.as_ref(), None),
            "host and client resolve the raw placement from their shared descriptor lookup",
        );
    }

    #[test]
    fn missing_viewmodel_descriptor_drops_local_presentation_without_stale_asset() {
        use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
        use postretro_entities::{EntityRegistry, Transform};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(
                weapon,
                DescriptorProvenance {
                    canonical_name: "reference_pistol".to_owned(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        let mut inventory = postretro_entities::components::inventory::Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();

        assert!(
            local_viewmodel_asset(
                &registry,
                pawn,
                &[weapon_viewmodel_descriptor("reference_pistol", None, None)],
            )
            .is_none()
        );
    }

    #[test]
    fn replicated_weapon_archetype_resolves_viewmodel_without_weapon_entity() {
        let descriptors = vec![weapon_viewmodel_descriptor(
            "reference_pistol",
            Some("models/pistol/view.gltf"),
            Some(WeaponPlacementDescriptor {
                offset: postretro_foundation::PlacementOffset {
                    right: 0.1,
                    up: 0.2,
                    forward: 0.3,
                },
                rotation: postretro_foundation::PlacementRotation::default(),
            }),
        )];
        assert_eq!(
            viewmodel_asset_for_archetype("reference_pistol", &descriptors),
            Some((
                "models/pistol/view.gltf",
                Some(WeaponPlacementDescriptor {
                    offset: postretro_foundation::PlacementOffset {
                        right: 0.1,
                        up: 0.2,
                        forward: 0.3,
                    },
                    rotation: postretro_foundation::PlacementRotation::default(),
                }),
            ))
        );
        assert!(viewmodel_asset_for_archetype("missing", &descriptors).is_none());
        assert!(
            viewmodel_asset_for_archetype(
                "reference_pistol",
                &[weapon_viewmodel_descriptor("reference_pistol", None, None)],
            )
            .is_none()
        );
    }
}
