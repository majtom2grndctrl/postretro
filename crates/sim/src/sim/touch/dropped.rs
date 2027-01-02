//! The level's dropped weapons, oldest first: who may have each, and when it
//! goes. An enemy that was put down is not one of them.
//! See: context/lib/items.md §3

use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Taker};
use postretro_foundation::{DroppedRule, DroppedVisibility};

use crate::item_spawner::ticks_last;

/// One weapon on the floor that a player put there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DroppedWeapon {
    pub item: EntityId,
    pub dropper: Taker,
    /// As the mod and the weapon had it when it was dropped.
    pub rule: DroppedRule,
    ticks: u32,
    /// Whoever it is first seen under was there before it.
    unseen: bool,
}

impl DroppedWeapon {
    pub(super) fn is_unseen(&self) -> bool {
        self.unseen
    }

    /// Whether `player` sees it and may take it.
    pub fn is_for(&self, player: Taker) -> bool {
        self.rule.visible_to == DroppedVisibility::Everyone || self.dropper == player
    }

    fn is_due(&self, tick_dt: f32) -> bool {
        self.rule.despawn_ms > 0.0 && ticks_last(self.ticks, tick_dt, self.rule.despawn_ms)
    }
}

/// Oldest drop first.
#[derive(Debug, Default)]
pub(super) struct DroppedWeapons(Vec<DroppedWeapon>);

impl DroppedWeapons {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &DroppedWeapon> {
        self.0.iter()
    }

    /// Count a weapon as the latest dropped.
    pub(super) fn push(&mut self, item: EntityId, dropper: Taker, rule: DroppedRule, unseen: bool) {
        self.forget(item);
        self.0.push(DroppedWeapon {
            item,
            dropper,
            rule,
            ticks: 0,
            unseen,
        });
    }

    /// What `from` dropped was `to`'s all along.
    pub(super) fn reattribute(&mut self, from: Taker, to: Taker) {
        for weapon in &mut self.0 {
            if weapon.dropper == from {
                weapon.dropper = to;
            }
        }
    }

    pub(super) fn forget(&mut self, item: EntityId) {
        self.0.retain(|weapon| weapon.item != item);
    }

    /// Start a tick: forget those that left the floor by another route, and
    /// age the rest. One in a level held still does not age.
    pub(super) fn start_tick(&mut self, registry: &EntityRegistry) {
        self.0.retain(|weapon| {
            registry.has_component_kind(weapon.item, ComponentKind::Touchable) == Ok(true)
                && !registry
                    .is_marked_for_end_of_frame_removal(weapon.item)
                    .unwrap_or(true)
        });
        for weapon in &mut self.0 {
            if !registry.is_held(weapon.item) {
                weapon.ticks = weapon.ticks.saturating_add(1);
            }
        }
    }

    pub(super) fn get(&self, item: EntityId) -> Option<&DroppedWeapon> {
        self.0.iter().find(|weapon| weapon.item == item)
    }

    /// A pass has looked at every weapon but those of a level held still.
    pub(super) fn mark_seen(&mut self, registry: &EntityRegistry) {
        for weapon in &mut self.0 {
            weapon.unseen &= registry.is_held(weapon.item);
        }
    }

    /// Take out the weapons whose time is up, and then the oldest over `max`.
    pub(super) fn clear_floor(&mut self, max: usize, tick_dt: f32) -> Vec<EntityId> {
        let mut gone = Vec::new();
        self.0.retain(|weapon| {
            let due = weapon.is_due(tick_dt);
            if due {
                gone.push(weapon.item);
            }
            !due
        });
        let over = self.0.len().saturating_sub(max);
        gone.extend(self.0.drain(..over).map(|weapon| weapon.item));
        gone
    }
}
