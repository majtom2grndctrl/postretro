// `components.inventory`, shared by both entity readers.
// See: context/lib/scripting.md §1 (parser twins, Handles over strings)

use super::attack_mode_lowering::weapon_entity;
use super::{DescriptorError, InventoryDescriptor};
use serde_json::Value;

/// Read the block from either VM's JSON. `quickMelee` still holds the handle
/// the mod passed, so spreading one player's inventory into another's keeps
/// it; the loadout arrives lowered to names.
pub(crate) fn inventory_from_json(
    mut block: Value,
) -> Result<InventoryDescriptor, DescriptorError> {
    if let Some(choice) = block.get_mut("quickMelee") {
        let path = "components.inventory.quickMelee";
        match &*choice {
            Value::Object(weapon) => {
                let (name, _) = weapon_entity(weapon, path)?;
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
    }
    serde_json::from_value(block).map_err(|error| DescriptorError::InvalidShape {
        reason: format!("`components.inventory` invalid: {error}"),
    })
}
