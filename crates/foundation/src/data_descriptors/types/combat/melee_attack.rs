// Shared load/runtime resolution of an NPC attack that swings a melee weapon.
// See: context/lib/entity_model.md §7c (Equipment and switching)

use super::{ResolutionMode, WeaponDescriptor};
use crate::weapon_activation::strike_scales;
use crate::{ActivationStepDescriptor, StrikeDescriptor};

/// What an NPC's attack swings in its mode: the first strike of the primary
/// action. No mode index means the weapon has no modes.
pub struct ResolvedMeleeMode<'a> {
    pub index: Option<u8>,
    pub strike: &'a StrikeDescriptor,
    /// How far the strike lands at full charge, the only charge an NPC swings at.
    pub reach: f32,
    pub recovery_ms: f32,
    /// The action charges first, so its press is not yet its swing.
    pub charges: bool,
}

impl WeaponDescriptor {
    /// Resolve the attack's named mode, else the weapon's default, on a melee
    /// weapon. `None` for any other weapon, or a mode it does not list.
    pub fn resolve_melee_attack_mode(
        &self,
        requested: Option<&str>,
    ) -> Option<ResolvedMeleeMode<'_>> {
        if self.resolution != ResolutionMode::Melee {
            return None;
        }
        let index = match requested {
            Some(name) => Some(self.mode_index(name)?),
            None => self.default_mode_index(),
        };
        let mode = index.and_then(|index| self.modes.get(usize::from(index)));
        let action = mode
            .and_then(|mode| mode.primary.as_ref())
            .unwrap_or(&self.primary);
        let Some(ActivationStepDescriptor::Strike(strike)) = action.steps.first() else {
            return None;
        };
        // A mode's scale changes only what the strike takes from the weapon.
        let base = strike
            .reach
            .unwrap_or_else(|| self.range * mode.and_then(|mode| mode.range_scale).unwrap_or(1.0));
        let scales = strike_scales(strike, "strike").ok()?;
        Some(ResolvedMeleeMode {
            index,
            strike,
            reach: base * scales.evaluate(1.0).ok()?.range,
            recovery_ms: action.recovery_ms,
            charges: action.charge.is_some(),
        })
    }

    /// Whether an NPC can attack with this weapon in `mode`: it launches a
    /// projectile or swings a strike there. Load checks and AI binding share
    /// this rule.
    pub fn attacks_for_npc(&self, mode: Option<&str>) -> bool {
        self.resolve_projectile_attack_mode(mode).is_some()
            || self.resolve_melee_attack_mode(mode).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn action(name: &str, reach: Option<f32>, recovery_ms: f32) -> serde_json::Value {
        let mut strike = json!({ "kind": "strike", "name": name, "arc": 90.0 });
        if let Some(reach) = reach {
            strike["reach"] = json!(reach);
        }
        strike["scale"] = json!({ "range": 1.5 });
        json!({ "trigger": "press", "recoveryMs": recovery_ms, "steps": [strike] })
    }

    #[test]
    fn a_melee_attack_swings_its_modes_first_strike_at_that_strikes_reach() {
        let blade: WeaponDescriptor = serde_json::from_value(json!({
            "damage": 10.0, "range": 2.0, "resolution": "melee",
            "primary": action("slash", None, 700.0),
            "modes": [
                { "name": "high", "label": "HIGH", "rangeScale": 2.0 },
                { "name": "low", "label": "LOW", "rangeScale": 2.0,
                  "primary": action("rising", Some(1.0), 500.0) },
            ],
        }))
        .unwrap();
        let resolved = |mode| {
            let found = blade.resolve_melee_attack_mode(mode).unwrap();
            let name = found.strike.name.clone();
            (found.index, name, found.reach, found.recovery_ms)
        };
        // An inherited reach takes the mode's scale; an authored one stands.
        assert_eq!(resolved(None), (Some(0), "slash".into(), 6.0, 700.0));
        assert_eq!(
            resolved(Some("low")),
            (Some(1), "rising".into(), 1.5, 500.0)
        );
        assert!(blade.resolve_melee_attack_mode(Some("missing")).is_none());
        assert!(blade.attacks_for_npc(None) && !blade.attacks_for_npc(Some("missing")));

        let rifle: WeaponDescriptor = serde_json::from_value(json!({
            "damage": 10.0, "range": 20.0, "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        }))
        .unwrap();
        assert!(rifle.resolve_melee_attack_mode(None).is_none());
        assert!(!rifle.attacks_for_npc(None));
    }
}
