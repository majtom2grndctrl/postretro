// Viewmodel motion profile: how the first-person weapon moves with weapon
// state, look, shots and landings, and how its tiers resolve.
// See: context/lib/movement.md §1 (Viewmodel motion)

use std::ops::Add;

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::combat::author_axes_to_camera_space;

/// One group of a profile as authored: a value, or `false`, which turns the
/// group off and stops it inheriting. An omitted group is `None` around this.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "AuthoredGroup<T>",
    into = "AuthoredGroup<T>",
    bound(
        serialize = "T: Clone + Serialize",
        deserialize = "T: Deserialize<'de>"
    )
)]
pub enum ViewmodelMotionGroup<T> {
    Off,
    On(T),
}

/// The authored spelling of a group: `false` or its table.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum AuthoredGroup<T> {
    Flag(bool),
    Table(T),
}

impl<T> TryFrom<AuthoredGroup<T>> for ViewmodelMotionGroup<T> {
    type Error = &'static str;

    fn try_from(group: AuthoredGroup<T>) -> Result<Self, Self::Error> {
        match group {
            AuthoredGroup::Flag(false) => Ok(Self::Off),
            AuthoredGroup::Flag(true) => Err("a motion group is a table or `false`, not `true`"),
            AuthoredGroup::Table(value) => Ok(Self::On(value)),
        }
    }
}

impl<T> From<ViewmodelMotionGroup<T>> for AuthoredGroup<T> {
    fn from(group: ViewmodelMotionGroup<T>) -> Self {
        match group {
            ViewmodelMotionGroup::Off => Self::Flag(false),
            ViewmodelMotionGroup::On(value) => Self::Table(value),
        }
    }
}

/// An authored motion profile, on a weapon or as the mod default. Every group
/// is optional; an omitted one inherits from the next tier. Presentation only:
/// each peer resolves it from its own content and it never rides the wire.
///
/// Script content passes the shared raw-value validator before it becomes this
/// type, so every range below holds for a parsed profile.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ViewmodelMotionDescriptor {
    /// The pose a switch, or a vault that blocks fire, lowers the weapon to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowered: Option<ViewmodelMotionGroup<ViewmodelMotionPose>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<ViewmodelMotionGroup<ViewmodelVaultShares>>,
    /// How the weapon in hand moves while the quick-melee weapon swings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_melee: Option<ViewmodelMotionGroup<ViewmodelQuickMelee>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_lag: Option<ViewmodelMotionGroup<ViewmodelLookLag>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_kick: Option<ViewmodelMotionGroup<ViewmodelKick>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landing_kick: Option<ViewmodelMotionGroup<ViewmodelKick>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload_dip: Option<ViewmodelMotionGroup<ViewmodelReloadDip>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_drift: Option<ViewmodelMotionGroup<ViewmodelIdleDrift>>,
}

/// A delta from the weapon's placement at full strength, in camera axes. The
/// rotation turns the weapon about its own origin.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewmodelMotionPose {
    #[serde(default)]
    pub position_from_center: ViewmodelMotionOffset,
    #[serde(default)]
    pub rotation: ViewmodelMotionRotation,
}

impl ViewmodelMotionPose {
    /// The delta at `weight` of full strength.
    pub fn scaled(self, weight: f32) -> Self {
        let offset = self.position_from_center;
        let rotation = self.rotation;
        Self {
            position_from_center: ViewmodelMotionOffset {
                right: offset.right * weight,
                up: offset.up * weight,
                forward: offset.forward * weight,
            },
            rotation: ViewmodelMotionRotation {
                yaw: rotation.yaw * weight,
                pitch: rotation.pitch * weight,
                roll: rotation.roll * weight,
            },
        }
    }

    /// The delta in camera space, by the conversion placement uses.
    pub fn camera_space(self) -> (Vec3, Quat) {
        let ViewmodelMotionOffset { right, up, forward } = self.position_from_center;
        let ViewmodelMotionRotation { yaw, pitch, roll } = self.rotation;
        author_axes_to_camera_space([right, up, forward], [yaw, pitch, roll])
    }
}

