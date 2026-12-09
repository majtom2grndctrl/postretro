// Authored attack modes: named overrides a weapon lists and a selection picks between.
// See: context/lib/entity_model.md §Components (Attack modes)

use serde::{Deserialize, Serialize};

use super::projectile_validation::{validate_projectile_descriptor, validate_splash_descriptor};
use super::{AuthoredHandle, ProjectileDescriptor, ResolutionMode, SplashDescriptor};
use crate::data_descriptors::{DescriptorError, validate_ascii_identifier};

/// At most this many modes per weapon, so every mode has an index command.
pub const MAX_ATTACK_MODES: usize = 10;
/// Upper bound on `modeSwitchMs`, the activation wait ceiling at 60 Hz.
pub const MAX_MODE_SWITCH_MS: u32 = 60_000;

/// One authored mode. Its name is its identity game-wide: two declarations of
/// one name are one mode when equal. Every field but the name is optional; an
/// omitted one falls back to the listing weapon's own value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttackModeDescriptor {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<crate::WeaponActivationDescriptor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<crate::WeaponActivationDescriptor>,
    /// Multiplies the weapon's `range`, beneath every step's range scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_type: Option<AuthoredHandle>,
    /// Makes every shot of this mode a projectile; replaces the weapon's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projectile: Option<ProjectileDescriptor>,
    /// Splash for this mode's projectile shots; replaces the weapon's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub splash: Option<SplashDescriptor>,
}

impl AttackModeDescriptor {
    /// The resolution this mode's shots take on a weapon of `weapon` resolution.
    pub fn resolution_over(&self, weapon: ResolutionMode) -> ResolutionMode {
        if self.projectile.is_some() {
            ResolutionMode::Projectile
        } else {
            weapon
        }
    }

    /// A mode that sets its projectile or its splash replaces the weapon's splash.
    pub fn overrides_splash(&self) -> bool {
        self.projectile.is_some() || self.splash.is_some()
    }

