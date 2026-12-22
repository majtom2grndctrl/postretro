// Font weight, style and font-file declarations shared by the theme, the
// `text` widget and `ModManifest.fonts`.
// See: context/lib/ui.md §2, §5

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

/// A font weight: a whole number from 1 to 1000. Serializes as that number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "u16")]
pub struct FontWeight(u16);

impl FontWeight {
    /// The engine's value for the required `regular` theme token.
    pub const REGULAR: Self = Self(400);
    /// The engine's value for the required `strong` theme token.
    pub const STRONG: Self = Self(700);
    pub const MIN: u16 = 1;
    pub const MAX: u16 = 1000;

    pub fn get(self) -> u16 {
        self.0
    }

    /// The nearest weight to a number a font file declares, which may lie
    /// outside the authored range.
    pub fn nearest_to(declared: u16) -> Self {
        Self(declared.clamp(Self::MIN, Self::MAX))
    }
}

impl TryFrom<f64> for FontWeight {
    type Error = String;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        let in_range = (f64::from(Self::MIN)..=f64::from(Self::MAX)).contains(&value);
        if in_range && value.fract() == 0.0 {
            Ok(Self(value as u16))
        } else {
            Err(format!(
                "font weight must be a whole number from {} to {}, got {value}",
                Self::MIN,
                Self::MAX,
            ))
        }
    }
}

impl From<FontWeight> for u16 {
    fn from(weight: FontWeight) -> Self {
        weight.0
    }
}

/// Upright or italic text. A plain value: no theme token carries it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
}

impl FontStyle {
    /// The authored value, as widget data and `ModManifest.fonts` spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Italic => "italic",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Normal, Self::Italic]
            .into_iter()
            .find(|style| style.as_str() == value)
    }
}

/// The files behind one style of a family. Paths are relative to the mod root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontFiles {
    /// One file. A variable file supplies its whole weight range, a static file
    /// the one weight it declares.
    Single(String),
    /// One file per weight. Each draws only at its key, a variable file included.
    ByWeight(BTreeMap<FontWeight, String>),
}

/// One family of `ModManifest.fonts`. `normal` is required: the drains skip a
/// family that declares no usable upright files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFamilyFiles {
    pub normal: FontFiles,
    pub italic: Option<FontFiles>,
}

impl FontFamilyFiles {
    /// The short form: one upright file and no italics.
    pub fn single(path: impl Into<String>) -> Self {
        Self {
            normal: FontFiles::Single(path.into()),
            italic: None,
        }
    }
}

/// Font assets declared by `ModManifest.fonts`: family name → files. The boot
/// and level-load callers register them with the session's font system.
/// See: context/lib/ui.md §5.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModFontAssets {
    pub families: HashMap<String, FontFamilyFiles>,
}
