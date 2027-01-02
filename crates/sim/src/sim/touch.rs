//! Host-authoritative touch evaluation for world items.
//! See: context/lib/entity_model.md §7 · context/lib/items.md §2

mod choice;
mod drop;
mod dropped;
mod geometry;
mod overlap;
mod policy;
mod presses;
mod sight;
mod trade;

#[cfg(test)]
use std::collections::HashMap;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor, ScriptCtx, TouchMode};
use postretro_foundation::{DroppedRule, DroppedWieldables};

use choice::Choosing;
pub use choice::{ItemChoice, PressChoice};
use drop::{Floor, place_in_world};
use dropped::DroppedWeapons;
pub use dropped::{DroppedWeapon, Dropper};
pub(crate) use geometry::{sphere_capsule_distance_squared, sphere_overlaps_capsule};
use overlap::{Overlaps, is_world_item, lying, standing_on, world_items};
use policy::{take, would_hand_over, would_take};
pub use presses::TouchPresses;
pub(crate) use sight::{Look, Looks};
use trade::Trades;

use super::settlement::{SettlementWarnings, SettlementWorld};
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::wieldable_inventory::settle_picked_up;
use crate::trigger_system::{AuthoritativePlayer, PlayerId, canonical_player_capsules};

/// A player's pawn, capsule centre, radius and half height.
type PlayerCapsule = (EntityId, Vec3, f32, f32);
type PlayerCapsules = BTreeMap<PlayerId, PlayerCapsule>;

/// What one fixed tick's choosing and touch passes read beside the registry.
#[derive(Clone, Copy)]
pub(crate) struct TouchInputs<'a> {
    pub(crate) collision_world: &'a CombinedCollisionWorld<'a>,
    pub(crate) descriptors: &'a [EntityTypeDescriptor],
    pub(crate) players: &'a [AuthoritativePlayer],
    pub(crate) presses: &'a TouchPresses,
    pub(crate) capabilities: &'a super::player_life::TriggerStageCapabilities,
    pub(crate) looks: Looks<'a>,
    /// The slots and expressions items read and give, and the mod's rule for
    /// what is dropped.
    pub(crate) scripts: Option<&'a ScriptCtx>,
    pub(crate) tick_dt: f32,
}

/// One player who overlaps an item.
struct TouchEvaluation {
    player: PlayerId,
    pawn: EntityId,
    distance_squared: f32,
    /// They reach for it this tick, and would take it: for the weapon in this
    /// slot, where there is one. Who would not take it never contests, and so
    /// cannot keep it from another.
    contests: Option<Option<usize>>,
}

/// Observable touch-side changes produced by one authoritative fixed tick.
#[derive(Debug, Default)]
pub(crate) struct TouchTickEvents {
    pub(crate) repointed_pawns: Vec<EntityId>,
    pub(crate) dropped_item_meshes: Vec<EntityId>,
}

/// Per-level state for deterministic item touch, touch edges, and what a press
/// would do.
///
/// Sorted occupancy keys make edge emission stable across equivalent input
/// orderings. The pass takes an item only after reducing its contestants to at
/// most one winner.
#[derive(Debug, Default)]
pub struct TouchSystem {
    /// Who was on a dropped item before it was there, and has not left since.
    occupants: BTreeMap<EntityId, BTreeSet<PlayerId>>,
    dropped: DroppedWeapons,
    /// The pawns of the last pass. Another has only now arrived.
    known_pawns: BTreeSet<EntityId>,
    warned_duplicate_players: HashSet<PlayerId>,
    warned_non_touchable_descriptors: HashSet<String>,
    warnings: SettlementWarnings,
    /// What each player's presses would do. A player without an entry has
    /// nothing to press for.
    choices: BTreeMap<PlayerId, PressChoice>,
}

