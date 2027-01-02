// Data-context descriptors: Luau `triggerEvents` drains for the level script
// (volume-keyed) and the mod manifest (tag-keyed). Mirrors
// `js/trigger_events.rs`.
// See: context/lib/scripting.md §12 (Per-member sources)

use super::super::trigger_events::{
    TriggerEventEntry, item_event, level_trigger_event, mod_trigger_event, seam_event,
    trigger_event_key_shape,
};
use super::super::*;
use postretro_entities::data_descriptors::VolumeTriggerEventDescriptor;

/// Drain a level script's `triggerEvents`. Mirrors
/// [`drain_level_trigger_events_js`].
pub fn drain_level_trigger_events_lua(
    table: &Table,
    scope: &str,
) -> Result<Vec<VolumeTriggerEventDescriptor>, DescriptorError> {
    Ok(trigger_event_entries_lua(table, scope)?
        .into_iter()
        .filter_map(|(i, entry)| level_trigger_event(entry, i, scope))
        .collect())
}

/// Drain the mod manifest's `triggerEvents`. Mirrors
/// [`drain_mod_trigger_events_js`].
pub fn drain_mod_trigger_events_lua(
    table: &Table,
    scope: &str,
) -> Result<Vec<TriggerEventDescriptor>, DescriptorError> {
    Ok(trigger_event_entries_lua(table, scope)?
        .into_iter()
        .filter_map(|(i, entry)| mod_trigger_event(entry, i, scope))
        .collect())
}

fn trigger_event_entries_lua(
    table: &Table,
    scope: &str,
) -> Result<Vec<(i64, TriggerEventEntry)>, DescriptorError> {
    let Some(arr) = optional_manifest_array_lua(table, "triggerEvents", scope)? else {
        return Ok(Vec::new());
    };
    let len = validate_dense_lua_array(&arr, "`triggerEvents` field")?;
    let mut out = Vec::with_capacity(len);
    for slot in 1..=(len as i64) {
        let item: LuaValue = arr.get(slot).map_err(lua_err)?;
        // Diagnostics count entries from 0, matching the QuickJS drain.
        let i = slot - 1;
        match trigger_event_from_lua(item, i, scope) {
            Ok(Some(entry)) => out.push((i, entry)),
            Ok(None) => {}
            Err(e) => log::warn!(
                "[Scripting] {scope}: triggerEvents[{i}] is malformed and was skipped: {e}"
            ),
        }
    }
    Ok(out)
}

/// Parse one `triggerEvents` entry in either form. `Ok(None)` means the entry
/// parsed but its `event` is unrecognized (already logged); a malformed entry
/// returns `Err` for the caller to log and skip.
fn trigger_event_from_lua(
    value: LuaValue,
    i: i64,
    scope: &str,
) -> Result<Option<TriggerEventEntry>, DescriptorError> {
    let item = lua_table(value, "trigger-event entry")?;
    let event = get_required_string_lua(&item, "event")?;
    if !matches!(event.as_str(), "enter" | "exit") {
        log::warn!(
            "[Scripting] {scope}: triggerEvents[{i}] has unknown event `{event}` and was skipped"
        );
        return Ok(None);
    }
    let has_trigger = item.contains_key("trigger").map_err(lua_err)?;
    trigger_event_key_shape(has_trigger, item.contains_key("tag").map_err(lua_err)?)?;
    let fire = string_array_from_lua(&item, "fire")?;
    if has_trigger {
        return Ok(Some(TriggerEventEntry::Volume(
            VolumeTriggerEventDescriptor {
                trigger: EntityId::from_raw(get_required_u32_lua(&item, "trigger")?),
                event,
                fire,
            },
        )));
    }
    Ok(Some(TriggerEventEntry::Tag(TriggerEventDescriptor {
        tag: get_required_string_lua(&item, "tag")?,
        event,
        fire,
        levels: string_array_from_lua(&item, "levels")?,
    })))
}

