// Declared material glow: what a script says a model's glowing materials do.
// Descriptor data only; evaluation lives above this crate.
// See: context/lib/scripting.md §7 · context/lib/rendering_pipeline.md §7.8, §9

use std::sync::Arc;

use crate::PresentationEasing;

/// Linear RGB, each channel in `[0, 1]`, multiplied into the material's own
/// `extras.emissive` colour.
pub type GlowColor = [f32; 3];

/// The colour of a glow that authors none.
pub const GLOW_WHITE: GlowColor = [1.0, 1.0, 1.0];

/// One steady glow. `strength` multiplies the material's authored
/// `extras.emissive`: finite and at least 0. Strength 0 is a declared dark
/// glow, which is not the same as declaring none.
///
/// None of the glow types implement `Serialize`: a glow is each peer's own
/// presentation, so no wire row, tuning payload, digest or save can carry one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowLevel {
    pub strength: f32,
    pub color: GlowColor,
}

/// A glow that runs through samples over a period. `glow.pulse`,
/// `glow.flicker` and `glow.curve` all arrive as this, sampled by the SDK from
/// the same shapes emissive volumes use.
///
/// `strength` holds at least one sample, each finite and at least 0, spaced
/// evenly from the start of the period to its end: N samples are N - 1
/// intervals, as an emissive volume's brightness curve reads them.
/// `play_count` `None` loops; `Some(n)`, n at least 1, plays `n` periods and
/// then holds the last sample.
///
/// Samples are shared, so a clone onto a live component copies no curve.
#[derive(Debug, Clone, PartialEq)]
pub struct GlowCurve {
    /// Finite and above 0.
    pub period_ms: f32,
    pub strength: Arc<[f32]>,
    pub play_count: Option<u32>,
    pub color: GlowColor,
}

/// A glow that needs nothing but time: legal on a mesh, an animation state, a
/// projectile's model body and a weapon.
#[derive(Debug, Clone, PartialEq)]
pub enum GlowDescriptor {
    Steady(GlowLevel),
    Curve(GlowCurve),
}

impl GlowDescriptor {
    /// The greatest strength it declares.
    pub fn brightest(&self) -> f32 {
        match self {
            Self::Steady(level) => level.strength,
            Self::Curve(curve) => curve.strength.iter().copied().fold(0.0, f32::max),
        }
    }
}

/// Heat that exists only to be seen: each shot adds to it, and it cools when
/// the shots stop. It gates nothing and never overheats.
///
/// `heat_per_shot`, `hot_at` and `cool_per_second` are finite and above 0;
/// `cool_delay_ms` is finite and at least 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualHeat {
    /// May exceed `hot_at`: one shot then reaches full.
    pub heat_per_shot: f32,
    /// The heat that shows `hot`, and the most there can be.
    pub hot_at: f32,
    pub cool_per_second: f32,
    /// How long after the last shot cooling starts.
    pub cool_delay_ms: f32,
    /// Shapes heat ÷ `hot_at` into how far the glow stands from `cold` to
    /// `hot`, warming and cooling alike.
    pub easing: PresentationEasing,
}

/// A weapon's glow. One that follows the weapon's own state exists only here:
/// no mesh, animation state or projectile can hold it.
#[derive(Debug, Clone, PartialEq)]
pub struct WeaponGlowDescriptor {
    /// What it shows with no charge held.
    pub uncharged: UnchargedGlow,
    /// `glow.byCharge`: what a held charge brings `uncharged` to, blending as it
    /// grows. Some lane of the weapon or of one of its modes charges.
    pub full: Option<GlowLevel>,
}

impl From<UnchargedGlow> for WeaponGlowDescriptor {
    fn from(uncharged: UnchargedGlow) -> Self {
        Self {
            uncharged,
            full: None,
        }
    }
}

/// Every weapon glow but `glow.byCharge`, which wraps one of these.
#[derive(Debug, Clone, PartialEq)]
pub enum UnchargedGlow {
    /// A glow that ignores the weapon's state.
    Plain(GlowDescriptor),
    /// Between `cold` and `hot` as heat rises; `overheated` replaces both while
    /// the weapon is locked out. The weapon has a heat resource.
    ByHeat {
        cold: GlowLevel,
        hot: GlowLevel,
        overheated: Option<GlowDescriptor>,
    },
    /// `glow.byHeat` with `visualHeat`: between `cold` and `hot` as the
    /// weapon's visual heat rises. The weapon has no heat resource.
    ByVisualHeat {
        cold: GlowLevel,
        hot: GlowLevel,
        visual_heat: VisualHeat,
    },
    /// Between `empty` and `full` as the weapon's magazine (or direct carrier
    /// count when it has no magazine) fills. The weapon has an `ammo` block.
    ByAmmo { empty: GlowLevel, full: GlowLevel },
}
