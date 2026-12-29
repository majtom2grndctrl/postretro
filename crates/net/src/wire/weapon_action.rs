// What a pawn does with a weapon: a put-away, a draw, a reload, a strike or a held
// charge, and the mode its drawn weapon applies.
// See: context/lib/networking.md §Wire/codec invariants

use super::{
    ComponentPayload, MAX_ACTIVATION_LANE, QUICK_ACTIVATION_LANE, RawEntityRecord, ValidationError,
};
use bitcode::{Decode, Encode};

/// What a pawn is doing with a weapon: its active one, but on the quick-melee lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum WireWeaponActionKind {
    PutAway,
    Draw,
    /// A whole magazine, or one shell of a per-shell reload.
    Reload,
    Strike(WireStrike),
    Charge(WireCharge),
}

/// One strike of a melee weapon's action, by its place in the peer's own content.
/// A place that content lacks draws no clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct WireStrike {
    /// The activation lane it runs on. The last one is quick melee's, and runs the
    /// pawn's quick-melee weapon.
    pub lane: u8,
    /// Its index in the lane's action.
    pub index: u8,
    /// The mode it started in, numbered as [`RawEntityRecord::weapon_mode`] is.
    pub mode: u8,
}

/// A charged action whose trigger is still held, by its place in the peer's own
/// content. A place that content lacks draws no clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct WireCharge {
    /// The activation lane that charges, numbered as [`WireStrike::lane`] is.
    pub lane: u8,
    /// The mode it started in, numbered as [`RawEntityRecord::weapon_mode`] is.
    pub mode: u8,
}

/// A weapon's `mode`, an index into its list, as a record numbers it.
pub fn weapon_mode_position(mode: Option<u8>) -> u8 {
    mode.map_or(0, |index| index.saturating_add(1))
}

/// The index a record's mode `position` stands for, `None` for none.
pub fn weapon_mode_at(position: u8) -> Option<u8> {
    position.checked_sub(1)
}

impl WireWeaponActionKind {
    /// The activation lane it runs on; `None` for what no activation runs.
    fn lane(self) -> Option<u8> {
        match self {
            Self::PutAway | Self::Draw | Self::Reload => None,
            Self::Strike(strike) => Some(strike.lane),
            Self::Charge(charge) => Some(charge.lane),
        }
    }

    /// Whether the pawn's quick-melee weapon does this, which it can with no weapon
    /// in hand as well.
    pub fn is_quick(self) -> bool {
        self.lane() == Some(QUICK_ACTIVATION_LANE)
    }
}

/// One running weapon action. Every recipient gets it, the pawn's owner included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct WireWeaponAction {
    pub kind: WireWeaponActionKind,
    /// The host tick the action began on, in the unit of
    /// [`super::RawSnapshotMessage::server_tick`].
    pub start_tick: u32,
    /// Whole milliseconds the action lasts; never zero. A strike's is its whole
    /// swing at the speed it runs at. A charge's is the time it takes to fill, and
    /// it runs on past that until the pawn lets go of it.
    pub duration_ms: u32,
}

impl RawEntityRecord {
    /// An action belongs to the active weapon its record names, so it is valid
    /// only beside a valid `active_weapon_archetype`, which itself needs the
    /// record to carry `PlayerMovementState`. A quick strike or charge needs that
    /// state alone.
    pub(super) fn validate_weapon_action(
        &self,
        components: &[ComponentPayload],
    ) -> Result<Option<WireWeaponAction>, ValidationError> {
        let Some(action) = self.weapon_action else {
            return Ok(None);
        };
        if let Some(lane) = action.kind.lane()
            && lane > MAX_ACTIVATION_LANE
        {
            return Err(ValidationError::UnknownWeaponActionLane(lane));
        }
        let is_pawn = || {
            let mut components = components.iter();
            components.any(|payload| matches!(payload, ComponentPayload::PlayerMovementState(_)))
        };
        if !self.has_active_weapon_archetype && !(action.kind.is_quick() && is_pawn()) {
            return Err(ValidationError::WeaponActionWithoutActiveWeapon);
        }
        if action.duration_ms == 0 {
            return Err(ValidationError::ZeroWeaponActionDuration);
        }
        Ok(Some(action))
    }

    /// Any position is valid: one past the weapon's list names no mode there.
    pub(super) fn validate_weapon_mode(&self) -> Result<u8, ValidationError> {
        if self.weapon_mode != 0 && !self.has_active_weapon_archetype {
            return Err(ValidationError::WeaponModeWithoutActiveWeapon);
        }
        Ok(self.weapon_mode)
    }
}
