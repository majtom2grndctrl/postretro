// Declared model glow: the level a declaration asks for at a moment, and the
// limited level packed into a skinned instance's spare lanes.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter), §9

use postretro_entities::{
    GlowCurve, GlowDescriptor, GlowLevel, UnchargedGlow, WeaponGlowDescriptor,
};

/// The glow that draws a model's materials exactly as authored.
///
/// An instance that declares a glow at some times and not at others (one
/// animation state's, say) asks for this at the others. Declaring nothing
/// shows the same materials, but the limiter reads it as a glow that vanished
/// and would not see a flash between the two.
pub const AUTHORED_GLOW: GlowLevel = GlowLevel {
    strength: 1.0,
    color: [1.0; 3],
};

/// Where an instance's glow stands on the animation clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlowClock {
    /// Animation-clock seconds since the glow started: the instance's spawn,
    /// or the entry of the animation state that declares it. Before the start
    /// reads as the start.
    pub elapsed_seconds: f64,
    /// The instance's offset into a looping curve, as a fraction of its
    /// period. 0 for an animation state's glow. A finite curve ignores it.
    pub phase: f32,
}

/// A weapon's heat, as its glow reads it: its heat resource's, or its visual
/// heat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponHeatReading {
    /// Heat ÷ the heat it overheats at, or shows `hot` at.
    pub fraction: f32,
    /// The overheat latch, which outlasts a fraction of 1 as the weapon cools.
    /// Visual heat has none.
    pub overheated: bool,
}

/// What is known of the state a weapon's glow follows. An absent value shows
/// the glow at rest: cold, idle or full ammo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeaponGlowReading {
    pub heat: Option<WeaponHeatReading>,
    /// The held shot's charge fraction.
    pub charge: Option<f32>,
    /// Magazine ÷ capacity, or carrier resource count ÷ limit when magazineless.
    pub ammo: Option<f32>,
}

/// The level `glow` asks for at `clock`, before the limiter.
pub fn evaluate_glow(glow: &GlowDescriptor, clock: GlowClock) -> GlowLevel {
    match glow {
        GlowDescriptor::Steady(level) => *level,
        GlowDescriptor::Curve(curve) => GlowLevel {
            strength: curve_strength(curve, clock),
            color: curve.color,
        },
    }
}

/// The level a weapon's `glow` asks for at `clock` while the weapon reads
/// `weapon`, before the limiter.
pub fn evaluate_weapon_glow(
    glow: &WeaponGlowDescriptor,
    weapon: WeaponGlowReading,
    clock: GlowClock,
) -> GlowLevel {
    let uncharged = evaluate_uncharged(&glow.uncharged, weapon, clock);
    match glow.full {
        Some(full) => blend(uncharged, full, fraction_or(weapon.charge, 0.0)),
        None => uncharged,
    }
}

fn evaluate_uncharged(
    glow: &UnchargedGlow,
    weapon: WeaponGlowReading,
    clock: GlowClock,
) -> GlowLevel {
    match glow {
        UnchargedGlow::Plain(glow) => evaluate_glow(glow, clock),
        UnchargedGlow::ByHeat {
            cold,
            hot,
            overheated,
        } => match (overheated, weapon.heat) {
            (Some(overheated), Some(heat)) if heat.overheated => evaluate_glow(overheated, clock),
            (_, heat) => blend(
                *cold,
                *hot,
                fraction_or(heat.map(|heat| heat.fraction), 0.0),
            ),
        },
        UnchargedGlow::ByVisualHeat {
            cold,
            hot,
            visual_heat,
        } => {
            let fraction = fraction_or(weapon.heat.map(|heat| heat.fraction), 0.0);
            blend(*cold, *hot, visual_heat.easing.ease(fraction))
        }
        UnchargedGlow::ByAmmo { empty, full } => {
            blend(*empty, *full, fraction_or(weapon.ammo, 1.0))
        }
    }
}

/// A fraction in `[0, 1]`; absent or NaN reads as `rest`.
fn fraction_or(value: Option<f32>, rest: f32) -> f32 {
    value
        .filter(|value| !value.is_nan())
        .map_or(rest, |value| value.clamp(0.0, 1.0))
}

/// Strength and each colour channel, linear from `from` to `to`, exact at both
/// ends.
fn blend(from: GlowLevel, to: GlowLevel, t: f32) -> GlowLevel {
    GlowLevel {
        strength: lerp(from.strength, to.strength, t),
        color: std::array::from_fn(|channel| lerp(from.color[channel], to.color[channel], t)),
    }
}

fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from * (1.0 - t) + to * t
}

