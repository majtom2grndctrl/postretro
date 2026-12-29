// Checks of an action's `charge`, shared by the QuickJS and Luau weapon parsers
// so both runtimes reject the same values with the same diagnostics.
// See: context/lib/scripting.md §1 (parser twins) · context/lib/entity_model.md §Components

use postretro_foundation::CHARGE_INTERRUPT_SOURCES;

use super::strict_block::{invalid, open_listed};
use super::weapon_clips_block::{body_entry, view_entry, view_needs_viewmodel};
use super::{DescriptorError, RawValue};

/// The charge, a view, its `events`, and one event.
pub(crate) const CHARGE_BLOCK_DEPTH: u8 = 4;

const CHARGE_FIELDS: &[&str] = &["minMs", "fullMs", "interruptedBy", "view", "body"];

/// Judge the keys of the charge of the action at `action_path` (such as
/// `components.weapon.primary`), and its clips. Its times are the descriptor's own
/// check, and its interrupts are [`validate_charge_interrupts`]'s. `has_viewmodel` is
/// whether the weapon names the model that `view` takes its clip from.
pub(crate) fn check_charge(
    value: RawValue,
    action_path: &str,
    has_viewmodel: bool,
) -> Result<(), DescriptorError> {
    let path = format!("{action_path}.charge");
    let mut charge = open_listed(value, path, "charge field", CHARGE_FIELDS)?;
    if let Some((view, path)) = charge.take("view") {
        if !has_viewmodel {
            return Err(view_needs_viewmodel(&path));
        }
        view_entry(view, path)?;
    }
    if let Some((body, path)) = charge.take("body") {
        body_entry(body, path)?;
    }
    Ok(())
}

/// One `charge.interruptedBy` entry as a VM read it. `key` is `None` for a
/// Luau key that is not a string.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RawChargeInterrupt {
    pub key: Option<String>,
    pub value: RawInterruptValue,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum RawInterruptValue {
    /// `undefined` in JS; a Luau table never holds `nil`.
    Absent,
    Bool,
    /// Anything else, `null` included.
    Other,
}

/// Validate the entries of the `interruptedBy` map under `action_path` (such
/// as `components.weapon.primary`). The vocabulary is closed: an unknown
/// source names itself and the accepted ones. Entries are checked in key
/// order, so either VM reports the same first error.
pub(crate) fn validate_charge_interrupts(
    action_path: &str,
    mut entries: Vec<RawChargeInterrupt>,
) -> Result<(), DescriptorError> {
    let path = format!("{action_path}.charge.interruptedBy");
    let expected = CHARGE_INTERRUPT_SOURCES
        .iter()
        .map(|source| format!("`{source}`"))
        .collect::<Vec<_>>()
        .join(", ");
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    for entry in entries {
        let Some(key) = entry.key else {
            return Err(invalid(format!(
                "`{path}` keys must be interrupt source names; expected {expected}"
            )));
        };
        if !CHARGE_INTERRUPT_SOURCES.contains(&key.as_str()) {
            return Err(invalid(format!(
                "`{path}.{key}` is not a charge interrupt source; expected {expected}"
            )));
        }
        if entry.value == RawInterruptValue::Other {
            return Err(invalid(format!("`{path}.{key}` must be a boolean")));
        }
    }
    Ok(())
}
