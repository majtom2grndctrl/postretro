// What becomes of a dropped weapon: the mod's rule and one weapon's overrides.
// See: context/lib/items.md §3

use std::fmt;

use serde::de::{DeserializeOwned, Error, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// Weapons dropped in a level at once, when the mod names no `max`.
pub const DEFAULT_MAX_DROPPED_WIELDABLES: u16 = 64;
/// The most a mod may allow.
pub const MAX_DROPPED_WIELDABLES: u16 = 1024;

/// Who sees a dropped weapon, is prompted for it and may take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DroppedVisibility {
    #[default]
    Everyone,
    Dropper,
}

/// How long a save and a level's reload keep a dropped weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DroppedKeep {
    /// Every load of its level removes it.
    Never,
    /// Continue finds it; starting the level again does not.
    #[default]
    Level,
    /// As long as the run lasts.
    Run,
}

/// The mod's `droppedWieldables`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DroppedWieldables {
    /// One more removes the one dropped longest ago.
    pub max: u16,
    pub rule: DroppedRule,
}

impl Default for DroppedWieldables {
    fn default() -> Self {
        Self {
            max: DEFAULT_MAX_DROPPED_WIELDABLES,
            rule: DroppedRule::default(),
        }
    }
}

/// What becomes of one dropped weapon.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DroppedRule {
    pub visible_to: DroppedVisibility,
    /// Milliseconds on the floor. 0 is forever.
    pub despawn_ms: f32,
    pub keep: DroppedKeep,
}

impl DroppedRule {
    /// This rule with the keys that `over` names replaced.
    pub fn with(self, over: Option<&DroppedOverrides>) -> Self {
        let Some(over) = over else {
            return self;
        };
        Self {
            visible_to: over.visible_to.unwrap_or(self.visible_to),
            despawn_ms: over.despawn_ms.unwrap_or(self.despawn_ms),
            keep: over.keep.unwrap_or(self.keep),
        }
    }
}

/// The keys a weapon's `touchable.dropped` names.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DroppedOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_to: Option<DroppedVisibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub despawn_ms: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<DroppedKeep>,
}

impl<'de> Deserialize<'de> for DroppedWieldables {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let authored = deserializer.deserialize_map(Block {
            path: "droppedWieldables",
            takes_max: true,
        })?;
        Ok(Self {
            max: authored.max.unwrap_or(DEFAULT_MAX_DROPPED_WIELDABLES),
            rule: DroppedRule::default().with(Some(&authored.rule)),
        })
    }
}

/// Read `touchable.dropped`, naming the key a wrong value sits under.
pub(super) fn deserialize_overrides<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<DroppedOverrides>, D::Error> {
    struct Overrides(DroppedOverrides);
    impl<'de> Deserialize<'de> for Overrides {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserializer
                .deserialize_map(Block {
                    path: "components.touchable.dropped",
                    takes_max: false,
                })
                .map(|authored| Self(authored.rule))
        }
    }
    Ok(Option::<Overrides>::deserialize(deserializer)?.map(|overrides| overrides.0))
}

#[derive(Default)]
struct Authored {
    max: Option<u16>,
    rule: DroppedOverrides,
}

/// The block at `path`.
struct Block {
    path: &'static str,
    takes_max: bool,
}

impl Block {
    /// The value under `key`, or `None` for null.
    fn value<'de, T: DeserializeOwned, A: MapAccess<'de>>(
        &self,
        map: &mut A,
        key: &str,
        expected: &str,
    ) -> Result<Option<T>, A::Error> {
        map.next_value::<Option<T>>().map_err(|error| {
            A::Error::custom(format!("`{}.{key}` must be {expected}: {error}", self.path))
        })
    }
}

impl<'de> Visitor<'de> for Block {
    type Value = Authored;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "`{}` to be an object", self.path)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut authored = Authored::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "max" if self.takes_max => {
                    let expected = format!("a whole number from 1 to {MAX_DROPPED_WIELDABLES}");
                    authored.max = self
                        .value::<f64, _>(&mut map, &key, &expected)?
                        .map(|max| {
                            let whole = max.fract() == 0.0
                                && (1.0..=f64::from(MAX_DROPPED_WIELDABLES)).contains(&max);
                            whole.then_some(max as u16).ok_or_else(|| {
                                A::Error::custom(format!(
                                    "`{}.max` must be {expected}, got {max}",
                                    self.path
                                ))
                            })
                        })
                        .transpose()?;
                }
                "visibleTo" => {
                    authored.rule.visible_to =
                        self.value(&mut map, &key, "\"everyone\" or \"dropper\"")?;
                }
                "despawnMs" => {
                    let expected = "a finite number of milliseconds, 0 or more";
                    authored.rule.despawn_ms = self.value::<f32, _>(&mut map, &key, expected)?;
                    if let Some(ms) = authored.rule.despawn_ms
                        && !(ms.is_finite() && ms >= 0.0)
                    {
                        return Err(A::Error::custom(format!(
                            "`{}.despawnMs` must be {expected}, got {ms}",
                            self.path
                        )));
                    }
                }
                "keep" => {
                    authored.rule.keep =
                        self.value(&mut map, &key, "\"never\", \"level\" or \"run\"")?;
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                    let max = if self.takes_max { "`max`, " } else { "" };
                    return Err(A::Error::custom(format!(
                        "`{}.{key}` is not a key of this block; expected {max}`visibleTo`, `despawnMs` or `keep`",
                        self.path
                    )));
                }
            }
        }
        Ok(authored)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_omitted_key_keeps_its_default_and_an_override_replaces_only_the_keys_it_names() {
        let authored: DroppedWieldables =
            serde_json::from_value(json!({ "despawnMs": 30000, "keep": "run" })).unwrap();
        assert_eq!(authored.max, 64);
        assert_eq!(authored.rule.visible_to, DroppedVisibility::Everyone);

        let over: DroppedOverrides = deserialize_overrides(json!({ "despawnMs": 0 }))
            .unwrap()
            .unwrap();
        let rule = authored.rule.with(Some(&over));
        assert_eq!(rule.despawn_ms, 0.0);
        assert_eq!(rule.keep, DroppedKeep::Run);
        assert_eq!(authored.rule.with(None), authored.rule);
    }

    #[test]
    fn a_despawn_time_that_is_not_finite_names_its_key() {
        // A script number that JSON cannot hold arrives as null or is refused
        // before it gets here; one that overflows an `f32` does get here.
        let error = serde_json::from_value::<DroppedWieldables>(json!({ "despawnMs": 1e300 }))
            .unwrap_err()
            .to_string();
        assert!(error.contains("`droppedWieldables.despawnMs`"), "{error}");
    }
}
