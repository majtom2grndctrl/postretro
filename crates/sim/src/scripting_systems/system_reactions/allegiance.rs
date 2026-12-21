// Live allegiance writes: `setSentiment`, `adjustSentiment` and `setFriendlyFire`.
// Registered as system reactions; applied at the app's frame-end drain.
// See: context/lib/scripting.md §10.4 · context/lib/entity_model.md §Components (Allegiance)

use postretro_entities::{
    FactionRegistry, FriendlyFireDispatch, FriendlyFireRow, FriendlyFireRowDescriptor, ScriptCtx,
};
use postretro_scripting_core::data_descriptors::friendly_fire_row_from_json;
use postretro_scripting_core::reaction_registry::{
    ReactionError, SystemReactionCommand, SystemReactionRegistry,
};

const SET_FRIENDLY_FIRE: &str = "setFriendlyFire";

// These writes are consequential system reactions like `setState`, but they
// stay on the app-drain route even for trigger fires: the overlays are not a
// tick-context slot table, so the next tick is the first reader to see one.
pub(super) fn register_allegiance_primitives(registry: &mut SystemReactionRegistry) {
    registry.register("setSentiment", |args, queue| {
        let parsed: SetSentimentArgs =
            serde_json::from_value(args.clone()).map_err(|e| ReactionError::InvalidArgument {
                reason: format!("setSentiment: failed to deserialize args: {e}"),
            })?;
        if !parsed.value.is_finite() {
            return Err(ReactionError::InvalidArgument {
                reason: format!("setSentiment: value must be finite, got {}", parsed.value),
            });
        }
        queue.push(SystemReactionCommand::SetSentiment {
            from: parsed.from,
            to: parsed.to,
            value: parsed.value,
        });
        Ok(())
    });
    registry.register("adjustSentiment", |args, queue| {
        let parsed: AdjustSentimentArgs =
            serde_json::from_value(args.clone()).map_err(|e| ReactionError::InvalidArgument {
                reason: format!("adjustSentiment: failed to deserialize args: {e}"),
            })?;
        if !parsed.delta.is_finite() {
            return Err(ReactionError::InvalidArgument {
                reason: format!(
                    "adjustSentiment: delta must be finite, got {}",
                    parsed.delta
                ),
            });
        }
        queue.push(SystemReactionCommand::AdjustSentiment {
            from: parsed.from,
            to: parsed.to,
            delta: parsed.delta,
        });
        Ok(())
    });
    registry.register(SET_FRIENDLY_FIRE, |args, queue| {
        let (from, to, row) = parse_set_friendly_fire(args)
            .map_err(|reason| ReactionError::InvalidArgument { reason })?;
        queue.push(SystemReactionCommand::SetFriendlyFire { from, to, row });
        Ok(())
    });
}

/// `{ from, to, damage, knockback?, dispatch?, shots? }`: the manifest row's
/// keys with `from`/`to` for the pair. A malformed row or scale drops the
/// whole step here; names wait for the drain.
fn parse_set_friendly_fire(
    args: &serde_json::Value,
) -> Result<(String, String, FriendlyFireRowDescriptor), String> {
    let map = args
        .as_object()
        .ok_or_else(|| format!("{SET_FRIENDLY_FIRE}: args must be an object"))?;
    let name = |key: &str| match map.get(key) {
        Some(serde_json::Value::String(name)) => Ok(name.clone()),
        _ => Err(format!(
            "{SET_FRIENDLY_FIRE}: `{key}` must be a faction name"
        )),
    };
    let (from, to) = (name("from")?, name("to")?);
    let path = format!("{SET_FRIENDLY_FIRE} from `{from}` to `{to}`");
    let row = friendly_fire_row_from_json(map, &["from", "to"], &path)?;
    FriendlyFireRow::from_descriptor(&row).map_err(|error| format!("{path}: {error}"))?;
    Ok((from, to, row))
}