impl TouchSystem {
    pub fn clear(&mut self) {
        self.occupants.clear();
        self.dropped.clear();
        self.known_pawns.clear();
        self.warned_duplicate_players.clear();
        self.warned_non_touchable_descriptors.clear();
        self.warnings.clear();
        self.choices.clear();
    }

    /// What `player`'s presses would do, as of the last tick.
    pub fn choice(&self, player: PlayerId) -> PressChoice {
        self.choices.get(&player).copied().unwrap_or_default()
    }

    /// Whether `player`'s press of `use` is for an item, and so for no trigger
    /// or seam.
    pub(crate) fn takes_use(&self, player: PlayerId) -> bool {
        self.choice(player).by_use.is_some()
    }

    /// Whether what `player` pressed this tick may put the weapon in hand on
    /// the floor. A selection pressed with it must reach that weapon first.
    pub(crate) fn may_give_up_weapon(&self, presses: &TouchPresses, player: PlayerId) -> bool {
        presses.drops(player)
            || presses.trades(player)
            || (presses.uses(player)
                && self
                    .choice(player)
                    .by_use
                    .is_some_and(|choice| choice.trades))
    }

    /// The level's dropped weapons, the one dropped longest ago first.
    pub fn dropped_weapons(&self) -> impl Iterator<Item = &DroppedWeapon> {
        self.dropped.iter()
    }

    /// Put `item` back on the floor where it stands, as the latest dropped. A
    /// player who arrives on it with the level must leave before `auto` takes it.
    pub fn restore_dropped(
        &mut self,
        registry: &mut EntityRegistry,
        item: EntityId,
        descriptor: &EntityTypeDescriptor,
        dropper: Dropper,
        rule: DroppedRule,
    ) {
        place_in_world(registry, item, descriptor);
        let over = descriptor
            .touchable
            .as_ref()
            .and_then(|touchable| touchable.dropped.as_ref());
        self.dropped.push(item, dropper, rule.with(over), true);
    }

