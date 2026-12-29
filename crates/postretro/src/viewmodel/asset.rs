// Which first-person model and authored placement each weapon in view draws.
// See: context/lib/entity_model.md §Components

use postretro_combat_model::TuningPayload;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry, EntityTypeDescriptor};
use postretro_foundation::{WeaponPlacementDescriptor, resolve_weapon_placement};

use crate::netcode::NetEndpoint;

/// A first-person model one frame draws.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DrawnViewmodel<'a> {
    /// The entity whose raw id seeds the model's animation phase.
    pub(crate) seed: EntityId,
    /// Canonical name of the weapon.
    pub(crate) weapon: &'a str,
    pub(crate) model: &'a str,
    pub(crate) placement: WeaponPlacementDescriptor,
}

/// What this session draws for `local_pawn` this frame, the weapon in hand first. A
/// connected client takes placements from the host, everyone else from local content.
/// `quick` is the quick-melee weapon while the view draws it
/// (`WeaponActions::swing_in_view`).
pub(crate) fn drawn_viewmodels<'a>(
    registry: &'a EntityRegistry,
    local_pawn: EntityId,
    content: &'a DataRegistry,
    endpoint: Option<&'a NetEndpoint>,
    quick: Option<EntityId>,
) -> [Option<DrawnViewmodel<'a>>; 2] {
    [
        hand_viewmodel(registry, local_pawn, content, endpoint),
        quick.and_then(|quick| quick_viewmodel(registry, quick, content, endpoint)),
    ]
}

fn hand_viewmodel<'a>(
    registry: &'a EntityRegistry,
    local_pawn: EntityId,
    content: &'a DataRegistry,
    endpoint: Option<&'a NetEndpoint>,
) -> Option<DrawnViewmodel<'a>> {
    match endpoint {
        Some(NetEndpoint::Client {
            replication,
            tuning,
            ..
        }) => client_viewmodel(
            registry,
            local_pawn,
            &content.entities,
            tuning.as_deref(),
            replication.local_active_weapon_archetype(),
        ),
        _ => host_viewmodel(registry, local_pawn, content),
    }
}

/// The quick-melee weapon in its own placement, over the peer's own choice of model.
fn quick_viewmodel<'a>(
    registry: &'a EntityRegistry,
    quick: EntityId,
    content: &'a DataRegistry,
    endpoint: Option<&NetEndpoint>,
) -> Option<DrawnViewmodel<'a>> {
    let weapon = weapon_archetype(registry, quick)?;
    let (model, placement) = viewmodel_asset_for_archetype(weapon, &content.entities)?;
    let placement = match endpoint {
        Some(NetEndpoint::Client { tuning, .. }) => {
            tuning.as_deref()?.placement_for_archetype(weapon)?.clone()
        }
        _ => resolve_weapon_placement(
            content.default_weapon_placement.as_ref(),
            None,
            placement.as_ref(),
            None,
        ),
    };
    Some(DrawnViewmodel {
        seed: quick,
        weapon,
        model,
        placement,
    })
}

/// What a host or single-player session draws: the active weapon, placed by
/// local content.
fn host_viewmodel<'a>(
    registry: &'a EntityRegistry,
    local_pawn: EntityId,
    content: &'a DataRegistry,
) -> Option<DrawnViewmodel<'a>> {
    let (weapon, model, placement, _) =
        local_viewmodel_asset(registry, local_pawn, &content.entities)?;
    Some(DrawnViewmodel {
        seed: weapon,
        weapon: weapon_archetype(registry, weapon)?,
        model,
        placement: resolve_weapon_placement(
            content.default_weapon_placement.as_ref(),
            None,
            placement.as_ref(),
            None,
        ),
    })
}

/// What a connected client draws: a local model, always placed by host tuning.
///
/// The archetype the host replicates stands in only until the local inventory
/// holds an active weapon. After that it trails the client's own switch by a
/// round trip, so a weapon with no `viewmodel` draws nothing, as on a host,
/// rather than the weapon just put away.
fn client_viewmodel<'a>(
    registry: &'a EntityRegistry,
    local_pawn: EntityId,
    descriptors: &'a [EntityTypeDescriptor],
    tuning: Option<&TuningPayload>,
    replicated_archetype: Option<&'a str>,
) -> Option<DrawnViewmodel<'a>> {
    let holds_weapon = registry
        .get_component::<Inventory>(local_pawn)
        .is_ok_and(|inventory| inventory.active_wieldable().is_some());
    if holds_weapon {
        let (weapon, model, _, active_slot) =
            local_viewmodel_asset(registry, local_pawn, descriptors)?;
        return Some(DrawnViewmodel {
            seed: weapon,
            weapon: weapon_archetype(registry, weapon)?,
            model,
            placement: tuning?.placement_for_slot(active_slot)?.clone(),
        });
    }
    let archetype = replicated_archetype?;
    let (model, _) = viewmodel_asset_for_archetype(archetype, descriptors)?;
    Some(DrawnViewmodel {
        seed: local_pawn,
        weapon: archetype,
        model,
        placement: tuning?.placement_for_archetype(archetype)?.clone(),
    })
}

