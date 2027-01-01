// The engine's own `fists`, registered in every mod, and the weapon a
// player's or a weapon's quick melee may name.
// See: context/lib/scripting.md §2, §11

use postretro_entities::data_descriptors::{
    EntityTypeDescriptor, QuickMeleeChoice, descriptor_label, fists_entity,
};
use postretro_foundation::{FISTS_NAME, ResolutionMode};

/// Add `fists` after the mod's own entities, then hold every `quickMelee`
/// of a player or a weapon against what the mod now registers. Every path that reads a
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
    for (index, owner) in entities.iter().enumerate() {
        let of_player = owner.inventory.as_ref().map(|it| &it.quick_melee);
        let of_weapon = owner.weapon.as_ref().map(|it| &it.quick_melee);
        for (block, choice) in [("inventory", of_player), ("weapon", of_weapon)] {
            let Some(QuickMeleeChoice::Weapon(name)) = choice else {
                continue;
            };
            check_choice(entities, name).map_err(|reason| {
                format!(
                    "{}: `entities[{index}].components.{block}.quickMelee`: `{name}` {reason}",
                    descriptor_label(owner.canonical_name.as_deref()),
                )
            })?;
        }
    }
    Ok(())
}

/// Why quick melee may not swing the weapon `name`.
fn check_choice(entities: &[EntityTypeDescriptor], name: &str) -> Result<(), &'static str> {
    // A later descriptor of one name replaces the earlier.
    let weapon = entities
        .iter()
        .rfind(|entity| entity.canonical_name.as_deref() == Some(name))
        .and_then(|entity| entity.weapon.as_ref());
    match weapon {
        None => Err("names no weapon this mod lists in `entities`"),
        Some(weapon) if weapon.resolution != ResolutionMode::Melee => {
            Err("must be a melee weapon: its `components.weapon.resolution` is not `melee`")
        }
        Some(weapon)
            if weapon
                .ammo
                .as_ref()
                .is_some_and(|ammo| ammo.magazine.is_some()) =>
        {
            Err("may hold no `components.weapon.ammo.magazine`, since nothing reloads it")
        }
        Some(_) => Ok(()),
    }
}
