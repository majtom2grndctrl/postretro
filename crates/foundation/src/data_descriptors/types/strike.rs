//! Authored strikes: what one swing of a melee action does and when.
//! See: context/lib/entity_model.md §Components (Weapon activations)
use serde::{Deserialize, Serialize};

use super::activation::ShotScaleDescriptor;
use super::weapon_clips::{BodyClipEntry, ViewClipEntry};
use crate::{AuthoredHandle, DescriptorError, KnockbackDescriptor, NumberOrIr};

/// At most this many strikes in one action, the bound a shot action has.
pub const MAX_ACTION_STRIKES: usize = crate::weapon_activation::MAX_ACTIVATION_SHOTS;
/// The longest swing, window or chain a strike may author.
pub const MAX_STRIKE_MS: u32 = 60_000;

/// A span of a swing in whole milliseconds from its start, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StrikeSpanMs {
    pub start_ms: u32,
    pub end_ms: u32,
}

/// Multipliers on a strike's resolved values, authored or inherited. A shot's
/// projectile axes have nothing to scale here, so they are refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct StrikeScaleDescriptor {
    pub damage: NumberOrIr,
    pub reach: NumberOrIr,
    pub knockback_speed: NumberOrIr,
    pub resource_cost: NumberOrIr,
}

impl Default for StrikeScaleDescriptor {
    fn default() -> Self {
        Self {
            damage: 1.0.into(),
            reach: 1.0.into(),
            knockback_speed: 1.0.into(),
            resource_cost: 1.0.into(),
        }
    }
}

impl StrikeScaleDescriptor {
    /// The same axes as a shot's scale, whose `range` a strike calls its reach and
    /// whose projectile axes stay at one.
    pub fn to_shot_scale(&self) -> ShotScaleDescriptor {
        ShotScaleDescriptor {
            damage: self.damage.clone(),
            range: self.reach.clone(),
            knockback_speed: self.knockback_speed.clone(),
            resource_cost: self.resource_cost.clone(),
            ..Default::default()
        }
    }
}

/// One strike. Its name is a label for diagnostics, not a registry key: nothing
/// looks a strike up by it. Every omitted value but `arc` falls back to the
/// weapon's own or to nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StrikeDescriptor {
    pub name: String,
    /// Full angle of the wedge about the wielder's yaw, in degrees.
    pub arc: f32,
    /// Metres from the wielder's body; the weapon's `range` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_type: Option<AuthoredHandle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<StrikeSpanMs>,
    /// When a press continues the combo. Unread on an action's last strike, so
    /// one strike can end one combo and continue another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain: Option<StrikeSpanMs>,
    /// Replaces the weapon's knockback whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knockback: Option<KnockbackDescriptor>,
    #[serde(default)]
    pub scale: StrikeScaleDescriptor,
    /// The swing on the wielder's own view and on its body. An NPC attack's
    /// `release` animates its swing, so it reads neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewClipEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<BodyClipEntry>,
}

impl StrikeDescriptor {
    /// The authored fields only a weapon's swing reads: the release of an NPC's
    /// attack owns its animation, and the graph what follows it.
    pub fn weapon_only_fields(&self) -> impl Iterator<Item = &'static str> {
        [
            ("view", self.view.is_some()),
            ("body", self.body.is_some()),
            ("swingMs", self.swing_ms.is_some()),
            ("chain", self.chain.is_some()),
        ]
        .into_iter()
        .filter_map(|(field, authored)| authored.then_some(field))
    }

    /// The window, at the start tick when none is authored.
    pub fn window_or_start(&self) -> StrikeSpanMs {
        self.window.unwrap_or_default()
    }

    /// The swing's length, which without one ends with the window.
    pub fn swing_or_window_ms(&self) -> u32 {
        self.swing_ms.unwrap_or(self.window_or_start().end_ms)
    }

    /// Everything but `scale`, which compiles with the action. `path` names the
    /// step this strike is listed at. A window may outlast the chain's opening
    /// here, since a host's row carries what its clip resolved to; load refuses
    /// authored numbers that do.
    pub fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        let invalid = |field: &str, reason: String| {
            Err(DescriptorError::InvalidShape {
                reason: format!("`{path}.{field}` {reason} (strike `{}`)", self.name),
            })
        };
        if self.name.trim().is_empty() {
            return invalid("name", "must not be empty".into());
        }
        if !self.arc.is_finite() || self.arc <= 0.0 || self.arc > 360.0 {
            return invalid(
                "arc",
                format!("must be degrees above 0 and at most 360, got {}", self.arc),
            );
        }
        if let Some(reach) = self.reach
            && (!reach.is_finite() || reach <= 0.0)
        {
            return invalid("reach", format!("must be metres above 0, got {reach}"));
        }
        if let Some(damage) = self.damage
            && (!damage.is_finite() || damage < 0.0)
        {
            return invalid("damage", format!("must be 0 or more, got {damage}"));
        }
        if let Some(knockback) = &self.knockback {
            knockback.validate(&format!("{path}.knockback"))?;
        }
        for (field, value) in [
            ("swingMs", self.swing_ms),
            ("chain.endMs", self.chain.map(|chain| chain.end_ms)),
        ] {
            if let Some(value) = value.filter(|value| *value > MAX_STRIKE_MS) {
                return invalid(
                    field,
                    format!("must be at most {MAX_STRIKE_MS}, got {value}"),
                );
            }
        }
        let window = self.window_or_start();
        if window.start_ms > window.end_ms {
            return invalid("window", "must not end before it starts".into());
        }
        if window.end_ms > MAX_STRIKE_MS {
            return invalid(
                "window.endMs",
                format!("must be at most {MAX_STRIKE_MS}, got {}", window.end_ms),
            );
        }
        if self.swing_ms.is_some_and(|swing| window.end_ms > swing) {
            return invalid("window.endMs", "must not pass `swingMs`".into());
        }
        if self
            .chain
            .is_some_and(|chain| chain.start_ms > chain.end_ms)
        {
            return invalid("chain", "must not end before it starts".into());
        }
        Ok(())
    }
}
