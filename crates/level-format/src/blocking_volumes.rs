//! Blocking volumes: invisible convex brushes that stop players, NPCs or both.
//! See: context/lib/entity_model.md §7 (Blocking Volumes)

use crate::environment_volumes::EnvironmentBrush;

/// Which kinds of body a volume stops. Never empty: a volume that stopped
/// nobody would have no effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockedBodies(u8);

impl BlockedBodies {
    pub const PLAYERS: Self = Self(1 << 0);
    pub const NPCS: Self = Self(1 << 1);
    pub const EVERYONE: Self = Self(Self::PLAYERS.0 | Self::NPCS.0);

    /// `None` for a mask naming no kind, or one this version does not know.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits == 0 || bits & !Self::EVERYONE.0 != 0 {
            return None;
        }
        Some(Self(bits))
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn stops_players(self) -> bool {
        self.0 & Self::PLAYERS.0 != 0
    }

    pub const fn stops_npcs(self) -> bool {
        self.0 & Self::NPCS.0 != 0
    }
}

/// One `blocking_volume` entity: the union of its convex brushes.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockingVolumeRecord {
    pub blocks: BlockedBodies,
    pub brushes: Vec<EnvironmentBrush>,
}
