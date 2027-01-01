// What the players and slots an offer touches held before it, to put back.

use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::slot_table::SlotRecord;
use postretro_entities::{AmmoReserve, EntityId};

use super::SettlementWorld;
use super::counts::Count;

enum Saved {
    Health(EntityId, HealthComponent),
    Layers(EntityId, DefenseLayersComponent),
    Resources(EntityId, AmmoReserve),
    /// The whole record, so that an exchange put back notifies nobody.
    Slot(String, SlotRecord),
}

pub(super) struct Journal(Vec<Saved>);

impl Journal {
    pub(super) fn of<'c>(
        world: &SettlementWorld<'_>,
        counts: impl Iterator<Item = (EntityId, &'c Count)>,
    ) -> Self {
        let registry = &*world.registry;
        let mut journal = Journal(Vec::new());
        for (player, count) in counts {
            if journal.holds(player, count) {
                continue;
            }
            let saved = match count {
                Count::Health => registry
                    .get_component(player)
                    .ok()
                    .map(|health: &HealthComponent| Saved::Health(player, health.clone())),
                Count::Layer(_) => registry
                    .get_component(player)
                    .ok()
                    .map(|layers: &DefenseLayersComponent| Saved::Layers(player, layers.clone())),
                Count::Resource(_) => registry
                    .get_component(player)
                    .ok()
                    .map(|reserve: &AmmoReserve| Saved::Resources(player, reserve.clone())),
                Count::PlayerSlot(name) | Count::SharedSlot(name) => {
                    world.scripts.and_then(|scripts| {
                        let record = scripts.slot_table.borrow().get(name)?.clone();
                        Some(Saved::Slot(name.clone(), record))
                    })
                }
            };
            journal.0.extend(saved);
        }
        journal
    }

    fn holds(&self, player: EntityId, count: &Count) -> bool {
        self.0.iter().any(|saved| match (saved, count) {
            (Saved::Health(owner, _), Count::Health)
            | (Saved::Layers(owner, _), Count::Layer(_))
            | (Saved::Resources(owner, _), Count::Resource(_)) => *owner == player,
            (Saved::Slot(saved, _), Count::PlayerSlot(name) | Count::SharedSlot(name)) => {
                saved == name
            }
            _ => false,
        })
    }

    pub(super) fn restore(self, world: &mut SettlementWorld<'_>) {
        for saved in self.0 {
            // Each was read from a live component, which an exchange never
            // removes.
            let _ = match saved {
                Saved::Health(player, health) => world.registry.set_component(player, health),
                Saved::Layers(player, layers) => world.registry.set_component(player, layers),
                Saved::Resources(player, reserve) => world.registry.set_component(player, reserve),
                Saved::Slot(name, record) => {
                    if let Some(scripts) = world.scripts
                        && let Some(live) = scripts.slot_table.borrow_mut().get_mut(&name)
                    {
                        *live = record;
                    }
                    Ok(())
                }
            };
        }
    }
}
