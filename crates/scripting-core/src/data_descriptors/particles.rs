// `particles` manifest drain: both runtimes convert each effect handle to JSON
// and parse it here, so they judge each layer alike. Ranges live on
// `ParticleEffect::validate` in foundation.
// See: context/lib/scripting.md §2

use std::sync::Arc;

use super::conv::PARTICLES_KIND;
use super::declaration_list::{
    ConvertedEntry, DeclarationList, EntryPath, convert_declaration_list_js,
    convert_declaration_list_lua, shape,
};
use super::*;
use serde_json::{Map, Value};

/// Keys a layer may carry. Anything else drops the effect.
const LAYER_KEYS: [&str; 28] = [
    "blend",
    "sprite",
    "delayMs",
    "burst",
    "rate",
    "durationMs",
    "lifetimeMs",
    "spawnArea",
    "direction",
    "spreadDegrees",
    "speed",
    "inheritVelocity",
    "gravityScale",
    "drag",
    "collide",
    "size",
    "sizeOverLifetime",
    "rotationDegrees",
    "spinDegreesPerSecond",
    "stretchMs",
    "frames",
    "color",
    "colorOverLifetime",
    "opacityOverLifetime",
    "emissive",
    "emissiveOverLifetime",
    "scatterBias",
    "pixelLook",
];

const PARTICLES: DeclarationList = DeclarationList {
    field: "particles",
    entries: "particle effects",
};

/// Drain `particles` from a QuickJS manifest object. An effect that is
/// malformed, out of range or a later duplicate drops alone with a warning; a
/// non-array field warns once and declares none. Never rejects the manifest.
pub fn drain_particles_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
    scope: &str,
) -> Result<ParticleEffectRegistry, DescriptorError> {
    let converted = convert_declaration_list_js(ctx, obj, PARTICLES, scope)?;
    Ok(registry_from(scope, converted))
}

/// Drain `particles` from a Luau manifest table: the twin of
/// [`drain_particles_js`].
pub fn drain_particles_lua(
    table: &Table,
    scope: &str,
) -> Result<ParticleEffectRegistry, DescriptorError> {
    let converted = convert_declaration_list_lua(table, PARTICLES, scope)?;
    Ok(registry_from(scope, converted))
}

fn registry_from(scope: &str, converted: Vec<ConvertedEntry>) -> ParticleEffectRegistry {
    ParticleEffectRegistry::from_declarations(
        scope,
        converted
            .into_iter()
            .enumerate()
            .map(|(index, entry)| entry.and_then(|entry| effect_from_json(index, &entry))),
    )
}

/// Parse one converted handle's shape: `{ kind: "particles", name, layers }`.
fn effect_from_json(index: usize, entry: &Value) -> Result<ParticleEffect, DescriptorError> {
    let path = EntryPath::new(PARTICLES.field, index);
    let entry = path.open(entry, "particle effect", &["kind", "name", "layers"])?;
    if entry.get("kind").and_then(Value::as_str) != Some(PARTICLES_KIND) {
        return Err(shape(format!(
            "`{}` must be \"{PARTICLES_KIND}\", as `defineParticles` writes it",
            path.field("kind")
        )));
    }
    let layers = list(path.required(entry, "layers")?).ok_or_else(|| {
        shape(format!(
            "`{}` must be a list of layers",
            path.field("layers")
        ))
    })?;
    let layers: Vec<ParticleLayer> = layers
        .iter()
        .enumerate()
        .map(|(layer, value)| {
            let path = EntryPath::at(path.field(&format!("layers[{layer}]")));
            let entry = path.open(value, "particle layer", &LAYER_KEYS)?;
            layer_from_fields(&Fields { path, entry })
        })
        .collect::<Result<_, _>>()?;
    Ok(ParticleEffect {
        name: Fields { path, entry }.required_string("name")?,
        layers: layers.into(),
    })
}

