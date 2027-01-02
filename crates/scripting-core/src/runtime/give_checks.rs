// Load checks of what an item gives: the handles and weapons its lists name,
// and the keys that only suit a weapon or only suit anything else.
// See: context/lib/items.md §2

use crate::data_descriptors::EntityTypeDescriptor;
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::resources::ResourceVocabulary;
use postretro_foundation::{Credits, GiveDescriptor, NumberOrIr};

/// Check `descriptor`'s touchable, naming the failing key path. `components`
/// is the authored path of the descriptor's components.
pub(super) fn check_touchable(
    components: &str,
    descriptor: &EntityTypeDescriptor,
    entities: &[EntityTypeDescriptor],
    defense: &DefenseVocabulary,
    resources: &ResourceVocabulary,
) -> Result<(), String> {
    let Some(touchable) = &descriptor.touchable else {
        return Ok(());
    };
    let path = format!("{components}.touchable");
    if descriptor.weapon.is_some() {
        if !touchable.gives.is_empty() {
            return Err(format!(
                "`{path}.gives` cannot stand beside `weapon`: a weapon gives itself"
            ));
        }
        if touchable.credits == Credits::Everyone {
            return Err(format!(
                "`{path}.credits` cannot be \"everyone\" beside `weapon`: one player takes the weapon"
            ));
        }
    } else {
        if touchable.if_owned.is_some() {
            return Err(format!(
                "`{path}.ifOwned` needs `weapon`: only a weapon can be owned already"
            ));
        }
        if touchable.dropped.is_some() {
            return Err(format!(
                "`{path}.dropped` needs `weapon`: only a weapon can be dropped"
            ));
        }
    }
    let lists = [
        ("gives", touchable.gives.as_slice()),
        ("ifOwned", touchable.if_owned.as_deref().unwrap_or_default()),
    ];
    for (key, list) in lists {
        check_give_references(&format!("{path}.{key}"), list, entities, defense, resources)?;
    }
    Ok(())
}

/// Check that each entry of a `gives` list names something registered, and warn
/// about one that could never give anything.
pub(super) fn check_give_references(
    path: &str,
    gives: &[GiveDescriptor],
    entities: &[EntityTypeDescriptor],
    defense: &DefenseVocabulary,
    resources: &ResourceVocabulary,
) -> Result<(), String> {
    for (index, entry) in gives.iter().enumerate() {
        let path = format!("{path}[{index}]");
        match entry {
            GiveDescriptor::Resource { resource, amount } => {
                resources.check_resource(&format!("{path}.resource"), resource)?;
                if let NumberOrIr::Literal(amount) = amount
                    && *amount > 0.0
                    && *amount < 1.0
                {
                    log::warn!(
                        "[Scripting] `{path}.amount` is {amount}, which gives nothing: a resource is given in whole units, rounded down"
                    );
                }
            }
            GiveDescriptor::Layer { layer, .. } => {
                defense.check_layer(&format!("{path}.layer"), layer)?;
            }
            GiveDescriptor::Weapon { weapon } => {
                let registered = entities
                    .iter()
                    .find(|entity| entity.canonical_name.as_deref() == Some(weapon));
                match registered {
                    Some(entity) if entity.weapon.is_some() => {}
                    Some(_) => {
                        return Err(format!("`{path}`: entity `{weapon}` is not a weapon"));
                    }
                    None => {
                        return Err(format!(
                            "`{path}`: weapon `{weapon}` is not registered in `defineMod({{ entities }})`"
                        ));
                    }
                }
            }
            // A slot is checked with the store schemas.
            GiveDescriptor::Health { .. } | GiveDescriptor::Slot { .. } => {}
        }
    }
    Ok(())
}
