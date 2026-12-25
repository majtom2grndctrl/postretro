// A mod's skies as one versioned JSON document, and the validator both its readers share.
// See: context/lib/resource_management.md §4.8

use std::collections::BTreeSet;

use postretro_level_format::sky::{bounds, is_sky_name};
use serde::Serialize;
use serde_json::Value;

use crate::descriptor::{CityGlow, LayerDescriptor, Moon, SkyDescriptor};
use crate::fields::{Fields, Read, shown};
use crate::layer::{self, Notes};
use crate::warning::{Fault, LAYER_DROPPED, SKY_DROPPED, SkyWarning};

/// The document's format epoch; any other version is refused.
pub const SKY_DOCUMENT_VERSION: u64 = 1;

/// `{ "version": 1, "skies": [ … ] }`: the skies a mod's sky module lists, as
/// its script left them. Only the envelope has been read.
///
/// In it, a number JSON cannot hold is null, `layers` nests lists at any depth,
/// each control is written out wherever it is used, and `from` is absent on a
/// layer no `defineSkyLayer` function made and null where that function has no
/// name.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyDocument {
    skies: Vec<Value>,
}

/// One sky with every value in bounds. What its images hold is still unread.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckedSky {
    pub descriptor: SkyDescriptor,
    /// Farthest first.
    pub layers: Vec<CheckedLayer>,
    /// Layers left out, each with its warning.
    pub dropped_layers: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckedLayer {
    /// How a warning names it: its place in the sky, the function that made it
    /// and its image.
    pub label: String,
    pub descriptor: LayerDescriptor,
}

impl SkyDocument {
    /// The error is a reason the whole document cannot be read.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut document: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let version = document.get("version").and_then(Value::as_u64);
        if version != Some(SKY_DOCUMENT_VERSION) {
            return Err(format!(
                "its version is {}; this build reads {SKY_DOCUMENT_VERSION}",
                document.get("version").map_or("missing".into(), shown)
            ));
        }
        match document.get_mut("skies").map(Value::take) {
            Some(Value::Array(skies)) => Ok(Self { skies }),
            _ => Err("it holds no `skies` list".to_owned()),
        }
    }

    /// Whether it lists a sky called `name`, sound or not.
    pub fn lists(&self, name: &str) -> bool {
        self.skies.iter().any(|sky| name_of(sky) == Some(name))
    }

    /// Checks the skies `used` asks for, in the order the mod lists them, and
    /// leaves the rest unread: a level hears nothing of a sky it does not show.
    pub fn check(&self, used: impl Fn(&str) -> bool) -> (Vec<CheckedSky>, Vec<SkyWarning>) {
        let mut skies = Vec::new();
        let mut warnings = Notes::default();
        let mut seen = BTreeSet::new();
        for (place, value) in (1..).zip(&self.skies) {
            let Some(name) = name_of(value) else {
                warnings.note(SkyWarning {
                    message: format!(
                        "sky {place} in the mod's list has no name of up to 64 letters, digits \
                         and _ . : -; nothing can wear it"
                    ),
                    ..SkyWarning::default()
                });
                continue;
            };
            if !used(name) {
                continue;
            }
            if !seen.insert(name) {
                let twice = Fault {
                    field: None,
                    problem: "the mod lists two skies by this name".to_owned(),
                };
                warnings.note(twice.warn(name, None, "the first stands"));
                continue;
            }
            match read_sky(value, name, &mut warnings) {
                Ok(sky) => skies.push(sky),
                Err(fault) => warnings.note(fault.warn(name, None, SKY_DROPPED)),
            }
        }
        (skies, warnings.into_inner())
    }
}

fn name_of(sky: &Value) -> Option<&str> {
    sky.get("name")
        .and_then(Value::as_str)
        .filter(|name| is_sky_name(name))
}

fn read_sky(value: &Value, name: &str, notes: &mut Notes) -> Read<CheckedSky> {
    let fields = Fields::new(value, "")?;
    let colour = bounds::AT_LEAST_ZERO;
    let moon = Fields::new(fields.need("moon")?, "moon")?;
    let glow = Fields::new(fields.need("cityGlow")?, "cityGlow")?;
    let descriptor = SkyDescriptor {
        name: name.to_owned(),
        zenith: fields.triple("zenith", colour)?,
        horizon: fields.triple("horizon", colour)?,
        wind: fields.number("wind", bounds::FINITE)?,
        moon: Moon {
            angles: moon.triple("angles", bounds::FINITE)?,
            color: moon.triple("color", colour)?,
        },
        city_glow: CityGlow {
            color: glow.triple("color", colour)?,
            strength: layer::driven_number(&glow, "strength", colour, notes)?,
        },
    };
    let listed = fields.need("layers")?;
    if !listed.is_array() {
        return Err(Fault::at(
            "layers",
            format!("{} is not a list of layers", shown(listed)),
        ));
    }
    for (fields, known) in [
        (&fields, SKY_FIELDS.as_slice()),
        (&moon, &["angles", "color"]),
        (&glow, &["color", "strength"]),
    ] {
        notes.strangers(name, None, fields.strangers(known));
    }

    let mut flat = Vec::new();
    flatten(listed, &mut flat);
    let mut layers = Vec::new();
    let mut dropped_layers = 0;
    for (place, value) in (1..).zip(flat) {
        let label = layer::label(place, value);
        match layer::read(value, (name, &label), descriptor.wind, notes) {
            Ok(descriptor) => layers.push(CheckedLayer { label, descriptor }),
            Err(fault) => {
                dropped_layers += 1;
                notes.note(fault.warn(name, Some(&label), LAYER_DROPPED));
            }
        }
    }
    Ok(CheckedSky {
        descriptor,
        layers,
        dropped_layers,
    })
}

const SKY_FIELDS: [&str; 8] = [
    "kind", "name", "zenith", "horizon", "wind", "moon", "cityGlow", "layers",
];

/// Lists nest at any depth; the parser has already bounded how deep.
fn flatten<'a>(value: &'a Value, flat: &mut Vec<&'a Value>) {
    match value {
        Value::Array(list) => list.iter().for_each(|value| flatten(value, flat)),
        value => flat.push(value),
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
