//! Who took an item or let go of a weapon.
//! See: context/lib/items.md §3

use postretro_foundation::Seat;
use serde::{Deserialize, Serialize};

use crate::registry::{EntityId, EntityRegistry};

/// A player, by what outlives the pawn they took or dropped something with.
/// No seat is given out twice, so a record of a released one names nobody.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Taker {
    Seat(Seat),
    /// A pawn without one.
    Pawn(EntityId),
}

impl Taker {
    pub fn of(registry: &EntityRegistry, pawn: EntityId) -> Self {
        registry
            .seat_for_pawn(pawn)
            .map_or(Self::Pawn(pawn), Self::Seat)
    }
}
