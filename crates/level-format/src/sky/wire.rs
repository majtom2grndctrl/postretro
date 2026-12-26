// The Sky section's bytes: writing it whole, and reading it back with every check but the images'.
// See: context/lib/build_pipeline.md §PRL section IDs

//! On-disk layout (little-endian; every `f32` finite; a name is a `u8` byte
//! length and that many ASCII bytes):
//!
//! ```text
//! u16  version (SKY_VERSION)
//! u8   control count; per control: name, f32 start value
//! u16  sky count, at least 1; per sky:
//!   name, f32 x3 anchor, f32 x3 zenith, f32 x3 horizon, f32 wind,
//!   f32 x3 moon angles, f32 x3 moon colour, f32 x3 city glow,
//!   driven number: city glow strength
//!   u8 layer count; per layer, farthest first:
//!     u8   kind: 0 overhead, 1 horizon
//!     f32  height, texel, tilt, facing (overhead)
//!          or distance (0 absent), arc, facing (horizon)
//!     driven number: speed
//!     f32  emissive, 0 with no glow image
//!     u16  colour, normals, glow image, dither (65535 absent)
//!     helper list: glow
//!     helper list: visible
//!     u32  tile count; u8 per tile: 0 mixed, 1 empty, 2 solid
//! u16  image count; per image:
//!   u8 format: 0 colour, 1 normals, 2 order map; u16 width, u16 height,
//!   u32 codec: 0 raw, 1 zstd; u32 stored length, stored bytes
//! u32  texture count; per texture, ascending: u32 texture index, u16 sky index
//!
//! driven number: u8 control index (255 none), f32 at 0, f32 at 1
//! helper list: u8 count; per helper:
//!   u8 type: 0 driven by, 1 streak, 2 blink; u8 control index (255 none);
//!   u8 transition: 0 stutter, 1 fade, 2 cut (a streak or a blink: 2);
//!   f32 span (0 absent), f32 facing;
//!   streak: f32 width, f32 x3 colour; blink: f32 seconds, f32 share;
//!   u8 order map count; per map: u16 image index, and for a streak f32 x2
//!   where its light sits
//! ```
//!
//! The tile count is stored because the image that sizes a skip map comes later
//! in the section. One that disagrees with its image is that image's damage,
//! which costs the layer and not the level: the loader checks it as it decodes.

use std::io::{self, Write};
use std::sync::Arc;

use crate::lightmap::{eof, invalid};

use super::bounds::{self, SkyBound};
use super::{
    DrivenNumber, MAX_SKY_CONTROLS, MAX_SKY_HELPERS, MAX_SKY_LAYERS, NO_CONTROL, NO_IMAGE,
    SKIP_SOLID, SKY_VERSION, SkyControl, SkyHelper, SkyHelperRule, SkyImageFormat, SkyLayer,
    SkyLayerKind, SkyRecord, SkySection, SkyTexture, SkyTransition, StoredBytes, StoredSkyImage,
    is_sky_name,
};

const IMAGE_HEADER_BYTES: usize = 1 + 2 + 2 + 4 + 4;
const TEXTURE_RECORD_BYTES: usize = 4 + 2;

