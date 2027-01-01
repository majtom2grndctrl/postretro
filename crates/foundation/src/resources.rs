// Carried resource vocabulary: `defineResource({ max, refill })` declarations
// registered in `defineMod({ resources })`.
// See: context/lib/items.md §1 · context/lib/scripting.md §2, §5, §11

use serde::{Deserialize, Serialize};

use crate::data_descriptors::{AuthoredHandle, NumberOrIr};
use crate::defense::{declaration_entry, list_entries};

/// Maximum number of resources a mod may register in `defineMod({ resources })`.
pub const MAX_DECLARED_RESOURCES: usize = 256;

/// Carry limit when `defineResource` omits `max`.
pub const DEFAULT_RESOURCE_MAX: u32 = 250;

/// Largest exact whole number an `f32` engine reading represents (`2^24`).
pub const MAX_RESOURCE_LIMIT: u32 = 16_777_216;

/// Prefix of the owner-private player resource count slots.
pub const PLAYER_RESOURCE_SLOT_PREFIX: &str = "player.resource.";

/// Suffix of a player resource's limit slot.
pub const RESOURCE_MAX_SUFFIX: &str = ".max";

/// Optional self-refill policy of a resource (`refill: { perSecond, delayMs }`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceRefillDeclaration {
    pub per_second: NumberOrIr,
    #[serde(default = "default_refill_delay_ms")]
    pub delay_ms: NumberOrIr,
}

const fn default_refill_delay_ms() -> NumberOrIr {
    NumberOrIr::Literal(0.0)
}

/// One registered resource declaration in `defineMod({ resources })` order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDeclaration {
    pub name: String,
    pub max: NumberOrIr,
    pub refill: Option<ResourceRefillDeclaration>,
}

/// A mod's registered resource table, indexed by registration order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResourceVocabulary {
    pub resources: Vec<ResourceDeclaration>,
}

impl ResourceVocabulary {
    pub fn is_empty(&self) -> bool {
        self.resources.is_empty()
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.resources
            .iter()
            .position(|resource| resource.name == name)
    }

    pub fn get(&self, name: &str) -> Option<&ResourceDeclaration> {
        self.resources.iter().find(|resource| resource.name == name)
    }

    /// Literal `max` for `name` when registered with a literal limit, or
    /// [`DEFAULT_RESOURCE_MAX`] when `name` is unknown to an unconfigured test
    /// registry.
    pub fn resolved_literal_max(&self, name: &str) -> u32 {
        match self.get(name).map(|decl| &decl.max) {
            Some(NumberOrIr::Literal(max)) => clamp_resource_max(*max),
            Some(NumberOrIr::Ir(_)) | None => DEFAULT_RESOURCE_MAX,
        }
    }

    /// Check a resource handle reference at `path`: must be a resource handle
    /// registered in `defineMod({ resources })`. Returns its registration index.
    pub fn check_resource(&self, path: &str, handle: &AuthoredHandle) -> Result<usize, String> {
        let handle = handle.handle(path)?;
        let name = handle
            .expect_resource()
            .map_err(|error| format!("`{path}`: {error}"))?;
        self.index_of(name).ok_or_else(|| {
            format!("`{path}`: resource `{name}` is not registered in `defineMod({{ resources }})`")
        })
    }

    /// Parse the manifest's `resources` array (absent when `None`).
    /// Every failure names its key path.
    pub fn from_manifest(resources: Option<&serde_json::Value>) -> Result<Self, String> {
        let entries = list_entries("resources", resources)?;
        let mut vocabulary = ResourceVocabulary::default();
        for (index, entry) in entries.iter().enumerate() {
            let path = format!("resources[{index}]");
            if index >= MAX_DECLARED_RESOURCES {
                return Err(format!(
                    "`{path}`: at most {MAX_DECLARED_RESOURCES} resources may be registered"
                ));
            }
            let (name, object) = declaration_entry(&path, entry, "resource")?;
            for key in object.keys() {
                if !matches!(key.as_str(), "kind" | "name" | "max" | "refill") {
                    return Err(format!(
                        "`{path}.{key}`: `defineResource` takes no option `{key}`"
                    ));
                }
            }
            if vocabulary.index_of(&name).is_some() {
                return Err(format!("`{path}`: resource `{name}` is registered twice"));
            }
            let max = parse_resource_max(&format!("{path}.max"), object.get("max"))?;
            let refill = parse_resource_refill(&format!("{path}.refill"), object.get("refill"))?;
            vocabulary
                .resources
                .push(ResourceDeclaration { name, max, refill });
        }
        Ok(vocabulary)
    }
}

