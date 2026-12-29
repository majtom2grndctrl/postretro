// Quick-melee instances a pawn carries: one for each weapon that the pawn itself
// or a weapon it carries names, kept in step with what names them.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::components::inventory::{
    HandQuickMelee, Inventory, WIELDABLE_SLOT_CAPACITY,
};
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::registry::{
    ComponentKind, EntityId, EntityRegistry, RegistryError, Transform,
};
use postretro_foundation::QuickMeleeChoice;
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

use super::super::MapEntity;
use super::super::data_archetype::find_descriptor;
use super::spawn_owned_weapon;

/// The pawn's own quick-melee weapon, as [`settle_quick_melee`] is to leave it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum OwnQuickMelee<'a> {
    /// Whatever it is.
    Kept,
    /// The one of this name, or none.
    Named(Option<&'a str>),
}

/// What each wieldable slot's weapon names for quick melee. `None` reads as one that
/// names nothing.
pub(crate) type HandChoices<'a> = [Option<&'a QuickMeleeChoice>; WIELDABLE_SLOT_CAPACITY];

/// Replace `pawn`'s inventory, and despawn each quick weapon that nothing in the new
/// one names any more. Such a weapon is nowhere else to be found.
pub(crate) fn replace_inventory(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    inventory: Inventory,
) -> Result<(), RegistryError> {
    let before = registry.get_component::<Inventory>(pawn).ok().cloned();
    registry.set_component(pawn, inventory.clone())?;
    for weapon in before.iter().flat_map(Inventory::quick_weapons) {
        if !inventory.carries(weapon) {
            let _ = registry.despawn(weapon);
        }
    }
    Ok(())
}

/// Give `pawn` one instance of every weapon that it or a weapon it carries names for
/// quick melee, and no other. An instance of a name still in use stays, whatever it is
/// in the middle of and whichever weapon named it before. One that nothing names any more
/// goes, with its recovery, heat and cell.
pub(crate) fn settle_quick_melee<'a>(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    descriptors: &[EntityTypeDescriptor],
    own: OwnQuickMelee<'a>,
    choices: HandChoices<'a>,
) {
    let Ok(before) = registry.get_component::<Inventory>(pawn).cloned() else {
        return;
    };
    let mut after = before.clone();
    // Looked up once a name, so a weapon that cannot be had warns once.
    let mut found: Vec<(&str, Option<EntityId>)> = Vec::new();
    let mut instance = |registry: &mut EntityRegistry, name: &'a str| {
        if let Some((_, weapon)) = found.iter().find(|(known, _)| *known == name) {
            return *weapon;
        }
        let weapon = before
            .quick_weapons()
            .find(|&weapon| is_named(registry, weapon, name))
            .or_else(|| spawn_quick_weapon(registry, pawn, descriptors, name));
        found.push((name, weapon));
        weapon
    };
    if let OwnQuickMelee::Named(name) = own {
        after.own_quick_melee = name.and_then(|name| instance(registry, name));
    }
    for (slot, choice) in choices.into_iter().enumerate() {
        after.hand_quick_melee[slot] = match (before.wieldables[slot], choice) {
            (None, _) => HandQuickMelee::Unresolved,
            (Some(_), None | Some(QuickMeleeChoice::Omitted)) => HandQuickMelee::Pawns,
            (Some(_), Some(QuickMeleeChoice::Off)) => HandQuickMelee::Off,
            // A weapon this machine cannot make swings nothing here.
            (Some(_), Some(QuickMeleeChoice::Weapon(name))) => {
                instance(registry, name).map_or(HandQuickMelee::Off, HandQuickMelee::Weapon)
            }
        };
    }
    if after != before && replace_inventory(registry, pawn, after.clone()).is_err() {
        for weapon in after.quick_weapons().filter(|&it| !before.carries(it)) {
            let _ = registry.despawn(weapon);
        }
    }
}

/// [`settle_quick_melee`] by what the carried weapons' own descriptors name.
pub(super) fn settle_from_descriptors(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    descriptors: &[EntityTypeDescriptor],
    own: OwnQuickMelee<'_>,
) {
    let Ok(inventory) = registry.get_component::<Inventory>(pawn) else {
        return;
    };
    let choices = inventory.wieldables.map(|weapon| {
        let provenance = registry
            .get_component::<DescriptorProvenance>(weapon?)
            .ok()?;
        let descriptor = find_descriptor(descriptors, &provenance.canonical_name)?;
        Some(&descriptor.weapon.as_ref()?.quick_melee)
    });
    settle_quick_melee(registry, pawn, descriptors, own, choices);
}

/// Look up what each weapon picked up since the last call names for quick melee. Call
/// after whatever may hand a pawn a weapon; it allocates only when one was.
pub(crate) fn settle_picked_up(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
) {
    let pawns: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::Inventory)
        .map(|(pawn, _)| pawn)
        .filter(|&pawn| {
            registry
                .get_component::<Inventory>(pawn)
                .is_ok_and(Inventory::has_unresolved_quick_melee)
        })
        .collect();
    for pawn in pawns {
        settle_from_descriptors(registry, pawn, descriptors, OwnQuickMelee::Kept);
    }
}

/// Give each pawn the quick-melee weapons that its own descriptor and its weapons'
/// name now, after a mod reload. The ten wieldables stay what the player carries.
pub fn refresh_quick_melee(registry: &mut EntityRegistry, descriptors: &[EntityTypeDescriptor]) {
    let pawns: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::Inventory)
        .map(|(pawn, _)| pawn)
        .collect();
    for pawn in pawns {
        let player = registry
            .get_component::<DescriptorProvenance>(pawn)
            .ok()
            .and_then(|provenance| find_descriptor(descriptors, &provenance.canonical_name));
        let own = player.map_or(OwnQuickMelee::Kept, |player| {
            let inventory = player.inventory.as_ref();
            OwnQuickMelee::Named(inventory.and_then(|inventory| inventory.quick_melee_weapon()))
        });
        settle_from_descriptors(registry, pawn, descriptors, own);
    }
}

fn is_named(registry: &EntityRegistry, weapon: EntityId, name: &str) -> bool {
    registry
        .get_component::<DescriptorProvenance>(weapon)
        .is_ok_and(|provenance| provenance.canonical_name == name)
}

fn spawn_quick_weapon(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    descriptors: &[EntityTypeDescriptor],
    canonical_name: &str,
) -> Option<EntityId> {
    let placement = MapEntity {
        map_ordinal: None,
        classname: canonical_name.to_string(),
        origin: registry
            .get_component::<Transform>(pawn)
            .map_or(glam::Vec3::ZERO, |transform| transform.position),
        angles: glam::Vec3::ZERO,
        key_values: Default::default(),
        tags: vec![],
    };
    let (weapon, _) = spawn_owned_weapon(
        registry,
        &placement,
        descriptors,
        canonical_name,
        "quick melee",
    )?;
    Some(weapon)
}
