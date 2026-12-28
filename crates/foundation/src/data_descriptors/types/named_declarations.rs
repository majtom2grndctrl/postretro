// The warn-and-drop rule of a manifest list whose entries are known by name.
// See: context/lib/scripting.md §2

use super::particles::{ENGINE_NAME_PREFIX, MAX_PARTICLE_NAME_BYTES};
use crate::data_descriptors::DescriptorError;

/// Keep the good entries of `list` in authored order. Each bad one is dropped
/// alone, with a warning naming its key path: a shape error, a name that is
/// empty, too long or the engine's, a failure of `validate`, or a name an
/// earlier entry took. `noun` says what an entry is.
pub(super) fn keep_named<T>(
    scope: &str,
    list: &str,
    noun: &str,
    entries: impl IntoIterator<Item = Result<T, DescriptorError>>,
    name_of: impl Fn(&T) -> &str,
    validate: impl Fn(&T) -> Result<(), String>,
) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();
    let mut places: Vec<usize> = Vec::new();
    for (index, entry) in entries.into_iter().enumerate() {
        let at = format!("{list}[{index}]");
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                // A shape error's reason already names its key path.
                let reason = match error {
                    DescriptorError::InvalidShape { reason } => reason,
                    other => other.to_string(),
                };
                log::warn!("[Scripting] {scope}: {at} is malformed and was skipped: {reason}");
                continue;
            }
        };
        let name = name_of(&entry);
        if let Err(reason) = check_name(name) {
            log::warn!("[Scripting] {scope}: {at}.name {reason}; the {noun} was rejected");
            continue;
        }
        if let Err(reason) = validate(&entry) {
            log::warn!("[Scripting] {scope}: {at}.{reason}; {noun} '{name}' was rejected");
            continue;
        }
        if let Some(earlier) = kept.iter().position(|other| name_of(other) == name) {
            log::warn!(
                "[Scripting] {scope}: {at}.name duplicates {noun} '{name}' declared at {list}[{}]; the first declaration stands",
                places[earlier],
            );
            continue;
        }
        kept.push(entry);
        places.push(index);
    }
    kept
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("must be a non-empty string".to_owned());
    }
    // A map's names are trimmed as they load, so a padded one is never found.
    if name.trim() != name {
        return Err(format!("'{name}' starts or ends with a space"));
    }
    if name.len() > MAX_PARTICLE_NAME_BYTES {
        return Err(format!(
            "must be at most {MAX_PARTICLE_NAME_BYTES} bytes, got {}",
            name.len()
        ));
    }
    if name.starts_with(ENGINE_NAME_PREFIX) {
        return Err(format!(
            "'{name}' starts with `{ENGINE_NAME_PREFIX}`, which is the engine's own"
        ));
    }
    Ok(())
}
