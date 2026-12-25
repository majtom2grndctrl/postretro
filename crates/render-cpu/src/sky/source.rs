// The example rooftop sky, written out by hand from the sky PNGs, for captures and tests.
// See: context/plans/in-progress/living-sky/index.md (Scripting surface)

//! Stands in for the level's own sky data, behind [`LevelSky`]: nothing that
//! draws knows this file. Compiled only with the `sky-source` feature, so no
//! shipped engine decodes a sky PNG.

use std::path::{Path, PathBuf};

use glam::Vec3;

use super::description::{
    Driven, Helper, HelperRule, Layer, LayerKind, LevelSky, OrderMap, Sky, SkyControl, SkyImage,
    SkyImageFormat, SkyTexture, Transition,
};
use super::texel::{LAST, OUTSIDE};

/// The texture whose faces wear the example sky.
pub const ROOFTOP_TEXTURE: &str = "sky/rooftop";

const POWER: u8 = 0;
const CLOUDS: u8 = 1;
const TOWER: u8 = 2;
const DUST: u8 = 3;
const STRIKE: u8 = 4;
const STORM: u8 = 5;
/// The falling tower's bearing. The example writes 17, but a bearing turns
/// counter-clockwise and the tower stands 17 degrees to the right of centre.
const TOWER_BEARING: f32 = -17.0;

/// The rooftop sky from the PNGs under `skies`, its anchor at `anchor`, worn
/// by `texture`.
pub fn rooftop(skies: &Path, anchor: Vec3, texture: u32) -> Result<LevelSky, String> {
    let mut images = Images {
        skies,
        names: Vec::new(),
        images: Vec::new(),
    };
    let night_moon = Vec3::new(0.10, 0.16, 0.17);
    let sky = Sky {
        anchor,
        zenith: Vec3::new(0.01, 0.02, 0.03),
        horizon: Vec3::new(0.10, 0.04, 0.02),
        wind: 0.0,
        moon_angles: Vec3::new(-40.0, 200.0, 0.0),
        moon: night_moon,
        city_glow: Vec3::new(0.62, 0.20, 0.075),
        city_glow_strength: Driven {
            control: Some(POWER),
            from: 0.14,
            to: 1.0,
        },
        layers: layers(&mut images)?,
    };
    let control = |name: &str, start| SkyControl {
        name: name.to_owned(),
        start,
    };
    Ok(LevelSky {
        controls: vec![
            control("power", 1.0),
            control("clouds", 1.0),
            control("tower", 1.0),
            control("dust", 0.0),
            control("strike", 0.0),
            control("storm", 0.0),
        ],
        skies: vec![sky],
        images: images.images,
        textures: vec![SkyTexture { texture, sky: 0 }],
    })
}

fn layers(images: &mut Images<'_>) -> Result<Vec<Layer>, String> {
    let overhead = |height, texel| LayerKind::Overhead {
        height,
        texel,
        tilt: 0.0,
        facing: 0.0,
    };
    let horizon = |distance, arc, facing| LayerKind::Horizon {
        distance,
        arc,
        facing,
    };
    let ring = |distance| horizon(distance, 360.0, 0.0);

    let stars = images.layer("stars", overhead(2000.0, 23.0))?;

    let opening = OrderMap {
        image: images.order("opening")?,
        span: Some(4000.0),
        facing: TOWER_BEARING,
    };
    let mut far_deck = images.layer("clouds", overhead(780.0, 8.0))?;
    far_deck.speed = Driven::fixed(3.0);
    far_deck.visible = vec![driven(CLOUDS, Transition::Cut, opening)];

    let mut near_deck = images.layer("clouds", overhead(300.0, 4.5))?;
    near_deck.speed = Driven {
        control: Some(STORM),
        from: 8.0,
        to: 60.0,
    };
    near_deck.visible = far_deck.visible.clone();
    near_deck.glow = vec![Helper {
        rule: HelperRule::Streak {
            control: STRIKE,
            width: 0.1,
            colour: Vec3::new(0.74, 0.90, 1.0),
        },
        orders: vec![on_image(images.order("bolt_a")?)],
    }];

    let mut far_city = images.layer("far_city", ring(900.0))?;
    let far_power = on_image(images.order("far_power")?);
    far_city.glow = vec![driven(POWER, Transition::Cut, far_power)];

    let mut far_bank = images.layer("far_bank", horizon(0.0, 180.0, 0.0))?;
    far_bank.speed = Driven::fixed(5.0);

    let near_fall = on_image(images.order("near_fall")?);
    let mut near_city = images.layer("near_city", ring(240.0))?;
    let near_power = on_image(images.order("near_power")?);
    near_city.glow = vec![
        driven(POWER, Transition::Stutter, near_power),
        blink(280.0, on_image(images.order("near_life")?)),
    ];
    near_city.visible = vec![driven(TOWER, Transition::Cut, near_fall)];

    let mut signs = images.layer("signs", ring(240.0))?;
    signs.glow = vec![
        driven(POWER, Transition::Stutter, near_power),
        blink(3.0, on_image(images.order("signs_chase")?)),
    ];
    signs.visible = near_city.visible.clone();

    let mut near_bank = images.layer("near_bank", horizon(0.0, 180.0, 0.0))?;
    near_bank.speed = Driven::fixed(3.0);

    let mut dust = images.layer("dust", horizon(200.0, 90.0, TOWER_BEARING))?;
    let dust_rise = on_image(images.order("dust_rise")?);
    dust.visible = vec![driven(DUST, Transition::Cut, dust_rise)];

    Ok(vec![
        stars, far_deck, near_deck, far_city, far_bank, near_city, signs, near_bank, dust,
    ])
}

