// The range each field of a particle effect must keep.
// Caps leave wide room past any sensible look: they stop a slip that would
// hang a frame or leave the range of the maths, and no more.
// See: context/lib/scripting.md §2

use std::fmt;

use super::{
    DrawRange, ParticleCollide, ParticleDirection, ParticleEffect, ParticleFrames, ParticleLayer,
    SpawnArea,
};

const MAX_LAYERS: usize = 64;
const MAX_CURVE_VALUES: usize = 256;
const MAX_TIME_MS: f32 = 600_000.0;
const MAX_COUNT: u32 = 65_536;
const MAX_METRES: f32 = 10_000.0;
const MAX_DEGREES: f32 = 1_000_000.0;
const MAX_SCALE: f32 = 1_000.0;

/// The first field of an effect that is out of range.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleFieldError {
    /// Its authored key path within the effect, as `layers[1].burst`.
    pub field: String,
    /// What it must be.
    pub requirement: String,
    pub got: String,
}

impl fmt::Display for ParticleFieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}, got {}", self.field, self.requirement, self.got)
    }
}

/// Where in the effect a check stands.
struct Checks {
    layer: usize,
}

impl Checks {
    fn fail(&self, field: &str, requirement: String, got: impl fmt::Debug) -> ParticleFieldError {
        ParticleFieldError {
            field: format!("layers[{}].{field}", self.layer),
            requirement,
            got: format!("{got:?}"),
        }
    }

    /// Every one of `values` is finite and from `min` to `max`.
    fn within(
        &self,
        field: &str,
        values: &[f32],
        min: f32,
        max: f32,
    ) -> Result<(), ParticleFieldError> {
        match values
            .iter()
            .find(|value| !value.is_finite() || !(min..=max).contains(*value))
        {
            None => Ok(()),
            Some(value) => Err(self.fail(field, format!("must be from {min} to {max}"), value)),
        }
    }

    /// Finite, above 0 and at most `max`.
    fn above_zero(&self, field: &str, value: f32, max: f32) -> Result<(), ParticleFieldError> {
        if value.is_finite() && value > 0.0 && value <= max {
            return Ok(());
        }
        Err(self.fail(field, format!("must be above 0 and at most {max}"), value))
    }

    fn ordered(&self, field: &str, range: DrawRange) -> Result<(), ParticleFieldError> {
        if range.min <= range.max {
            return Ok(());
        }
        Err(self.fail(
            field,
            "must put its smaller end first".to_owned(),
            [range.min, range.max],
        ))
    }

    fn range(
        &self,
        field: &str,
        range: DrawRange,
        min: f32,
        max: f32,
    ) -> Result<(), ParticleFieldError> {
        self.within(field, &[range.min, range.max], min, max)?;
        self.ordered(field, range)
    }

    fn length<T>(&self, field: &str, curve: &[T]) -> Result<(), ParticleFieldError> {
        if (1..=MAX_CURVE_VALUES).contains(&curve.len()) {
            return Ok(());
        }
        Err(self.fail(
            field,
            format!("must hold from 1 to {MAX_CURVE_VALUES} values"),
            curve.len(),
        ))
    }

    fn curve(&self, field: &str, curve: &[f32], max: f32) -> Result<(), ParticleFieldError> {
        self.length(field, curve)?;
        self.within(field, curve, 0.0, max)
    }
}

impl ParticleEffect {
    /// Check every layer's ranges. An effect that fails is dropped whole.
    pub fn validate(&self) -> Result<(), ParticleFieldError> {
        if !(1..=MAX_LAYERS).contains(&self.layers.len()) {
            return Err(ParticleFieldError {
                field: "layers".to_owned(),
                requirement: format!("must hold from 1 to {MAX_LAYERS} layers"),
                got: self.layers.len().to_string(),
            });
        }
        self.layers
            .iter()
            .enumerate()
            .try_for_each(|(layer, declared)| declared.validate(&Checks { layer }))
    }
}

impl ParticleLayer {
    fn validate(&self, check: &Checks) -> Result<(), ParticleFieldError> {
        if !is_collection_name(&self.sprite) {
            return Err(check.fail(
                "sprite",
                "must name a folder under `textures/`, as `gore/blood_drop`".to_owned(),
                &self.sprite,
            ));
        }
        self.validate_times(check)?;
        self.validate_motion(check)?;
        self.validate_look(check)
    }

