// Checked skies made into a level's Sky section: images read, bounded, stored once, tiles mapped.
// See: context/lib/resource_management.md §4.9 · build_pipeline.md §PRL section IDs

use std::collections::{BTreeMap, BTreeSet};

use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sky::{
    DrivenNumber, MAX_SKY_CONTROLS, MAX_SKY_IMAGE_BYTES, MAX_SKY_IMAGE_SIDE, MAX_SKY_LAYERS,
    SkyControl, SkyHelper, SkyHelperRule, SkyImage, SkyImageFormat, SkyLayer, SkyLayerKind,
    SkyRecord, SkySection, SkyTransition, StoredSkyImage,
};
use serde::{Deserialize, Serialize};

use crate::check::{CheckedLayer, CheckedSky};
use crate::descriptor::{
    ControlDescriptor, HelperDescriptor, LayerDescriptor, LayerKindDescriptor, NumberDescriptor,
    TransitionDescriptor,
};
use crate::images::{GLOW, NORMALS, SkyImageFiles, decode_png, png_size};
use crate::place::horizon_scroll;
use crate::skip::SkipMap;
use crate::streak::streak_start;
use crate::warning::{Fault, LAYER_DROPPED, SKY_DROPPED, SkyWarning};

/// Images a section can index: one value of a `u16` says there is none.
const MOST_IMAGES: usize = u16::MAX as usize;

/// A level's skies ready to store, but for what only its faces can say: every
/// anchor is at the origin and no texture wears a sky yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Assembled {
    pub section: SkySection,
    /// Parallel to the section's skies.
    pub skies: Vec<AssembledSky>,
    pub warnings: Vec<SkyWarning>,
}

/// What is said about a baked sky beside what the level stores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssembledSky {
    pub dropped_layers: usize,
    /// How a warning names each layer the sky kept.
    pub layers: Vec<String>,
}

/// Bakes `skies` in order, each image once however many layers name it. A sky
/// that would pass the level's bound on controls or image bytes is dropped, and
/// a later one that fits still goes in. Holds the stored images, and beside them
/// one image being read.
pub fn assemble(skies: &[CheckedSky], files: &dyn SkyImageFiles, codec: BlockCodec) -> Assembled {
    let mut level = Level {
        files,
        codec,
        section: SkySection::default(),
        held: BTreeMap::new(),
        decoded_bytes: 0,
        conflicts: BTreeSet::new(),
    };
    let mut assembled = Assembled::default();
    for sky in skies {
        let mark = level.mark();
        match level.sky(sky, &mut assembled.warnings) {
            Ok((record, said)) => {
                level.section.skies.push(record);
                assembled.skies.push(said);
            }
            Err(fault) => {
                level.return_to(&mark);
                let name = &sky.descriptor.name;
                assembled.warnings.push(fault.warn(name, None, SKY_DROPPED));
            }
        }
    }
    let conflicts = level.conflicts.into_iter().map(|message| SkyWarning {
        message,
        ..SkyWarning::default()
    });
    assembled.warnings.extend(conflicts);
    assembled.section = level.section;
    assembled
}

type ImageKey = (String, SkyImageFormat);

struct Level<'a> {
    files: &'a dyn SkyImageFiles,
    codec: BlockCodec,
    section: SkySection,
    held: BTreeMap<ImageKey, u16>,
    decoded_bytes: u64,
    /// Controls named with two starts.
    conflicts: BTreeSet<String>,
}

/// How much of the level was settled at some point.
struct Mark {
    controls: usize,
    images: usize,
    decoded_bytes: u64,
    conflicts: BTreeSet<String>,
}

/// What a fault costs.
enum Loss {
    Layer(Fault),
    Sky(Fault),
}

impl From<Fault> for Loss {
    fn from(fault: Fault) -> Self {
        Self::Layer(fault)
    }
}

/// What a layer reads an image for.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Colour,
    Normals,
    Glow,
    Dither,
    /// An order map: of a streak or not, and what it can say of a tile.
    Order {
        streak: bool,
        lies_on_image: bool,
        hides: bool,
    },
}

struct Want {
    key: ImageKey,
    /// The field that names it.
    field: String,
    role: Role,
}

