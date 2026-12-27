// The engine's own `fists`, registered in every mod, and the weapon each
// player's quick melee may name.
// See: context/lib/scripting.md §2, §11

use postretro_entities::data_descriptors::{
    EntityTypeDescriptor, QuickMeleeChoice, descriptor_label, fists_entity,
};
use postretro_foundation::{FISTS_NAME, ResolutionMode, WeaponResource};

/// Add `fists` after the mod's own entities, then hold every player's
/// `quickMelee` against what the mod now registers. Every path that reads a
/// manifest runs this, so first load and reload register one set.
pub(crate) fn register_engine_weapons(
    entities: &mut Vec<EntityTypeDescriptor>,
    faction_names: &mut Vec<Option<String>>,
) -> Result<(), String> {
    let named_fists =
        |entity: &EntityTypeDescriptor| entity.canonical_name.as_deref() == Some(FISTS_NAME);
    if let Some(index) = entities.iter().position(named_fists) {
        return Err(format!(
            "`entities[{index}].canonicalName`: `{FISTS_NAME}` is the SDK's own weapon, which every mod has; a mod never lists it or names an entity after it"
        ));
    }
    entities.push(fists_entity());
    faction_names.push(None);
    check_quick_melee(entities)
}

fn check_quick_melee(entities: &[EntityTypeDescriptor]) -> Result<(), String> {
    for (index, player) in entities.iter().enumerate() {
        let Some(inventory) = &player.inventory else {
            continue;
        };
        let QuickMeleeChoice::Weapon(name) = &inventory.quick_melee else {
            continue;
        };
        // A later descriptor of one name replaces the earlier.
        let weapon = entities
            .iter()
            .rfind(|entity| entity.canonical_name.as_deref() == Some(name))
            .and_then(|entity| entity.weapon.as_ref());
        let reason = match weapon {
            None => "names no weapon this mod lists in `entities`",
            Some(weapon) if weapon.resolution != ResolutionMode::Melee => {
                "must be a melee weapon: its `components.weapon.resolution` is not `melee`"
            }
            Some(weapon) if matches!(weapon.resource, Some(WeaponResource::Ammo(_))) => {
                "may hold no `ammo` resource, since nothing reloads it"
            }
            Some(_) => continue,
        };
        return Err(format!(
            "{}: `entities[{index}].components.inventory.quickMelee`: `{name}` {reason}",
            descriptor_label(player.canonical_name.as_deref()),
        ));
    }
    Ok(())
}
