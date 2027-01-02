//! Who a player is, whatever body they have.
//! See: context/lib/scripting.md §12 (Player events)

use std::fmt;

use postretro_foundation::Seat;

use crate::registry::{EntityId, EntityRegistry};

/// A player's identity across ticks. A seat survives disconnect holds and
/// reclaims; the pawn and the connection id do not. The marked local pawn is
/// a player even when no seat ledger bound it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerKey {
    Seat(Seat),
    Unseated(EntityId),
}

impl PlayerKey {
    pub fn of(registry: &EntityRegistry, pawn: EntityId) -> Self {
        registry
            .seat_for_pawn(pawn)
            .map_or(Self::Unseated(pawn), Self::Seat)
    }

    pub fn seat(self) -> Option<Seat> {
        match self {
            Self::Seat(seat) => Some(seat),
            Self::Unseated(_) => None,
        }
    }

    /// The body this player has now, alive or dead.
    pub fn pawn(self, registry: &EntityRegistry) -> Option<EntityId> {
        match self {
            Self::Seat(seat) => registry.pawn_for_seat(seat),
            Self::Unseated(pawn) => registry.exists(pawn).then_some(pawn),
        }
    }
}

impl fmt::Display for PlayerKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Seat(seat) => write!(f, "the player in seat {}", seat.0),
            Self::Unseated(_) => write!(f, "the local player"),
        }
    }
}