/// Clamp a finite evaluated or literal limit into `1..=MAX_RESOURCE_LIMIT`.
pub fn clamp_resource_max(value: f32) -> u32 {
    if !value.is_finite() {
        return DEFAULT_RESOURCE_MAX;
    }
    let floored = value.floor().clamp(1.0, MAX_RESOURCE_LIMIT as f32);
    floored as u32
}

fn parse_resource_max(path: &str, value: Option<&serde_json::Value>) -> Result<NumberOrIr, String> {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(NumberOrIr::Literal(DEFAULT_RESOURCE_MAX as f32));
    };
    if let Some(number) = value.as_number() {
        let raw = number
            .as_f64()
            .ok_or_else(|| format!("`{path}` must be a finite whole number"))?;
        if !raw.is_finite()
            || raw.fract() != 0.0
            || raw < 1.0
            || raw > f64::from(MAX_RESOURCE_LIMIT)
        {
            return Err(format!(
                "`{path}` must be a whole number in [1, {MAX_RESOURCE_LIMIT}], got {number}"
            ));
        }
        return Ok(NumberOrIr::Literal(raw as f32));
    }
    let parsed: NumberOrIr = serde_json::from_value(value.clone())
        .map_err(|error| format!("`{path}` must be a number or Number expression: {error}"))?;
    match &parsed {
        NumberOrIr::Literal(literal) => {
            if !literal.is_finite()
                || literal.fract() != 0.0
                || *literal < 1.0
                || *literal > MAX_RESOURCE_LIMIT as f32
            {
                return Err(format!(
                    "`{path}` must be a whole number in [1, {MAX_RESOURCE_LIMIT}], got {literal}"
                ));
            }
        }
        NumberOrIr::Ir(node) => {
            crate::weapon_activation::check_activation_ir_caps(node)
                .map_err(|error| format!("`{path}` expression {error}"))?;
        }
    }
    Ok(parsed)
}