    fn validate_times(&self, check: &Checks) -> Result<(), ParticleFieldError> {
        check.range("delayMs", self.delay_ms, 0.0, MAX_TIME_MS)?;
        let [fewest, most] = self.burst;
        if fewest > most || most > MAX_COUNT {
            return Err(check.fail(
                "burst",
                format!("must be from 0 to {MAX_COUNT}, its smaller end first"),
                self.burst,
            ));
        }
        check.within("rate", &[self.rate], 0.0, MAX_COUNT as f32)?;
        if most == 0 && self.rate == 0.0 {
            return Err(ParticleFieldError {
                field: format!("layers[{}]", check.layer),
                requirement: "must have a `burst` or a `rate` above 0".to_owned(),
                got: "neither".to_owned(),
            });
        }
        if let Some(duration) = self.duration_ms {
            check.above_zero("durationMs", duration, MAX_TIME_MS)?;
        }
        for end in [self.lifetime_ms.min, self.lifetime_ms.max] {
            check.above_zero("lifetimeMs", end, MAX_TIME_MS)?;
        }
        check.ordered("lifetimeMs", self.lifetime_ms)
    }

    fn validate_motion(&self, check: &Checks) -> Result<(), ParticleFieldError> {
        match self.spawn_area {
            Some(SpawnArea::Sphere(radius)) => {
                check.within("spawnArea.radius", &[radius], 0.0, MAX_METRES)?;
            }
            Some(SpawnArea::Box(sides)) => {
                check.within("spawnArea.box", &sides, 0.0, MAX_METRES)?;
            }
            None => {}
        }
        if let ParticleDirection::Along(way) = self.direction {
            if !way.iter().all(|axis| axis.is_finite()) || way == [0.0; 3] {
                return Err(check.fail(
                    "direction",
                    "must be finite and point somewhere".to_owned(),
                    way,
                ));
            }
        }
        check.within("spreadDegrees", &[self.spread_degrees], 0.0, 180.0)?;
        check.range("speed", self.speed, 0.0, MAX_METRES)?;
        check.within(
            "inheritVelocity",
            &[self.inherit_velocity],
            -MAX_SCALE,
            MAX_SCALE,
        )?;
        check.range("gravityScale", self.gravity_scale, -MAX_SCALE, MAX_SCALE)?;
        check.range("drag", self.drag, 0.0, MAX_SCALE)?;
        if let Some(ParticleCollide::Bounce(kept)) = self.collide {
            check.within("collide.bounce", &[kept], 0.0, 1.0)?;
        }
        Ok(())
    }

    fn validate_look(&self, check: &Checks) -> Result<(), ParticleFieldError> {
        if let Some(size) = self.size {
            for end in [size.min, size.max] {
                check.above_zero("size", end, MAX_METRES)?;
            }
            check.ordered("size", size)?;
        }
        check.curve("sizeOverLifetime", &self.size_over_lifetime, MAX_SCALE)?;
        check.range(
            "rotationDegrees",
            self.rotation_degrees,
            -MAX_DEGREES,
            MAX_DEGREES,
        )?;
        check.range(
            "spinDegreesPerSecond",
            self.spin_degrees_per_second,
            -MAX_DEGREES,
            MAX_DEGREES,
        )?;
        check.within("stretchMs", &[self.stretch_ms], 0.0, MAX_TIME_MS)?;
        if let ParticleFrames::PerSecond(rate) = self.frames {
            check.above_zero("frames.fps", rate, MAX_SCALE)?;
        }
        check.within("color", self.color.as_flattened(), 0.0, MAX_SCALE)?;
        check.length("colorOverLifetime", &self.color_over_lifetime)?;
        check.within(
            "colorOverLifetime",
            self.color_over_lifetime.as_flattened(),
            0.0,
            MAX_SCALE,
        )?;
        check.curve("opacityOverLifetime", &self.opacity_over_lifetime, 1.0)?;
        check.range("emissive", self.emissive, 0.0, MAX_SCALE)?;
        check.curve(
            "emissiveOverLifetime",
            &self.emissive_over_lifetime,
            MAX_SCALE,
        )?;
        check.within("scatterBias", &[self.scatter_bias], 0.0, 100.0)
    }
}

/// Folder names with a `/` between them, staying under the texture root. An
/// image's own path names no folder.
fn is_collection_name(name: &str) -> bool {
    !name.contains(['\\', ':'])
        && !name.trim_end().to_ascii_lowercase().ends_with(".png")
        && name
            .split('/')
            .all(|part| !matches!(part.trim(), "" | "." | ".."))
}