/// Two deltas at once: positions and angles sum per axis, so the sum is still
/// one shift and one turn about the weapon's origin.
impl Add for ViewmodelMotionPose {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let (offset, rotation) = (self.position_from_center, self.rotation);
        Self {
            position_from_center: ViewmodelMotionOffset {
                right: offset.right + other.position_from_center.right,
                up: offset.up + other.position_from_center.up,
                forward: offset.forward + other.position_from_center.forward,
            },
            rotation: ViewmodelMotionRotation {
                yaw: rotation.yaw + other.rotation.yaw,
                pitch: rotation.pitch + other.rotation.pitch,
                roll: rotation.roll + other.rotation.roll,
            },
        }
    }
}

/// Metres, each finite. `forward` is toward the aim, camera-space -Z.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewmodelMotionOffset {
    pub right: f32,
    pub up: f32,
    pub forward: f32,
}

/// Degrees, each in `[-MAX_ANGLE, MAX_ANGLE]`, in placement's axes and order.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewmodelMotionRotation {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

impl ViewmodelMotionRotation {
    pub const MAX_ANGLE: f32 = 180.0;
}

/// Shares of the climb a vault lower ramps over, each in `[0, MAX_SHARE]`. A
/// share stays `None` through resolution: it comes from half the pawn's vault
/// pose row, never from the next tier's group.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewmodelVaultShares {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_in: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_out: Option<f32>,
}

impl ViewmodelVaultShares {
    pub const MAX_SHARE: f32 = 0.5;
}

/// The dip that clears the view for the quick-melee weapon while that swings beside the
/// weapon in hand. With a pose of its own it is also the blow itself, for a swing that
/// neither a model nor a clip shows.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewmodelQuickMelee {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_from_center: Option<ViewmodelMotionOffset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<ViewmodelMotionRotation>,
    /// Shares of the swing, in `[0, MAX_SHARE]`. `None` takes the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_in: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_out: Option<f32>,
}

impl ViewmodelQuickMelee {
    pub const MAX_SHARE: f32 = 0.5;
    pub const DEFAULT_EASE_IN: f32 = 0.3;
    pub const DEFAULT_EASE_OUT: f32 = 0.4;

    /// Whether it sets either half of a pose of its own.
    pub fn has_pose(&self) -> bool {
        self.position_from_center.is_some() || self.rotation.is_some()
    }

    /// The pose at full strength: its own if it [`has`](Self::has_pose) one, else `lowered`.
    pub fn pose(&self, lowered: ViewmodelMotionPose) -> ViewmodelMotionPose {
        if !self.has_pose() {
            return lowered;
        }
        ViewmodelMotionPose {
            position_from_center: self.position_from_center.unwrap_or_default(),
            rotation: self.rotation.unwrap_or_default(),
        }
    }
}

/// How far the weapon trails the player's look, swinging about the camera.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewmodelLookLag {
    /// Largest trail in degrees, in `[0, MAX_ANGLE]`.
    #[serde(default)]
    pub yaw: f32,
    /// Largest trail in degrees, in `[0, MAX_ANGLE]`.
    #[serde(default)]
    pub pitch: f32,
    /// 1/sec, in `[MIN_RATE, MAX_RATE]` of [`ViewmodelMotionDescriptor`].
    pub settle_rate: f32,
}

impl ViewmodelLookLag {
    pub const MAX_ANGLE: f32 = 90.0;
}

/// An impulse per shot or landing, settled by a critically damped spring.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewmodelKick {
    #[serde(flatten)]
    pub pose: ViewmodelMotionPose,
    /// 1/sec, in `[MIN_RATE, MAX_RATE]` of [`ViewmodelMotionDescriptor`].
    pub tension: f32,
}

/// A dip held through a reload, weighted by its progress.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewmodelReloadDip {
    #[serde(flatten)]
    pub pose: ViewmodelMotionPose,
    /// Share of the reload, in `[0, 1]`; default [`Self::DEFAULT_SHARE`].
    #[serde(default = "default_reload_share")]
    pub ease_in: f32,
    /// Share of the reload, in `[0, 1]`; default [`Self::DEFAULT_SHARE`].
    /// `ease_in + ease_out` is at most 1.
    #[serde(default = "default_reload_share")]
    pub ease_out: f32,
}

impl ViewmodelReloadDip {
    pub const DEFAULT_SHARE: f32 = 0.2;
}

const fn default_reload_share() -> f32 {
    ViewmodelReloadDip::DEFAULT_SHARE
}