/// `curve`'s strength at `clock`: N samples are N − 1 even intervals over one
/// period, linear between. A finite curve holds its last sample once played.
fn curve_strength(curve: &GlowCurve, clock: GlowClock) -> f32 {
    let Some((&last, earlier)) = curve.strength.split_last() else {
        return 0.0;
    };
    // f64, so a long session's clock keeps its place in a short period.
    let periods = clock.elapsed_seconds.max(0.0) * 1000.0 / f64::from(curve.period_ms);
    if !periods.is_finite() {
        return last;
    }
    let cycle = match curve.play_count {
        Some(count) if periods >= f64::from(count) => return last,
        Some(_) => periods.fract(),
        None => (periods + f64::from(clock.phase)).rem_euclid(1.0),
    };
    let at = cycle * earlier.len() as f64;
    let index = at as usize;
    match (curve.strength.get(index), curve.strength.get(index + 1)) {
        (Some(&from), Some(&to)) => lerp(from, to, at.fract() as f32),
        _ => last,
    }
}

/// The most a presented glow may multiply by. A model's shader multiplies it by
/// a material strength of up to `EMISSIVE_VALUE_CEILING` before it caps the
/// product there, and a following light by its intensity, so it stays far from
/// overflow. It is no look limit: a material as dim as 0.0001 still reaches the
/// ceiling under it.
pub(crate) const MAX_GLOW_STRENGTH: f32 = 1.0e6;

/// `level` with a strength in `[0, MAX_GLOW_STRENGTH]` and channels in
/// `[0, 1]`: a bad number asks for nothing, a huge one for the most.
pub(crate) fn sound_level(level: GlowLevel) -> GlowLevel {
    GlowLevel {
        strength: sound_strength(level.strength),
        color: level.color.map(|channel| up_to(channel, 1.0)),
    }
}

/// `strength` in `[0, MAX_GLOW_STRENGTH]`, and 0 for NaN.
pub(crate) fn sound_strength(strength: f32) -> f32 {
    up_to(strength, MAX_GLOW_STRENGTH)
}

fn up_to(value: f32, most: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, most)
    }
}

/// A glow the photosensitivity limiter has passed, which is the only kind a
/// draw takes. `ModelGlowClamp::present` alone makes one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresentedGlow(GlowLevel);

/// Set in the strength lane of every declared glow, so strength 0 packs apart
/// from no glow. A strength is never negative, so its sign bit is free.
const DECLARED: u32 = 1 << 31;
/// The colour lane's bit 0 belongs to the near-camera dissolve; the channels
/// follow it, 10 bits each.
const CHANNEL_SHIFTS: [u32; 3] = [1, 11, 21];
const CHANNEL_MAX: u32 = 0x3ff;

impl PresentedGlow {
    pub(crate) fn limited(level: GlowLevel) -> Self {
        Self(level)
    }

    /// The multiplier on each material's own strength, at most
    /// `MAX_GLOW_STRENGTH`. A light that follows the glow multiplies by this.
    pub fn strength(self) -> f32 {
        self.0.strength
    }

    /// The linear tint, before it packs. A draw takes it packed; tests read it.
    pub fn color(self) -> [f32; 3] {
        self.0.color
    }

    /// Pack into the skinned `Instance.base_and_pad.zw` lanes, which
    /// `skinned_mesh_material.wgsl` decodes. `z` holds the colour, 10 bits a
    /// channel (within 1/2046), and leaves bit 0 clear; `w` holds the strength
    /// as its own f32 bits, exact, with the sign bit marking a declared glow.
    /// An instance with no glow leaves both lanes' glow bits 0.
    pub fn pack(self) -> [u32; 2] {
        let GlowLevel { strength, color } = sound_level(self.0);
        let color = color
            .iter()
            .zip(CHANNEL_SHIFTS)
            .fold(0, |lane, (channel, shift)| {
                lane | (((channel * CHANNEL_MAX as f32).round() as u32) << shift)
            });
        [color, DECLARED | strength.to_bits()]
    }

    /// The CPU twin of the decode in `skinned_mesh_material.wgsl`, for tests:
    /// `None` where the instance declares no glow.
    pub fn unpack([color, strength]: [u32; 2]) -> Option<GlowLevel> {
        (strength & DECLARED != 0).then(|| GlowLevel {
            strength: f32::from_bits(strength & !DECLARED),
            color: CHANNEL_SHIFTS
                .map(|shift| ((color >> shift) & CHANNEL_MAX) as f32 / CHANNEL_MAX as f32),
        })
    }
}

#[cfg(test)]
#[path = "model_glow_tests.rs"]
mod tests;
