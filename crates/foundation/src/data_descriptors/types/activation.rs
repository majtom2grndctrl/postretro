//! Closed authoring data for weapon actions. Runtime programs live beside the component.
use serde::{Deserialize, Serialize};

use super::{BodyClipEntry, StrikeDescriptor, ViewClipEntry};
use crate::weapon_activation::{CompiledActivation, check_duration};
use crate::{DescriptorError, NumberOrIr, validate_sound_key};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivationTrigger {
    Press,
    Hold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationCharge {
    pub min_ms: f32,
    pub full_ms: f32,
    /// Which sources may cut the charge short before its shot fires. Omitted:
    /// every source does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted_by: Option<ChargeInterrupts>,
    /// The first-person wind-up, stretched to `full_ms` and held on its last frame
    /// until the charge ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewClipEntry>,
    /// The wind-up on a player's body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<BodyClipEntry>,
}

impl ActivationCharge {
    /// Whether a vault that blocks fire cancels this charge. Defaults to true.
    pub fn interrupted_by_vault(&self) -> bool {
        self.interrupted_by
            .as_ref()
            .is_none_or(|interrupts| interrupts.vault)
    }

    /// Whether a quick melee press cancels this charge and swings. Defaults to
    /// true.
    pub fn interrupted_by_quick_melee(&self) -> bool {
        self.interrupted_by
            .as_ref()
            .is_none_or(|interrupts| interrupts.quick_melee)
    }
}

/// Closed map from an interrupt source to whether it cancels a charge still
/// charging. Every key is optional and defaults to `true`. Further sources
/// (taking damage, NPC interactions) join this map, so an unknown key rejects
/// rather than being read as a source it is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChargeInterrupts {
    /// A vault with `allowFire` off. `false` keeps the charge charging through
    /// the climb; its release fires once the climb ends.
    #[serde(default = "interrupts_by_default")]
    pub vault: bool,
    /// The wielder's quick melee. `false` keeps the charge and spends the press.
    #[serde(default = "interrupts_by_default")]
    pub quick_melee: bool,
}

impl Default for ChargeInterrupts {
    fn default() -> Self {
        Self {
            vault: true,
            quick_melee: true,
        }
    }
}

fn interrupts_by_default() -> bool {
    true
}

