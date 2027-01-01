// Health descriptor: hit points, hitbox and hit-zone multipliers authored on an
// entity's `components.health` block.
// See: context/lib/entity_model.md §Components

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::data_descriptors::{DescriptorError, ImpactBlock, NumberOrIr};
use crate::defense::{
    HandleRef, LAYER_CAPACITY_RANGE, LAYER_DELAY_MS_RANGE, LAYER_RATE_RANGE, MULTIPLIER_RANGE,
};
use crate::ir::IrNode;

/// Valid evaluated range of `components.health.max`: at least `1.0`, so an
/// expression that evaluates to zero or less clamps to `1.0` (`items.md` §1).
pub const HEALTH_MAX_RANGE: (f32, f32) = (1.0, f32::MAX);

/// Placeholder literal `max` stored on [`HealthDescriptor`] when `max` is an
/// expression, before entity-scoped evaluation runs.
pub const DEFAULT_EXPR_HEALTH_MAX: f32 = 100.0;

/// Authored health component preset attached to an entity type descriptor.
/// `max` is the entity's hit-point ceiling (a literal `>= 1` or an expression
/// stored in `max_expr`); the optional `hitbox` makes the entity a hitscan and
/// swept-projectile target (one world-aligned AABB, fixed per archetype).
/// Wire keys are camelCase. Runtime data-archetype spawn materializes this into
/// a health component with `current == max`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(try_from = "RawHealthDescriptor", into = "RawHealthDescriptor")]
pub struct HealthDescriptor {
    pub max: f32,
    /// Present when `components.health.max` was authored as a Number expression.
    pub max_expr: Option<IrNode>,
    pub hitbox: Option<HitboxDescriptor>,
    /// Per-skeletal-zone damage multipliers, tag → factor (e.g. `"head" → 1.5`).
    /// A shot landing on a tagged zone scales the weapon's payload by this
    /// factor; an absent zone or an unlisted tag applies `1.0`. Each factor must
    /// be finite and `>= 0`. Defaults to empty (every zone applies `1.0`).
    pub zone_multipliers: HashMap<String, f32>,
    /// Defense layers in drain order: each drains before health on every hit.
    pub layers: Vec<DefenseLayerEntry>,
    /// Health's own resistance per damage type, keyed by type name: scales
    /// that type on health only. A missing key is ×1.
    pub resist: BTreeMap<String, NumberOrIr>,
    /// How the body answers a hit. `None` leaves it to the mod's body default.
    /// Each peer reads it from its own descriptor, so it is never serialized;
    /// the script readers set it after deserializing the rest.
    pub impact: Option<ImpactBlock>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawHealthDescriptor {
    max: NumberOrIr,
    #[serde(default)]
    hitbox: Option<HitboxDescriptor>,
    #[serde(default, rename = "zoneMultipliers")]
    zone_multipliers: HashMap<String, f32>,
    #[serde(default)]
    layers: Vec<DefenseLayerEntry>,
    #[serde(default)]
    resist: BTreeMap<String, NumberOrIr>,
}

impl From<HealthDescriptor> for RawHealthDescriptor {
    fn from(desc: HealthDescriptor) -> Self {
        let max = match desc.max_expr {
            Some(node) => NumberOrIr::Ir(node),
            None => NumberOrIr::Literal(desc.max),
        };
        Self {
            max,
            hitbox: desc.hitbox,
            zone_multipliers: desc.zone_multipliers,
            layers: desc.layers,
            resist: desc.resist,
        }
    }
}

impl TryFrom<RawHealthDescriptor> for HealthDescriptor {
    type Error = String;

    fn try_from(raw: RawHealthDescriptor) -> Result<Self, Self::Error> {
        let (max, max_expr) = match raw.max {
            NumberOrIr::Literal(value) => (value, None),
            NumberOrIr::Ir(node) => (DEFAULT_EXPR_HEALTH_MAX, Some(node)),
        };
        Ok(Self {
            max,
            max_expr,
            hitbox: raw.hitbox,
            zone_multipliers: raw.zone_multipliers,
            layers: raw.layers,
            resist: raw.resist,
            impact: None,
        })
    }
}

/// A handle reference as authored, kept raw so a bad one is reported with
/// its key path instead of a bare serde message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AuthoredHandle(pub serde_json::Value);

impl AuthoredHandle {
    pub fn from_handle(handle: &HandleRef) -> Self {
        Self(serde_json::to_value(handle).expect("handle refs serialize"))
    }

    /// The handle this value carries, or a diagnostic naming `path`.
    pub fn handle(&self, path: &str) -> Result<HandleRef, String> {
        HandleRef::from_json(&self.0).map_err(|error| format!("`{path}`: {error}"))
    }
}

/// One defense layer on a descriptor: the layer kind it is an instance of,
/// its capacity and recharge, and its own resistances. Each parameter is a
/// literal or a Number expression.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DefenseLayerEntry {
    pub layer: AuthoredHandle,
    pub capacity: NumberOrIr,
    #[serde(default)]
    pub recharge_delay_ms: Option<NumberOrIr>,
    #[serde(default)]
    pub recharge_rate: Option<NumberOrIr>,
    /// This layer's resistance per damage type, keyed by type name: scales
    /// that type on this layer only.
    #[serde(default)]
    pub resist: BTreeMap<String, NumberOrIr>,
}

