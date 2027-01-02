//! Who took an item or let go of a weapon.
//! See: context/lib/items.md §3

use postretro_foundation::Seat;
use serde::{Deserialize, Serialize};

use crate::registry::{EntityId, EntityRegistry};

/// A player, by what outlives the pawn they took or dropped something with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Taker {
    /// The character they play, by its id. It is the same player after a rejoin,
    /// whatever seat that gives them.
    Character([u8; 16]),
    /// A player with no character of their own, for as long as their seat is
    /// kept.
    Seat(Seat),
    /// A pawn without one.
    Pawn(EntityId),
}

impl Taker {
    pub fn of(registry: &EntityRegistry, pawn: EntityId) -> Self {
        if let Some(character) = registry.character_of_pawn(pawn) {
            return Self::Character(character);
        }
        registry
            .seat_for_pawn(pawn)
            .map_or(Self::Pawn(pawn), Self::Seat)
    }
}