impl SkySection {
    pub fn byte_len(&self) -> usize {
        let mut counted = Counted(0);
        self.write_to(&mut counted)
            .expect("counting bytes cannot fail");
        counted.0
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.byte_len());
        self.write_to(&mut bytes)
            .expect("writing to memory cannot fail");
        bytes
    }

    /// Writes the section without holding a second copy of its images.
    pub fn write_to(&self, out: &mut dyn Write) -> io::Result<()> {
        let mut out = Writer(out);
        out.put(&SKY_VERSION.to_le_bytes())?;
        out.put(&[self.controls.len() as u8])?;
        for control in &self.controls {
            out.name(&control.name)?;
            out.f32s(&[control.start])?;
        }
        out.put(&(self.skies.len() as u16).to_le_bytes())?;
        for sky in &self.skies {
            out.sky(sky)?;
        }
        out.put(&(self.images.len() as u16).to_le_bytes())?;
        for image in &self.images {
            out.put(&[image.format.as_u8()])?;
            out.put(&image.width.to_le_bytes())?;
            out.put(&image.height.to_le_bytes())?;
            out.put(&image.codec.to_le_bytes())?;
            out.put(&(image.stored.len() as u32).to_le_bytes())?;
            out.put(&image.stored)?;
        }
        out.put(&(self.textures.len() as u32).to_le_bytes())?;
        for worn in &self.textures {
            out.put(&worn.texture.to_le_bytes())?;
            out.put(&worn.sky.to_le_bytes())?;
        }
        Ok(())
    }

    /// Reads the section, keeping `data` for its images' stored bytes. Refuses
    /// anything the build never writes; an image's own bytes are checked only
    /// when it is decoded, because a damaged one costs its layers alone.
    pub fn from_bytes(data: Vec<u8>) -> crate::Result<Self> {
        let data = Arc::new(data);
        let mut reader = Reader {
            data: &data,
            at: 0,
            controls: 0,
        };
        let version = reader.u16("version")?;
        if version != SKY_VERSION {
            return Err(invalid(format!(
                "Sky version {version} is unknown; this build reads version {SKY_VERSION}; \
                 re-bake the level"
            )));
        }
        let controls = reader.controls()?;
        let sky_count = reader.u16("sky count")?;
        if sky_count == 0 {
            return Err(invalid("Sky section holds no sky"));
        }
        let skies = (0..sky_count)
            .map(|index| reader.sky(index))
            .collect::<crate::Result<Vec<_>>>()?;
        let image_count = usize::from(reader.u16("image count")?);
        reader.fits(image_count, IMAGE_HEADER_BYTES, "image count")?;
        let images = (0..image_count)
            .map(|index| reader.image(index, &data))
            .collect::<crate::Result<Vec<_>>>()?;
        let textures = reader.textures(skies.len())?;
        if reader.at != data.len() {
            return Err(invalid(format!(
                "Sky section has {} trailing bytes",
                data.len() - reader.at
            )));
        }
        let section = Self {
            controls,
            skies,
            images,
            textures,
        };
        section.check_images()?;
        Ok(section)
    }

    /// Every image a layer names exists and holds what the layer reads there.
    fn check_images(&self) -> crate::Result<()> {
        for sky in &self.skies {
            for (at, layer) in sky.layers.iter().enumerate() {
                for (index, format) in layer.images() {
                    let held = self.images.get(usize::from(index)).map(|held| held.format);
                    if held != Some(format) {
                        return Err(invalid(format!(
                            "Sky '{}' layer {at} reads image {index} as {format:?}, but the \
                             table holds {held:?} there",
                            sky.name
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// The textures that wear a sky are exactly the level's class 3 textures.
    pub fn validate_against_level(
        &self,
        classes: &crate::surface_class::SurfaceClassSection,
    ) -> crate::Result<()> {
        let worn = self.textures.iter().map(|worn| worn.texture);
        if worn.clone().eq(classes.sky_textures()) {
            return Ok(());
        }
        Err(invalid(format!(
            "Sky maps textures {:?}, but the surface classes make {:?} sky",
            worn.collect::<Vec<_>>(),
            classes.sky_textures().collect::<Vec<_>>()
        )))
    }
}

struct Counted(usize);

impl Write for Counted {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Writer<'a>(&'a mut dyn Write);

impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }

    fn name(&mut self, name: &str) -> io::Result<()> {
        debug_assert!(is_sky_name(name), "{name}");
        self.put(&[name.len() as u8])?;
        self.put(name.as_bytes())
    }

    fn f32s(&mut self, values: &[f32]) -> io::Result<()> {
        values
            .iter()
            .try_for_each(|value| self.put(&value.to_le_bytes()))
    }

    fn driven(&mut self, number: DrivenNumber) -> io::Result<()> {
        self.put(&[number.control.unwrap_or(NO_CONTROL)])?;
        self.f32s(&[number.from, number.to])
    }

    fn sky(&mut self, sky: &SkyRecord) -> io::Result<()> {
        self.name(&sky.name)?;
        self.f32s(&sky.anchor)?;
        self.f32s(&sky.zenith)?;
        self.f32s(&sky.horizon)?;
        self.f32s(&[sky.wind])?;
        self.f32s(&sky.moon_angles)?;
        self.f32s(&sky.moon_colour)?;
        self.f32s(&sky.city_glow)?;
        self.driven(sky.city_glow_strength)?;
        self.put(&[sky.layers.len() as u8])?;
        sky.layers.iter().try_for_each(|layer| self.layer(layer))
    }

    fn layer(&mut self, layer: &SkyLayer) -> io::Result<()> {
        match layer.kind {
            SkyLayerKind::Overhead {
                height,
                texel,
                tilt,
                facing,
            } => {
                self.put(&[0])?;
                self.f32s(&[height, texel, tilt, facing])?;
            }
            SkyLayerKind::Horizon {
                distance,
                arc,
                facing,
            } => {
                self.put(&[1])?;
                self.f32s(&[distance.unwrap_or(0.0), arc, facing])?;
            }
        }
        self.driven(layer.speed)?;
        self.f32s(&[layer.emissive])?;
        for image in [
            Some(layer.colour),
            layer.normal,
            layer.glow_image,
            layer.dither,
        ] {
            self.put(&image.unwrap_or(NO_IMAGE).to_le_bytes())?;
        }
        for helpers in [&layer.glow, &layer.visible] {
            self.put(&[helpers.len() as u8])?;
            helpers.iter().try_for_each(|helper| self.helper(helper))?;
        }
        self.put(&(layer.skip.len() as u32).to_le_bytes())?;
        self.put(&layer.skip)
    }

    fn helper(&mut self, helper: &SkyHelper) -> io::Result<()> {
        let (kind, control, transition) = match helper.rule {
            SkyHelperRule::DrivenBy {
                control,
                transition,
            } => (0, control, transition),
            SkyHelperRule::Streak { control, .. } => (1, control, SkyTransition::Cut),
            SkyHelperRule::Blink { .. } => (2, NO_CONTROL, SkyTransition::Cut),
        };
        let transition = match transition {
            SkyTransition::Stutter => 0,
            SkyTransition::Fade => 1,
            SkyTransition::Cut => 2,
        };
        self.put(&[kind, control, transition])?;
        self.f32s(&[helper.span.unwrap_or(0.0), helper.facing])?;
        let mut lights = None;
        match &helper.rule {
            SkyHelperRule::DrivenBy { .. } => {}
            SkyHelperRule::Streak {
                width,
                colour,
                lights: placed,
                ..
            } => {
                debug_assert_eq!(placed.len(), helper.orders.len());
                self.f32s(&[*width])?;
                self.f32s(colour)?;
                lights = Some(placed);
            }
            SkyHelperRule::Blink { seconds, share } => self.f32s(&[*seconds, *share])?,
        }
        self.put(&[helper.orders.len() as u8])?;
        for (at, image) in helper.orders.iter().enumerate() {
            self.put(&image.to_le_bytes())?;
            if let Some(lights) = lights {
                self.f32s(&lights[at])?;
            }
        }
        Ok(())
    }
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    /// How many controls the level holds, once read.
    controls: usize,
}

impl Reader<'_> {
    fn run(&mut self, len: usize, what: &str) -> crate::Result<&[u8]> {
        let bytes = self
            .data
            .get(self.at..)
            .and_then(|rest| rest.get(..len))
            .ok_or_else(|| eof(format!("Sky section truncated at {what}")))?;
        self.at += len;
        Ok(bytes)
    }

    fn bytes<const N: usize>(&mut self, what: &str) -> crate::Result<[u8; N]> {
        Ok(self.run(N, what)?.try_into().expect("a run of N bytes"))
    }

    fn u8(&mut self, what: &str) -> crate::Result<u8> {
        self.bytes(what).map(u8::from_le_bytes)
    }

    fn u16(&mut self, what: &str) -> crate::Result<u16> {
        self.bytes(what).map(u16::from_le_bytes)
    }

    fn u32(&mut self, what: &str) -> crate::Result<u32> {
        self.bytes(what).map(u32::from_le_bytes)
    }

    fn number(&mut self, bound: SkyBound, what: &str) -> crate::Result<f32> {
        let value = self.bytes(what).map(f32::from_le_bytes)?;
        if !bound.accepts(value) {
            return Err(invalid(format!(
                "Sky {what} is {value}; it must be {}",
                bound.words
            )));
        }
        Ok(value)
    }

    fn vec3(&mut self, bound: SkyBound, what: &str) -> crate::Result<[f32; 3]> {
        Ok([
            self.number(bound, what)?,
            self.number(bound, what)?,
            self.number(bound, what)?,
        ])
    }

    /// A length where a stored 0 means there is none.
    fn optional_length(&mut self, what: &str) -> crate::Result<Option<f32>> {
        let value = self.number(bounds::AT_LEAST_ZERO, what)?;
        Ok((value > 0.0).then_some(value))
    }

    /// Refuses a count the rest of the section cannot hold, before it sizes
    /// anything.
    fn fits(&self, count: usize, record_bytes: usize, what: &str) -> crate::Result<()> {
        let remaining = self.data.len() - self.at;
        if count > remaining / record_bytes {
            return Err(eof(format!(
                "Sky {what} {count} exceeds what the remaining {remaining} bytes can hold"
            )));
        }
        Ok(())
    }

    fn capped(&mut self, most: usize, what: &str) -> crate::Result<usize> {
        let count = usize::from(self.u8(what)?);
        if count > most {
            return Err(invalid(format!("Sky {what} {count} is above {most}")));
        }
        Ok(count)
    }

    fn name(&mut self, what: &str) -> crate::Result<String> {
        let len = usize::from(self.u8(what)?);
        let name = self.run(len, what)?;
        std::str::from_utf8(name)
            .ok()
            .filter(|name| is_sky_name(name))
            .map(str::to_owned)
            .ok_or_else(|| invalid(format!("Sky {what} is not a sky or control name")))
    }

    fn controls(&mut self) -> crate::Result<Vec<SkyControl>> {
        self.controls = self.capped(MAX_SKY_CONTROLS, "control count")?;
        let mut controls = Vec::<SkyControl>::with_capacity(self.controls);
        for index in 0..self.controls {
            let name = self.name(&format!("control {index} name"))?;
            if controls.iter().any(|control| control.name == name) {
                return Err(invalid(format!("Sky holds control '{name}' twice")));
            }
            let start = self.number(bounds::START, &format!("control '{name}' start"))?;
            controls.push(SkyControl { name, start });
        }
        Ok(controls)
    }

    fn control(&mut self, what: &str) -> crate::Result<Option<u8>> {
        let control = self.u8(&format!("{what} control"))?;
        if control == NO_CONTROL {
            return Ok(None);
        }
        if usize::from(control) >= self.controls {
            return Err(invalid(format!(
                "Sky {what} follows control {control}, but the level holds {}",
                self.controls
            )));
        }
        Ok(Some(control))
    }

    fn driven(&mut self, bound: SkyBound, what: &str) -> crate::Result<DrivenNumber> {
        let control = self.control(what)?;
        let from = self.number(bound, what)?;
        let to = self.number(bound, what)?;
        if control.is_none() && from != to {
            return Err(invalid(format!(
                "Sky {what} follows no control but has two ends, {from} and {to}"
            )));
        }
        Ok(DrivenNumber { control, from, to })
    }

    fn sky(&mut self, index: u16) -> crate::Result<SkyRecord> {
        let name = self.name(&format!("{index} name"))?;
        let what = |field: &str| format!("'{name}' {field}");
        let anchor = self.vec3(bounds::FINITE, &what("anchor"))?;
        let zenith = self.vec3(bounds::AT_LEAST_ZERO, &what("zenith"))?;
        let horizon = self.vec3(bounds::AT_LEAST_ZERO, &what("horizon"))?;
        let wind = self.number(bounds::FINITE, &what("wind"))?;
        let moon_angles = self.vec3(bounds::FINITE, &what("moon angles"))?;
        let moon_colour = self.vec3(bounds::AT_LEAST_ZERO, &what("moon colour"))?;
        let city_glow = self.vec3(bounds::AT_LEAST_ZERO, &what("city glow"))?;
        let city_glow_strength = self.driven(bounds::AT_LEAST_ZERO, &what("city glow strength"))?;
        let layer_count = self.capped(MAX_SKY_LAYERS, &what("layer count"))?;
        let layers = (0..layer_count)
            .map(|layer| self.layer(&what(&format!("layer {layer}"))))
            .collect::<crate::Result<_>>()?;
        Ok(SkyRecord {
            anchor,
            zenith,
            horizon,
            wind,
            moon_angles,
            moon_colour,
            city_glow,
            city_glow_strength,
            layers,
            name,
        })
    }

    fn layer(&mut self, what: &str) -> crate::Result<SkyLayer> {
        let field = |name: &str| format!("{what} {name}");
        let kind = match self.u8(&field("kind"))? {
            0 => SkyLayerKind::Overhead {
                height: self.number(bounds::LENGTH, &field("height"))?,
                texel: self.number(bounds::LENGTH, &field("texel"))?,
                tilt: self.number(bounds::TILT, &field("tilt"))?,
                facing: self.number(bounds::FINITE, &field("facing"))?,
            },
            1 => SkyLayerKind::Horizon {
                distance: self.optional_length(&field("distance"))?,
                arc: self.number(bounds::ARC, &field("arc"))?,
                facing: self.number(bounds::FINITE, &field("facing"))?,
            },
            kind => return Err(invalid(format!("Sky {what} kind {kind} is unknown"))),
        };
        let speed = self.driven(bounds::FINITE, &field("speed"))?;
        let emissive = self.number(bounds::EMISSIVE, &field("emissive"))?;
        let colour = self.u16(&field("colour"))?;
        if colour == NO_IMAGE {
            return Err(invalid(format!("Sky {what} has no colour image")));
        }
        let mut beside = |name| {
            let image = self.u16(&field(name))?;
            crate::Result::Ok((image != NO_IMAGE).then_some(image))
        };
        let normal = beside("normals")?;
        let glow_image = beside("glow image")?;
        let dither = beside("dither")?;
        if glow_image.is_none() && emissive != 0.0 {
            return Err(invalid(format!(
                "Sky {what} has no glow image but an emissive of {emissive}"
            )));
        }
        let glow = self.helpers(&field("glow"))?;
        let visible = self.helpers(&field("visible"))?;
        let tiles = self.u32(&field("skip map"))? as usize;
        let skip = self.run(tiles, &field("skip map"))?.to_vec();
        if let Some(class) = skip.iter().find(|&&class| class > SKIP_SOLID) {
            return Err(invalid(format!(
                "Sky {what} skip value {class} is unknown; the last is {SKIP_SOLID}"
            )));
        }
        Ok(SkyLayer {
            kind,
            speed,
            emissive,
            colour,
            normal,
            glow_image,
            dither,
            glow,
            visible,
            skip,
        })
    }

    fn helpers(&mut self, what: &str) -> crate::Result<Vec<SkyHelper>> {
        let count = self.capped(MAX_SKY_HELPERS, &format!("{what} helper count"))?;
        (0..count)
            .map(|index| self.helper(&format!("{what} helper {index}")))
            .collect()
    }

    fn helper(&mut self, what: &str) -> crate::Result<SkyHelper> {
        let field = |name: &str| format!("{what} {name}");
        let kind = self.u8(&field("type"))?;
        let control = self.control(what)?;
        let transition = match self.u8(&field("transition"))? {
            0 => SkyTransition::Stutter,
            1 => SkyTransition::Fade,
            2 => SkyTransition::Cut,
            other => {
                return Err(invalid(format!("Sky {what} transition {other} is unknown")));
            }
        };
        let span = self.optional_length(&field("span"))?;
        let facing = self.number(bounds::FINITE, &field("facing"))?;
        let driving = control.ok_or_else(|| invalid(format!("Sky {what} follows no control")));
        let mut rule = match kind {
            0 => SkyHelperRule::DrivenBy {
                control: driving?,
                transition,
            },
            1 => SkyHelperRule::Streak {
                control: driving?,
                width: self.number(bounds::WIDTH, &field("width"))?,
                colour: self.vec3(bounds::AT_LEAST_ZERO, &field("colour"))?,
                lights: Vec::new(),
            },
            2 => SkyHelperRule::Blink {
                seconds: self.number(bounds::AT_LEAST_ZERO, &field("seconds"))?,
                share: self.number(bounds::SHARE, &field("share"))?,
            },
            other => return Err(invalid(format!("Sky {what} type {other} is unknown"))),
        };
        let count = usize::from(self.u8(&field("order map count"))?);
        let streak = matches!(rule, SkyHelperRule::Streak { .. });
        if (streak && count == 0) || (!streak && count > 1) {
            return Err(invalid(format!("Sky {what} holds {count} order maps")));
        }
        let mut orders = Vec::with_capacity(count);
        for _ in 0..count {
            orders.push(self.u16(&field("order map"))?);
            if let SkyHelperRule::Streak { lights, .. } = &mut rule {
                let at = field("light");
                lights.push([
                    self.number(bounds::FINITE, &at)?,
                    self.number(bounds::FINITE, &at)?,
                ]);
            }
        }
        Ok(SkyHelper {
            rule,
            span,
            facing,
            orders,
        })
    }

    fn image(&mut self, index: usize, data: &Arc<Vec<u8>>) -> crate::Result<StoredSkyImage> {
        let what = format!("image {index}");
        let format = self.u8(&what)?;
        let format = SkyImageFormat::from_u8(format)
            .ok_or_else(|| invalid(format!("Sky {what} format {format} is unknown")))?;
        let width = self.u16(&what)?;
        let height = self.u16(&what)?;
        let codec = self.u32(&what)?;
        let len = self.u32(&what)? as usize;
        let start = self.at;
        self.run(len, &format!("{what} bytes"))?;
        Ok(StoredSkyImage {
            format,
            width,
            height,
            codec,
            stored: StoredBytes::of(data, start..start + len),
        })
    }

    fn textures(&mut self, skies: usize) -> crate::Result<Vec<SkyTexture>> {
        let count = self.u32("texture count")? as usize;
        self.fits(count, TEXTURE_RECORD_BYTES, "texture count")?;
        let mut textures = Vec::<SkyTexture>::with_capacity(count);
        for _ in 0..count {
            let texture = self.u32("texture index")?;
            let sky = self.u16("texture's sky")?;
            if textures.last().is_some_and(|last| last.texture >= texture) {
                return Err(invalid(format!(
                    "Sky texture {texture} does not follow the one before it"
                )));
            }
            if usize::from(sky) >= skies {
                return Err(invalid(format!(
                    "Sky texture {texture} wears sky {sky}, but the level holds {skies}"
                )));
            }
            textures.push(SkyTexture { texture, sky });
        }
        Ok(textures)
    }
}
