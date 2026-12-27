// Impact dispatch vocabulary: the IR inputs and command-target tokens every
// damage chokepoint fire publishes to impact policies.
//
// See: context/lib/scripting.md §11 (Impact policies)

use glam::Vec3;

use super::allegiance::AllegianceStamp;
use super::health::{DamageProducer, HitFacing};
use crate::registry::EntityId;
use postretro_foundation::{IrType, IrValue};

/// Exact numeric IR vocabulary published by every impact dispatch.
///
/// The command-target tokens are intentionally absent: the IR only carries
/// numbers and booleans, while entity references travel on a separate channel.
pub const IMPACT_AMOUNT_INPUT: &str = "@impact.amount";
pub const IMPACT_HEALTH_BEFORE_INPUT: &str = "@impact.healthBefore";
pub const IMPACT_HEALTH_AFTER_INPUT: &str = "@impact.healthAfter";
pub const IMPACT_MAX_HEALTH_INPUT: &str = "@impact.maxHealth";
/// The incoming amount after hit zones, before the friendly-fire row, type
/// and layers.
pub const IMPACT_RAW_INPUT: &str = "@impact.raw";
/// The layers' share of points dealt.
pub const IMPACT_ABSORBED_INPUT: &str = "@impact.absorbed";
/// This hit took some layer from above zero to zero.
pub const IMPACT_BROKE_INPUT: &str = "@impact.broke";
/// The friendly-fire row's damage scale on this hit, 1 when no row applies.
pub const IMPACT_DAMAGE_SCALE_INPUT: &str = "@impact.damageScale";
/// Prefix of the per-type Bools: `@impact.type.<name>` is true when the hit
/// dealt that registered type, the mod's default included. Each binds against
/// the registered vocabulary, so a type's identity never enters the IR.
pub const IMPACT_TYPE_INPUT_PREFIX: &str = "@impact.type.";
/// Prefix of the per-status Bools: `@impact.status.<name>` is true when the
/// hit is a tick of that registered status.
pub const IMPACT_STATUS_INPUT_PREFIX: &str = "@impact.status.";

pub const IMPACT_DISPATCH_INPUTS: [(&str, IrType); 8] = [
    (IMPACT_AMOUNT_INPUT, IrType::Number),
    (IMPACT_HEALTH_BEFORE_INPUT, IrType::Number),
    (IMPACT_HEALTH_AFTER_INPUT, IrType::Number),
    (IMPACT_MAX_HEALTH_INPUT, IrType::Number),
    (IMPACT_RAW_INPUT, IrType::Number),
    (IMPACT_ABSORBED_INPUT, IrType::Number),
    (IMPACT_BROKE_INPUT, IrType::Bool),
    (IMPACT_DAMAGE_SCALE_INPUT, IrType::Number),
];

/// Exact command-target token for the damaged entity in an impact dispatch.
pub const IMPACT_TARGET_TOKEN: &str = "@impact.target";

/// Exact command-target token for the attacker in an impact dispatch.
pub const IMPACT_SOURCE_TOKEN: &str = "@impact.source";

/// One observable fire of the damage chokepoint.
///
/// Numeric fields bind through [`IMPACT_DISPATCH_INPUTS`]. `target` and
/// `source` are opaque command-target values keyed by [`IMPACT_TARGET_TOKEN`]
/// and [`IMPACT_SOURCE_TOKEN`], respectively; they are never IR leaves.
#[derive(Debug, Clone, PartialEq)]
pub struct ImpactDispatch {
    /// Points dealt: the total drained from layers and health after type
    /// multipliers and resistances. Health's share is unfloored.
    pub amount: f32,
    /// The incoming amount after hit zones, before the friendly-fire row, type
    /// and layers.
    pub raw: f32,
    /// The layers' share of `amount`.
    pub absorbed: f32,
    /// This hit took some layer from above zero to zero.
    pub broke: bool,
    /// The registered damage type the hit dealt, the mod's default included.
    /// `None` for an untyped hit.
    pub damage_type: Option<u16>,
    /// The friendly-fire row's damage scale on this hit, 1 when no row
    /// applies.
    pub damage_scale: f32,
    pub health_before: f32,
    /// The raw post-subtraction value before the stored health is floored.
    pub health_after: f32,
    pub max_health: f32,
    pub target: EntityId,
    pub source: Option<EntityId>,
    /// The hit's source id, as the contributor ledger records it: an applied
    /// status keys to it when the hit has no damager.
    pub source_id: String,
    /// The registered status this hit is a tick of; `None` for any other hit.
    pub status: Option<u16>,
    /// Carried from [`DamageContext::stamp`](super::health::DamageContext::stamp)
    /// to the statuses this impact applies. Evaluator-only, like `point`.
    pub stamp: Option<AllegianceStamp>,
    pub producer: DamageProducer,
    /// World-space contact point carried from [`DamageContext::point`].
    /// Evaluator-only: never an IR input, so [`Self::ir_values`] omits it.
    pub point: Option<Vec3>,
    /// Carried from [`DamageContext::facing`](super::health::DamageContext::facing).
    /// Evaluator-only, like `point`.
    pub facing: HitFacing,
}

impl ImpactDispatch {
    /// Values for the numeric half of the impact dispatch scope, ordered by
    /// the fixed vocabulary so a later consumer can seed a bound scope directly.
    pub fn ir_values(&self) -> [(&'static str, IrValue); 8] {
        [
            (IMPACT_AMOUNT_INPUT, IrValue::Number(self.amount)),
            (
                IMPACT_HEALTH_BEFORE_INPUT,
                IrValue::Number(self.health_before),
            ),
            (
                IMPACT_HEALTH_AFTER_INPUT,
                IrValue::Number(self.health_after),
            ),
            (IMPACT_MAX_HEALTH_INPUT, IrValue::Number(self.max_health)),
            (IMPACT_RAW_INPUT, IrValue::Number(self.raw)),
            (IMPACT_ABSORBED_INPUT, IrValue::Number(self.absorbed)),
            (IMPACT_BROKE_INPUT, IrValue::Bool(self.broke)),
            (
                IMPACT_DAMAGE_SCALE_INPUT,
                IrValue::Number(self.damage_scale),
            ),
        ]
    }
}