/// Interrupt sources `ChargeInterrupts` accepts, in authored spelling.
pub const CHARGE_INTERRUPT_SOURCES: [&str; 2] = ["vault", "quickMelee"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationSounds {
    #[serde(default)]
    pub fire: Option<String>,
    #[serde(default)]
    pub impact: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationEmits {
    #[serde(default)]
    pub activate: Option<String>,
    #[serde(default)]
    pub impact: Option<String>,
}

/// Independent multipliers. Omitted axes retain one; only charge is readable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ShotScaleDescriptor {
    pub damage: NumberOrIr,
    pub range: NumberOrIr,
    pub projectile_speed: NumberOrIr,
    pub projectile_radius: NumberOrIr,
    pub projectile_size: NumberOrIr,
    pub knockback_speed: NumberOrIr,
    pub resource_cost: NumberOrIr,
}

impl Default for ShotScaleDescriptor {
    fn default() -> Self {
        Self {
            damage: 1.0.into(),
            range: 1.0.into(),
            projectile_speed: 1.0.into(),
            projectile_radius: 1.0.into(),
            projectile_size: 1.0.into(),
            knockback_speed: 1.0.into(),
            resource_cost: 1.0.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ActivationStepDescriptor {
    Shot {
        #[serde(default)]
        // Authoring-only indirection; serde retains the same scale object.
        // Fixed-tick execution reads the separately installed compiled program.
        scale: Box<ShotScaleDescriptor>,
    },
    Wait {
        #[serde(rename = "durationMs")]
        duration_ms: f32,
    },
    /// One strike of a melee action's combo. Never beside a shot or a wait.
    Strike(Box<StrikeDescriptor>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WeaponActivationDescriptor {
    pub trigger: ActivationTrigger,
    pub recovery_ms: f32,
    pub steps: Vec<ActivationStepDescriptor>,
    #[serde(default)]
    pub charge: Option<ActivationCharge>,
    #[serde(default)]
    pub sounds: Option<ActivationSounds>,
    #[serde(default)]
    pub emits: Option<ActivationEmits>,
}

impl WeaponActivationDescriptor {
    /// Construct the ordinary single-shot action used by engine fixtures.
    pub fn single(trigger: ActivationTrigger, recovery_ms: f32) -> Self {
        Self {
            trigger,
            recovery_ms,
            steps: vec![ActivationStepDescriptor::Shot {
                scale: Box::default(),
            }],
            charge: None,
            sounds: None,
            emits: None,
        }
    }

    /// Whether this action runs strikes rather than shots.
    pub fn is_melee(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step, ActivationStepDescriptor::Strike(_)))
    }

    /// Whether this action's charge keeps charging through a vault that blocks
    /// fire (`charge.interruptedBy.vault: false`). False for an uncharged action.
    pub fn charge_survives_vault(&self) -> bool {
        self.charge
            .as_ref()
            .is_some_and(|charge| !charge.interrupted_by_vault())
    }

    /// Clear what each peer reads from its own content: the action's sounds, and
    /// the clips of its charge and its strikes.
    pub fn strip_local_presentation(&mut self) {
        self.sounds = None;
        if let Some(charge) = &mut self.charge {
            charge.view = None;
            charge.body = None;
        }
        for step in &mut self.steps {
            if let ActivationStepDescriptor::Strike(strike) = step {
                strike.view = None;
                strike.body = None;
            }
        }
    }

    /// Compare `self` (live, unstripped) against `stripped` (as installed in a
    /// tuning payload after `strip_local_presentation` and `write_timings`),
    /// allocating nothing.
    pub fn matches_stripped(&self, stripped: &Self, program: Option<&CompiledActivation>) -> bool {
        if self.trigger != stripped.trigger
            || self.recovery_ms != stripped.recovery_ms
            || self.emits != stripped.emits
            || self.steps.len() != stripped.steps.len()
        {
            return false;
        }
        match (&self.charge, &stripped.charge) {
            (None, None) => {}
            (Some(a), Some(b))
                if a.min_ms == b.min_ms
                    && a.full_ms == b.full_ms
                    && a.interrupted_by == b.interrupted_by => {}
            _ => return false,
        }
        let mut strike_index = 0usize;
        for (a, b) in self.steps.iter().zip(&stripped.steps) {
            match (a, b) {
                (
                    ActivationStepDescriptor::Shot { scale: sa },
                    ActivationStepDescriptor::Shot { scale: sb },
                ) if sa == sb => {}
                (
                    ActivationStepDescriptor::Wait { duration_ms: da },
                    ActivationStepDescriptor::Wait { duration_ms: db },
                ) if da == db => {}
                (ActivationStepDescriptor::Strike(sa), ActivationStepDescriptor::Strike(sb)) => {
                    let compiled = program.and_then(|prog| prog.strikes.get(strike_index));
                    strike_index += 1;
                    let super::StrikeDescriptor {
                        name: name_a,
                        arc: arc_a,
                        reach: reach_a,
                        damage: damage_a,
                        damage_type: dt_a,
                        swing_ms: swing_a,
                        window: win_a,
                        chain: chain_a,
                        knockback: kb_a,
                        scale: scale_a,
                        view: _,
                        body: _,
                    } = sa.as_ref();
                    let super::StrikeDescriptor {
                        name: name_b,
                        arc: arc_b,
                        reach: reach_b,
                        damage: damage_b,
                        damage_type: dt_b,
                        swing_ms: swing_b,
                        window: win_b,
                        chain: chain_b,
                        knockback: kb_b,
                        scale: scale_b,
                        view: _,
                        body: _,
                    } = sb.as_ref();
                    let (swing_ms, window) = match compiled {
                        Some(compiled) => (
                            Some(compiled.timing.swing_ms),
                            Some(super::StrikeSpanMs {
                                start_ms: compiled.timing.window_ms.0,
                                end_ms: compiled.timing.window_ms.1,
                            }),
                        ),
                        None => (*swing_a, *win_a),
                    };
                    if name_a != name_b
                        || arc_a != arc_b
                        || reach_a != reach_b
                        || damage_a != damage_b
                        || dt_a != dt_b
                        || chain_a != chain_b
                        || kb_a != kb_b
                        || scale_a != scale_b
                        || swing_ms != *swing_b
                        || window != *win_b
                    {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    pub fn validate(&self, path: &str) -> Result<(), DescriptorError> {
        check_duration(self.recovery_ms, true, &format!("{path}.recoveryMs"))?;
        CompiledActivation::compile(self, path)?;
        if let Some(sounds) = &self.sounds {
            for (field, key) in [
                ("fire", sounds.fire.as_deref()),
                ("impact", sounds.impact.as_deref()),
            ] {
                if let Some(key) = key {
                    validate_sound_key(&format!("{path}.sounds.{field}"), key)?;
                }
            }
        }
        if let Some(emits) = &self.emits {
            for (field, alias) in [
                ("activate", emits.activate.as_deref()),
                ("impact", emits.impact.as_deref()),
            ] {
                if let Some(alias) = alias
                    && (alias.trim().is_empty()
                        || alias.len() > crate::MAX_DESCRIPTOR_CUE_NAME_BYTES
                        || alias == field)
                {
                    return Err(DescriptorError::InvalidShape {
                        reason: format!(
                            "`{path}.emits.{field}` must be non-empty, at most 256 UTF-8 bytes, and differ from the built-in `{field}` address"
                        ),
                    });
                }
            }
        }
        Ok(())
    }
}
