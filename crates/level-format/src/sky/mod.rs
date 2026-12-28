// Sky PRL section (ID 65): a level's skies, their controls, images and skip maps.
// See: context/lib/build_pipeline.md §PRL section IDs · resource_management.md §4.9

mod atlas;
pub mod bounds;
mod image;
mod wire;

pub use atlas::{SKY_IMAGE_FORMATS, SKY_PAGE_BLOCKS, SkyAtlasSize, SkyAtlases};
pub use image::{ImageDamage, SkyImage, SkyImageFormat, StoredBytes, StoredSkyImage};

/// Section-internal format epoch; any other version is refused as stale.
pub const SKY_VERSION: u16 = 2;

/// Controls one level's skies may use between them.
pub const MAX_SKY_CONTROLS: usize = 16;
/// Layers one sky may hold.
pub const MAX_SKY_LAYERS: usize = 16;
/// Helpers one property of a layer may hold.
pub const MAX_SKY_HELPERS: usize = 4;
/// What an image's side is at most, in texels: what every adapter guarantees.
pub const MAX_SKY_IMAGE_SIDE: u32 = 8192;
/// What one level's sky images decode to at most, each counted once.
pub const MAX_SKY_IMAGE_BYTES: u64 = 32 << 20;
/// A control's or a sky's name, in bytes.
pub const MAX_SKY_NAME_BYTES: usize = 64;

/// A skip map tile's side, in texels of the layer's colour image.
pub const SKIP_TILE: u32 = 8;
/// The tile must be read.
pub const SKIP_MIXED: u8 = 0;
/// Neither paint nor glow can show.
pub const SKIP_EMPTY: u8 = 1;
/// Nothing on the image can thin it.
pub const SKIP_SOLID: u8 = 2;

/// An order map's texel outside the effect.
pub const ORDER_OUTSIDE: u8 = 255;
/// The last place an order map can paint.
pub const ORDER_LAST: u8 = 254;

const NO_CONTROL: u8 = u8::MAX;
const NO_IMAGE: u16 = u16::MAX;

/// Whether `name` can name a sky or a control: up to 64 bytes of
/// `[A-Za-z0-9_.:-]`.
pub fn is_sky_name(name: &str) -> bool {
    (1..=MAX_SKY_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte))
}

/// How many skip tiles an image of this size has.
pub fn skip_tiles(width: u32, height: u32) -> usize {
    width.div_ceil(SKIP_TILE) as usize * height.div_ceil(SKIP_TILE) as usize
}

/// Everything a level's skies draw from. Absent from a level where no drawn
/// face wears one. The byte layout is written out in `wire.rs`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkySection {
    pub controls: Vec<SkyControl>,
    pub skies: Vec<SkyRecord>,
    /// Shared by every layer that names them, by index.
    pub images: Vec<StoredSkyImage>,
    /// The textures that wear a sky, ascending.
    pub textures: Vec<SkyTexture>,
}

/// A number from 0 to 1 that script moves.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyControl {
    pub name: String,
    /// Its value as the level opens.
    pub start: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkyTexture {
    pub texture: u32,
    pub sky: u16,
}

/// Colours are linear RGB; bearings and angles are degrees.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyRecord {
    pub name: String,
    /// The centre of the bounds of the faces that wear the sky, engine metres.
    pub anchor: [f32; 3],
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    /// The bearing clouds travel toward.
    pub wind: f32,
    /// Pitch, yaw and roll, as `light_sun` takes them: the way the light
    /// travels.
    pub moon_angles: [f32; 3],
    pub moon_colour: [f32; 3],
    pub city_glow: [f32; 3],
    pub city_glow_strength: DrivenNumber,
    /// Farthest first.
    pub layers: Vec<SkyLayer>,
}

/// A number, or one a control moves between two ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrivenNumber {
    /// Into the level's controls; without one the two ends are equal.
    pub control: Option<u8>,
    /// With the control at 0.
    pub from: f32,
    /// With the control at 1.
    pub to: f32,
}

