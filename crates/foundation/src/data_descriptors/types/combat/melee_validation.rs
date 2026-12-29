// What a melee weapon may not author, and which weapons may hold strikes.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::{ResolutionMode, WeaponDescriptor};
use crate::WeaponActivationDescriptor;
use crate::data_descriptors::DescriptorError;

impl WeaponDescriptor {
    /// A melee weapon strikes on every action it can run, in every mode it
    /// lists, and authors nothing only a shot reads. No other weapon strikes.
    ///
    /// Spread and bloom default to 0 here, so an authored 0 is refused where
    /// the authored keys are still known: the script parsers.
    pub(super) fn validate_melee_shape(&self) -> Result<(), DescriptorError> {
        let melee = self.resolution == ResolutionMode::Melee;
        if melee {
            self.refuse_shot_fields()?;
        }
        self.each_action(|path, action| {
            let reason = match (action.is_melee(), melee) {
                (true, false) => {
                    "holds a strike, which needs `components.weapon.resolution` to be `melee`"
                }
                (false, true) => {
                    "must hold strikes from `defineStrike`, since `components.weapon.resolution` is `melee`"
                }
                _ => return Ok(()),
            };
            Err(refused(&format!("{path}.steps"), reason))
        })
    }

    fn refuse_shot_fields(&self) -> Result<(), DescriptorError> {
        if self.pellet_count > 1 {
            return Err(refused(
                "components.weapon.pelletCount",
                &format!(
                    "must be 1 or omitted when `components.weapon.resolution` is `melee`, got {}",
                    self.pellet_count
                ),
            ));
        }
        let weapon = "components.weapon".to_string();
        let mut authored = vec![
            (weapon.clone(), "projectile", self.projectile.is_some()),
            (weapon.clone(), "splash", self.splash.is_some()),
            (weapon, "muzzleOffset", self.muzzle_offset.is_some()),
        ];
        for (index, mode) in self.modes.iter().enumerate() {
            let path = format!("components.weapon.modes[{index}]");
            authored.push((path.clone(), "projectile", mode.projectile.is_some()));
            authored.push((path, "splash", mode.splash.is_some()));
        }
        match authored.into_iter().find(|(_, _, authored)| *authored) {
            Some((path, field, _)) => Err(refused(
                &format!("{path}.{field}"),
                "must be omitted when `components.weapon.resolution` is `melee`",
            )),
            None => Ok(()),
        }
    }

    /// Visit the weapon's own actions, then each listed mode's.
    fn each_action(
        &self,
        visit: impl Fn(&str, &WeaponActivationDescriptor) -> Result<(), DescriptorError>,
    ) -> Result<(), DescriptorError> {
        visit("components.weapon.primary", &self.primary)?;
        if let Some(secondary) = &self.secondary {
            visit("components.weapon.secondary", secondary)?;
        }
        for (index, mode) in self.modes.iter().enumerate() {
            for (lane, action) in [("primary", &mode.primary), ("secondary", &mode.secondary)] {
                if let Some(action) = action {
                    visit(&format!("components.weapon.modes[{index}].{lane}"), action)?;
                }
            }
        }
        Ok(())
    }
}

fn refused(path: &str, reason: &str) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("`{path}` {reason}"),
    }
}

#[cfg(test)]
mod tests {
    use crate::WeaponDescriptor;
    use serde_json::{Value, json};

    fn weapon(resolution: &str, step: Value, extra: Value) -> Result<WeaponDescriptor, String> {
        let mut descriptor = json!({
            "damage": 30.0, "range": 2.2, "resolution": resolution,
            "primary": { "trigger": "press", "recoveryMs": 700.0, "steps": [step] },
        });
        for (key, value) in extra.as_object().unwrap() {
            descriptor[key] = value.clone();
        }
        serde_json::from_value::<WeaponDescriptor>(descriptor)
            .map_err(|error| error.to_string())?
            .validate()
            .map_err(|error| error.to_string())
    }

    fn strike() -> Value {
        json!({ "kind": "strike", "name": "slash", "arc": 100.0 })
    }

    fn action(step: Value) -> Value {
        json!({ "trigger": "press", "recoveryMs": 0.0, "steps": [step] })
    }

    #[test]
    fn a_melee_weapon_refuses_every_field_only_a_shot_reads() {
        let projectile = json!({
            "speed": 40.0, "radius": 0.1, "lifetimeMs": 1000.0,
            "visual": { "body": { "kind": "sprite", "sprite": "fx/bolt.png" } },
        });
        let splash = json!({ "radius": 3.0 });
        for (extra, path) in [
            (json!({ "pelletCount": 2 }), "components.weapon.pelletCount"),
            (
                json!({ "projectile": projectile }),
                "components.weapon.projectile",
            ),
            (json!({ "splash": splash }), "components.weapon.splash"),
            (
                json!({ "muzzleOffset": [0.0, 0.0, 0.0] }),
                "components.weapon.muzzleOffset",
            ),
            (
                json!({ "modes": [{ "name": "high" }, { "name": "low", "projectile": projectile }] }),
                "components.weapon.modes[1].projectile",
            ),
            (
                json!({ "modes": [{ "name": "high", "splash": splash }] }),
                "components.weapon.modes[0].splash",
            ),
        ] {
            let error = weapon("melee", strike(), extra).expect_err(path);
            assert!(error.contains(&format!("`{path}`")), "{error}");
            assert!(error.contains("is `melee`"), "{error}");
        }
        assert!(weapon("melee", strike(), json!({ "pelletCount": 1 })).is_ok());
    }

    #[test]
    fn strikes_and_shots_are_refused_on_the_other_kind_of_weapon() {
        let shot = || json!({ "kind": "shot" });
        for (resolution, own, other, reason) in [
            ("melee", strike(), shot(), "must hold strikes"),
            ("hitscan", shot(), strike(), "holds a strike"),
        ] {
            assert!(weapon(resolution, own.clone(), json!({})).is_ok());
            for (extra, path) in [
                (
                    json!({ "secondary": action(other.clone()) }),
                    "components.weapon.secondary.steps",
                ),
                (
                    json!({ "modes": [{ "name": "low", "primary": action(other.clone()) }] }),
                    "components.weapon.modes[0].primary.steps",
                ),
                (
                    json!({ "modes": [{ "name": "low", "secondary": action(other.clone()) }] }),
                    "components.weapon.modes[0].secondary.steps",
                ),
            ] {
                let error = weapon(resolution, own.clone(), extra).expect_err(path);
                assert!(error.contains(&format!("`{path}` {reason}")), "{error}");
            }
            let error = weapon(resolution, other, json!({})).unwrap_err();
            assert!(
                error.contains(&format!("`components.weapon.primary.steps` {reason}")),
                "{error}"
            );
        }
    }
}
