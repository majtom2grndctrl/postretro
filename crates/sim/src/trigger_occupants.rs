//! Who came into each trigger volume or level seam this tick, who left it and
//! who is inside, by player. The registry holds the record of it.
//! See: context/lib/entity_model.md §5 · context/lib/scripting.md §5 (Occupancy)

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry};

use crate::trigger_system::PlayerId;

/// Each player's pawn and its upright capsule: centre, radius and half height.
pub(crate) type PlayerCapsules = BTreeMap<PlayerId, (EntityId, Vec3, f32, f32)>;

/// One volume's players after this tick's settling.
#[derive(Debug, Default)]
pub(crate) struct Crossing {
    pub(crate) entered: BTreeSet<PlayerId>,
    pub(crate) left: BTreeSet<PlayerId>,
    pub(crate) inside: BTreeSet<PlayerId>,
}

/// The pawn each player had when the volumes last settled. The registry records
/// bodies; a player whose pawn is replaced is still who stood there.
#[derive(Debug, Default)]
pub(crate) struct Occupants {
    pawns: BTreeMap<PlayerId, EntityId>,
}

impl Occupants {
    pub(crate) fn clear(&mut self) {
        self.pawns.clear();
    }

    /// The pawn `player` had at the last settling.
    pub(crate) fn pawn(&self, player: PlayerId) -> Option<EntityId> {
        self.pawns.get(&player).copied()
    }

    /// Settle every one of `volumes`, each with its own inside test, and return
    /// what its players did, in the order given. Nothing may fire before this
    /// returns: what fires may ask about any of them.
    pub(crate) fn settle<Inside>(
        &mut self,
        registry: &mut EntityRegistry,
        players: &PlayerCapsules,
        volumes: impl IntoIterator<Item = (EntityId, Inside)>,
    ) -> Vec<(EntityId, Crossing)>
    where
        Inside: Fn(Vec3, f32, f32) -> bool,
    {
        let crossings = volumes
            .into_iter()
            .map(|(volume, is_inside)| {
                let before: BTreeSet<PlayerId> = self
                    .pawns
                    .iter()
                    .filter(|&(_, &pawn)| registry.is_body_inside(pawn, volume))
                    .map(|(&player, _)| player)
                    .collect();
                let now = players
                    .iter()
                    .filter(|(_, (_, center, radius, half))| is_inside(*center, *radius, *half));
                let (inside, pawns): (BTreeSet<PlayerId>, Vec<EntityId>) =
                    now.map(|(&player, &(pawn, ..))| (player, pawn)).unzip();
                registry.settle_bodies_inside(volume, pawns);
                let crossing = Crossing {
                    entered: inside.difference(&before).copied().collect(),
                    left: before.difference(&inside).copied().collect(),
                    inside,
                };
                (volume, crossing)
            })
            .collect();
        self.pawns = players
            .iter()
            .map(|(&player, &(pawn, ..))| (player, pawn))
            .collect();
        crossings
    }
}
