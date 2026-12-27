// Attack-mode projection for the weapon stat seam: which listed mode applies and
// what it resolves over the weapon's own values.
// See: context/lib/entity_model.md §Components (Attack modes)

use postretro_foundation::{
    AttackModeNumbers, AttackModeRoute, InstalledAttackMode, NO_ATTACK_MODE, ProjectileDescriptor,
    ResolutionMode, SplashDescriptor, WeaponActivationDescriptor, WeaponDescriptor,
    attack_mode_index,
};

use super::WeaponComponent;

/// The mode a set of effective stats resolves: its list position (from 0), name
/// and label.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveMode<'a> {
    pub index: u8,
    pub name: &'a str,
    pub label: &'a str,
}

pub(super) struct Resolved<'a> {
    pub primary: &'a WeaponActivationDescriptor,
    pub secondary: Option<&'a WeaponActivationDescriptor>,
    pub secondary_route: Option<&'a AttackModeRoute>,
    pub range_scale: f32,
    pub resolution: ResolutionMode,
    pub projectile: Option<&'a ProjectileDescriptor>,
    pub splash: Option<&'a SplashDescriptor>,
    pub damage_type: Option<&'a str>,
}

pub(super) fn resolve<'a>(
    weapon: &'a WeaponComponent,
    mode: Option<(u8, &'a InstalledAttackMode)>,
) -> Resolved<'a> {
    let Some((_, mode)) = mode else {
        return Resolved {
            primary: &weapon.primary,
            secondary: weapon.secondary.as_deref(),
            secondary_route: weapon.secondary_route.as_ref(),
            range_scale: 1.0,
            resolution: weapon.resolution,
            projectile: weapon.projectile.as_ref(),
            splash: weapon.splash.as_ref(),
            damage_type: weapon.damage_type.as_deref(),
        };
    };
    let projectile = mode.projectile.as_ref().or(weapon.projectile.as_ref());
    Resolved {
        primary: mode.primary.as_deref().unwrap_or(&weapon.primary),
        secondary: if mode.overrides_secondary {
            mode.secondary.as_deref()
        } else {
            weapon.secondary.as_deref()
        },
        secondary_route: if mode.overrides_secondary {
            mode.secondary_route.as_ref()
        } else {
            weapon.secondary_route.as_ref()
        },
        range_scale: mode.range_scale,
        resolution: if mode.projectile.is_some() {
            ResolutionMode::Projectile
        } else {
            weapon.resolution
        },
        projectile,
        splash: if mode.overrides_splash {
            mode.splash.as_ref()
        } else {
            weapon.splash.as_ref()
        },
        damage_type: mode
            .damage_type
            .as_deref()
            .or(weapon.damage_type.as_deref()),
    }
}

/// The applied mode a replacement table keeps: the previous mode while still
/// listed, else the default, or none when the table lists none; warning once
/// when a listed name is dropped.
pub(super) fn keep_listed_mode(
    desc: &WeaponDescriptor,
    table: &[InstalledAttackMode],
    previous: Option<&str>,
) -> Option<u8> {
    if table.is_empty() {
        if let Some(name) = previous {
            log::warn!(
                "[Weapon] attack mode `{name}` is no longer listed; the weapon now lists no modes"
            );
        }
        return None;
    }
    if let Some(name) = previous {
        if let Some(index) = attack_mode_index(table, name) {
            return Some(index);
        }
        log::warn!(
            "[Weapon] attack mode `{name}` is no longer listed; falling back to the default mode"
        );
    }
    desc.default_mode_index()
}

impl WeaponComponent {
    /// The installed mode at `mode`, with its index; `None` without modes.
    pub fn attack_mode(&self, mode: Option<u8>) -> Option<(u8, &InstalledAttackMode)> {
        let index = mode?;
        self.attack_modes
            .get(usize::from(index))
            .map(|mode| (index, mode))
    }

    /// The mode whose own projectile a shot started in `mode` flies: its name
    /// when that mode sets one, `None` when the shot flies the weapon's.
    pub fn projectile_mode_name(&self, mode: Option<u8>) -> Option<&str> {
        self.attack_mode(mode)
            .filter(|(_, mode)| mode.projectile.is_some())
            .map(|(_, mode)| &*mode.name)
    }

    /// The mode work on this weapon runs in now: a live execution's captured
    /// mode, else the applied mode a start would take.
    pub fn firing_mode(&self) -> Option<u8> {
        self.state
            .activation_cursor()
            .map_or(self.applied_mode, |cursor| cursor.mode)
    }

    /// The listed modes' names, in index order.
    pub fn attack_mode_names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.attack_modes.iter().map(|mode| &*mode.name)
    }

    /// Whether an applied mode change still holds starts on `tick`, a client
    /// tick compared with wrapping.
    pub fn mode_switch_holds(&self, tick: u32) -> bool {
        self.mode_switch_hold_until
            .is_some_and(|until| (until.wrapping_sub(tick) as i32) > 0)
    }

    /// Number of modes this weapon lists.
    pub fn attack_mode_count(&self) -> usize {
        self.attack_modes.len()
    }

    /// Restore a carried mode name on a freshly composed instance, which holds
    /// its default: the listed mode by that name, else the default, warning
    /// once when the name is unlisted or a modal weapon carries none. No cue,
    /// hold or execution follows a restore.
    pub fn restore_carried_mode(&mut self, name: Option<&str>, weapon: &str) {
        match name {
            Some(name) => {
                if let Some(index) = attack_mode_index(&self.attack_modes, name) {
                    self.applied_mode = Some(index);
                } else {
                    log::warn!(
                        "[Weapon] `{weapon}` does not list carried attack mode `{name}`; falling back to the default mode"
                    );
                }
            }
            None if !self.attack_modes.is_empty() => {
                log::warn!(
                    "[Weapon] `{weapon}` carries no attack mode; falling back to the default mode"
                );
            }
            None => {}
        }
    }

    /// Re-stamp each listed mode's game-wide number by name from `numbers`, the
    /// table the data registry owns (`DataRegistry::attack_mode_numbers`). A
    /// component restored from serialized state carries no numbers, which serde
    /// skips, so whoever restores one calls this before it enters play. A name
    /// the table never interned reads as no mode.
    pub fn stamp_attack_mode_numbers(&mut self, numbers: &AttackModeNumbers) {
        self.attack_modes = self
            .attack_modes
            .iter()
            .map(|mode| InstalledAttackMode {
                number: numbers.number(&mode.name).unwrap_or(NO_ATTACK_MODE),
                ..mode.clone()
            })
            .collect();
    }

    /// Apply the listed mode at `index`; `false`, changing nothing, when the
    /// weapon lists no mode there or already applies it. A combo belongs to its
    /// mode, so it ends here, and changing back does not resume it.
    pub fn apply_attack_mode(&mut self, index: u8) -> bool {
        if usize::from(index) >= self.attack_modes.len() || self.applied_mode == Some(index) {
            return false;
        }
        self.applied_mode = Some(index);
        self.end_combo();
        true
    }
}