impl DrivenNumber {
    pub const fn fixed(value: f32) -> Self {
        Self {
            control: None,
            from: value,
            to: value,
        }
    }
}

/// Images are indices into the section's.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyLayer {
    pub kind: SkyLayerKind,
    /// Metres a second. Along the sky's wind on an overhead layer; on a horizon
    /// layer the share of the wind that crosses its centre, positive toward the
    /// image's right, already worked out by the build.
    pub speed: DrivenNumber,
    /// Scales the glow image, as a texture's strength scales its `_e` map: 0 to
    /// [`crate::emissive::EMISSIVE_VALUE_CEILING`], and 0 with no glow image. A
    /// streak keeps the brightness of its own colour.
    pub emissive: f32,
    pub colour: u16,
    pub normal: Option<u16>,
    pub glow_image: Option<u16>,
    /// A tile fixed to the layer's cells: where paint is partly clear, its
    /// first texels are the first to go.
    pub dither: Option<u16>,
    pub glow: Vec<SkyHelper>,
    pub visible: Vec<SkyHelper>,
    /// One class per [`SKIP_TILE`] tile of the colour image, row by row from
    /// its top left.
    pub skip: Vec<u8>,
}

/// Lengths are metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkyLayerKind {
    Overhead {
        height: f32,
        texel: f32,
        tilt: f32,
        facing: f32,
    },
    Horizon {
        /// `None` shows no parallax.
        distance: Option<f32>,
        arc: f32,
        facing: f32,
    },
}

/// What decides one property of each texel, by its painted place.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyHelper {
    pub rule: SkyHelperRule,
    /// Metres an overhead layer's order map covers; `None` is one repeat of the
    /// colour image.
    pub span: Option<f32>,
    /// The bearing the top of an overhead layer's order map is turned toward.
    /// The map stays centred above the anchor.
    pub facing: f32,
    /// Order maps: several for a streak, one a play; otherwise at most one.
    pub orders: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SkyHelperRule {
    DrivenBy {
        control: u8,
        transition: SkyTransition,
    },
    Streak {
        control: u8,
        width: f32,
        colour: [f32; 3],
        /// Where its light sits in each order map, in that map's texels.
        lights: Vec<[f32; 2]>,
    },
    Blink {
        seconds: f32,
        share: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkyTransition {
    Stutter,
    Fade,
    Cut,
}

impl SkySection {
    /// Whether each image keeps the level's within [`MAX_SKY_IMAGE_BYTES`],
    /// taking the table in order and each at the size it declares, damaged or
    /// not: what a level decodes and what it makes room for then agree.
    pub fn images_in_bound(&self) -> impl Iterator<Item = bool> + '_ {
        let mut total = 0;
        self.images.iter().map(move |image| {
            let with = total + image.decoded_bytes();
            let fits = with <= MAX_SKY_IMAGE_BYTES;
            if fits {
                total = with;
            }
            fits
        })
    }
}

impl SkyLayer {
    /// Every image the layer needs: its colour, then its normals, glow and
    /// dither, then its helpers' order maps.
    pub fn images(&self) -> impl Iterator<Item = (u16, SkyImageFormat)> + '_ {
        let beside = [
            (Some(self.colour), SkyImageFormat::Colour),
            (self.normal, SkyImageFormat::Normal),
            (self.glow_image, SkyImageFormat::Colour),
            (self.dither, SkyImageFormat::Order),
        ];
        let orders = self.glow.iter().chain(&self.visible);
        beside
            .into_iter()
            .filter_map(|(image, format)| Some((image?, format)))
            .chain(
                orders
                    .flat_map(|helper| &helper.orders)
                    .map(|&image| (image, SkyImageFormat::Order)),
            )
    }
}

#[cfg(test)]
mod tests;
