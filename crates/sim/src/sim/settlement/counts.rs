// The counts an offer moves. Health, layers and resources change through the
// engine's grant functions; a slot changes here.
// See: context/lib/items.md §1, §2

use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::grant::{
    grant_health, grant_layer, grant_resource, spend_resource,
};
use postretro_entities::components::health::{HealthComponent, is_depleted};
use postretro_entities::slot_table::{SlotTable, SlotValue};
use postretro_entities::{AmmoReserve, EntityId, ScriptCtx};
use postretro_foundation::{GiveDescriptor, Seat};

use super::SettlementWorld;

/// One number a player holds, or that all of them share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Count {
    Health,
    Resource(String),
    Layer(String),
    PlayerSlot(String),
    SharedSlot(String),
}

impl Count {
    /// The count `entry` names. `None` for a weapon, and for a name the load
    /// would have refused.
    pub(super) fn named_by(entry: &GiveDescriptor, scripts: Option<&ScriptCtx>) -> Option<Self> {
        match entry {
            GiveDescriptor::Health { .. } => Some(Count::Health),
            GiveDescriptor::Resource { resource, .. } => {
                let handle = resource.handle("resource").ok()?;
                Some(Count::Resource(handle.expect_resource().ok()?.to_string()))
            }
            GiveDescriptor::Layer { layer, .. } => {
                let handle = layer.handle("layer").ok()?;
                Some(Count::Layer(handle.expect_layer().ok()?.to_string()))
            }
            GiveDescriptor::Slot { slot, .. } => {
                let table = scripts?.slot_table.borrow();
                Some(if table.get(slot)?.schema.per_owner {
                    Count::PlayerSlot(slot.clone())
                } else {
                    Count::SharedSlot(slot.clone())
                })
            }
            GiveDescriptor::Weapon { .. } => None,
        }
    }

    /// What `player` holds. `None` when they cannot hold any.
    pub(super) fn held(&self, world: &SettlementWorld<'_>, player: EntityId) -> Option<f32> {
        let registry = &*world.registry;
        match self {
            Count::Health => registry
                .get_component::<HealthComponent>(player)
                .ok()
                .map(|health| health.current),
            Count::Resource(name) => registry
                .get_component::<AmmoReserve>(player)
                .ok()
                .map(|reserve| reserve.available(name) as f32),
            Count::Layer(name) => registry
                .get_component::<DefenseLayersComponent>(player)
                .ok()
                .and_then(|layers| layers.layer(name))
                .map(|layer| layer.value),
            Count::PlayerSlot(name) | Count::SharedSlot(name) => {
                let table = world.scripts?.slot_table.borrow();
                ranged_slot(&table, name, self.seat(world, player)).map(|(value, ..)| value)
            }
        }
    }

    /// Add `amount`, as far as the limit in force now allows. Quiet where
    /// `player` cannot hold any: this runs every tick a player stands on an
    /// item.
    pub(super) fn raise(&self, world: &mut SettlementWorld<'_>, player: EntityId, amount: f32) {
        if amount <= 0.0 {
            return;
        }
        let Some(held) = self.held(world, player) else {
            return;
        };
        match self {
            Count::Health => {
                let depleted = world
                    .registry
                    .get_component::<HealthComponent>(player)
                    .is_ok_and(is_depleted);
                if !depleted {
                    grant_health(world.registry, player, amount);
                }
            }
            Count::Resource(name) => {
                grant_resource(world.registry, player, name, amount);
            }
            Count::Layer(name) => {
                grant_layer(world.registry, player, name, Some(amount));
            }
            Count::PlayerSlot(_) | Count::SharedSlot(_) => {
                self.move_slot(world, player, |_, max| Some((held + amount).min(max)));
            }
        }
    }

    /// Take `amount` off, whole units of a resource, or nothing at all when it
    /// is not there. Returns whether it was paid.
    pub(super) fn pay(
        &self,
        world: &mut SettlementWorld<'_>,
        payer: EntityId,
        amount: f32,
    ) -> bool {
        if amount == 0.0 {
            return true;
        }
        let Some(held) = self.held(world, payer) else {
            return false;
        };
        match self {
            Count::Resource(name) => {
                spend_resource(world.registry, payer, name, amount.ceil() as u32)
            }
            Count::PlayerSlot(_) | Count::SharedSlot(_) => {
                self.move_slot(world, payer, |min, _| {
                    let left = held - amount;
                    // A cost too small to move the number is not paid.
                    (left >= min && left < held).then_some(left)
                })
            }
            // Load refuses both in a cost.
            Count::Health | Count::Layer(_) => false,
        }
    }

    pub(super) fn slot(&self) -> Option<&str> {
        match self {
            Count::PlayerSlot(name) | Count::SharedSlot(name) => Some(name),
            _ => None,
        }
    }

    /// Write the slot's `next` value, from its bottom and top. Nothing is
    /// written for `None` or for the value it has: a write is a notification.
    fn move_slot(
        &self,
        world: &mut SettlementWorld<'_>,
        player: EntityId,
        next: impl FnOnce(f32, f32) -> Option<f32>,
    ) -> bool {
        let seat = self.seat(world, player);
        let (Some(name), Some(scripts)) = (self.slot(), world.scripts) else {
            return false;
        };
        let mut table = scripts.slot_table.borrow_mut();
        let Some((value, min, max)) = ranged_slot(&table, name, seat) else {
            return false;
        };
        let Some(next) = next(min, max) else {
            return false;
        };
        if next != value
            && let Some(record) = table.get_mut(name)
        {
            match seat {
                Some(seat) if record.schema.per_owner => {
                    record.set_per_seat_value(seat, SlotValue::Number(next));
                }
                _ => record.write_value(Some(SlotValue::Number(next))),
            }
        }
        true
    }

    fn seat(&self, world: &SettlementWorld<'_>, player: EntityId) -> Option<Seat> {
        world.registry.seat_for_pawn(player)
    }
}

/// A number slot's value, bottom and top. A per-player slot needs a seat.
fn ranged_slot(table: &SlotTable, name: &str, seat: Option<Seat>) -> Option<(f32, f32, f32)> {
    let record = table.get(name)?;
    let range = record.schema.range?;
    let value = if record.schema.per_owner {
        record.per_seat_value(seat?)
    } else {
        record.value.as_ref()
    };
    match value? {
        SlotValue::Number(value) => Some((*value, range.min, range.max)),
        _ => None,
    }
}