fn parse_resource_refill(
    path: &str,
    value: Option<&serde_json::Value>,
) -> Result<Option<ResourceRefillDeclaration>, String> {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let object = value
        .as_object()
        .ok_or_else(|| format!("`{path}` must be an object"))?;
    for key in object.keys() {
        if !matches!(key.as_str(), "perSecond" | "delayMs") {
            return Err(format!("`{path}.{key}`: unknown `refill` field `{key}`"));
        }
    }
    let per_second_raw = object
        .get("perSecond")
        .filter(|v| !v.is_null())
        .ok_or_else(|| format!("`{path}.perSecond` is required"))?;
    if let Some(number) = per_second_raw.as_number() {
        let raw = number
            .as_f64()
            .ok_or_else(|| format!("`{path}.perSecond` must be a finite number > 0"))?;
        let cast = raw as f32;
        if !raw.is_finite() || raw <= 0.0 || !cast.is_finite() || cast <= 0.0 {
            return Err(format!(
                "`{path}.perSecond` must be a finite number > 0, got {number}"
            ));
        }
    }
    let per_second: NumberOrIr = serde_json::from_value(per_second_raw.clone())
        .map_err(|e| format!("`{path}.perSecond` must be a number or Number expression: {e}"))?;
    match &per_second {
        NumberOrIr::Literal(rate) if !rate.is_finite() || *rate <= 0.0 => {
            return Err(format!(
                "`{path}.perSecond` must be a finite number > 0, got {rate}"
            ));
        }
        NumberOrIr::Literal(_) => {}
        NumberOrIr::Ir(node) => {
            crate::weapon_activation::check_activation_ir_caps(node)
                .map_err(|error| format!("`{path}.perSecond` expression {error}"))?;
        }
    }
    let delay_ms = match object.get("delayMs").filter(|v| !v.is_null()) {
        None => default_refill_delay_ms(),
        Some(raw) => {
            if let Some(number) = raw.as_number() {
                let raw_f64 = number
                    .as_f64()
                    .ok_or_else(|| format!("`{path}.delayMs` must be a finite number >= 0"))?;
                let cast = raw_f64 as f32;
                if !raw_f64.is_finite() || raw_f64 < 0.0 || !cast.is_finite() {
                    return Err(format!(
                        "`{path}.delayMs` must be a finite number >= 0, got {number}"
                    ));
                }
            }
            let parsed: NumberOrIr = serde_json::from_value(raw.clone()).map_err(|e| {
                format!("`{path}.delayMs` must be a number or Number expression: {e}")
            })?;
            match &parsed {
                NumberOrIr::Literal(delay) if !delay.is_finite() || *delay < 0.0 => {
                    return Err(format!(
                        "`{path}.delayMs` must be a finite number >= 0, got {delay}"
                    ));
                }
                NumberOrIr::Literal(_) => {}
                NumberOrIr::Ir(node) => {
                    crate::weapon_activation::check_activation_ir_caps(node)
                        .map_err(|error| format!("`{path}.delayMs` expression {error}"))?;
                }
            }
            parsed
        }
    };
    Ok(Some(ResourceRefillDeclaration {
        per_second,
        delay_ms,
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn vocabulary_defaults_max_and_validates_bounds_duplicates_and_count_cap() {
        let vocab = ResourceVocabulary::from_manifest(Some(&json!([
            { "kind": "resource", "name": "bullets" },
            { "kind": "resource", "name": "shells", "max": 50 },
            { "kind": "resource", "name": "plasma", "max": 100, "refill": { "perSecond": 25, "delayMs": 600 } },
        ])))
        .unwrap();
        assert_eq!(vocab.resolved_literal_max("bullets"), 250);
        assert_eq!(vocab.resolved_literal_max("shells"), 50);
        assert_eq!(vocab.index_of("plasma"), Some(2));

        let dup = ResourceVocabulary::from_manifest(Some(&json!([
            { "kind": "resource", "name": "shells" },
            { "kind": "resource", "name": "shells" },
        ])))
        .unwrap_err();
        assert!(dup.contains("resources[1]"), "{dup}");

        for bad_max in [json!(0), json!(-5), json!(12.5), json!(16_777_217)] {
            let err = ResourceVocabulary::from_manifest(Some(&json!([
                { "kind": "resource", "name": "shells", "max": bad_max }
            ])))
            .unwrap_err();
            assert!(err.contains("resources[0].max"), "{err}");
        }

        let bad_rate = ResourceVocabulary::from_manifest(Some(&json!([
            { "kind": "resource", "name": "plasma", "refill": { "perSecond": 0, "delayMs": 100 } }
        ])))
        .unwrap_err();
        assert!(
            bad_rate.contains("resources[0].refill.perSecond"),
            "{bad_rate}"
        );

        let bad_delay = ResourceVocabulary::from_manifest(Some(&json!([
            { "kind": "resource", "name": "plasma", "refill": { "perSecond": 5, "delayMs": -1 } }
        ])))
        .unwrap_err();
        assert!(
            bad_delay.contains("resources[0].refill.delayMs"),
            "{bad_delay}"
        );

        let entries: Vec<_> = (0..=MAX_DECLARED_RESOURCES)
            .map(|i| json!({ "kind": "resource", "name": format!("r{i}") }))
            .collect();
        let cap_err = ResourceVocabulary::from_manifest(Some(&json!(entries))).unwrap_err();
        assert!(cap_err.contains("resources[256]"), "{cap_err}");
    }
}
