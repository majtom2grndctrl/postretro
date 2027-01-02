// `components.inventory`, and the `quickMelee` it shares with
// `components.weapon`, for both entity readers.
// See: context/lib/scripting.md §1 (parser twins, Handles over strings)

use super::attack_mode_lowering::weapon_entity;
use super::{DescriptorError, InventoryDescriptor};
use serde_json::Value;

/// Read the block from either VM's JSON. The loadout arrives lowered to names.
pub(crate) fn inventory_from_json(
    mut block: Value,
) -> Result<InventoryDescriptor, DescriptorError> {
    lower_quick_melee(&mut block, "components.inventory")?;
    // Luau's empty table converts to an empty object.
    if let Some(loadout) = block.get_mut("loadout")
        && loadout.as_object().is_some_and(serde_json::Map::is_empty)
    {
        *loadout = Value::Array(Vec::new());
    }
    let descriptor: InventoryDescriptor =
        serde_json::from_value(block).map_err(|error| DescriptorError::InvalidShape {
            reason: format!("`components.inventory` invalid: {error}"),
        })?;
    descriptor
        .validate_slots_literal()
        .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    Ok(descriptor)
}

/// Lower the `quickMelee` of the block at `path` to a name. It still holds the
/// handle the mod passed, so a block spread into another keeps it.
pub(crate) fn lower_quick_melee(block: &mut Value, path: &str) -> Result<(), DescriptorError> {
    let Some(choice) = block.get_mut("quickMelee") else {
        return Ok(());
    };
    let path = format!("{path}.quickMelee");
    match &*choice {
        Value::Object(weapon) => {
            let (name, _) = weapon_entity(weapon, &path)?;
            *choice = Value::String(name);
        }
        Value::String(name) => {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`{path}` must be a weapon's `defineEntity` value, not the name `{name}`"
                ),
            });
        }
        _ => {}
    }
    Ok(())
}
