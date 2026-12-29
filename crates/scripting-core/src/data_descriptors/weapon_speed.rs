// `components.weaponSpeed` shape checks, shared by the QuickJS and Luau entity
// parsers so both runtimes accept and refuse the same values alike.
// See: context/lib/scripting.md §1 (parser twins) · context/lib/entity_model.md §Components

use postretro_entities::data_descriptors::descriptor_label;

use super::{DescriptorError, NumberOrIr, WeaponSpeedDescriptor, ir_node_from_json};

/// One entry as a VM read it. `null`, `undefined` and `nil` are omissions the
/// readers drop, so they never reach this.
pub(crate) enum RawSpeedEntry {
    Number(f64),
    /// An object or table, which only a runtime expression may be.
    Object(serde_json::Value),
    Other,
}

const ENTRIES: [&str; 3] = ["switch", "reload", "attack"];

/// Assemble the block, reading its entries in order through `read` one at a
/// time, so a refusal names the entry it is about. `keys` are the block's own
/// keys; one outside the vocabulary refuses the block.
pub(crate) fn weapon_speed_from_entries(
    mut keys: Vec<String>,
    mut read: impl FnMut(&str) -> Result<Option<RawSpeedEntry>, DescriptorError>,
) -> Result<WeaponSpeedDescriptor, DescriptorError> {
    // Sorted, so either VM reports the same first unknown key.
    keys.sort();
    if let Some(key) = keys.iter().find(|key| !ENTRIES.contains(&key.as_str())) {
        return Err(invalid(format!(
            "`components.weaponSpeed.{key}` is not a weapon speed entry; expected `switch`, `reload` or `attack`"
        )));
    }
    let mut entry = |key: &str| {
        let path = format!("components.weaponSpeed.{key}");
        match read(key).map_err(|error| at_path(&path, error))? {
            None => Ok(None),
            Some(RawSpeedEntry::Number(value)) => Ok(Some(NumberOrIr::Literal(value as f32))),
            Some(RawSpeedEntry::Object(json)) => {
                ir_node_from_json(json, &path).map(|node| Some(NumberOrIr::Ir(node)))
            }
            Some(RawSpeedEntry::Other) => Err(invalid(format!(
                "`{path}` must be a number or a runtime expression"
            ))),
        }
    };
    WeaponSpeedDescriptor {
        switch: entry("switch")?,
        reload: entry("reload")?,
        attack: entry("attack")?,
    }
    .validate()
}

pub(crate) fn weapon_speed_not_an_object() -> DescriptorError {
    invalid("`components.weaponSpeed` must be an object when supplied".to_string())
}

/// Locate a component parser's refusal by the descriptor it came from: the
/// weapon and weapon-speed parsers know only their own key paths. A descriptor
/// with no name locates nothing, so its refusal passes unchanged.
pub(crate) fn in_descriptor(
    canonical_name: Option<&str>,
    error: DescriptorError,
) -> DescriptorError {
    match error {
        DescriptorError::InvalidShape { reason } if canonical_name.is_some() => {
            invalid(format!("{}: {reason}", descriptor_label(canonical_name)))
        }
        other => other,
    }
}

/// Name the entry a VM conversion failed in, such as an expression that holds
/// a non-finite number: the bridge reports paths from the value it was given.
fn at_path(path: &str, error: DescriptorError) -> DescriptorError {
    match error {
        DescriptorError::InvalidShape { reason } => invalid(format!("`{path}`: {reason}")),
        other => other,
    }
}

fn invalid(reason: String) -> DescriptorError {
    DescriptorError::InvalidShape { reason }
}
