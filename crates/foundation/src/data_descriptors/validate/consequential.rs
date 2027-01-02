// Pure-JSON payload checks for consequential player primitives and member verbs.
// See: context/lib/scripting.md §12 (Entity addressing)

use super::super::types::{START_ATTACK_POOL, STOP_ATTACK_POOL};
use super::foundation::validate_ascii_identifier;

/// The value a respawn step's non-finite `health` lowers to before JSON,
/// which cannot carry NaN or infinities. Zero is always invalid health, so
/// the authoritative drain warns and restores the pawn's maximum. The VM
/// converters and the build-time light pass both lower through this value,
/// so the two agree on which reactions survive load.
pub const INVALID_RESPAWN_HEALTH: i32 = 0;

/// Primitives whose `args` are fixed author-time payloads checked at load.
/// Downstream command dispatch assumes these checks ran.
pub fn is_consequential_primitive(primitive: &str) -> bool {
    matches!(
        primitive,
        "grantHealth"
            | "grantResource"
            | "takeResource"
            | "grantLayer"
            | "addSlot"
            | "setLifeState"
            | "respawn"
            | "transact"
    )
}

/// Validate a consequential primitive's, trap verb's or attack-pool verb's `args` at `site`
/// (`"primitive"`, `"sequence step 2"`). Every other primitive passes
/// unchecked. The reason names the reaction so the caller's skip or reject
/// points at it.
///
/// Both VM converters and the build-time light pass call this one check, so
/// a reaction the runtime drops for a bad sequence step reserves no light. A
/// bad primitive body is different: the runtime rejects the whole manifest,
/// while the light pass still reserves for that manifest's other reactions.
pub fn validate_consequential_args(
    reaction: &str,
    site: &str,
    primitive: &str,
    args: &serde_json::Value,
) -> Result<(), String> {
    match primitive {
        "startTrap" => {
            return validate_start_trap_args(args)
                .map_err(|detail| format!("reaction `{reaction}` {site}: {detail}"));
        }
        "fireTrap" | "stopTrap" | START_ATTACK_POOL | STOP_ATTACK_POOL => {
            return validate_no_args(primitive, args)
                .map_err(|detail| format!("reaction `{reaction}` {site}: {detail}"));
        }
        _ => {}
    }
    if !is_consequential_primitive(primitive) {
        return Ok(());
    }
    let fail = |detail: String| format!("reaction `{reaction}` {site}: {detail}");

    let object = args
        .as_object()
        .ok_or_else(|| fail(format!("`{primitive}` `args` must be an object")))?;
    if matches!(primitive, "setLifeState" | "respawn") {
        // Authors never write `args.state`: the SDK maps `setLifeState(name)`
        // and `respawn({ lifeState })` onto it, so name the authored spelling.
        let authored = if primitive == "respawn" {
            "the `lifeState` option"
        } else {
            "the state name"
        };
        let state = object.get("state");
        if primitive == "setLifeState" || state.is_some() {
            let name = state.and_then(serde_json::Value::as_str).ok_or_else(|| {
                fail(format!(
                    "`{primitive}` {authored} (`args.state`) must be a string identifier"
                ))
            })?;
            validate_ascii_identifier(&format!("{primitive}.args.state"), name)
                .map_err(|error| fail(format!("{error} ({authored})")))?;
        }
        // Respawn normalizes non-positive, non-finite or out-of-range health
        // at execution. Load-time validation checks the authored type only.
        if primitive == "respawn" && object.get("health").is_some_and(|value| !value.is_number()) {
            return Err(fail("`respawn` `args.health` must be a number".to_string()));
        }
        return Ok(());
    }
    if primitive == "transact" {
        // Whether a mod registers it is checked with the manifest, and for a
        // level script at install.
        let handle = object
            .get("transaction")
            .ok_or_else(|| fail("`transact` `args.transaction` is missing".to_string()))?;
        return crate::defense::HandleRef::from_json(handle)
            .and_then(|handle| handle.expect_transaction().map(drop))
            .map_err(|error| fail(format!("`transact` `args.transaction`: {error}")));
    }
    if primitive == "addSlot" {
        if object
            .get("slot")
            .and_then(serde_json::Value::as_str)
            .is_none()
        {
            return Err(fail("`addSlot` `args.slot` must be a string".to_string()));
        }
        return finite_f32(object.get("delta"))
            .map_err(|detail| fail(format!("`addSlot` `args.delta` {detail}")));
    }

    if primitive == "grantLayer" {
        // The layer reference itself is checked at install, where a bad one
        // (a bare string, a type handle, an unregistered name) drops only
        // this reaction. Here only the amount: none fills to capacity.
        if !object.contains_key("layer") {
            return Err(fail("`grantLayer` `args.layer` is missing".to_string()));
        }
        if let Some(amount) = object.get("amount") {
            finite_f32(Some(amount))
                .map_err(|detail| fail(format!("`grantLayer` `args.amount` {detail}")))?;
        }
        return Ok(());
    }
    finite_f32(object.get("amount"))
        .map_err(|detail| fail(format!("`{primitive}` `args.amount` {detail}")))?;
    if matches!(primitive, "grantResource" | "takeResource") {
        let Some(raw_resource) = object.get("resource") else {
            return Err(fail(format!("`{primitive}` `args.resource` is missing")));
        };
        let handle = crate::defense::HandleRef::from_json(raw_resource)
            .map_err(|error| fail(format!("`{primitive}` `args.resource`: {error}")))?;
        handle
            .expect_resource()
            .map_err(|error| fail(format!("`{primitive}` `args.resource`: {error}")))?;
    }
    Ok(())
}