/// A slow oscillation while the weapon is idle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewmodelIdleDrift {
    #[serde(flatten)]
    pub pose: ViewmodelMotionPose,
    /// Cycles/sec, in `(0, MAX_FREQUENCY]`.
    pub frequency: f32,
}

impl ViewmodelIdleDrift {
    pub const MAX_FREQUENCY: f32 = 10.0;
}

impl ViewmodelMotionDescriptor {
    /// Bounds of every settle rate and tension, 1/sec.
    pub const MIN_RATE: f32 = 0.1;
    pub const MAX_RATE: f32 = 240.0;
}

/// A profile with every group settled: off, or the value one tier authored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedViewmodelMotion {
    pub lowered: ViewmodelMotionGroup<ViewmodelMotionPose>,
    pub vault: ViewmodelMotionGroup<ViewmodelVaultShares>,
    pub quick_melee: ViewmodelMotionGroup<ViewmodelQuickMelee>,
    pub look_lag: ViewmodelMotionGroup<ViewmodelLookLag>,
    pub fire_kick: ViewmodelMotionGroup<ViewmodelKick>,
    pub landing_kick: ViewmodelMotionGroup<ViewmodelKick>,
    pub reload_dip: ViewmodelMotionGroup<ViewmodelReloadDip>,
    pub idle_drift: ViewmodelMotionGroup<ViewmodelIdleDrift>,
}

/// The pose a weapon lowers to when no tier authors one. The model swaps at
/// full weight, so it has to carry a weapon at the legacy placement out of
/// frame.
pub const ENGINE_LOWERED_POSE: ViewmodelMotionPose = ViewmodelMotionPose {
    position_from_center: ViewmodelMotionOffset {
        right: 0.0,
        up: -0.5,
        forward: 0.0,
    },
    rotation: ViewmodelMotionRotation {
        yaw: 0.0,
        pitch: -15.0,
        roll: 0.0,
    },
};

/// What a profile falls back to. Lowering shows a fire lockout the engine's own
/// switch durations, vault gate and quick melee create in every mod, so it is on;
/// the rest is feel, which stays opt-in.
pub const ENGINE_VIEWMODEL_MOTION: ResolvedViewmodelMotion = ResolvedViewmodelMotion {
    lowered: ViewmodelMotionGroup::On(ENGINE_LOWERED_POSE),
    vault: ViewmodelMotionGroup::On(ViewmodelVaultShares {
        ease_in: None,
        ease_out: None,
    }),
    quick_melee: ViewmodelMotionGroup::On(ViewmodelQuickMelee {
        position_from_center: None,
        rotation: None,
        ease_in: None,
        ease_out: None,
    }),
    look_lag: ViewmodelMotionGroup::Off,
    fire_kick: ViewmodelMotionGroup::Off,
    landing_kick: ViewmodelMotionGroup::Off,
    reload_dip: ViewmodelMotionGroup::Off,
    idle_drift: ViewmodelMotionGroup::Off,
};

/// Resolve a motion profile group by group: the highest tier that authors a
/// group, `false` included, supplies it whole. Allocation-free, so the render
/// seam can call it every frame.
///
/// The character and per-instance tiers are parameters now, as they are for
/// placement, so their future storage homes cannot change the precedence.
pub fn resolve_viewmodel_motion(
    mod_default: Option<&ViewmodelMotionDescriptor>,
    character: Option<&ViewmodelMotionDescriptor>,
    weapon: Option<&ViewmodelMotionDescriptor>,
    instance: Option<&ViewmodelMotionDescriptor>,
) -> ResolvedViewmodelMotion {
    fn group<T>(
        tiers: [Option<&ViewmodelMotionDescriptor>; 4],
        authored: impl Fn(&ViewmodelMotionDescriptor) -> Option<ViewmodelMotionGroup<T>>,
        engine: ViewmodelMotionGroup<T>,
    ) -> ViewmodelMotionGroup<T> {
        tiers
            .into_iter()
            .flatten()
            .find_map(authored)
            .unwrap_or(engine)
    }

    let tiers = [instance, weapon, character, mod_default];
    let engine = ENGINE_VIEWMODEL_MOTION;
    ResolvedViewmodelMotion {
        lowered: group(tiers, |tier| tier.lowered, engine.lowered),
        vault: group(tiers, |tier| tier.vault, engine.vault),
        quick_melee: group(tiers, |tier| tier.quick_melee, engine.quick_melee),
        look_lag: group(tiers, |tier| tier.look_lag, engine.look_lag),
        fire_kick: group(tiers, |tier| tier.fire_kick, engine.fire_kick),
        landing_kick: group(tiers, |tier| tier.landing_kick, engine.landing_kick),
        reload_dip: group(tiers, |tier| tier.reload_dip, engine.reload_dip),
        idle_drift: group(tiers, |tier| tier.idle_drift, engine.idle_drift),
    }
}