impl Level<'_> {
    fn mark(&self) -> Mark {
        Mark {
            controls: self.section.controls.len(),
            images: self.section.images.len(),
            decoded_bytes: self.decoded_bytes,
            conflicts: self.conflicts.clone(),
        }
    }

    fn return_to(&mut self, mark: &Mark) {
        self.section.controls.truncate(mark.controls);
        self.conflicts.clone_from(&mark.conflicts);
        self.forget_images(mark);
    }

    fn forget_images(&mut self, mark: &Mark) {
        self.section.images.truncate(mark.images);
        self.held
            .retain(|_, image| usize::from(*image) < mark.images);
        self.decoded_bytes = mark.decoded_bytes;
    }

    fn sky(
        &mut self,
        sky: &CheckedSky,
        warnings: &mut Vec<SkyWarning>,
    ) -> Result<(SkyRecord, AssembledSky), Fault> {
        let descriptor = &sky.descriptor;
        let name = &descriptor.name;
        let strength = &descriptor.city_glow.strength;
        let mut record = SkyRecord {
            name: name.clone(),
            anchor: [0.0; 3],
            zenith: descriptor.zenith,
            horizon: descriptor.horizon,
            wind: descriptor.wind,
            moon_angles: descriptor.moon.angles,
            moon_colour: descriptor.moon.color,
            city_glow: descriptor.city_glow.color,
            city_glow_strength: self.driven(strength, |end| end)?,
            layers: Vec::new(),
        };
        let mut said = AssembledSky {
            dropped_layers: sky.dropped_layers,
            layers: Vec::new(),
        };
        for (at, layer) in sky.layers.iter().enumerate() {
            if record.layers.len() == MAX_SKY_LAYERS {
                let extra = sky.layers.len() - at;
                said.dropped_layers += extra;
                let full = Fault::at("layers", format!("a sky takes {MAX_SKY_LAYERS} layers"));
                let outcome = format!("the nearest {extra} are dropped, from {}", layer.label);
                warnings.push(full.warn(name, None, &outcome));
                break;
            }
            let mark = self.mark();
            match self.layer(layer, (name, descriptor.wind), warnings) {
                Ok(baked) => {
                    record.layers.push(baked);
                    said.layers.push(layer.label.clone());
                }
                Err(Loss::Layer(fault)) => {
                    self.forget_images(&mark);
                    said.dropped_layers += 1;
                    warnings.push(fault.warn(name, Some(&layer.label), LAYER_DROPPED));
                }
                Err(Loss::Sky(fault)) => return Err(fault),
            }
        }
        Ok((record, said))
    }

    fn layer(
        &mut self,
        checked: &CheckedLayer,
        (sky, wind): (&str, f32),
        warnings: &mut Vec<SkyWarning>,
    ) -> Result<SkyLayer, Loss> {
        let layer = &checked.descriptor;
        let wants = self.measured(layer)?;

        let mut skip = None;
        let mut beside = [None; 3];
        let mut colour = 0;
        let mut orders = Vec::new();
        let glows = wants.iter().any(|want| want.role == Role::Glow);
        for want in &wants {
            let (index, image) = self.image(want)?;
            match (want.role, &mut skip) {
                (Role::Colour, skip) => {
                    colour = index;
                    *skip = Some(SkipMap::new(&image));
                }
                (Role::Normals, _) => beside[0] = Some(index),
                (Role::Glow, Some(skip)) => {
                    beside[1] = Some(index);
                    skip.glow(&image);
                }
                // It leaves clear paint clear and solid paint solid, so the
                // skip map holds.
                (Role::Dither, _) => beside[2] = Some(index),
                (
                    Role::Order {
                        streak,
                        lies_on_image,
                        hides,
                    },
                    Some(skip),
                ) => {
                    if lies_on_image && hides {
                        skip.hides(&image);
                    }
                    if lies_on_image && streak && !glows {
                        skip.streak(&image);
                    }
                    let light = if streak {
                        streak_start(&image)
                    } else {
                        [0.0; 2]
                    };
                    orders.push((index, light));
                }
                (_, None) => unreachable!("the colour image is the first a layer wants"),
            }
        }
        let mut skip = skip.expect("a layer always wants its colour image");
        let on_image = matches!(layer.kind, LayerKindDescriptor::Horizon { .. });
        if on_image
            && layer
                .visible
                .iter()
                .any(|helper| helper.orders().is_empty())
        {
            skip.hides_all();
        }

        let [normal, glow_image, dither] = beside;
        if layer.emissive.is_some() && glow_image.is_none() {
            let dark = Fault::at(
                "emissive",
                format!("there is no {}{GLOW} image", layer.image),
            );
            warnings.push(dark.warn(sky, Some(&checked.label), "it is ignored"));
        }
        let (kind, scroll) = kind(layer.kind, wind);
        let mut orders = orders.into_iter();
        Ok(SkyLayer {
            kind,
            speed: self.driven(&layer.speed, scroll).map_err(Loss::Sky)?,
            emissive: glow_image.map_or(0.0, |_| layer.emissive.unwrap_or(1.0)),
            colour,
            normal,
            glow_image,
            dither,
            glow: self.helpers(&layer.glow, &mut orders)?,
            visible: self.helpers(&layer.visible, &mut orders)?,
            skip: skip.classes(),
        })
    }

    /// Every image `layer` reads, colour first, once each is known to be there
    /// and in bounds. None of them has been decoded.
    fn measured(&self, layer: &LayerDescriptor) -> Result<Vec<Want>, Loss> {
        let mut wants = Vec::new();
        let mut size = [0; 2];
        let mut fresh = BTreeMap::new();
        for want in wants_of(layer) {
            let optional = matches!(want.role, Role::Normals | Role::Glow);
            let Some(measured) = self.measure(&want)? else {
                if optional {
                    continue;
                }
                let missing = format!("there is no textures/{}.png", want.key.0);
                return Err(Fault::at(want.field, missing).into());
            };
            if want.role == Role::Colour {
                size = measured;
            } else if optional && measured != size {
                let [[w, h], [cw, ch]] = [measured, size];
                let unlike = format!(
                    "textures/{}.png is {w} by {h}, but the image it lies on is {cw} by {ch}",
                    want.key.0
                );
                return Err(Fault::at(want.field, unlike).into());
            }
            if !self.held.contains_key(&want.key) {
                let [width, height] = measured;
                fresh.insert(want.key.clone(), want.key.1.decoded_bytes(width, height));
            }
            wants.push(want);
        }
        let bytes = self.decoded_bytes + fresh.values().sum::<u64>();
        if bytes > MAX_SKY_IMAGE_BYTES {
            return Err(Loss::Sky(Fault {
                field: None,
                problem: format!(
                    "the level's sky images would decode to {bytes} bytes with it, past \
                     {MAX_SKY_IMAGE_BYTES}"
                ),
            }));
        }
        if self.section.images.len() + fresh.len() > MOST_IMAGES {
            return Err(Loss::Sky(Fault {
                field: None,
                problem: format!("the level's skies would hold more than {MOST_IMAGES} images"),
            }));
        }
        Ok(wants)
    }

    /// An image's size, `None` if there is no such file.
    fn measure(&self, want: &Want) -> Result<Option<[u32; 2]>, Fault> {
        if let Some(&held) = self.held.get(&want.key) {
            let held = &self.section.images[usize::from(held)];
            return Ok(Some([held.width.into(), held.height.into()]));
        }
        let Some(bytes) = self.read(want)? else {
            return Ok(None);
        };
        let size = png_size(&bytes).map_err(|reason| damaged(want, reason))?;
        if size.iter().any(|&side| side > MAX_SKY_IMAGE_SIDE) {
            let [width, height] = size;
            return Err(Fault::at(
                &want.field,
                format!(
                    "textures/{}.png is {width} by {height}; a side is at most \
                     {MAX_SKY_IMAGE_SIDE} texels",
                    want.key.0
                ),
            ));
        }
        Ok(Some(size))
    }

    fn read(&self, want: &Want) -> Result<Option<Vec<u8>>, Fault> {
        self.files
            .read(&want.key.0)
            .map_err(|error| damaged(want, error))
    }

    /// An image's index and texels, storing it if no layer has named it yet.
    fn image(&mut self, want: &Want) -> Result<(u16, SkyImage), Fault> {
        if let Some(&held) = self.held.get(&want.key) {
            let image = self.section.images[usize::from(held)].decode();
            return Ok((held, image.map_err(|reason| damaged(want, reason))?));
        }
        let image = {
            let bytes = self
                .read(want)?
                .ok_or_else(|| damaged(want, "it is gone"))?;
            decode_png(&bytes, want.key.1).map_err(|reason| damaged(want, reason))?
        };
        self.decoded_bytes += image.bytes.len() as u64;
        let index = self.section.images.len() as u16;
        self.section
            .images
            .push(StoredSkyImage::encode(&image, self.codec));
        self.held.insert(want.key.clone(), index);
        Ok((index, image))
    }

    fn control(&mut self, control: &ControlDescriptor) -> Result<u8, Fault> {
        let controls = &mut self.section.controls;
        if let Some(at) = controls.iter().position(|held| held.name == control.name) {
            let (name, first, second) = (&control.name, controls[at].start, control.start);
            if first != second {
                self.conflicts.insert(format!(
                    "sky control '{name}' starts at {first} in one place and at {second} in \
                     another; {first} stands"
                ));
            }
            return Ok(at as u8);
        }
        if controls.len() == MAX_SKY_CONTROLS {
            return Err(Fault {
                field: None,
                problem: format!(
                    "the level's skies would use more than {MAX_SKY_CONTROLS} controls with it, \
                     '{}' among them",
                    control.name
                ),
            });
        }
        controls.push(SkyControl {
            name: control.name.clone(),
            start: control.start,
        });
        Ok((controls.len() - 1) as u8)
    }

    /// `number` with `turned` applied to both its ends.
    fn driven(
        &mut self,
        number: &NumberDescriptor,
        turned: impl Fn(f32) -> f32,
    ) -> Result<DrivenNumber, Fault> {
        let [from, to] = number.ends().map(turned);
        let control = number.control();
        let control = control.map(|control| self.control(control)).transpose()?;
        Ok(DrivenNumber { control, from, to })
    }

    /// `helpers` with their maps taken from `orders`, which lists every map of
    /// the layer in turn.
    fn helpers(
        &mut self,
        helpers: &[HelperDescriptor],
        orders: &mut impl Iterator<Item = (u16, [f32; 2])>,
    ) -> Result<Vec<SkyHelper>, Loss> {
        let mut baked = Vec::with_capacity(helpers.len());
        for helper in helpers {
            let control = helper.control().map(|control| self.control(control));
            let control = control.transpose().map_err(Loss::Sky)?;
            let (maps, lights): (Vec<u16>, Vec<[f32; 2]>) =
                orders.take(helper.orders().len()).unzip();
            let moved = || control.expect("a helper that a control moves names one");
            let rule = match helper {
                HelperDescriptor::DrivenBy(helper) => SkyHelperRule::DrivenBy {
                    control: moved(),
                    transition: match helper.transition {
                        TransitionDescriptor::Stutter => SkyTransition::Stutter,
                        TransitionDescriptor::Fade => SkyTransition::Fade,
                        TransitionDescriptor::Cut => SkyTransition::Cut,
                    },
                },
                HelperDescriptor::Streak(helper) => SkyHelperRule::Streak {
                    control: moved(),
                    width: helper.width,
                    colour: helper.color,
                    lights,
                },
                HelperDescriptor::Blink(helper) => SkyHelperRule::Blink {
                    seconds: helper.seconds,
                    share: helper.share,
                },
            };
            let place = helper.place();
            baked.push(SkyHelper {
                rule,
                span: place.span,
                facing: place.facing,
                orders: maps,
            });
        }
        Ok(baked)
    }
}

