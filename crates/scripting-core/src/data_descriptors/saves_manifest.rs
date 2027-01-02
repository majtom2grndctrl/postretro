// VM-agnostic resolution of the manifest's `saves` block, shared by the
// QuickJS and Luau drains so both runtimes clamp and warn identically. The
// drains only classify raw VM values into `AuthoredValue`; every rule and
// warning lives here. A bad slot count never rejects the manifest; an unknown
// key or `onQuit` does, since the engine would do what the author did not ask
// for.
// See: context/lib/scripting.md §5 (Durable State Store)

use super::DescriptorError;
use super::input_block::AuthoredValue;
use crate::runtime::{MAX_CHARACTER_SLOTS, MAX_RUN_SLOTS, OnQuit, SaveSlotCounts, SavesManifest};

/// Resolve the authored `saves` block. A block that gives neither count keeps
/// the one automatic character and run, as having none does. A value that is
/// not an object warns and uses one slot of each kind, since the author did
/// declare a block.
pub(crate) fn resolve_saves(
    scope: &str,
    raw: AuthoredValue,
) -> Result<SavesManifest, DescriptorError> {
    if matches!(raw, AuthoredValue::Absent) {
        return Ok(SavesManifest::default());
    }
    let Some(entries) = raw.into_entries() else {
        log::warn!(
            "[Scripting] {scope}: `saves` must be an object with `characterSlots`, `runSlots` or `onQuit`; using 1 slot of each kind"
        );
        return Ok(SavesManifest::with_slots(1, 1));
    };
    let mut character_slots = AuthoredValue::Absent;
    let mut run_slots = AuthoredValue::Absent;
    let mut on_quit = AuthoredValue::Absent;
    for (key, value) in entries {
        match key.as_str() {
            "characterSlots" => character_slots = value,
            "runSlots" => run_slots = value,
            "onQuit" => on_quit = value,
            _ => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`saves.{key}` is not a key of this block; expected `characterSlots`, `runSlots` or `onQuit`"
                    ),
                });
            }
        }
    }
    let characters = resolve_slot_count(
        scope,
        "characterSlots",
        character_slots,
        MAX_CHARACTER_SLOTS,
    );
    let runs = resolve_slot_count(scope, "runSlots", run_slots, MAX_RUN_SLOTS);
    let slots = (characters.is_some() || runs.is_some()).then(|| SaveSlotCounts {
        characters: characters.unwrap_or(1),
        runs: runs.unwrap_or(1),
    });
    Ok(SavesManifest {
        slots,
        on_quit: resolve_on_quit(on_quit)?,
    })
}

fn resolve_on_quit(raw: AuthoredValue) -> Result<OnQuit, DescriptorError> {
    let found = match raw {
        AuthoredValue::Absent => return Ok(OnQuit::default()),
        AuthoredValue::String(rule) => match rule.as_str() {
            "keep" => return Ok(OnQuit::Keep),
            "revert" => return Ok(OnQuit::Revert),
            _ => format!("`{rule}`"),
        },
        _ => "a value that is not text".to_owned(),
    };
    Err(DescriptorError::InvalidShape {
        reason: format!("`saves.onQuit` must be `keep` or `revert`, found {found}"),
    })
}

/// One slot count: a whole number of at least 1, clamped to `cap` with a
/// warning. Non-numeric, fractional or below 1 warns and uses 1; `None` when
/// the block leaves it out.
fn resolve_slot_count(scope: &str, field: &str, raw: AuthoredValue, cap: usize) -> Option<usize> {
    let count = match raw {
        AuthoredValue::Number(count)
            if count.is_finite() && count.fract() == 0.0 && count >= 1.0 =>
        {
            count
        }
        AuthoredValue::Absent => return None,
        _ => {
            log::warn!(
                "[Scripting] {scope}: `saves.{field}` must be a whole number of at least 1; using 1"
            );
            return Some(1);
        }
    };
    if count > cap as f64 {
        log::warn!(
            "[Scripting] {scope}: `saves.{field}` {count} is above the engine cap of {cap}; clamping to {cap}"
        );
        return Some(cap);
    }
    Some(count as usize)
}
