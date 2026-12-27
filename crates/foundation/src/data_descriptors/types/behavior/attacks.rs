//! A behavior's attacks: which form takes which field, how far each reaches,
//! and the built-in weapon behind an attack that swings a strike.
//! See: context/lib/entity_model.md §7c (Stances and attacks)

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::data_descriptors::{DescriptorError, validate_ascii_identifier, validate_sound_key};
use crate::weapon_activation::strike_scales;
use crate::{
    ActivationStepDescriptor, ActivationTrigger, MAX_STRIKE_MS, ResolutionMode, StrikeDescriptor,
    WeaponActivationDescriptor, WeaponDescriptor,
};

/// Tuning consumed by a named [`super::ActionVerb::Attack`] entry.
///
/// An attack takes one of three forms. A strike attack swings its `strike` with
/// the NPC's body, through a built-in weapon ([`Self::built_in_weapon`]). A
/// weapon attack names a carried weapon's canonical descriptor. A contact
/// attack has neither and keeps its combat stats inline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttackParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strike: Option<Box<StrikeDescriptor>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
    /// The attack mode a weapon attack fires, by name; its weapon's default
    /// mode when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_range: Option<f32>,
    /// How far out a row into this attack waits in line and requests its turn:
    /// at least its reach, which stays the hit distance and the default. A
    /// weapon attack may name one only when its weapon is melee, which the
    /// mod-wide checks judge. It moves no combat slot: `engagement_radius` and
    /// `standoff_distance` still default from the reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_range: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_ms: Option<f32>,
    #[serde(default)]
    pub engagement_radius: Option<f32>,
    #[serde(default)]
    pub standoff_distance: Option<f32>,
    /// Presentation-only sound key played at the enemy when this attack fires.
    /// A weapon attack plays it as well as the weapon's own sounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// A contact attack's damage type. A weapon attack takes its weapon's and a
    /// strike attack its strike's, so naming one beside either rejects load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_type: Option<crate::AuthoredHandle>,
    /// The attack tokens this attack draws, each a handle or
    /// `token.with({ cost })`. `None` draws `defaultToken`; an empty list
    /// opts out of the attack budget.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::attack_budget::deserialize_draws"
    )]
    pub draws: Option<Vec<crate::attack_budget::TokenDraw>>,
}

/// The name of the weapon behind an archetype's strike attack: its kill credit,
/// damage source, cues and `strikes` rows carry it. Two archetypes may each
/// declare a different attack of one name, so it holds both.
pub fn built_in_weapon_name(archetype: &str, attack: &str) -> String {
    format!("{archetype}:{attack}")
}

impl AttackParams {
    /// How far the attack hits, scaled as its strike lands. `None` for a weapon
    /// attack, whose weapon knows. An expression in the strike's scale compiles
    /// here, so a tick reads the reach its bind resolved instead.
    pub fn reach(&self) -> Option<f32> {
        let Some(strike) = &self.strike else {
            return self.max_range;
        };
        let scale = strike.scale.range.literal().or_else(|| {
            let scales = strike_scales(strike, "strike").ok()?;
            Some(scales.evaluate(1.0).ok()?.range)
        })?;
        Some(strike.reach? * scale)
    }

    /// How far out a queued row into this attack waits in line and requests
    /// its turn: `queue_range`, else the reach. `None` for a weapon attack that
    /// names no `queue_range`.
    pub fn queue_distance(&self) -> Option<f32> {
        self.queue_range.or_else(|| self.reach())
    }

    /// The melee weapon a strike attack swings. The release owns the animation
    /// and the graph the chain, so its strike keeps only what places a hit:
    /// clips, `swingMs` and `chain` go unread. It has no sounds; the attack's
    /// own `sound` plays.
    pub fn built_in_weapon(&self) -> Option<WeaponDescriptor> {
        let strike = StrikeDescriptor {
            swing_ms: None,
            chain: None,
            view: None,
            body: None,
            ..(**self.strike.as_ref()?).clone()
        };
        Some(WeaponDescriptor {
            damage: strike.damage?,
            range: strike.reach?,
            primary: WeaponActivationDescriptor {
                steps: vec![ActivationStepDescriptor::Strike(Box::new(strike))],
                ..WeaponActivationDescriptor::single(ActivationTrigger::Press, self.cooldown_ms?)
            },
            knockback: None,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            secondary: None,
            secondary_route: None,
            resolution: ResolutionMode::Melee,
            projectile: None,
            splash: None,
            credit_source: None,
            damage_type: None,
            viewmodel: None,
            sounds: None,
            placement: None,
            viewmodel_motion: None,
            clips: None,
            glow: None,
            muzzle_offset: None,
            resource: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        })
    }

    fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        if self.strike.is_some() {
            self.validate_strike(path)?;
        } else if self.weapon.is_some() {
            self.validate_weapon(path)?;
        } else {
            self.validate_contact(path)?;
        }
        // `None` for a weapon attack: its weapon's reach is another descriptor's.
        let (reach, reach_field) = match &self.strike {
            Some(_) => (self.reach(), "strike.reach"),
            None => (self.max_range, "maxRange"),
        };
        if let Some(queue_range) = self.queue_range {
            positive(&format!("{path}.queueRange"), queue_range)?;
            if let Some(reach) = reach.filter(|reach| queue_range < *reach) {
                return Err(invalid(format!(
                    "`{path}.queueRange` must be a finite value >= `{path}.{reach_field}` ({reach}), got {queue_range}; it is how far out the attack waits in line, and `{reach_field}` how far it hits"
                )));
            }
        }
        if let Some(radius) = self.engagement_radius {
            positive(&format!("{path}.engagementRadius"), radius)?;
            if let Some(reach) = reach.filter(|reach| radius > *reach) {
                return Err(invalid(format!(
                    "`{path}.engagementRadius` must be <= `{path}.{reach_field}` ({reach}), got {radius}"
                )));
            }
        }
        if let Some(standoff_distance) = self.standoff_distance {
            positive(&format!("{path}.standoffDistance"), standoff_distance)?;
        }
        if let Some(sound) = self.sound.as_deref() {
            validate_sound_key(&format!("{path}.sound"), sound)?;
        }
        if let Some(draws) = &self.draws {
            crate::attack_budget::check_draw_shapes(&format!("{path}.draws"), draws)
                .map_err(invalid)?;
        }
        Ok(())
    }

    fn validate_strike(&self, path: &str) -> Result<(), DescriptorError> {
        let Some(strike) = &self.strike else {
            return Ok(());
        };
        let label = &strike.name;
        for (field, authored) in [
            ("weapon", self.weapon.is_some()),
            ("mode", self.mode.is_some()),
        ] {
            if authored {
                return Err(invalid(format!(
                    "`{path}.{field}` must be omitted when `{path}.strike` is present; the attack swings its strike `{label}` with the body, and a carried weapon's attack names that weapon instead"
                )));
            }
        }
        for (field, authored, on_strike) in [
            ("damage", self.damage.is_some(), "damage"),
            ("maxRange", self.max_range.is_some(), "reach"),
            ("damageType", self.damage_type.is_some(), "damageType"),
        ] {
            if authored {
                return Err(invalid(format!(
                    "`{path}.{field}` must be omitted when `{path}.strike` is present; put `{on_strike}` on the strike `{label}`"
                )));
            }
        }
        let strike_path = format!("{path}.strike");
        for (field, missing) in [
            ("reach", strike.reach.is_none()),
            ("damage", strike.damage.is_none()),
        ] {
            if missing {
                return Err(invalid(format!(
                    "`{strike_path}.{field}` is required: an attack's strike has no weapon to take it from (strike `{label}`)"
                )));
            }
        }
        strike.validate(&strike_path)?;
        let scales = strike_scales(strike, &strike_path)?;
        if let Err(error) = scales.evaluate(1.0) {
            return Err(invalid(format!(
                "`{strike_path}.scale.{}` must give a usable multiplier at charge 1, since an attack's strike has no charge to read (strike `{label}`)",
                error.field
            )));
        }
        let cooldown_ms = self.cooldown_ms.ok_or_else(|| {
            invalid(format!(
                "`{path}.cooldownMs` is required when `{path}.strike` is present"
            ))
        })?;
        if !(0.0..=MAX_STRIKE_MS as f32).contains(&cooldown_ms) || cooldown_ms.fract() != 0.0 {
            return Err(invalid(format!(
                "`{path}.cooldownMs` must be whole milliseconds from 0 to {MAX_STRIKE_MS}, got {cooldown_ms}"
            )));
        }
        Ok(())
    }

    fn validate_weapon(&self, path: &str) -> Result<(), DescriptorError> {
        if let Some(mode) = self.mode.as_deref() {
            validate_ascii_identifier(&format!("{path}.mode"), mode)?;
        }
        if self.damage_type.is_some() {
            return Err(invalid(format!(
                "`{path}.damageType` must be omitted when `{path}.weapon` is present; a weapon attack deals its weapon's or attack mode's type"
            )));
        }
        let inline_stats = [
            ("damage", self.damage),
            ("maxRange", self.max_range),
            ("cooldownMs", self.cooldown_ms),
        ];
        if let Some((field, _)) = inline_stats.iter().find(|(_, value)| value.is_some()) {
            return Err(invalid(format!(
                "`{path}.{field}` must be omitted when `{path}.weapon` is present"
            )));
        }
        Ok(())
    }

    fn validate_contact(&self, path: &str) -> Result<(), DescriptorError> {
        if self.mode.is_some() {
            return Err(invalid(format!(
                "`{path}.mode` needs `{path}.weapon`; only a weapon attack fires a mode"
            )));
        }
        let required = |field: &str, value: Option<f32>| {
            value.ok_or_else(|| {
                invalid(format!(
                    "`{path}.{field}` is required when `{path}.weapon` is absent"
                ))
            })
        };
        let damage = required("damage", self.damage)?;
        let max_range = required("maxRange", self.max_range)?;
        let cooldown_ms = required("cooldownMs", self.cooldown_ms)?;
        if !damage.is_finite() || damage < 0.0 {
            return Err(invalid(format!(
                "`{path}.damage` must be a finite value >= 0.0, got {damage}"
            )));
        }
        positive(&format!("{path}.maxRange"), max_range)?;
        positive(&format!("{path}.cooldownMs"), cooldown_ms)
    }
}

pub(super) fn validate_attacks(
    attacks: &BTreeMap<String, AttackParams>,
) -> Result<(), DescriptorError> {
    attacks.iter().try_for_each(|(name, attack)| {
        attack.validate(&format!("components.behavior.attacks.{name}"))
    })
}

fn positive(path: &str, value: f32) -> Result<(), DescriptorError> {
    if value.is_finite() && value > 0.0 {
        return Ok(());
    }
    Err(invalid(format!(
        "`{path}` must be a finite value > 0.0, got {value}"
    )))
}

fn invalid(reason: String) -> DescriptorError {
    DescriptorError::InvalidShape { reason }
}

#[cfg(test)]
#[path = "attacks_tests.rs"]
mod tests;
