//! Which items of the world are not there for one player while others see them,
//! and what the world forgets of a player who has left for good.
//! See: context/lib/items.md §3

use std::collections::{BTreeMap, HashSet};

use postretro_entities::{DataRegistry, EntityId, EntityRegistry, ScriptCtx, Taker};
use postretro_foundation::DroppedVisibility;

use super::{DroppedWeapon, TouchSystem, mod_rules};
use crate::item_spawner::{HandOuts, forget_takes_of, reattribute_takes};
use crate::spawner::SpawnContext;

/// The items that some player cannot see: another's dropped weapon, and what
/// they have taken from a point that hands one to each. The same facts decide
/// whom an item prompts and who may take it.
#[derive(Debug, Default)]
pub struct HiddenItems {
    dropped: Vec<DroppedWeapon>,
    taken: BTreeMap<EntityId, Vec<Taker>>,
}

impl HiddenItems {
    /// Every item `player` must not be shown.
    pub fn from(&self, player: Taker) -> HashSet<EntityId> {
        let dropped = self
            .dropped
            .iter()
            .filter(|weapon| !weapon.is_for(player))
            .map(|weapon| weapon.item);
        let taken = self
            .taken
            .iter()
            .filter(|(_, takers)| takers.contains(&player))
            .map(|(&item, _)| item);
        dropped.chain(taken).collect()
    }
}

impl TouchSystem {
    pub fn hidden_items(&self, registry: &EntityRegistry, data: &DataRegistry) -> HiddenItems {
        let hand_outs = HandOuts::of(registry, &data.entities, data.item_spawns);
        HiddenItems {
            dropped: self
                .dropped
                .iter()
                .filter(|weapon| weapon.rule.visible_to == DroppedVisibility::Dropper)
                .copied()
                .collect(),
            taken: hand_outs
                .taken()
                .map(|(item, takers)| (item, takers.to_vec()))
                .collect(),
        }
    }

    /// `player`'s seat is released: they will not be back in it. A character's
    /// own weapons wait for them, and what they took stays taken, but for a key
    /// whose slots went with the seat: that is there again.
    pub fn forget_player(
        &mut self,
        registry: &mut EntityRegistry,
        scripts: &ScriptCtx,
        spawns: &SpawnContext,
        player: Taker,
    ) {
        if !matches!(player, Taker::Character(_)) {
            let orphaned: Vec<EntityId> = self
                .dropped
                .iter()
                .filter(|weapon| {
                    weapon.rule.visible_to == DroppedVisibility::Dropper && weapon.dropper == player
                })
                .map(|weapon| weapon.item)
                .collect();
            for item in orphaned {
                self.dropped.forget(item);
                self.occupants.remove(&item);
                let _ = registry.mark_for_end_of_frame_removal(item);
            }
        }
        let (_, points) = mod_rules(Some(scripts));
        forget_takes_of(
            registry,
            spawns,
            &scripts.data_registry.borrow().entities,
            &scripts.slot_table.borrow(),
            points,
            player,
        );
    }

    /// The player known as `from` is `to`: what they took and dropped in this
    /// level is `to`'s, beside what `to` has already.
    pub fn recognize_player(&mut self, registry: &mut EntityRegistry, from: Taker, to: Taker) {
        self.dropped.reattribute(from, to);
        reattribute_takes(registry, from, to);
    }
}
