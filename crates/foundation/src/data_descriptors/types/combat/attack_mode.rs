// Authored attack modes: named overrides a weapon lists and a selection picks between.
// See: context/lib/entity_model.md §Components (Attack modes)

use serde::{Deserialize, Serialize};

use super::projectile_validation::{validate_projectile_descriptor, validate_splash_descriptor};
use super::{
    AuthoredHandle, ProjectileDescriptor, ResolutionMode, SplashDescriptor, WeaponDescriptor,
};
use crate::data_descriptors::{AttackModeClips, DescriptorError, validate_ascii_identifier};

/// At most this many modes per weapon, so every mode has an index command.
pub const MAX_ATTACK_MODES: usize = 10;
/// Upper bound on `modeSwitchMs`, the activation wait ceiling at 60 Hz.
pub const MAX_MODE_SWITCH_MS: u32 = 60_000;

/// What an alt-fire press does instead of starting a secondary activation.
/// Authored as `secondary: attackMode.cycle()` or `attackMode.select(mode)`;
/// lowering moves it to `secondaryRoute`, so `secondary` stays an activation.
/// A closed set that grows additively.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "route", rename_all = "camelCase", deny_unknown_fields)]
pub enum AttackModeRoute {
    /// Apply the next listed mode, wrapping.
    Cycle,
    /// Apply the named mode, which the weapon must list.
    Select { mode: String },
}