/// Authored hitbox sub-block: one world-aligned AABB. `half_extents` is the
/// box half-size on each axis; `offset` (zero when absent) shifts the box
/// center: a descriptor with `behavior` measures it from the feet; anything
/// else from the entity's transform position, which for a `movement` pawn is
/// its capsule centre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitboxDescriptor {
    pub half_extents: [f32; 3],
    #[serde(default)]
    pub offset: Option<[f32; 3]>,
}

impl HealthDescriptor {
    /// Authored `max` as a [`NumberOrIr`] for parameter binding and validation.
    pub fn authored_max(&self) -> NumberOrIr {
        match &self.max_expr {
            Some(node) => NumberOrIr::Ir(node.clone()),
            None => NumberOrIr::Literal(self.max),
        }
    }

    /// Validate bounds serde cannot enforce (the `LightDescriptor::validate`
    /// precedent): literal `max` finite and `>= 1` (or IR within depth/node
    /// caps); each `halfExtents` element finite and `> 0`; each `offset`
    /// element finite.
    pub fn validate(self) -> Result<Self, DescriptorError> {
        if let Some(node) = &self.max_expr {
            crate::weapon_activation::check_activation_ir_caps(node).map_err(|error| {
                DescriptorError::InvalidShape {
                    reason: format!("`components.health.max` expression {error}"),
                }
            })?;
        } else if !self.max.is_finite() || self.max < 1.0 {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`components.health.max` must be a finite value >= 1.0, got {}",
                    self.max
                ),
            });
        }
        if let Some(hitbox) = self.hitbox.as_ref() {
            for (axis, value) in ["x", "y", "z"].iter().zip(hitbox.half_extents) {
                if !value.is_finite() || value <= 0.0 {
                    return Err(DescriptorError::InvalidShape {
                        reason: format!(
                            "`components.health.hitbox.halfExtents.{axis}` must be a finite value > 0.0, got {value}"
                        ),
                    });
                }
            }
            if let Some(offset) = hitbox.offset {
                for (axis, value) in ["x", "y", "z"].iter().zip(offset) {
                    if !value.is_finite() {
                        return Err(DescriptorError::InvalidShape {
                            reason: format!(
                                "`components.health.hitbox.offset.{axis}` must be a finite value, got {value}"
                            ),
                        });
                    }
                }
            }
        }
        let mut kinds: Vec<String> = Vec::with_capacity(self.layers.len());
        for (index, entry) in self.layers.iter().enumerate() {
            let path = format!("components.health.layers[{index}]");
            let handle = entry
                .layer
                .handle(&format!("{path}.layer"))
                .map_err(|reason| DescriptorError::InvalidShape { reason })?;
            let name = handle
                .expect_layer()
                .map_err(|error| DescriptorError::InvalidShape {
                    reason: format!("`{path}.layer`: {error}"),
                })?;
            if kinds.iter().any(|kind| kind == name) {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`{path}.layer`: layer `{name}` is listed twice in one `layers`"
                    ),
                });
            }
            kinds.push(name.to_string());
            check_parameter(
                &format!("{path}.capacity"),
                &entry.capacity,
                LAYER_CAPACITY_RANGE,
            )?;
            if let Some(delay) = &entry.recharge_delay_ms {
                check_parameter(
                    &format!("{path}.rechargeDelayMs"),
                    delay,
                    LAYER_DELAY_MS_RANGE,
                )?;
            }
            if let Some(rate) = &entry.recharge_rate {
                check_parameter(&format!("{path}.rechargeRate"), rate, LAYER_RATE_RANGE)?;
            }
            for (key, value) in &entry.resist {
                check_parameter(&format!("{path}.resist.{key}"), value, MULTIPLIER_RANGE)?;
            }
        }
        for (key, value) in &self.resist {
            check_parameter(
                &format!("components.health.resist.{key}"),
                value,
                MULTIPLIER_RANGE,
            )?;
        }
        for (tag, factor) in &self.zone_multipliers {
            if !factor.is_finite() || *factor < 0.0 {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`components.health.zoneMultipliers.{tag}` must be a finite value >= 0.0, got {factor}"
                    ),
                });
            }
        }
        Ok(self)
    }
}

/// A literal must sit inside its range; an expression must fit the
/// depth-32 / 256-node cap. Expression results clamp at evaluation instead.
pub(super) fn check_parameter(
    path: &str,
    value: &NumberOrIr,
    range: (f32, f32),
) -> Result<(), DescriptorError> {
    match value {
        NumberOrIr::Literal(literal) => {
            if literal.is_finite() && (range.0..=range.1).contains(literal) {
                Ok(())
            } else {
                Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`{path}` must be a finite value in [{}, {}], got {literal}",
                        range.0, range.1
                    ),
                })
            }
        }
        NumberOrIr::Ir(node) => {
            crate::weapon_activation::check_activation_ir_caps(node).map_err(|error| {
                DescriptorError::InvalidShape {
                    reason: format!("`{path}` expression {error}"),
                }
            })
        }
    }
}
