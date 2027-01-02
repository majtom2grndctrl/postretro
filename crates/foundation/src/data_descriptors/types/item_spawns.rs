// How item points hand their items out, where a point's own key is blank.
// See: context/lib/items.md §3

use std::fmt;

use serde::de::{DeserializeOwned, Error, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

/// The mod's `itemSpawns`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ItemSpawns {
    /// Milliseconds from a take to the item's return. 0 is never.
    pub respawn_ms: f32,
    /// Every player may take the item once.
    pub per_player: bool,
    /// A take outlasts its level, for the run.
    pub keep_taken: bool,
}

const BLOCK: &str = "itemSpawns";

impl<'de> Deserialize<'de> for ItemSpawns {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(Block)
    }
}

struct Block;

impl Block {
    /// The value under `key`, or its default for null.
    fn value<'de, T: DeserializeOwned + Default, A: MapAccess<'de>>(
        map: &mut A,
        key: &str,
        expected: &str,
    ) -> Result<T, A::Error> {
        map.next_value::<Option<T>>()
            .map(Option::unwrap_or_default)
            .map_err(|error| {
                A::Error::custom(format!("`{BLOCK}.{key}` must be {expected}: {error}"))
            })
    }
}

impl<'de> Visitor<'de> for Block {
    type Value = ItemSpawns;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "`{BLOCK}` to be an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut authored = ItemSpawns::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "respawnMs" => {
                    let expected = "a finite number of milliseconds, 0 or more";
                    let ms: f32 = Self::value(&mut map, &key, expected)?;
                    if !(ms.is_finite() && ms >= 0.0) {
                        return Err(A::Error::custom(format!(
                            "`{BLOCK}.respawnMs` must be {expected}, got {ms}"
                        )));
                    }
                    authored.respawn_ms = ms;
                }
                "perPlayer" => authored.per_player = Self::value(&mut map, &key, "a boolean")?,
                "keepTaken" => authored.keep_taken = Self::value(&mut map, &key, "a boolean")?,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                    return Err(A::Error::custom(format!(
                        "`{BLOCK}.{key}` is not a key of this block; expected `respawnMs`, `perPlayer` or `keepTaken`"
                    )));
                }
            }
        }
        Ok(authored)
    }
}