impl AttackModeRoute {
    /// The listed mode this route applies from `current` on a weapon listing
    /// `names`; `None` when it acts on nothing: fewer than two modes, or a
    /// target equal to the current mode.
    pub fn target<'a>(
        &self,
        names: impl ExactSizeIterator<Item = &'a str>,
        current: Option<u8>,
    ) -> Option<u8> {
        let count = names.len();
        if count < 2 {
            return None;
        }
        let target = match self {
            Self::Cycle => current.map_or(0, |index| (usize::from(index) + 1) % count),
            Self::Select { mode } => {
                let mut names = names;
                names.position(|name| name == mode)?
            }
        };
        let target = u8::try_from(target).ok()?;
        (Some(target) != current).then_some(target)
    }
}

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
    /// An alt-fire selection route in place of `secondary`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_route: Option<AttackModeRoute>,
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
    /// Presentation only: each peer reads it from its own content, and the tuning
    /// payload never carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clips: Option<AttackModeClips>,
    /// The game-wide interned number of `name`, stamped when the descriptor
    /// installs (`AttackModeNumbers`); 0 until then. Never authored or persisted.
    #[serde(skip)]
    pub number: u32,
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

    /// A mode that sets a secondary activation or route replaces the weapon's
    /// whole secondary lane.
    pub fn overrides_secondary(&self) -> bool {
        self.secondary.is_some() || self.secondary_route.is_some()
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
        if self.secondary.is_some() && self.secondary_route.is_some() {
            return Err(DescriptorError::InvalidShape {
                reason: format!("`{path}.secondary` is an activation or a route, not both"),
            });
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

/// A `select` route's target must be one of the weapon's modes. A `cycle`
/// route, or any route on a weapon listing fewer than two modes, installs and
/// acts on nothing.
fn validate_route(
    route: Option<&AttackModeRoute>,
    path: &str,
    modes: &[AttackModeDescriptor],
) -> Result<(), DescriptorError> {
    if let Some(AttackModeRoute::Select { mode }) = route
        && !modes.iter().any(|listed| &listed.name == mode)
    {
        return Err(DescriptorError::InvalidShape {
            reason: format!(
                "`{path}` selects mode `{mode}`, which `components.weapon.modes` does not list"
            ),
        });
    }
    Ok(())
}

/// Weapon-level mode list checks: bounds, uniqueness, the default and routes.
pub(super) fn validate_weapon_modes(
    modes: &[AttackModeDescriptor],
    default_mode: Option<&str>,
    mode_switch_ms: u32,
    resolution: ResolutionMode,
    pellet_count: u32,
    secondary_route: Option<&AttackModeRoute>,
    has_secondary: bool,
) -> Result<(), DescriptorError> {
    if has_secondary && secondary_route.is_some() {
        return Err(DescriptorError::InvalidShape {
            reason: "`components.weapon.secondary` is an activation or a route, not both"
                .to_string(),
        });
    }
    validate_route(secondary_route, "components.weapon.secondary", modes)?;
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
        validate_route(
            mode.secondary_route.as_ref(),
            &format!("{path}.secondary"),
            modes,
        )?;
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

impl WeaponDescriptor {
    /// Whether alt-fire's selection route acts from some listed mode. A route
    /// on a weapon listing fewer than two modes, or one whose target is always
    /// the mode it is pressed in, never selects, so it leaves alt-fire
    /// irrelevant.
    pub fn alt_fire_route_can_act(&self) -> bool {
        self.modes.iter().enumerate().any(|(index, mode)| {
            let route = if mode.overrides_secondary() {
                mode.secondary_route.as_ref()
            } else {
                self.secondary_route.as_ref()
            };
            let names = self.modes.iter().map(|mode| mode.name.as_str());
            route.is_some_and(|route| route.target(names, u8::try_from(index).ok()).is_some())
        })
    }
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
    fn secondary_routes_select_listed_modes_and_cycle_inertly_below_two() {
        let listed = json!([{"name": "a"}, {"name": "b"}]);
        assert!(weapon(json!({"modes": listed, "secondaryRoute": {"route": "cycle"}})).is_ok());
        assert!(
            weapon(json!({"modes": listed, "secondaryRoute": {"route": "select", "mode": "b"}}))
                .is_ok()
        );
        // A cycle route on a weapon without modes installs inert.
        assert!(weapon(json!({"secondaryRoute": {"route": "cycle"}})).is_ok());
        rejects(
            json!({"modes": listed, "secondaryRoute": {"route": "select", "mode": "c"}}),
            "components.weapon.secondary",
        );
        rejects(
            json!({"modes": [{"name": "a", "secondaryRoute": {"route": "select", "mode": "z"}}, {"name": "b"}]}),
            "components.weapon.modes[0].secondary",
        );
        rejects(
            json!({"secondary": {"trigger": "press", "recoveryMs": 100.0, "steps": [{"kind": "shot"}]},
                   "secondaryRoute": {"route": "cycle"}}),
            "components.weapon.secondary",
        );
    }

    #[test]
    fn a_route_targets_the_next_or_named_mode_and_never_the_current() {
        use super::AttackModeRoute;
        let names = ["semi", "burst", "auto"];
        let target =
            |route: &AttackModeRoute, current| route.target(names.iter().copied(), current);
        assert_eq!(target(&AttackModeRoute::Cycle, Some(0)), Some(1));
        assert_eq!(target(&AttackModeRoute::Cycle, Some(2)), Some(0));
        let select = |mode: &str| AttackModeRoute::Select {
            mode: mode.to_string(),
        };
        assert_eq!(target(&select("auto"), Some(0)), Some(2));
        assert_eq!(target(&select("semi"), Some(0)), None);
        assert_eq!(
            AttackModeRoute::Cycle.target(["only"].iter().copied(), Some(0)),
            None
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

    #[test]
    fn alt_fire_route_acts_only_where_it_can_select() {
        let cycle = json!({"route": "cycle"});
        let acts = |extra: Value| weapon(extra).unwrap().alt_fire_route_can_act();
        assert!(acts(
            json!({"secondaryRoute": cycle, "modes": [{"name": "a"}, {"name": "b"}]})
        ));
        assert!(!acts(
            json!({"secondaryRoute": cycle, "modes": [{"name": "a"}]})
        ));
        assert!(!acts(json!({"secondaryRoute": cycle})));
        assert!(!acts(
            json!({"secondaryRoute": {"route": "select", "mode": "a"}, "modes": [{"name": "a"}]})
        ));
        // Only a mode sets the route, and from that mode it selects.
        assert!(acts(
            json!({"modes": [{"name": "a", "secondaryRoute": cycle}, {"name": "b"}]})
        ));
        // A route that only ever targets the mode it is pressed in never acts.
        assert!(!acts(json!({"modes": [
            {"name": "a", "secondaryRoute": {"route": "select", "mode": "a"}},
            {"name": "b"},
        ]})));
        assert!(!acts(json!({"modes": [{"name": "a"}, {"name": "b"}]})));
    }
}
