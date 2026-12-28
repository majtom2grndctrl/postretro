// What an observer cue says of its shot: weapon, damage type and origin.
// See: context/lib/networking.md §Presentation events vs. replicated state

use glam::Vec3;
use postretro_entities::{AiEmission, WeaponEmission};

/// The shot's own facts, frozen at the shot. Each is left out when unknown.
#[derive(Debug, Clone, Copy, Default)]
pub struct CueShot<'a> {
    /// The weapon's canonical name.
    pub weapon: Option<&'a str>,
    /// The type the shot deals, the mod's default included.
    pub damage_type: Option<&'a str>,
    /// Where an impact's contacts were reached from.
    pub origin: Option<Vec3>,
}

impl<'a> CueShot<'a> {
    pub(super) fn of_weapon(emission: &'a WeaponEmission) -> Self {
        Self {
            weapon: emission.weapon.as_deref(),
            damage_type: emission.damage_type.as_deref(),
            origin: emission.origin,
        }
    }

    pub(super) fn of_ai(emission: &'a AiEmission) -> Self {
        Self {
            weapon: emission.weapon.as_deref(),
            damage_type: emission.damage_type.as_deref(),
            origin: None,
        }
    }
}