    /// Weapon-independent checks; `path` names this mode's position.
    pub fn validate(
        &self,
        path: &str,
        weapon_resolution: ResolutionMode,
        pellet_count: u32,
    ) -> Result<(), DescriptorError> {
        validate_ascii_identifier(&format!("{path}.name"), &self.name)?;
        if let Some(primary) = &self.primary {
            primary.validate(&format!("{path}.primary"))?;
        }
        if let Some(secondary) = &self.secondary {
            secondary.validate(&format!("{path}.secondary"))?;
        }
        if let Some(scale) = self.range_scale
            && (!scale.is_finite() || scale <= 0.0)
        {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}.rangeScale` must be a finite value > 0.0, got {scale}"),
            });
        }
        if let Some(projectile) = &self.projectile {
            if pellet_count != 1 {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`{path}.projectile` needs a weapon firing one pellet; `components.weapon.pelletCount` is {pellet_count}"
                    ),
                });
            }
            validate_projectile_descriptor(projectile)?;
        }
        if let Some(splash) = &self.splash {
            if self.resolution_over(weapon_resolution) != ResolutionMode::Projectile {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`{path}.splash` needs projectile shots: set `{path}.projectile` or list the mode on a projectile weapon"
                    ),
                });
            }
            validate_splash_descriptor(splash)?;
        }
        Ok(())
    }
}

/// Weapon-level mode list checks: bounds, uniqueness and the default.
pub(super) fn validate_weapon_modes(
    modes: &[AttackModeDescriptor],
    default_mode: Option<&str>,
    mode_switch_ms: u32,
    resolution: ResolutionMode,
    pellet_count: u32,
) -> Result<(), DescriptorError> {
    if modes.len() > MAX_ATTACK_MODES {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`components.weapon.modes` lists at most {MAX_ATTACK_MODES} modes, got {}",
                modes.len()
            ),
        });
    }
    for (index, mode) in modes.iter().enumerate() {
        let path = format!("components.weapon.modes[{index}]");
        mode.validate(&path, resolution, pellet_count)?;
        if modes[..index]
            .iter()
            .any(|earlier| earlier.name == mode.name)
        {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}` lists mode `{}` twice", mode.name),
            });
        }
    }
    if let Some(default) = default_mode
        && !modes.iter().any(|mode| mode.name == default)
    {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`components.weapon.defaultMode` names `{default}`, which `components.weapon.modes` does not list"
            ),
        });
    }
    if mode_switch_ms > MAX_MODE_SWITCH_MS {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`components.weapon.modeSwitchMs` must be at most {MAX_MODE_SWITCH_MS}, got {mode_switch_ms}"
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::WeaponDescriptor;
    use serde_json::{Value, json};

    fn weapon(extra: Value) -> Result<WeaponDescriptor, String> {
        let mut descriptor = json!({
            "damage": 10.0, "range": 20.0, "resolution": "hitscan",
            "primary": {"trigger": "press", "recoveryMs": 100.0, "steps": [{"kind": "shot"}]},
        });
        for (key, value) in extra.as_object().unwrap() {
            descriptor[key] = value.clone();
        }
        serde_json::from_value::<WeaponDescriptor>(descriptor)
            .map_err(|error| error.to_string())?
            .validate()
            .map_err(|error| error.to_string())
    }

    fn rejects(extra: Value, path: &str) {
        let error = weapon(extra).expect_err("descriptor must be rejected");
        assert!(error.contains(path), "`{error}` does not name `{path}`");
    }

    fn projectile() -> Value {
        json!({"speed": 40.0, "radius": 0.1, "lifetimeMs": 1000.0,
               "visual": {"body": {"kind": "sprite", "sprite": "fx/bolt.png"}}})
    }

    #[test]
    fn a_weapon_lists_modes_with_a_default_and_switch_delay() {
        let weapon = weapon(json!({
            "modes": [{"name": "semi", "label": "SEMI"}, {"name": "burst", "rangeScale": 0.5}],
            "defaultMode": "burst",
            "modeSwitchMs": 250,
        }))
        .unwrap();
        assert_eq!(weapon.default_mode_index(), Some(1));
        assert_eq!(weapon.mode_index("semi"), Some(0));
        assert_eq!(weapon.mode_switch_ms, 250);
    }

    #[test]
    fn an_empty_mode_list_is_a_weapon_without_modes() {
        let weapon = weapon(json!({"modes": []})).unwrap();
        assert_eq!(weapon.default_mode_index(), None);
    }

    #[test]
    fn mode_list_rejections_name_their_field() {
        rejects(
            json!({"modes": [{"name": "a"}], "defaultMode": "b"}),
            "components.weapon.defaultMode",
        );
        rejects(
            json!({"modes": [{"name": "a"}, {"name": "a"}]}),
            "components.weapon.modes[1]",
        );
        let eleven: Vec<Value> = (0..11)
            .map(|index| json!({"name": format!("m{index}")}))
            .collect();
        rejects(json!({"modes": eleven}), "components.weapon.modes");
        rejects(
            json!({"modes": [{"name": ""}]}),
            "components.weapon.modes[0].name",
        );
        rejects(
            json!({"modes": [{"name": "x".repeat(65)}]}),
            "components.weapon.modes[0].name",
        );
        rejects(
            json!({"modes": [{"name": "no spaces"}]}),
            "components.weapon.modes[0].name",
        );
        rejects(
            json!({"modes": [{"name": "a", "rangeScale": 0.0}]}),
            "components.weapon.modes[0].rangeScale",
        );
        rejects(
            json!({"modes": [{"name": "a", "primary": {"trigger": "press", "recoveryMs": 100.0, "steps": []}}]}),
            "components.weapon.modes[0].primary",
        );
        rejects(
            json!({"modes": [{"name": "a", "splash": {"radius": 2.0}}]}),
            "components.weapon.modes[0].splash",
        );
        rejects(
            json!({"pelletCount": 6, "modes": [{"name": "a", "projectile": projectile()}]}),
            "components.weapon.modes[0].projectile",
        );
        rejects(
            json!({"modeSwitchMs": 60_001}),
            "components.weapon.modeSwitchMs",
        );
    }

    #[test]
    fn a_projectile_mode_carries_splash_on_a_hitscan_weapon() {
        let weapon = weapon(json!({
            "modes": [{"name": "bolt", "projectile": projectile(), "splash": {"radius": 2.0}}],
        }))
        .unwrap();
        assert!(weapon.modes[0].overrides_splash());
    }
}
