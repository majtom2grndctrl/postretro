// Checking one layer: its kind, its numbers and its images' names.
// See: context/lib/resource_management.md §4.9

use postretro_level_format::emissive::clamp_authored;
use postretro_level_format::sky::bounds::{self, SkyBound};
use postretro_level_format::sky::is_sky_name;
use serde_json::Value;

use crate::descriptor::{
    ControlDescriptor, DrivenNumberDescriptor, LayerDescriptor, LayerKindDescriptor, LayerOrigin,
    NumberDescriptor,
};
use crate::fields::{Fields, Read, number, shown};
use crate::helper::helpers;
use crate::place::{WIDEST_DRIFTING_ARC, across};
use crate::warning::{Fault, SkyWarning};

/// Warnings gathered so far, each once.
#[derive(Debug, Default)]
pub(crate) struct Notes(Vec<SkyWarning>);

impl Notes {
    pub fn note(&mut self, warning: SkyWarning) {
        // One control is read again wherever it is used.
        if !self.0.contains(&warning) {
            self.0.push(warning);
        }
    }

    pub fn strangers(&mut self, sky: &str, layer: Option<&str>, fields: Vec<String>) {
        for field in fields {
            let fault = Fault::at(field, "this build knows no such field");
            self.note(fault.warn(sky, layer, "it is ignored"));
        }
    }

    pub fn into_inner(self) -> Vec<SkyWarning> {
        self.0
    }
}

/// How a warning names the layer at `place`, counted from 1 at the farthest.
pub(crate) fn label(place: usize, value: &Value) -> String {
    let image = match value.get("image").and_then(Value::as_str) {
        Some(image) => format!(" ({image})"),
        None => String::new(),
    };
    match origin(value) {
        None => format!("layer {place}{image}"),
        Some(LayerOrigin::Named(name)) => format!("layer {place} '{name}'{image}"),
        Some(LayerOrigin::Unnamed) => {
            format!("layer {place} from a defineSkyLayer with no name{image}")
        }
    }
}

fn origin(value: &Value) -> Option<LayerOrigin> {
    value.get("from").map(|from| match from.as_str() {
        Some(name) if !name.is_empty() => LayerOrigin::Named(name.to_owned()),
        _ => LayerOrigin::Unnamed,
    })
}

const SHARED_FIELDS: [&str; 9] = [
    "kind", "from", "image", "dither", "speed", "emissive", "glow", "visible", "facing",
];

pub(crate) fn read(
    value: &Value,
    (sky, label): (&str, &str),
    wind: f32,
    notes: &mut Notes,
) -> Read<LayerDescriptor> {
    let fields = Fields::new(value, "")?;
    let (kind, own) = read_kind(&fields)?;
    let layer = LayerDescriptor {
        from: origin(value),
        kind,
        image: image_name(fields.need("image")?, "image")?,
        dither: fields
            .get("dither")
            .map(|name| image_name(name, "dither"))
            .transpose()?,
        speed: match fields.get("speed") {
            Some(_) => driven_number(&fields, "speed", bounds::FINITE, notes)?,
            None => NumberDescriptor::Fixed(0.0),
        },
        emissive: fields
            .get("emissive")
            .map(|value| emissive(value, (sky, label), notes)),
        glow: helpers(&fields, "glow", (sky, label), notes)?,
        visible: helpers(&fields, "visible", (sky, label), notes)?,
    };
    let known = [SHARED_FIELDS.as_slice(), own].concat();
    notes.strangers(sky, Some(label), fields.strangers(&known));
    if let LayerKindDescriptor::Horizon { arc, facing, .. } = kind
        && arc > WIDEST_DRIFTING_ARC
        && layer.speed.ends() != [0.0; 2]
        && across(wind, facing) != 0.0
    {
        let fault = Fault::at(
            "arc",
            format!("it drifts, but spans {arc} degrees; past {WIDEST_DRIFTING_ARC} it cannot"),
        );
        notes.note(fault.warn(sky, Some(label), "it stands still"));
    }
    Ok(layer)
}