#[cfg(test)]
mod tests {
    use super::ViewmodelMotionGroup::{Off, On};
    use super::*;

    fn lag(yaw: f32) -> Option<ViewmodelMotionGroup<ViewmodelLookLag>> {
        Some(On(ViewmodelLookLag {
            yaw,
            pitch: 0.0,
            settle_rate: 14.0,
        }))
    }

    fn kick(tension: f32) -> Option<ViewmodelMotionGroup<ViewmodelKick>> {
        Some(On(ViewmodelKick {
            pose: ViewmodelMotionPose::default(),
            tension,
        }))
    }

    #[test]
    fn unauthored_profile_resolves_to_the_engine_lower_and_nothing_else() {
        assert_eq!(
            resolve_viewmodel_motion(None, None, None, None),
            ENGINE_VIEWMODEL_MOTION
        );
        assert_eq!(
            resolve_viewmodel_motion(
                Some(&ViewmodelMotionDescriptor::default()),
                None,
                Some(&ViewmodelMotionDescriptor::default()),
                None,
            ),
            ENGINE_VIEWMODEL_MOTION,
            "a profile with no groups inherits all of them"
        );
    }

    #[test]
    fn each_group_resolves_to_its_own_highest_tier() {
        let mod_default = ViewmodelMotionDescriptor {
            look_lag: lag(1.0),
            fire_kick: kick(1.0),
            landing_kick: kick(1.0),
            ..Default::default()
        };
        let character = ViewmodelMotionDescriptor {
            look_lag: lag(2.0),
            fire_kick: kick(2.0),
            ..Default::default()
        };
        let weapon = ViewmodelMotionDescriptor {
            look_lag: lag(3.0),
            ..Default::default()
        };
        let instance = ViewmodelMotionDescriptor {
            look_lag: lag(4.0),
            ..Default::default()
        };
        let resolved = resolve_viewmodel_motion(
            Some(&mod_default),
            Some(&character),
            Some(&weapon),
            Some(&instance),
        );
        assert_eq!(Some(resolved.look_lag), lag(4.0));
        assert_eq!(Some(resolved.fire_kick), kick(2.0));
        assert_eq!(Some(resolved.landing_kick), kick(1.0));
        assert_eq!(resolved.lowered, On(ENGINE_LOWERED_POSE));
        let resolved =
            resolve_viewmodel_motion(Some(&mod_default), Some(&character), Some(&weapon), None);
        assert_eq!(Some(resolved.look_lag), lag(3.0));
    }

    #[test]
    fn weapon_setting_one_group_keeps_the_mod_defaults_others() {
        let lowered = On(ViewmodelMotionPose {
            position_from_center: ViewmodelMotionOffset {
                up: -0.3,
                ..Default::default()
            },
            ..Default::default()
        });
        let mod_default = ViewmodelMotionDescriptor {
            lowered: Some(lowered),
            look_lag: lag(1.5),
            fire_kick: kick(10.0),
            ..Default::default()
        };
        let weapon = ViewmodelMotionDescriptor {
            fire_kick: kick(18.0),
            ..Default::default()
        };
        assert_eq!(
            resolve_viewmodel_motion(Some(&mod_default), None, Some(&weapon), None),
            ResolvedViewmodelMotion {
                lowered,
                look_lag: lag(1.5).unwrap(),
                fire_kick: kick(18.0).unwrap(),
                ..ENGINE_VIEWMODEL_MOTION
            }
        );
    }

