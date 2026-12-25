// The `textShadow` of a widget that draws text, shared by the script bridges
// and raw serde descriptor loads.
// See: context/lib/ui.md §5

use postretro_foundation::{TextShadow, TextShadowColor};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::Value;

use super::values::ColorValue;

const OPT_OUT: &str = "none";

/// Which shadow a widget's text draws. The wire form is a theme token name, a
/// shadow object, or `"none"`.
#[derive(Debug, Clone, PartialEq)]
pub enum TextShadowValue {
    /// `"none"`: the text draws no shadow, bare or not.
    Off,
    Token(String),
    Literal(TextShadow<ColorValue>),
}

impl TextShadowValue {
    pub fn from_json(value: &Value) -> Result<Self, String> {
        match value {
            Value::String(name) if name == OPT_OUT => Ok(Self::Off),
            Value::String(token) => Ok(Self::Token(token.clone())),
            Value::Object(_) => TextShadow::from_json(value, "textShadow").map(Self::Literal),
            other => Err(format!(
                "`textShadow` must be a token name, a shadow object or \"none\", got {other}"
            )),
        }
    }
}

impl TextShadowColor for ColorValue {
    const EXPECTED: &'static str = "four finite numbers or a color token";

    fn from_json(value: &Value) -> Option<Self> {
        match value {
            Value::String(token) => Some(Self::Token(token.clone())),
            literal => <[f32; 4]>::from_json(literal).map(Self::Literal),
        }
    }
}

impl Serialize for TextShadowValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Off => serializer.serialize_str(OPT_OUT),
            Self::Token(token) => serializer.serialize_str(token),
            Self::Literal(shadow) => shadow.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for TextShadowValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_json(&Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}
