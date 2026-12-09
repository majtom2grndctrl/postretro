//! Installed attack modes: a weapon's mode list resolved once at install, so the
//! stat seam and execution read shared, immutable data per mode.
//! See: context/lib/entity_model.md §Components (Attack modes)
use std::sync::Arc;

use crate::{
    AttackModeDescriptor, AttackModeRoute, ProjectileDescriptor, SplashDescriptor,
    WeaponActivationDescriptor, WeaponDescriptor,
};

/// One listed mode, resolved for one weapon. The whole table is immutable while an
/// execution is live: every replacement of it cancels execution first, so an index
/// into it names the same action for the execution's life.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InstalledAttackMode {
    pub name: Arc<str>,
    /// The authored label; the name when none was authored.
    pub label: Arc<str>,
    #[serde(default)]
    pub primary: Option<Arc<WeaponActivationDescriptor>>,
    #[serde(default)]
    pub secondary: Option<Arc<WeaponActivationDescriptor>>,
    /// An alt-fire selection route in place of `secondary`.
    #[serde(default)]
    pub secondary_route: Option<AttackModeRoute>,
    /// The mode sets a secondary activation or route, replacing the weapon's
    /// whole secondary lane: an unset half is then absent, not inherited.
    #[serde(default)]
    pub overrides_secondary: bool,
    #[serde(default = "unit_scale")]
    pub range_scale: f32,
    /// The registered damage type this mode's hits deal; the weapon's when `None`.
    #[serde(default)]
    pub damage_type: Option<Arc<str>>,
    #[serde(default)]
    pub projectile: Option<ProjectileDescriptor>,
    /// Replaces the weapon's splash when the mode sets a projectile or a splash.
    #[serde(default)]
    pub overrides_splash: bool,
    #[serde(default)]
    pub splash: Option<SplashDescriptor>,
    /// The mode's game-wide interned number, from its stamped descriptor; 0 when
    /// unstamped. Never persisted.
    #[serde(skip)]
    pub number: u32,
}

fn unit_scale() -> f32 {
    1.0
}

impl InstalledAttackMode {
    pub fn from_descriptor(mode: &AttackModeDescriptor) -> Self {
        Self {
            name: Arc::from(mode.name.as_str()),
            label: Arc::from(mode.label.as_deref().unwrap_or(mode.name.as_str())),
            primary: mode.primary.clone().map(Arc::new),
            secondary: mode.secondary.clone().map(Arc::new),
            secondary_route: mode.secondary_route.clone(),
            overrides_secondary: mode.overrides_secondary(),
            range_scale: mode.range_scale.unwrap_or(1.0),
            damage_type: mode
                .damage_type
                .as_ref()
                .and_then(|handle| handle.handle("weapon.modes.damageType").ok())
                .map(|handle| Arc::from(handle.name())),
            projectile: mode.projectile.clone(),
            overrides_splash: mode.overrides_splash(),
            splash: mode.splash.clone(),
            number: mode.number,
        }
    }

    /// Install every mode a weapon lists, in list order.
    pub fn table(desc: &WeaponDescriptor) -> Arc<[InstalledAttackMode]> {
        desc.modes.iter().map(Self::from_descriptor).collect()
    }
}

/// Index of the mode named `name` in `table`.
pub fn attack_mode_index(table: &[InstalledAttackMode], name: &str) -> Option<u8> {
    table
        .iter()
        .position(|mode| mode.name.as_ref() == name)
        .map(|index| index as u8)
}