    #[test]
    fn groups_replace_whole_and_a_partial_vault_group_takes_no_share_from_the_next_tier() {
        let shares = |ease_in, ease_out| Some(On(ViewmodelVaultShares { ease_in, ease_out }));
        let mod_default = ViewmodelMotionDescriptor {
            vault: shares(Some(0.1), Some(0.3)),
            look_lag: Some(On(ViewmodelLookLag {
                yaw: 5.0,
                pitch: 5.0,
                settle_rate: 9.0,
            })),
            ..Default::default()
        };
        let weapon = ViewmodelMotionDescriptor {
            vault: shares(Some(0.2), None),
            look_lag: lag(2.0),
            ..Default::default()
        };
        let resolved = resolve_viewmodel_motion(Some(&mod_default), None, Some(&weapon), None);
        assert_eq!(Some(resolved.vault), shares(Some(0.2), None));
        assert_eq!(
            Some(resolved.look_lag),
            lag(2.0),
            "an omitted pitch is 0, not the mod default's"
        );
    }

    #[test]
    fn off_stops_a_group_at_its_tier_and_an_omitted_group_inherits() {
        let mod_default = ViewmodelMotionDescriptor {
            look_lag: lag(1.5),
            fire_kick: kick(10.0),
            ..Default::default()
        };
        let weapon = ViewmodelMotionDescriptor {
            lowered: Some(Off),
            vault: Some(Off),
            look_lag: Some(Off),
            ..Default::default()
        };
        let resolved = resolve_viewmodel_motion(Some(&mod_default), None, Some(&weapon), None);
        assert_eq!(resolved.look_lag, Off);
        assert_eq!(Some(resolved.fire_kick), kick(10.0));
        assert_eq!(resolved.lowered, Off, "`false` beats the engine pose too");
        assert_eq!(resolved.vault, Off);
        let relit = ViewmodelMotionDescriptor {
            look_lag: lag(3.0),
            ..Default::default()
        };
        assert_eq!(
            Some(resolve_viewmodel_motion(Some(&weapon), None, Some(&relit), None).look_lag),
            lag(3.0),
            "a higher tier turns a group back on"
        );
    }

    #[test]
    fn a_quick_melee_dip_goes_to_the_lowered_pose_until_it_sets_either_half_of_its_own() {
        let down = ViewmodelMotionOffset {
            up: -0.2,
            ..Default::default()
        };
        let rolled = ViewmodelMotionRotation {
            roll: 20.0,
            ..Default::default()
        };
        for (position_from_center, rotation, expected) in [
            (None, None, ENGINE_LOWERED_POSE),
            (
                Some(down),
                None,
                ViewmodelMotionPose {
                    position_from_center: down,
                    ..Default::default()
                },
            ),
            (
                None,
                Some(rolled),
                ViewmodelMotionPose {
                    rotation: rolled,
                    ..Default::default()
                },
            ),
        ] {
            let dip = ViewmodelQuickMelee {
                position_from_center,
                rotation,
                ..Default::default()
            };
            assert_eq!(dip.pose(ENGINE_LOWERED_POSE), expected);
        }
    }

    #[test]
    fn serde_names_match_the_script_surface_and_false_round_trips() {
        let authored = serde_json::json!({
            "lowered": false,
            "vault": { "easeIn": 0.25 },
            "quickMelee": {
                "rotation": { "yaw": 0.0, "pitch": 0.0, "roll": 12.0 },
                "easeOut": 0.25,
            },
            "lookLag": { "yaw": 2.0, "pitch": 1.5, "settleRate": 14.0 },
            "fireKick": {
                "positionFromCenter": { "right": 0.0, "up": 0.0, "forward": -0.5 },
                "rotation": { "yaw": 0.0, "pitch": 1.5, "roll": 0.0 },
                "tension": 18.0,
            },
            "landingKick": false,
            "reloadDip": {
                "positionFromCenter": { "right": 0.0, "up": -0.125, "forward": 0.0 },
                "rotation": { "yaw": 0.0, "pitch": 0.0, "roll": 12.0 },
                "easeIn": 0.25,
                "easeOut": 0.5,
            },
            "idleDrift": {
                "positionFromCenter": { "right": 0.5, "up": 0.0, "forward": 0.0 },
                "rotation": { "yaw": 0.0, "pitch": 0.0, "roll": 0.0 },
                "frequency": 0.25,
            },
        });
        let profile: ViewmodelMotionDescriptor = serde_json::from_value(authored.clone()).unwrap();
        assert_eq!(profile.lowered, Some(Off));
        assert_eq!(serde_json::to_value(profile).unwrap(), authored);
        serde_json::from_value::<ViewmodelMotionDescriptor>(serde_json::json!({ "lowered": true }))
            .expect_err("`true` names no pose");
    }
}