fn on_image(image: u16) -> OrderMap {
    OrderMap {
        image,
        span: None,
        facing: 0.0,
    }
}

fn driven(control: u8, transition: Transition, order: OrderMap) -> Helper {
    Helper {
        rule: HelperRule::DrivenBy {
            control,
            transition,
        },
        orders: vec![order],
    }
}

fn blink(seconds: f32, order: OrderMap) -> Helper {
    Helper {
        rule: HelperRule::Blink {
            seconds,
            share: 0.8,
        },
        orders: vec![order],
    }
}

/// The level's one table of images, each decoded once whoever names it.
struct Images<'a> {
    skies: &'a Path,
    names: Vec<(String, SkyImageFormat)>,
    images: Vec<SkyImage>,
}

impl Images<'_> {
    /// A layer of `name`, with the normals and the glow lying beside it.
    fn layer(&mut self, name: &str, kind: LayerKind) -> Result<Layer, String> {
        let beside = |suffix: &str| {
            let name = format!("{name}{suffix}");
            self.path(&name).is_file().then_some(name)
        };
        let (normal, glow) = (beside("_n"), beside("_e"));
        let mut image =
            |name: Option<String>, format| name.map(|name| self.index(&name, format)).transpose();
        Ok(Layer {
            kind,
            normal: image(normal, SkyImageFormat::Normal)?,
            glow_image: image(glow, SkyImageFormat::Colour)?,
            colour: self.index(name, SkyImageFormat::Colour)?,
            speed: Driven::fixed(0.0),
            glow: Vec::new(),
            visible: Vec::new(),
        })
    }

    fn order(&mut self, name: &str) -> Result<u16, String> {
        self.index(name, SkyImageFormat::Order)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.skies.join(format!("{name}.png"))
    }

    fn index(&mut self, name: &str, format: SkyImageFormat) -> Result<u16, String> {
        let named = |held: &(String, SkyImageFormat)| held.0 == name && held.1 == format;
        if let Some(held) = self.names.iter().position(named) {
            return Ok(held as u16);
        }
        let path = self.path(name);
        let decoded =
            image::open(&path).map_err(|error| format!("sky image {}: {error}", path.display()))?;
        self.images.push(texels(&decoded, format));
        self.names.push((name.to_owned(), format));
        Ok((self.images.len() - 1) as u16)
    }
}

/// A PNG's texels as a sky holds them. In an order map a clear texel is outside
/// the effect, and painted white is the last value inside it.
fn texels(decoded: &image::DynamicImage, format: SkyImageFormat) -> SkyImage {
    let (width, height) = (decoded.width(), decoded.height());
    let bytes = match format {
        SkyImageFormat::Colour => decoded.to_rgba8().into_raw(),
        SkyImageFormat::Normal => decoded
            .to_rgb8()
            .pixels()
            .flat_map(|texel| [texel.0[0], texel.0[1]])
            .collect(),
        SkyImageFormat::Order => decoded
            .to_luma_alpha8()
            .pixels()
            .map(|texel| match texel.0 {
                [_, 0] => OUTSIDE,
                [shade, _] => shade.min(LAST),
            })
            .collect(),
    };
    SkyImage {
        format,
        width,
        height,
        bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::super::skip;
    use super::*;

    fn dev_rooftop() -> LevelSky {
        let skies = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/textures/skies");
        rooftop(&skies, Vec3::ZERO, 0).expect("the example sky's images are checked in")
    }

    #[test]
    fn the_example_sky_decodes_whole_and_holds_each_image_once() {
        let level = dev_rooftop();
        assert_eq!(level.skies[0].layers.len(), 9);
        // The decks share their image and its normals; the skyline and signs, two maps.
        assert_eq!(level.images.len(), 24);
        let decoded: usize = level.images.iter().map(|image| image.bytes.len()).sum();
        assert!(decoded < 32 << 20, "{decoded} bytes");
    }

    #[test]
    fn the_example_skyline_is_solid_but_for_what_falls() {
        let level = dev_rooftop();
        let near_city = &level.skies[0].layers[5];
        let classes = skip::skip_map(near_city, &level.images);
        let row = &classes[13 * 96..14 * 96];
        // The falling texels are painted from column 404 to 437, above the feet.
        let painted = &classes[8 * 96 + 51..8 * 96 + 54];
        assert!(painted.iter().all(|&class| class != skip::SOLID));
        assert!(row.iter().filter(|&&class| class == skip::SOLID).count() > 64);
    }
}
