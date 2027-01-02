// What the players and slots an offer touches held before it, to put back.

use postretro_entities::components::ammo_reserve::{ResourceCheckpoint, reserve_mut};
use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::slot_table::SlotCheckpoint;
use postretro_entities::{AmmoReserve, EntityId};

use super::SettlementWorld;
use super::counts::Count;

enum Saved {
    Health(EntityId, HealthComponent),
    Layers(EntityId, DefenseLayersComponent),
    /// The one entry, or `None` for a resource the player had no entry for.
    Resource(EntityId, String, Option<ResourceCheckpoint>),
    /// The payer's or a credited player's own value.
    PlayerSlot(EntityId, String, SlotCheckpoint),
    SharedSlot(String, SlotCheckpoint),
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
                Count::Resource(name) => {
                    registry
                        .get_component(player)
                        .ok()
                        .map(|reserve: &AmmoReserve| {
                            Saved::Resource(player, name.clone(), reserve.capture_checkpoint(name))
                        })
                }
                // One without a seat holds none.
                Count::PlayerSlot(name) => registry.seat_for_pawn(player).and_then(|seat| {
                    let table = world.scripts?.slot_table.borrow();
                    let before = table.get(name)?.capture_checkpoint(Some(seat));
                    Some(Saved::PlayerSlot(player, name.clone(), before))
                }),
                Count::SharedSlot(name) => world.scripts.and_then(|scripts| {
                    let table = scripts.slot_table.borrow();
                    let before = table.get(name)?.capture_checkpoint(None);
                    Some(Saved::SharedSlot(name.clone(), before))
                }),
            };
            journal.0.extend(saved);
        }
        journal
    }

    fn holds(&self, player: EntityId, count: &Count) -> bool {
        self.0.iter().any(|saved| match (saved, count) {
            (Saved::Health(owner, _), Count::Health)
            | (Saved::Layers(owner, _), Count::Layer(_)) => *owner == player,
            (Saved::Resource(owner, saved, _), Count::Resource(name))
            | (Saved::PlayerSlot(owner, saved, _), Count::PlayerSlot(name)) => {
                *owner == player && saved == name
            }
            (Saved::SharedSlot(saved, _), Count::SharedSlot(name)) => saved == name,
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
                Saved::Resource(player, name, before) => {
                    if let Some(reserve) = reserve_mut(world.registry, player) {
                        match before {
                            Some(before) => reserve.restore_checkpoint(before),
                            None => reserve.remove(&name),
                        }
                    }
                    Ok(())
                }
                Saved::PlayerSlot(_, name, before) | Saved::SharedSlot(name, before) => {
                    if let Some(scripts) = world.scripts
                        && let Some(live) = scripts.slot_table.borrow_mut().get_mut(&name)
                    {
                        live.restore_checkpoint(before);
                    }
                    Ok(())
                }
            };
        }
    }
}
