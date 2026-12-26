// The timed act of a pawn's drawn weapon: a put-away, a draw or a reload.
// See: context/lib/networking.md §Wire/codec invariants

use super::{RawEntityRecord, ValidationError};
use bitcode::{Decode, Encode};

/// What a pawn is doing with its active weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum WireWeaponActionKind {
    PutAway,
    Draw,
    /// A whole magazine, or one shell of a per-shell reload.
    Reload,
}

/// One running weapon action. Every recipient gets it, the pawn's owner included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct WireWeaponAction {
    pub kind: WireWeaponActionKind,
    /// The host tick the action began on, in the unit of
    /// [`super::RawSnapshotMessage::server_tick`].
    pub start_tick: u32,
    /// Whole milliseconds the action lasts; never zero.
    pub duration_ms: u32,
}

impl RawEntityRecord {
    /// An action belongs to the active weapon its record names, so it is valid
    /// only beside a valid `active_weapon_archetype`, which itself needs the
    /// record to carry `PlayerMovementState`.
    pub(super) fn validate_weapon_action(
        &self,
    ) -> Result<Option<WireWeaponAction>, ValidationError> {
        let Some(action) = self.weapon_action else {
            return Ok(None);
        };
        if !self.has_active_weapon_archetype {
            return Err(ValidationError::WeaponActionWithoutActiveWeapon);
        }
        if action.duration_ms == 0 {
            return Err(ValidationError::ZeroWeaponActionDuration);
        }
        Ok(Some(action))
    }
}