fn damaged(want: &Want, reason: impl std::fmt::Display) -> Fault {
    let problem = format!("textures/{}.png cannot be read: {reason}", want.key.0);
    Fault::at(&want.field, problem)
}

/// Its colour, what may lie beside it, its dither, then `glow`'s order maps and `visible`'s.
fn wants_of(layer: &LayerDescriptor) -> Vec<Want> {
    let lies_on_image = matches!(layer.kind, LayerKindDescriptor::Horizon { .. });
    let own = |beside: &str, format, role| Want {
        key: (format!("{}{beside}", layer.image), format),
        field: "image".to_owned(),
        role,
    };
    let mut wants = vec![
        own("", SkyImageFormat::Colour, Role::Colour),
        own(NORMALS, SkyImageFormat::Normal, Role::Normals),
        own(GLOW, SkyImageFormat::Colour, Role::Glow),
    ];
    wants.extend(layer.dither.iter().map(|tile| Want {
        key: (tile.clone(), SkyImageFormat::Order),
        field: "dither".to_owned(),
        role: Role::Dither,
    }));
    for (property, helpers) in [("glow", &layer.glow), ("visible", &layer.visible)] {
        for (at, helper) in helpers.iter().enumerate() {
            let field = match helpers.len() {
                1 => format!("{property}.order"),
                _ => format!("{property}[{at}].order"),
            };
            wants.extend(helper.orders().iter().map(|order| Want {
                key: (order.clone(), SkyImageFormat::Order),
                field: field.clone(),
                role: Role::Order {
                    streak: matches!(helper, HelperDescriptor::Streak(_)),
                    lies_on_image,
                    hides: property == "visible",
                },
            }));
        }
    }
    wants
}

/// A layer's kind as the level stores it, and what turns its authored speed
/// into the one it draws with.
fn kind(kind: LayerKindDescriptor, wind: f32) -> (SkyLayerKind, Box<dyn Fn(f32) -> f32>) {
    match kind {
        LayerKindDescriptor::Overhead {
            height,
            texel,
            tilt,
            facing,
        } => {
            let kind = SkyLayerKind::Overhead {
                height,
                texel,
                tilt,
                facing,
            };
            (kind, Box::new(|speed| speed))
        }
        LayerKindDescriptor::Horizon {
            distance,
            arc,
            facing,
        } => {
            let kind = SkyLayerKind::Horizon {
                distance,
                arc,
                facing,
            };
            (
                kind,
                Box::new(move |speed| horizon_scroll(speed, wind, facing, arc)),
            )
        }
    }
}

#[cfg(test)]
#[path = "assemble_tests.rs"]
mod tests;