    /// Run a tick with every player's capabilities as they stand now, each of
    /// them looking level along -Z.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_authoritative_tick(
        &mut self,
        registry: &mut EntityRegistry,
        collision_world: &CombinedCollisionWorld<'_>,
        descriptors: &[EntityTypeDescriptor],
        players: &[AuthoritativePlayer],
        use_pressed: &HashMap<PlayerId, bool>,
        drop_pressed: &HashMap<PlayerId, bool>,
        scripts: Option<&ScriptCtx>,
    ) -> TouchTickEvents {
        let presses = TouchPresses {
            use_pressed: use_pressed.clone(),
            drop_pressed: drop_pressed.clone(),
            ..TouchPresses::default()
        };
        let capabilities = super::player_life::TriggerStageCapabilities::capture(registry, players);
        let remote = players.iter().map(|player| (player.pawn, (0.0, 0.0)));
        let inputs = TouchInputs {
            collision_world,
            descriptors,
            players,
            presses: &presses,
            capabilities: &capabilities,
            looks: Looks {
                local: None,
                remote: &remote.collect(),
            },
            scripts,
            tick_dt: 1.0 / 60.0,
        };
        self.choose(registry, inputs, |_, _, _| false);
        self.run_authoritative_tick_with_capabilities(registry, inputs)
    }

    /// Decide what each player's presses would do, from what lies there now.
    /// Runs before triggers and seams, so that a press an item takes reaches
    /// neither. `world_use` says whether one of them would answer a player.
    pub(crate) fn choose(
        &mut self,
        registry: &mut EntityRegistry,
        inputs: TouchInputs<'_>,
        world_use: impl Fn(&EntityRegistry, PlayerId, &PlayerCapsule) -> bool,
    ) {
        let capsules =
            canonical_player_capsules(registry, inputs.players, &mut self.warned_duplicate_players);
        let world_use = capsules
            .iter()
            .filter(|&(&player, capsule)| world_use(registry, player, capsule))
            .map(|(&player, _)| player)
            .collect();
        self.choices = self.choices_now(registry, inputs, &capsules, &world_use);
    }

    fn choices_now(
        &mut self,
        registry: &mut EntityRegistry,
        inputs: TouchInputs<'_>,
        capsules: &PlayerCapsules,
        world_use: &BTreeSet<PlayerId>,
    ) -> BTreeMap<PlayerId, PressChoice> {
        let items = world_items(registry);
        let overlaps = Overlaps::of(
            registry,
            &items,
            capsules,
            &self.dropped,
            &self.occupants,
            inputs.looks,
        );
        let trades = Trades::of(
            registry,
            inputs.collision_world,
            inputs.descriptors,
            capsules,
            &overlaps,
            |_| true,
        );
        let pawns: Vec<EntityId> = capsules.values().map(|&(pawn, ..)| pawn).collect();
        let mut world = SettlementWorld {
            registry,
            descriptors: inputs.descriptors,
            scripts: inputs.scripts,
            warnings: &mut self.warnings,
        };
        Choosing {
            capsules,
            capabilities: inputs.capabilities,
            overlaps: &overlaps,
            trades: &trades,
            world_use,
        }
        .choose(&mut world, &pawns)
    }

    /// Runs after trigger dispatch and before AI on every host/single-player
    /// fixed tick. Drop placement shares this pass so release, occupancy
    /// seeding, and touch evaluation use one authoritative ordering.
    pub(crate) fn run_authoritative_tick_with_capabilities(
        &mut self,
        registry: &mut EntityRegistry,
        inputs: TouchInputs<'_>,
    ) -> TouchTickEvents {
        let TouchInputs {
            collision_world,
            descriptors,
            players,
            presses,
            capabilities,
            looks,
            scripts,
            tick_dt,
        } = inputs;
        let rules = scripts.map_or_else(DroppedWieldables::default, |ctx| {
            ctx.data_registry.borrow().dropped_wieldables
        });

        let capsules =
            canonical_player_capsules(registry, players, &mut self.warned_duplicate_players);
        // A press acts on what lay there when the tick began: nothing dropped
        // now is taken now.
        let items = world_items(registry);
        self.dropped.start_tick(registry);
        let mut events = self.drop_wieldables(
            registry,
            collision_world,
            descriptors,
            &capsules,
            presses,
            rules.rule,
        );
        self.guard_dropped(registry, &items, &capsules);
        let overlaps = Overlaps::of(
            registry,
            &items,
            &capsules,
            &self.dropped,
            &self.occupants,
            looks,
        );

        let pawns: Vec<EntityId> = capsules.values().map(|&(pawn, ..)| pawn).collect();
        let mut trades = Trades::of(
            registry,
            collision_world,
            descriptors,
            &capsules,
            &overlaps,
            |player| presses.uses(player) || presses.trades(player),
        );
        let mut changed = presses.drop_pressed.values().any(|&pressed| pressed);
        let mut floor = Floor {
            occupants: &mut self.occupants,
            dropped: &mut self.dropped,
            descriptors,
            capsules: &capsules,
            rule: rules.rule,
        };
        let mut world = SettlementWorld {
            registry,
            descriptors,
            scripts,
            warnings: &mut self.warnings,
        };
        for (item, item_overlaps) in &overlaps.players {
            let auto = overlaps.modes[item] == TouchMode::Auto;
            let mut evaluations = Vec::with_capacity(item_overlaps.len());
            for (&player, overlap) in item_overlaps {
                let (pawn, ..) = capsules[&player];
                let chosen = self.choices.get(&player).copied().unwrap_or_default();
                let used = chosen
                    .by_use
                    .filter(|choice| choice.item == *item && presses.uses(player));
                let traded = chosen
                    .by_trade
                    .filter(|choice| choice.item == *item && presses.trades(player));
                // What was chosen is judged again: a trigger may have changed
                // what the player can have.
                let mut contests = None;
                if capabilities.permits_seam_touch(player) {
                    if (auto && !overlap.drop_guarded) || used.is_some() {
                        let slot = used
                            .filter(|choice| choice.trades)
                            .and_then(|_| trades.slot_by_use(player));
                        contests = would_take(&mut world, &pawns, pawn, *item, slot).map(|_| slot);
                    }
                    if contests.is_none() && traded.is_some() {
                        let slot = trades.slot(player);
                        contests =
                            would_hand_over(&mut world, &pawns, pawn, *item, slot).map(|_| slot);
                    }
                }
                evaluations.push(TouchEvaluation {
                    player,
                    pawn,
                    distance_squared: overlap.distance_squared,
                    contests,
                });
            }

            let winner = evaluations
                .iter()
                .filter_map(|evaluation| Some((evaluation, evaluation.contests?)))
                .min_by(|(left, _), (right, _)| {
                    left.distance_squared
                        .total_cmp(&right.distance_squared)
                        .then_with(|| left.player.cmp(&right.player))
                });
            let taken = winner.and_then(|(winner, slot)| {
                take(&mut world, &pawns, winner.pawn, *item, slot).map(|settled| (winner, settled))
            });
            let Some((winner, settled)) = taken else {
                continue;
            };
            changed = true;
            floor.dropped.forget(*item);
            if settled.given_up.is_some()
                && let Some(put_down) = trades.close(winner.player)
            {
                floor.receive(world.registry, winner.pawn, put_down, &mut events);
            }
            events.repointed_pawns.extend(settled.armed);
        }

        // Takes come first, so a weapon taken as its time runs out is taken, and
        // one traded for the oldest pushes nothing off a full floor.
        for gone in self.dropped.clear_floor(usize::from(rules.max), tick_dt) {
            let _ = registry.mark_for_end_of_frame_removal(gone);
            self.occupants.remove(&gone);
            changed = true;
        }
        self.dropped.mark_seen(registry);
        self.known_pawns = pawns.into_iter().collect();

        // A weapon can reach a pawn by other routes than a touch.
        settle_picked_up(registry, descriptors);
        if changed {
            // What the players are shown now is what their next press finds.
            let world_use = self
                .choices
                .iter()
                .filter(|(_, choice)| choice.world_use)
                .map(|(&player, _)| player)
                .collect();
            self.choices = self.choices_now(registry, inputs, &capsules, &world_use);
        }
        events.repointed_pawns.sort_unstable();
        events.repointed_pawns.dedup();
        events.dropped_item_meshes.sort_unstable();
        events.dropped_item_meshes.dedup();
        events
    }

    /// Keep count of who was on each dropped weapon before it was there.
    fn guard_dropped(
        &mut self,
        registry: &EntityRegistry,
        items: &[EntityId],
        capsules: &PlayerCapsules,
    ) {
        let dropped = self.dropped.by_item();
        self.occupants
            .retain(|item, _| is_world_item(registry, *item));
        for item in items {
            let weapon = dropped.get(item);
            if weapon.is_none() && !self.occupants.contains_key(item) {
                continue;
            }
            let Some((touchable, center)) = lying(registry, *item) else {
                continue;
            };
            let on_it = standing_on(capsules, center, touchable.radius);
            if let Some(weapon) = weapon {
                // Whoever it lay under when they arrived was there before it.
                let arrived = on_it.iter().filter(|player| {
                    weapon.is_unseen() || !self.known_pawns.contains(&capsules[*player].0)
                });
                self.occupants.entry(*item).or_default().extend(arrived);
            }
            if let Some(guarded) = self.occupants.get_mut(item) {
                guarded.retain(|player| on_it.contains(player));
                if guarded.is_empty() {
                    self.occupants.remove(item);
                }
            }
        }
    }
}

#[cfg(test)]
mod held_enemy_drop_tests;

#[cfg(test)]
mod tests;
