// What a level's skies hold, as the level will store it: controls, skies, layers, images, faces.
// See: context/plans/in-progress/living-sky/index.md (Scripting surface, Wire format)

use glam::Vec3;

/// Layers one sky may hold.
pub const MAX_LAYERS: usize = 16;
/// Helpers one property of a layer may hold.
pub const MAX_HELPERS: usize = 4;
/// What every image's side is at most, in texels.
pub const MAX_IMAGE_SIDE: u32 = 8192;

/// Every sky of one level: the seam between where a sky comes from and what
/// draws it. Drawing reads this and never asks who filled it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LevelSky {
    pub controls: Vec<SkyControl>,
    pub skies: Vec<Sky>,
    /// Shared by every layer that names them, by index.
    pub images: Vec<SkyImage>,
    /// Which textures wear which sky.
    pub textures: Vec<SkyTexture>,
}

impl LevelSky {
    /// The sky texture `texture` wears.
    pub fn sky_of(&self, texture: u32) -> Option<usize> {
        self.textures
            .iter()
            .find(|worn| worn.texture == texture)
            .map(|worn| usize::from(worn.sky))
    }

    /// The index of the control called `name`.
    pub fn control(&self, name: &str) -> Option<usize> {
        self.controls
            .iter()
            .position(|control| control.name == name)
    }

    /// Every control at the value the level opens with.
    pub fn start_values(&self) -> Vec<f32> {
        self.controls.iter().map(|control| control.start).collect()
    }
}

/// A number from 0 to 1 that script moves: 1 is whole, 0 is gone.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyControl {
    pub name: String,
    pub start: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkyTexture {
    pub texture: u32,
    pub sky: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sky {
    /// The centre of the bounds of the faces that wear the sky, engine metres.
    pub anchor: Vec3,
    pub zenith: Vec3,
    pub horizon: Vec3,
    /// The bearing clouds travel toward.
    pub wind: f32,
    /// Pitch, yaw and roll in degrees, as `light_sun` takes them: the way the
    /// light travels.
    pub moon_angles: Vec3,
    pub moon: Vec3,
    pub city_glow: Vec3,
    pub city_glow_strength: Driven,
    /// Farthest first.
    pub layers: Vec<Layer>,
}

/// A number, or one a control moves between two ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Driven {
    pub control: Option<u8>,
    pub from: f32,
    pub to: f32,
}

impl Driven {
    pub const fn fixed(value: f32) -> Self {
        Self {
            control: None,
            from: value,
            to: value,
        }
    }

    pub fn at(self, controls: &[f32]) -> f32 {
        let Some(control) = self.control else {
            return self.to;
        };
        self.from + (self.to - self.from) * control_value(controls, control)
    }
}

/// A control's value, 1 for one the level lacks: the whole sky.
pub fn control_value(controls: &[f32], control: u8) -> f32 {
    controls
        .get(usize::from(control))
        .map_or(1.0, |value| value.clamp(0.0, 1.0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub kind: LayerKind,
    pub colour: u16,
    pub normal: Option<u16>,
    pub glow_image: Option<u16>,
    /// Metres a second, along the sky's wind.
    pub speed: Driven,
    pub glow: Vec<Helper>,
    pub visible: Vec<Helper>,
}

/// Lengths in metres, angles in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LayerKind {
    Overhead {
        height: f32,
        texel: f32,
        tilt: f32,
        facing: f32,
    },
    /// `distance` 0 means no parallax.
    Horizon {
        distance: f32,
        arc: f32,
        facing: f32,
    },
}

/// What decides one property of each texel, by its painted place.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub rule: HelperRule,
    /// A streak may hold several, one a play; every other rule at most one.
    pub orders: Vec<OrderMap>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HelperRule {
    DrivenBy {
        control: u8,
        transition: Transition,
    },
    Streak {
        control: u8,
        width: f32,
        colour: Vec3,
    },
    Blink {
        seconds: f32,
        share: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    Stutter,
    Fade,
    Cut,
}

/// An order map and where an overhead layer lays it. On a horizon layer it
/// lies on the image, and neither number is read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderMap {
    pub image: u16,
    /// Metres the map's width covers; `None` is one repeat of the image.
    pub span: Option<f32>,
    pub facing: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkyImageFormat {
    /// RGBA8, sRGB: a layer's paint, or its glow.
    Colour,
    /// RG8: a normal's image right and image down.
    Normal,
    /// R8: 0 first, 254 last, [`super::texel::OUTSIDE`] outside the effect.
    Order,
}

impl SkyImageFormat {
    pub const fn texel_bytes(self) -> usize {
        match self {
            Self::Colour => 4,
            Self::Normal => 2,
            Self::Order => 1,
        }
    }
}

/// Tightly packed texels, row 0 at the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkyImage {
    pub format: SkyImageFormat,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

impl SkyImage {
    /// The texel at `x`, `y`, both inside the image.
    pub fn texel(&self, x: u32, y: u32) -> &[u8] {
        let size = self.format.texel_bytes();
        let at = (y as usize * self.width as usize + x as usize) * size;
        &self.bytes[at..at + size]
    }
}
