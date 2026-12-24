// Weapon speed descriptor: the wielder's multipliers on its weapons' switch
// and reload durations, authored on an entity's `components.weaponSpeed` block.
// See: context/lib/entity_model.md §Components

use serde::{Deserialize, Serialize};

use super::health::check_parameter;
use crate::data_descriptors::{DescriptorError, NumberOrIr};

/// The speeds a weapon can run at: a literal outside it fails load, and an
/// expression's result clamps to it. The lower bound keeps a duration finite.
pub const WEAPON_SPEED_RANGE: (f32, f32) = (0.1, 10.0);

/// How fast this entity handles whatever weapon it wields. Each entry is a
/// literal or a Number expression over the entity's own values, and divides
/// the weapon's authored duration: 1.25 is 25% faster. An omitted entry is 1.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WeaponSpeedDescriptor {
    /// Scales `lowerMs` and `raiseMs` alike.
    #[serde(default)]
    pub switch: Option<NumberOrIr>,
    /// Scales `reloadMs`.
    #[serde(default)]
    pub reload: Option<NumberOrIr>,
}

impl WeaponSpeedDescriptor {
    /// Every entry the block may author, with its key path.
    pub fn entries(&self) -> [(&'static str, Option<&NumberOrIr>); 2] {
        [
            ("components.weaponSpeed.switch", self.switch.as_ref()),
            ("components.weaponSpeed.reload", self.reload.as_ref()),
        ]
    }

    /// Validate what serde cannot: literal ranges and expression size caps.
    pub fn validate(self) -> Result<Self, DescriptorError> {
        for (path, entry) in self.entries() {
            if let Some(value) = entry {
                check_parameter(path, value, WEAPON_SPEED_RANGE)?;
            }
        }
        Ok(self)
    }
}