/// Resolve a local first-person asset strictly through the pawn's live weapon
/// ownership relationship. Model selection remains local descriptor content;
/// connected-client placement is replaced with host tuning at the caller.
fn local_viewmodel_asset<'a>(
    registry: &EntityRegistry,
    local_pawn: EntityId,
    descriptors: &'a [EntityTypeDescriptor],
) -> Option<(EntityId, &'a str, Option<WeaponPlacementDescriptor>, usize)> {
    let inventory = registry.get_component::<Inventory>(local_pawn).ok()?;
    let active_slot = inventory.active_slot;
    let weapon = inventory.active_wieldable()?;
    let archetype = weapon_archetype(registry, weapon)?;
    let (viewmodel, placement) = viewmodel_asset_for_archetype(archetype, descriptors)?;
    Some((weapon, viewmodel, placement, active_slot))
}

/// The canonical archetype a weapon entity was spawned from.
fn weapon_archetype(registry: &EntityRegistry, weapon: EntityId) -> Option<&str> {
    registry
        .get_component::<DescriptorProvenance>(weapon)
        .ok()
        .map(|provenance| provenance.canonical_name.as_str())
}

/// Resolve optional first-person presentation from a shared weapon archetype.
/// It needs no weapon entity, so a connected client can use it before its
/// inventory exists.
fn viewmodel_asset_for_archetype<'a>(
    archetype: &str,
    descriptors: &'a [EntityTypeDescriptor],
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

    /// A pawn holding `pistol` and `bare`, the second with no viewmodel, the
    /// first active.
    fn armed_pawn(
        host: &[EntityTypeDescriptor],
    ) -> (EntityRegistry, EntityId, [EntityId; 2], TuningPayload) {
        use postretro_entities::Transform;
        use postretro_entities::components::weapon::WeaponComponent;
        use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let mut inventory = Inventory::default();
        let weapons = [0, 1].map(|slot| {
            let weapon = registry.spawn(Transform::default());
            let descriptor = &host[slot];
            registry
                .set_component(
                    weapon,
                    WeaponComponent::from_descriptor(descriptor.weapon.as_ref().unwrap()),
                )
                .unwrap();
            registry
                .set_component(
                    weapon,
                    DescriptorProvenance {
                        canonical_name: descriptor.canonical_name.clone().unwrap(),
                        owned_components: Default::default(),
                        map_overrides: Default::default(),
                        spawn_path: DescriptorSpawnPath::DefaultWeapon,
                    },
                )
                .unwrap();
            inventory.wieldables[slot] = Some(weapon);
            weapon
        });
        registry.set_component(pawn, inventory).unwrap();
        let tuning = crate::netcode::tuning_payload_for_pawn(
            &registry,
            pawn,
            host,
            None,
            &postretro_combat_model::EnvironmentTuning {
                level_gravity: 0.0,
                fluids: Default::default(),
                status_names: Vec::new(),
            },
            &[],
            0,
        );
        (registry, pawn, weapons, tuning)
    }

    #[test]
    fn client_viewmodel_falls_back_to_the_replicated_archetype_only_without_a_local_weapon() {
        let host_place = placement(0.4, -0.2, 0.7, 15.0);
        let host = [
            weapon_viewmodel_descriptor("pistol", Some("host.glb"), Some(host_place.clone())),
            weapon_viewmodel_descriptor("bare", None, None),
        ];
        let own = [
            weapon_viewmodel_descriptor(
                "pistol",
                Some("own.glb"),
                Some(placement(9.0, 9.0, 9.0, 0.0)),
            ),
            weapon_viewmodel_descriptor("bare", None, None),
        ];
        let (mut registry, pawn, weapons, tuning) = armed_pawn(&host);
        let draw = |registry: &EntityRegistry, replicated| {
            client_viewmodel(registry, pawn, &own, Some(&tuning), replicated)
                .map(|drawn| (drawn.seed, drawn.model.to_owned(), drawn.placement))
        };
        let pistol = |seed| Some((seed, "own.glb".to_owned(), host_place.clone()));

        assert_eq!(draw(&registry, None), pistol(weapons[0]));
        assert_eq!(
            client_viewmodel(&registry, pawn, &own, None, Some("pistol")),
            None,
            "nothing is placed before host tuning lands"
        );

        // Switched to the weapon with no viewmodel; the host still reports the
        // old one for a round trip.
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.active_slot = 1;
        registry.set_component(pawn, inventory.clone()).unwrap();
        assert_eq!(draw(&registry, Some("pistol")), None);
        let mut content = DataRegistry::new();
        content.entities = own.to_vec();
        assert_eq!(host_viewmodel(&registry, pawn, &content), None);

        // Before the inventory exists, and while it is empty, the replicated
        // archetype stands in.
        registry.set_component(pawn, Inventory::default()).unwrap();
        assert_eq!(draw(&registry, Some("pistol")), pistol(pawn));
        assert_eq!(draw(&registry, Some("bare")), None);
        assert_eq!(draw(&registry, None), None);

        inventory.active_slot = 0;
        registry.set_component(pawn, inventory).unwrap();
        let drawn = host_viewmodel(&registry, pawn, &content).unwrap();
        assert_eq!((drawn.seed, drawn.model), (weapons[0], "own.glb"));
        assert_eq!(drawn.placement, placement(9.0, 9.0, 9.0, 0.0));
    }
}
