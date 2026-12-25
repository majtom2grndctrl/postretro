// The text shadow a theme token or a widget's `textShadow` authors, and the one
// place its fields and limits are checked.
// See: context/lib/ui.md §2, §5

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::{Map, Value};

/// A crisp outline plus a blurred shadow behind text. Lengths are logical px.
/// `C` is the color slot: a literal in a theme, a literal or token on a widget.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TextShadow<C = [f32; 4]> {
    /// Tints both parts. Linear RGBA.
    pub color: C,
    /// How far the crisp outline reaches past the letter's edge.
    pub outline: f32,
    /// CSS blur radius.
    pub blur: f32,
    /// Moves the blurred part only.
    pub offset: [f32; 2],
    /// Multiplies the blurred part's darkness.
    pub strength: f32,
}

/// A color slot a shadow can hold.
pub trait TextShadowColor: Sized {
    /// Completes "must be …" in the error for a value `from_json` refuses.
    const EXPECTED: &'static str;

    fn from_json(value: &Value) -> Option<Self>;
}

impl TextShadowColor for [f32; 4] {
    const EXPECTED: &'static str = "four finite numbers";

    fn from_json(value: &Value) -> Option<Self> {
        let channels = Self::deserialize(value).ok()?;
        channels.iter().all(|c| c.is_finite()).then_some(channels)
    }
}

const FIELDS: [&str; 5] = ["color", "outline", "blur", "offset", "strength"];

impl TextShadow {
    /// The engine theme's `default` token.
    pub const ENGINE_DEFAULT: Self = Self {
        color: [0.0, 0.0, 0.0, 0.9],
        outline: 1.0,
        blur: 4.0,
        offset: [0.0, 0.0],
        strength: 1.6,
    };
    pub const MAX_OUTLINE: f32 = 8.0;
    pub const MAX_BLUR: f32 = 32.0;
    /// Per axis, in either direction.
    pub const MAX_OFFSET: f32 = 32.0;
    pub const MAX_STRENGTH: f32 = 4.0;
}

impl<C: TextShadowColor> TextShadow<C> {
    /// Read a shadow authored at `path`, which every error names.
    pub fn from_json(value: &Value, path: &str) -> Result<Self, String> {
        let Value::Object(fields) = value else {
            return Err(format!(
                "`{path}` must be an object with a `color`, got {value}"
            ));
        };
        if let Some(unknown) = fields.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(format!(
                "`{path}.{unknown}` is not a shadow field; expected color, outline, blur, offset or strength"
            ));
        }
        let color = field(fields, "color").ok_or_else(|| format!("`{path}.color` is required"))?;
        let number = |name: &str, default: f32, max: f32| match field(fields, name) {
            None => Ok(default),
            Some(value) => number_in(value, 0.0, max).ok_or_else(|| {
                format!("`{path}.{name}` must be a number from 0 to {max}, got {value}")
            }),
        };
        Ok(Self {
            color: C::from_json(color)
                .ok_or_else(|| format!("`{path}.color` must be {}, got {color}", C::EXPECTED))?,
            outline: number("outline", 0.0, TextShadow::MAX_OUTLINE)?,
            blur: number("blur", 0.0, TextShadow::MAX_BLUR)?,
            offset: match field(fields, "offset") {
                None => [0.0, 0.0],
                Some(value) => offset_from_json(value).ok_or_else(|| {
                    let max = TextShadow::MAX_OFFSET;
                    format!("`{path}.offset` must be two numbers from -{max} to {max}, got {value}")
                })?,
            },
            strength: number("strength", 1.0, TextShadow::MAX_STRENGTH)?,
        })
    }
}

/// An explicit null is an absent field, as it is elsewhere in widget data.
fn field<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    fields.get(name).filter(|value| !value.is_null())
}

/// Checked before narrowing, which could round a number past the limit onto it.
fn number_in(value: &Value, min: f32, max: f32) -> Option<f32> {
    let number = value.as_f64()?;
    (f64::from(min)..=f64::from(max))
        .contains(&number)
        .then_some(number as f32)
}

fn offset_from_json(value: &Value) -> Option<[f32; 2]> {
    let [x, y] = value.as_array()?.as_slice() else {
        return None;
    };
    let axis = |value| number_in(value, -TextShadow::MAX_OFFSET, TextShadow::MAX_OFFSET);
    Some([axis(x)?, axis(y)?])
}

impl<'de> Deserialize<'de> for TextShadow {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_json(&value, "textShadow").map_err(D::Error::custom)
    }
}