fn resolve_faction(factions: &FactionRegistry, role: &str, name: &str) -> Result<f32, String> {
    factions
        .resolve_name(name)
        .ok_or_else(|| format!("unknown {role} faction `{name}`"))
}

/// Apply one name-addressed live-sentiment write at the app's frame-end system
/// reaction drain. The authored registry remains immutable: resolve names and
/// the baseline while holding its read borrow, then mutate only the sparse
/// session overlay after that borrow has dropped.
fn apply_sentiment_write(
    script_ctx: &ScriptCtx,
    from: &str,
    to: &str,
    value: f32,
    is_adjustment: bool,
) -> Result<(), String> {
    if !value.is_finite() {
        return Err(format!(
            "{} value must be finite, got {value}",
            if is_adjustment {
                "adjustSentiment delta"
            } else {
                "setSentiment"
            }
        ));
    }

    let (from_index, to_index, baseline) = {
        let data_registry = script_ctx.data_registry.borrow();
        let factions = &data_registry.factions;
        let from_index = resolve_faction(factions, "from", from)?;
        let to_index = resolve_faction(factions, "to", to)?;
        let baseline = factions.sentiment(from_index, to_index);
        (from_index, to_index, baseline)
    };

    // The App drain owns the primary client-authority gate. Keep the writer itself
    // closed as well so focused callers cannot accidentally bypass that boundary.
    // This comes after reaction input validation, so a client still observes the
    // same invalid-value/unknown-faction rejection as the host.
    if !script_ctx.owner_slot_writes_enabled.get() {
        return Ok(());
    }

    let mut overlay = script_ctx.faction_sentiment.borrow_mut();
    if is_adjustment {
        overlay
            .adjust(from_index, to_index, value, baseline)
            .map_err(|error| error.to_string())?;
    } else {
        overlay
            .set(from_index, to_index, value, baseline)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Apply an absolute live-sentiment write queued by `setSentiment`.
pub fn apply_set_sentiment(
    script_ctx: &ScriptCtx,
    from: &str,
    to: &str,
    value: f32,
) -> Result<(), String> {
    apply_sentiment_write(script_ctx, from, to, value, false)
}

/// Apply a relative live-sentiment write queued by `adjustSentiment`.
pub fn apply_adjust_sentiment(
    script_ctx: &ScriptCtx,
    from: &str,
    to: &str,
    delta: f32,
) -> Result<(), String> {
    apply_sentiment_write(script_ctx, from, to, delta, true)
}

/// Apply a live friendly-fire write queued by `setFriendlyFire`. Names and
/// `dispatch` types resolve against the committed content, and the host-only
/// gate closes after them, as for sentiment. A row equal to the pair's table
/// row leaves no override.
pub fn apply_set_friendly_fire(
    script_ctx: &ScriptCtx,
    from: &str,
    to: &str,
    row: &FriendlyFireRowDescriptor,
) -> Result<(), String> {
    let row = FriendlyFireRow::from_descriptor(row)?;
    let (from_index, to_index, baseline) = {
        let data_registry = script_ctx.data_registry.borrow();
        let factions = &data_registry.factions;
        let from_index = resolve_faction(factions, "from", from)?;
        let to_index = resolve_faction(factions, "to", to)?;
        if let FriendlyFireDispatch::Types(names) = row.dispatch()
            && let Some(missing) = names
                .iter()
                .find(|name| data_registry.defense.type_index(name).is_none())
        {
            return Err(format!(
                "`dispatch` names damage type `{missing}`, which the mod does not declare"
            ));
        }
        let baseline = factions.friendly_fire_row(from_index, to_index).clone();
        (from_index, to_index, baseline)
    };
    if !script_ctx.owner_slot_writes_enabled.get() {
        return Ok(());
    }
    script_ctx
        .friendly_fire
        .borrow_mut()
        .set(from_index, to_index, row, &baseline)
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetSentimentArgs {
    from: String,
    to: String,
    value: f32,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdjustSentimentArgs {
    from: String,
    to: String,
    delta: f32,
}