/// A trap `start`'s per-run options: absent, or an object whose optional
/// `intervalMs` is finite and positive and whose optional `phaseMs` is finite
/// and non-negative. A literal outside that rejects the reaction at install, as
/// the same value on the map KVP leaves the trap inert.
fn validate_start_trap_args(args: &serde_json::Value) -> Result<(), String> {
    let object = match args {
        serde_json::Value::Null => return Ok(()),
        serde_json::Value::Object(object) => object,
        _ => return Err("`startTrap` `args` must be an object".to_string()),
    };
    for (key, positive) in [("intervalMs", true), ("phaseMs", false)] {
        let Some(value) = object.get(key) else {
            continue;
        };
        // Trap timing is f64 end to end, so any finite number is in range.
        let Some(number) = value.as_f64().filter(|number| number.is_finite()) else {
            return Err(format!("`startTrap` `args.{key}` must be a finite number"));
        };
        if positive && number <= 0.0 {
            return Err(format!(
                "`startTrap` `args.{key}` must be positive, got {number}"
            ));
        }
        if !positive && number < 0.0 {
            return Err(format!(
                "`startTrap` `args.{key}` must not be negative, got {number}"
            ));
        }
    }
    if let Some(unknown) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "intervalMs" | "phaseMs"))
    {
        return Err(format!(
            "`startTrap` `args.{unknown}` is not a trap start option"
        ));
    }
    Ok(())
}

/// `fireTrap`, `stopTrap` and the attack-pool verbs take no options: absent
/// `args` lowers to null or an empty object, and anything else is an
/// authoring mistake.
fn validate_no_args(primitive: &str, args: &serde_json::Value) -> Result<(), String> {
    let empty = match args {
        serde_json::Value::Null => true,
        serde_json::Value::Object(object) => object.is_empty(),
        _ => false,
    };
    if empty {
        Ok(())
    } else {
        Err(format!("`{primitive}` takes no `args`"))
    }
}

/// A payload number must be finite in f64 and still finite once narrowed to
/// the f32 the handlers store.
fn finite_f32(value: Option<&serde_json::Value>) -> Result<(), &'static str> {
    let Some(number) = value.and_then(serde_json::Value::as_f64) else {
        return Err("must be a finite number");
    };
    if !number.is_finite() || !(number as f32).is_finite() {
        return Err("must be a finite number representable as f32");
    }
    Ok(())
}

#[cfg(test)]
#[path = "consequential_life_state_tests.rs"]
mod life_state_tests;