fn layer_from_fields(fields: &Fields) -> Result<ParticleLayer, DescriptorError> {
    let blend = fields.required_word(
        "blend",
        &[
            ("additive", ParticleBlend::Additive),
            ("cutout", ParticleBlend::Cutout),
        ],
    )?;
    let sprite = fields.required_string("sprite")?;
    fields.path.required(fields.entry, "lifetimeMs")?;
    let mut layer = ParticleLayer::new(blend, &sprite, DrawRange::ZERO);

    set(&mut layer.lifetime_ms, fields.draw("lifetimeMs")?);
    set(&mut layer.delay_ms, fields.draw("delayMs")?);
    set(&mut layer.burst, fields.count("burst")?);
    set(&mut layer.rate, fields.number("rate")?);
    layer.duration_ms = fields.number("durationMs")?;

    layer.spawn_area = fields.spawn_area()?;
    set(&mut layer.direction, fields.direction()?);
    set(&mut layer.spread_degrees, fields.number("spreadDegrees")?);
    set(&mut layer.speed, fields.draw("speed")?);
    set(
        &mut layer.inherit_velocity,
        fields.number("inheritVelocity")?,
    );
    set(&mut layer.gravity_scale, fields.draw("gravityScale")?);
    set(&mut layer.drag, fields.draw("drag")?);
    layer.collide = fields.collide()?;

    layer.size = fields.draw("size")?;
    set(
        &mut layer.size_over_lifetime,
        fields.curve("sizeOverLifetime")?,
    );
    set(&mut layer.rotation_degrees, fields.draw("rotationDegrees")?);
    set(
        &mut layer.spin_degrees_per_second,
        fields.draw("spinDegreesPerSecond")?,
    );
    set(&mut layer.stretch_ms, fields.number("stretchMs")?);
    set(&mut layer.frames, fields.frames()?);
    set(&mut layer.color, fields.color()?);
    set(
        &mut layer.color_over_lifetime,
        fields.color_curve("colorOverLifetime")?,
    );
    set(
        &mut layer.opacity_over_lifetime,
        fields.curve("opacityOverLifetime")?,
    );
    set(&mut layer.emissive, fields.draw("emissive")?);
    set(
        &mut layer.emissive_over_lifetime,
        fields.curve("emissiveOverLifetime")?,
    );
    set(&mut layer.scatter_bias, fields.number("scatterBias")?);
    set(
        &mut layer.pixel_look,
        fields.path.optional_bool(fields.entry, "pixelLook")?,
    );
    Ok(layer)
}

/// Leaves `field` at its default where the author omits it.
fn set<T>(field: &mut T, authored: Option<T>) {
    if let Some(authored) = authored {
        *field = authored;
    }
}

/// A list's entries. Luau spells an empty one `{}`, as it does an empty object.
pub(super) fn list(value: &Value) -> Option<&[Value]> {
    match value {
        Value::Array(entries) => Some(entries),
        Value::Object(entries) if entries.is_empty() => Some(&[]),
        _ => None,
    }
}

fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let entries: &[Value; N] = list(value)?.try_into().ok()?;
    let mut numbers = [0.0; N];
    for (number, entry) in numbers.iter_mut().zip(entries) {
        *number = entry.as_f64()? as f32;
    }
    Some(numbers)
}

/// One object's fields and where it sits.
struct Fields<'a> {
    path: EntryPath,
    entry: &'a Map<String, Value>,
}