/// Luau twin of the level-only teleporter-event drain.
pub fn drain_level_teleport_events_lua(
    table: &Table,
    scope: &str,
) -> Result<Vec<TeleportEventDescriptor>, DescriptorError> {
    let Some(arr) = optional_manifest_array_lua(table, "teleportEvents", scope)? else {
        return Ok(Vec::new());
    };
    let len = validate_dense_lua_array(&arr, "`teleportEvents` field")?;
    let mut events = Vec::with_capacity(len);
    for i in 0..len {
        let parsed = (|| -> Result<TeleportEventDescriptor, DescriptorError> {
            let item = lua_table(
                arr.get::<LuaValue>(i + 1).map_err(lua_err)?,
                "teleport-event entry",
            )?;
            if item.contains_key("tag").map_err(lua_err)?
                || item.contains_key("levels").map_err(lua_err)?
            {
                return Err(DescriptorError::InvalidShape { reason: "teleportEvents accepts only level teleporter member ids, without tag or levels".into() });
            }
            let event = get_required_string_lua(&item, "event")?;
            if event != "teleport" {
                return Err(DescriptorError::InvalidShape {
                    reason: format!("unknown teleport event `{event}`"),
                });
            }
            Ok(TeleportEventDescriptor {
                teleporter: EntityId::from_raw(get_required_u32_lua(&item, "teleporter")?),
                event,
                fire: string_array_from_lua(&item, "fire")?,
            })
        })();
        match parsed {
            Ok(event) => events.push(event),
            Err(error) => log::warn!(
                "[Scripting] {scope}: teleportEvents[{i}] is malformed and was skipped: {error}"
            ),
        }
    }
    Ok(events)
}

/// Luau twin of the level-only seam-event drain.
pub fn drain_level_seam_events_lua(
    table: &Table,
    scope: &str,
) -> Result<Vec<SeamEventDescriptor>, DescriptorError> {
    let Some(arr) = optional_manifest_array_lua(table, "seamEvents", scope)? else {
        return Ok(Vec::new());
    };
    let len = validate_dense_lua_array(&arr, "`seamEvents` field")?;
    let mut events = Vec::with_capacity(len);
    for i in 0..len {
        let parsed = (|| -> Result<SeamEventDescriptor, DescriptorError> {
            let item = lua_table(
                arr.get::<LuaValue>(i + 1).map_err(lua_err)?,
                "seam-event entry",
            )?;
            if item.contains_key("tag").map_err(lua_err)?
                || item.contains_key("levels").map_err(lua_err)?
            {
                return Err(DescriptorError::InvalidShape {
                    reason: "seamEvents accepts only level seam member ids, without tag or levels"
                        .into(),
                });
            }
            let event = seam_event(&get_required_string_lua(&item, "event")?)?;
            Ok(SeamEventDescriptor {
                seam: EntityId::from_raw(get_required_u32_lua(&item, "seam")?),
                event,
                fire: string_array_from_lua(&item, "fire")?,
            })
        })();
        match parsed {
            Ok(event) => events.push(event),
            Err(error) => log::warn!(
                "[Scripting] {scope}: seamEvents[{i}] is malformed and was skipped: {error}"
            ),
        }
    }
    Ok(events)
}

/// Luau twin of the level-only item-event drain.
pub fn drain_level_item_events_lua(
    table: &Table,
    scope: &str,
) -> Result<Vec<ItemEventDescriptor>, DescriptorError> {
    let Some(arr) = optional_manifest_array_lua(table, "itemEvents", scope)? else {
        return Ok(Vec::new());
    };
    let len = validate_dense_lua_array(&arr, "`itemEvents` field")?;
    let mut events = Vec::with_capacity(len);
    for i in 0..len {
        let parsed = (|| -> Result<ItemEventDescriptor, DescriptorError> {
            let item = lua_table(
                arr.get::<LuaValue>(i + 1).map_err(lua_err)?,
                "item-event entry",
            )?;
            if item.contains_key("tag").map_err(lua_err)?
                || item.contains_key("levels").map_err(lua_err)?
            {
                return Err(DescriptorError::InvalidShape {
                    reason: "itemEvents accepts only item point member ids, without tag or levels"
                        .into(),
                });
            }
            item_event(&get_required_string_lua(&item, "event")?)?;
            Ok(ItemEventDescriptor {
                item_spawn: EntityId::from_raw(get_required_u32_lua(&item, "itemSpawn")?),
                fire: string_array_from_lua(&item, "fire")?,
            })
        })();
        match parsed {
            Ok(event) => events.push(event),
            Err(error) => log::warn!(
                "[Scripting] {scope}: itemEvents[{i}] is malformed and was skipped: {error}"
            ),
        }
    }
    Ok(events)
}