/// A layer's kind with the numbers it alone has, and their fields' names.
fn read_kind(fields: &Fields<'_>) -> Read<(LayerKindDescriptor, &'static [&'static str])> {
    let facing = || Ok(fields.optional("facing", bounds::FINITE)?.unwrap_or(0.0));
    match fields.tag("kind") {
        Some("overhead") => {
            let kind = LayerKindDescriptor::Overhead {
                height: fields.number("height", bounds::LENGTH)?,
                texel: fields.number("texel", bounds::LENGTH)?,
                tilt: fields.optional("tilt", bounds::TILT)?.unwrap_or(0.0),
                facing: facing()?,
            };
            Ok((kind, &["height", "texel", "tilt"]))
        }
        Some("horizon") => {
            let kind = LayerKindDescriptor::Horizon {
                distance: fields.optional("distance", bounds::LENGTH)?,
                arc: fields.optional("arc", bounds::ARC)?.unwrap_or(360.0),
                facing: facing()?,
            };
            Ok((kind, &["distance", "arc"]))
        }
        Some("failed") => {
            let reason = fields.tag("reason").unwrap_or("it gave no reason");
            Err(Fault {
                field: None,
                problem: format!("the function that makes it failed: {reason}"),
            })
        }
        _ => {
            let problem = match fields.get("kind") {
                Some(kind) => format!("{} is not a layer kind this build knows", shown(kind)),
                None => "it is missing".to_owned(),
            };
            Err(Fault::at("kind", problem))
        }
    }
}

/// Reads as a texture's `emissive` in `materials.toml` does: no value costs the
/// layer.
fn emissive(value: &Value, (sky, label): (&str, &str), notes: &mut Notes) -> f32 {
    let mut warn = |problem: String, outcome: &str| {
        notes.note(Fault::at("emissive", problem).warn(sky, Some(label), outcome));
    };
    match value.as_f64() {
        Some(number) => {
            let (strength, clamped) = clamp_authored(number, &number);
            if let Some((problem, outcome)) = clamped {
                warn(problem, &outcome);
            }
            strength
        }
        None if value.is_null() => {
            warn("it is not a finite number".to_owned(), "reading 1");
            1.0
        }
        None => {
            warn(format!("{} is not a number", shown(value)), "reading 1");
            1.0
        }
    }
}

/// An image's path under `textures/`. Nothing it can say leads out of there.
pub(crate) fn image_name(value: &Value, path: &str) -> Read<String> {
    let fault = |problem: &str| Err(Fault::at(path, format!("{} {problem}", shown(value))));
    let Some(name) = value.as_str() else {
        return fault("is not an image's name");
    };
    let leads_down = name
        .split('/')
        .all(|step| !step.is_empty() && step != "." && step != "..");
    if !leads_down || name.contains(['\\', ':', '\0']) {
        return fault("is not a path under the mod's textures/");
    }
    if name.to_ascii_lowercase().ends_with(".png") {
        return fault("has an extension; an image is named without one");
    }
    Ok(name.to_owned())
}

/// A number, or `drivenBy` with two ends.
pub(crate) fn driven_number(
    fields: &Fields<'_>,
    field: &str,
    bound: SkyBound,
    notes: &mut Notes,
) -> Read<NumberDescriptor> {
    let (value, path) = (fields.need(field)?, fields.path(field));
    if !value.is_object() {
        return number(value, bound, &path).map(NumberDescriptor::Fixed);
    }
    let driven = Fields::new(value, &path)?;
    if driven.tag("bind") != Some("drivenNumber") {
        return Err(Fault::at(
            path,
            "it is a number, so it takes one, or drivenBy(control, { from, to })",
        ));
    }
    Ok(NumberDescriptor::Driven(DrivenNumberDescriptor {
        control: control(&driven, notes)?,
        from: driven.number("from", bound)?,
        to: driven.number("to", bound)?,
    }))
}

pub(crate) fn control(fields: &Fields<'_>, notes: &mut Notes) -> Read<ControlDescriptor> {
    let (value, path) = (fields.need("control")?, fields.path("control"));
    if value.get("kind").and_then(Value::as_str) != Some("skyControl") {
        return Err(Fault::at(
            path,
            format!("{} is not a control made by defineSkyControl", shown(value)),
        ));
    }
    let control = Fields::new(value, &path)?;
    let name = control.text("name")?;
    if !is_sky_name(name) {
        return Err(Fault::at(
            control.path("name"),
            format!("{name:?} is not a name of up to 64 letters, digits and _ . : -"),
        ));
    }
    let start = match control.get("start") {
        None => 1.0,
        Some(start) => number(start, bounds::START, "start").unwrap_or_else(|fault| {
            let clamped = match start.as_f64() {
                Some(number) => number.clamp(0.0, 1.0) as f32,
                None => 1.0,
            };
            notes.note(SkyWarning {
                field: None,
                message: format!(
                    "sky control '{name}', `start`: {}; reading {clamped}",
                    fault.problem
                ),
                ..SkyWarning::default()
            });
            clamped
        }),
    };
    Ok(ControlDescriptor {
        name: name.to_owned(),
        start,
    })
}