impl<'a> Fields<'a> {
    /// The value of `field`; `null` is omitted.
    fn get(&self, field: &str) -> Option<&'a Value> {
        self.entry.get(field).filter(|value| !value.is_null())
    }

    /// Read `field` with `read`, which gives `None` for a value of the wrong
    /// shape. `expected` says the right one.
    fn read<T>(
        &self,
        field: &str,
        expected: &str,
        read: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<Option<T>, DescriptorError> {
        self.get(field)
            .map(|value| {
                read(value).ok_or_else(|| {
                    shape(format!("`{}` must be {expected}", self.path.field(field)))
                })
            })
            .transpose()
    }

    fn required_string(&self, field: &str) -> Result<String, DescriptorError> {
        self.path.required(self.entry, field)?;
        Ok(self
            .path
            .optional_string(self.entry, field)?
            .unwrap_or_default())
    }

    fn required_word<T: Copy>(
        &self,
        field: &str,
        words: &[(&str, T)],
    ) -> Result<T, DescriptorError> {
        word(self.path.required(self.entry, field)?, words).ok_or_else(|| {
            let names: Vec<String> = words
                .iter()
                .map(|(name, _)| format!("\"{name}\""))
                .collect();
            shape(format!(
                "`{}` must be {}",
                self.path.field(field),
                names.join(" or ")
            ))
        })
    }

    fn number(&self, field: &str) -> Result<Option<f32>, DescriptorError> {
        self.path.optional_number(self.entry, field)
    }

    /// One number, or the two ends each particle draws between.
    fn draw(&self, field: &str) -> Result<Option<DrawRange>, DescriptorError> {
        self.read(field, "a number or a `[min, max]` pair", |value| {
            if let Some(number) = value.as_f64() {
                return Some(DrawRange::fixed(number as f32));
            }
            let [min, max] = numbers::<2>(value)?;
            Some(DrawRange::new(min, max))
        })
    }

    /// One whole number, or the two ends of a drawn one.
    fn count(&self, field: &str) -> Result<Option<[u32; 2]>, DescriptorError> {
        let whole = |value: &Value| {
            let number = value.as_f64()?;
            let in_range = (0.0..=f64::from(u32::MAX)).contains(&number);
            (in_range && number.fract() == 0.0).then_some(number as u32)
        };
        self.read(
            field,
            "a whole number of at least 0, or a `[min, max]` pair of them",
            |value| {
                if let Some(count) = whole(value) {
                    return Some([count; 2]);
                }
                let [min, max] = value.as_array()?.as_slice() else {
                    return None;
                };
                Some([whole(min)?, whole(max)?])
            },
        )
    }

    fn curve(&self, field: &str) -> Result<Option<LifetimeCurve>, DescriptorError> {
        self.read(field, "a list of numbers", |value| {
            list(value)?
                .iter()
                .map(|entry| entry.as_f64().map(|number| number as f32))
                .collect::<Option<Arc<[f32]>>>()
        })
    }

    fn color_curve(&self, field: &str) -> Result<Option<LifetimeCurve<[f32; 3]>>, DescriptorError> {
        self.read(field, "a list of `[r, g, b]` colours", |value| {
            list(value)?
                .iter()
                .map(numbers::<3>)
                .collect::<Option<Arc<[[f32; 3]]>>>()
        })
    }

    fn color(&self) -> Result<Option<[[f32; 3]; 2]>, DescriptorError> {
        self.read("color", "`[r, g, b]`, or a pair of them", |value| {
            if let Some(color) = numbers::<3>(value) {
                return Some([color; 2]);
            }
            let [from, to] = value.as_array()?.as_slice() else {
                return None;
            };
            Some([numbers(from)?, numbers(to)?])
        })
    }

    fn direction(&self) -> Result<Option<ParticleDirection>, DescriptorError> {
        let expected = "\"normal\", \"up\", \"shot\", \"reflect\" or a vector, `[x, y, z]`";
        self.read("direction", expected, |value| {
            let words = [
                ("normal", ParticleDirection::Normal),
                ("up", ParticleDirection::Up),
                ("shot", ParticleDirection::Shot),
                ("reflect", ParticleDirection::Reflect),
            ];
            word(value, &words).or_else(|| numbers(value).map(ParticleDirection::Along))
        })
    }

    fn frames(&self) -> Result<Option<ParticleFrames>, DescriptorError> {
        let expected = "\"overLifetime\", \"random\" or `{ fps }`";
        self.read("frames", expected, |value| {
            let words = [
                ("overLifetime", ParticleFrames::OverLifetime),
                ("random", ParticleFrames::Random),
            ];
            word(value, &words)
                .or_else(|| Some(ParticleFrames::PerSecond(number(only(value, "fps")?)?)))
        })
    }

    fn collide(&self) -> Result<Option<ParticleCollide>, DescriptorError> {
        let expected = "\"die\", \"stick\" or `{ bounce }`";
        self.read("collide", expected, |value| {
            let words = [
                ("die", ParticleCollide::Die),
                ("stick", ParticleCollide::Stick),
            ];
            word(value, &words)
                .or_else(|| Some(ParticleCollide::Bounce(number(only(value, "bounce")?)?)))
        })
    }

    fn spawn_area(&self) -> Result<Option<SpawnArea>, DescriptorError> {
        let expected = "`{ radius }` or `{ box: [x, y, z] }`";
        self.read("spawnArea", expected, |value| {
            if let Some(radius) = only(value, "radius") {
                return Some(SpawnArea::Sphere(number(radius)?));
            }
            numbers(only(value, "box")?).map(SpawnArea::Box)
        })
    }
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32)
}

/// What the word `value` stands for.
fn word<T: Copy>(value: &Value, words: &[(&str, T)]) -> Option<T> {
    let authored = value.as_str()?;
    words
        .iter()
        .find(|(name, _)| *name == authored)
        .map(|&(_, meaning)| meaning)
}

/// The value of `key`, if `value` is an object that holds nothing else.
fn only<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let mut fields = value
        .as_object()?
        .iter()
        .filter(|(_, value)| !value.is_null());
    let (name, value) = fields.next()?;
    (name == key && fields.next().is_none()).then_some(value)
}
