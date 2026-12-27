// What a weapon can play, under the one name that tracks, clip tables and sounds
// share.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_foundation::{ActivationAction, WeaponClipAction};

/// One clip's place among all that a weapon plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plays {
    /// The pose it rests in while the mode at this index of its list is applied.
    Idle(Option<u8>),
    Fire,
    Reload,
    Draw,
    PutAway,
    Strike(StrikeRef),
}

/// One strike of a weapon, by where the weapon lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StrikeRef {
    pub(crate) action: ActivationAction,
    /// The mode it started in, whose own action it is where that mode sets one.
    pub(crate) mode: Option<u8>,
    pub(crate) index: u8,
}

impl Plays {
    /// The entry of the weapon's own `clips` that shows it. A strike has none there.
    pub(super) fn weapon_clip(self) -> Option<WeaponClipAction> {
        Some(match self {
            Self::Idle(_) => WeaponClipAction::Idle,
            Self::Fire => WeaponClipAction::Fire,
            Self::Reload => WeaponClipAction::Reload,
            Self::Draw => WeaponClipAction::Draw,
            Self::PutAway => WeaponClipAction::PutAway,
            Self::Strike(_) => return None,
        })
    }
}
