// A sky's descriptors, in the shapes and names the script surface gives them.
// See: context/lib/scripting.md

//! These are what is left once a document has been checked. Each serializes to
//! the JSON it was read from, defaults written out.

use serde::Serialize;

/// Linear RGB, or pitch, yaw and roll.
type Triple = [f32; 3];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkyDescriptor {
    pub name: String,
    pub zenith: Triple,
    pub horizon: Triple,
    /// The bearing clouds travel toward.
    pub wind: f32,
    pub moon: Moon,
    pub city_glow: CityGlow,
}

/// `angles` are `light_sun`'s: the way the light travels.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moon {
    pub angles: Triple,
    pub color: Triple,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CityGlow {
    pub color: Triple,
    pub strength: NumberDescriptor,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename = "skyControl")]
pub struct ControlDescriptor {
    pub name: String,
    pub start: f32,
}

/// A number, or `drivenBy(control, { from, to })`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum NumberDescriptor {
    Fixed(f32),
    Driven(DrivenNumberDescriptor),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "bind", rename = "drivenNumber")]
pub struct DrivenNumberDescriptor {
    pub control: ControlDescriptor,
    /// With the control at 0.
    pub from: f32,
    /// With the control at 1.
    pub to: f32,
}

/// Which `defineSkyLayer` function made a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerOrigin {
    Named(String),
    /// A function defined without a name.
    Unnamed,
}

impl Serialize for LayerOrigin {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Named(name) => serializer.serialize_str(name),
            Self::Unnamed => serializer.serialize_none(),
        }
    }
}

/// Images are named by their path under the mod's `textures/`, with no
/// extension.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerDescriptor {
    /// `None` for a layer written straight into its sky.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<LayerOrigin>,
    #[serde(flatten)]
    pub kind: LayerKindDescriptor,
    pub image: String,
    /// A tile that says which cells of soft paint go first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dither: Option<String>,
    /// Metres a second, along the sky's wind.
    pub speed: NumberDescriptor,
    /// Scales the `_e` image, clamped to what a texture's `emissive` may be;
    /// `None` reads 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissive: Option<f32>,
    pub glow: Vec<HelperDescriptor>,
    pub visible: Vec<HelperDescriptor>,
}

/// Lengths are metres, angles degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LayerKindDescriptor {
    Overhead {
        height: f32,
        texel: f32,
        tilt: f32,
        facing: f32,
    },
    Horizon {
        #[serde(skip_serializing_if = "Option::is_none")]
        distance: Option<f32>,
        arc: f32,
        facing: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "bind", rename_all = "camelCase")]
pub enum HelperDescriptor {
    DrivenBy(DrivenByHelper),
    Streak(StreakHelper),
    Blink(BlinkHelper),
}

/// How an overhead layer lays an order map: centred straight above the anchor.
/// A horizon layer's lies on its image, whatever these say.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct OrderPlace {
    /// Metres the map's width covers; `None` is one repeat of the image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<f32>,
    /// The bearing its top is turned toward. It moves nothing.
    pub facing: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DrivenByHelper {
    pub control: ControlDescriptor,
    pub transition: TransitionDescriptor,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(flatten)]
    pub place: OrderPlace,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StreakHelper {
    pub control: ControlDescriptor,
    pub width: f32,
    pub color: Triple,
    /// At least one: one a play.
    pub order: Vec<String>,
    #[serde(flatten)]
    pub place: OrderPlace,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlinkHelper {
    pub seconds: f32,
    pub share: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(flatten)]
    pub place: OrderPlace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionDescriptor {
    Stutter,
    Fade,
    Cut,
}

impl HelperDescriptor {
    pub fn control(&self) -> Option<&ControlDescriptor> {
        match self {
            Self::DrivenBy(helper) => Some(&helper.control),
            Self::Streak(helper) => Some(&helper.control),
            Self::Blink(_) => None,
        }
    }

    /// The order maps it names: several for a streak, else at most one.
    pub fn orders(&self) -> &[String] {
        match self {
            Self::DrivenBy(helper) => helper.order.as_slice(),
            Self::Streak(helper) => &helper.order,
            Self::Blink(helper) => helper.order.as_slice(),
        }
    }

    pub fn place(&self) -> OrderPlace {
        match self {
            Self::DrivenBy(helper) => helper.place,
            Self::Streak(helper) => helper.place,
            Self::Blink(helper) => helper.place,
        }
    }
}

impl NumberDescriptor {
    pub fn control(&self) -> Option<&ControlDescriptor> {
        match self {
            Self::Fixed(_) => None,
            Self::Driven(driven) => Some(&driven.control),
        }
    }

    /// Its value with the control at 0 and at 1.
    pub fn ends(&self) -> [f32; 2] {
        match self {
            Self::Fixed(value) => [*value; 2],
            Self::Driven(driven) => [driven.from, driven.to],
        }
    }
}
