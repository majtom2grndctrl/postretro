//! JSON that keeps its key order, for the generated game config: a project's
//! config lists its fields as the SDK's does, so the two read side by side.
//! The workspace's `serde_json` sorts object keys.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Number;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Json {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    /// A number as TrenchBroom reads it: integral values without a fraction.
    pub(super) fn number(value: f64) -> Self {
        if value.fract() == 0.0 && value.abs() < 1e15 {
            Self::Number(Number::from(value as i64))
        } else {
            Number::from_f64(value).map_or(Self::Null, Self::Number)
        }
    }

    pub(super) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(fields) => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// Set `key` in an object, in place when present and last when not. A
    /// value that is not an object becomes one.
    pub(super) fn set(&mut self, key: &str, value: Json) {
        if !matches!(self, Self::Object(_)) {
            *self = Self::Object(Vec::new());
        }
        if let Self::Object(fields) = self {
            match fields.iter_mut().find(|(name, _)| name == key) {
                Some((_, slot)) => *slot = value,
                None => fields.push((key.to_string(), value)),
            }
        }
    }

    /// The object at `key`, made an object when absent or not one.
    pub(super) fn object_mut(&mut self, key: &str) -> &mut Json {
        if !matches!(self.get(key), Some(Self::Object(_))) {
            self.set(key, Self::Object(Vec::new()));
        }
        match self {
            Self::Object(fields) => {
                &mut fields
                    .iter_mut()
                    .find(|(name, _)| name == key)
                    .expect("set above")
                    .1
            }
            _ => unreachable!("set above makes self an object"),
        }
    }

    /// Four-space indents; an array of plain values stays on one line, as the
    /// SDK writes its lists.
    pub(super) fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out.push('\n');
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        let indent = |depth: usize| "    ".repeat(depth);
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Number(number) => out.push_str(&number.to_string()),
            Self::String(text) => {
                out.push_str(&serde_json::to_string(text).expect("a string serializes"));
            }
            Self::Array(items) if items.is_empty() => out.push_str("[]"),
            Self::Array(items) if items.iter().all(Json::is_plain) => {
                out.push_str("[ ");
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        out.push_str(", ");
                    }
                    item.write(out, depth);
                }
                out.push_str(" ]");
            }
            Self::Array(items) => {
                out.push_str("[\n");
                for (at, item) in items.iter().enumerate() {
                    out.push_str(&indent(depth + 1));
                    item.write(out, depth + 1);
                    out.push_str(if at + 1 < items.len() { ",\n" } else { "\n" });
                }
                out.push_str(&indent(depth));
                out.push(']');
            }
            Self::Object(fields) if fields.is_empty() => out.push_str("{}"),
            Self::Object(fields) => {
                out.push_str("{\n");
                for (at, (key, value)) in fields.iter().enumerate() {
                    out.push_str(&indent(depth + 1));
                    out.push_str(&serde_json::to_string(key).expect("a string serializes"));
                    out.push_str(": ");
                    value.write(out, depth + 1);
                    out.push_str(if at + 1 < fields.len() { ",\n" } else { "\n" });
                }
                out.push_str(&indent(depth));
                out.push('}');
            }
        }
    }

    fn is_plain(&self) -> bool {
        !matches!(self, Self::Array(_) | Self::Object(_))
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Json, E> {
        Ok(Json::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Json, E> {
        Ok(Json::Number(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Number(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Json, E> {
        Ok(Number::from_f64(value).map_or(Json::Null, Json::Number))
    }

    fn visit_str<E>(self, value: &str) -> Result<Json, E> {
        Ok(Json::String(value.to_string()))
    }

    fn visit_string<E>(self, value: String) -> Result<Json, E> {
        Ok(Json::String(value))
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Json::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut fields: Vec<(String, Json)> = Vec::new();
        while let Some((key, value)) = map.next_entry::<String, Json>()? {
            // JSON's last-wins rule for a repeated key, kept in first place.
            match fields.iter_mut().find(|(name, _)| *name == key) {
                Some((_, slot)) => *slot = value,
                None => fields.push((key, value)),
            }
        }
        Ok(Json::Object(fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_prints_back_in_its_own_key_order_and_reads_the_same() {
        let text = "{\"version\": 9, \"name\": \"Postretro\", \"z\": {\"b\": [1, 2.5], \"a\": [{\"x\": true}]}}";
        let parsed = Json::parse(text).expect("parses");
        let printed = parsed.pretty();
        assert!(
            printed.find("\"version\"") < printed.find("\"name\""),
            "{printed}"
        );
        assert!(printed.find("\"b\"") < printed.find("\"a\""), "{printed}");
        let as_values = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        assert_eq!(as_values(&printed), as_values(text));
    }
}
