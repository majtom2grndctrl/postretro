//! Host-authoritative touch evaluation for world items.
//! See: context/lib/entity_model.md §7 · context/lib/items.md §2

mod choice;
mod drop;
mod dropped;
mod geometry;
mod hidden;
mod overlap;
mod placed_enemies;
mod policy;
mod presses;
mod sight;
mod trade;

#[cfg(test)]
use std::collections::HashMap;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use glam::Vec3;
use postretro_entities::{
    DescriptorProvenance, Emitter, EntityId, EntityRegistry, EntityTypeDescriptor, SaleAttempt,
    SaleOf, ScriptCtx, SettlementWarnings, SystemReactionCommand, Taker, TouchMode, Transform,
};
use postretro_foundation::{DroppedRule, DroppedWieldables, ItemSpawns};

use choice::Choosing;
pub use choice::{ItemChoice, PressChoice};
use drop::{Floor, is_enemy, place_in_world};
pub use dropped::DroppedWeapon;
use dropped::DroppedWeapons;
pub(crate) use geometry::{sphere_capsule_distance_squared, sphere_overlaps_capsule};
pub use hidden::HiddenItems;
use overlap::{Overlaps, TouchedItems, find_world_items, is_world_item, lying, standing_on};
pub use placed_enemies::PlacedEnemies;
use policy::Reach;
pub use presses::TouchPresses;
pub(crate) use sight::{Look, Looks};
use trade::Trades;

use super::settlement::SettlementWorld;
use crate::collision::moving::CombinedCollisionWorld;
use crate::item_spawner::{HandOuts, advance_item_points, another_item, record_take};
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting::builtins::wieldable_inventory::settle_picked_up;
use crate::spawner::SpawnContext;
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
    /// What an item point makes its item with. Without it no item returns.
    pub(crate) spawns: Option<&'a SpawnContext>,
    pub(crate) tick_dt: f32,
}

/// One item that a player took out of the world. An enemy is not one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTaken {
    pub player: PlayerId,
    pub pawn: EntityId,
    /// Its descriptor.
    pub item: String,
    /// The point it stood on; a dropped weapon has none.
    pub point: Option<EntityId>,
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
    /// They pressed for it and it has a price. They are told how that went.
    tries_to_buy: bool,
}

/// Observable touch-side changes produced by one authoritative fixed tick.
#[derive(Debug, Default)]
pub(crate) struct TouchTickEvents {
    pub(crate) repointed_pawns: Vec<EntityId>,
    pub(crate) dropped_item_meshes: Vec<EntityId>,
    /// In the order they settled.
    pub(crate) taken: Vec<ItemTaken>,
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
    placed_enemies: PlacedEnemies,
    /// The pawns of the last pass. Another has only now arrived.
    known_pawns: BTreeSet<EntityId>,
    warned_duplicate_players: HashSet<PlayerId>,
    warned_non_touchable_descriptors: HashSet<String>,
    warnings: SettlementWarnings,
    /// What each player's presses would do. A player without an entry has
    /// nothing to press for.
    choices: BTreeMap<PlayerId, PressChoice>,
    /// What lies in the world, as a pass finds it: kept between them for its
    /// room alone.
    world_items: Vec<EntityId>,
}

impl TouchSystem {
    pub fn clear(&mut self) {
        self.occupants.clear();
        self.dropped.clear();
        self.placed_enemies.clear();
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

    /// The enemies a player can pick up, as the map placed them.
    pub fn placed_enemies(&self) -> &PlacedEnemies {
        &self.placed_enemies
    }

    pub fn placed_enemies_mut(&mut self) -> &mut PlacedEnemies {
        &mut self.placed_enemies
    }

    /// Put `item` back on the floor where it stands, as the latest dropped. A
    /// player who arrives on it with the level must leave before `auto` takes it.
    pub fn restore_dropped(
        &mut self,
        registry: &mut EntityRegistry,
        item: EntityId,
        descriptor: &EntityTypeDescriptor,
        dropper: Taker,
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
            spawns: None,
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
        if registry.is_backdrop() {
            return;
        }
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
        find_world_items(registry, &mut self.world_items);
        let touched = TouchedItems::of(registry, &self.world_items, capsules);
        let (_, points) = mod_rules(inputs.scripts);
        let hand_outs = HandOuts::among(registry, inputs.descriptors, points, |item| {
            touched.has(item)
        });
        let overlaps = Overlaps::of(
            registry,
            touched,
            capsules,
            &self.dropped,
            &hand_outs,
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
            hand_outs: &hand_outs,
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
        if registry.is_backdrop() {
            return TouchTickEvents::default();
        }
        let TouchInputs {
            collision_world,
            descriptors,
            players,
            presses,
            capabilities,
            looks,
            scripts,
            spawns,
            tick_dt,
        } = inputs;
        let (rules, points) = mod_rules(scripts);
        self.placed_enemies.meet_held(registry);

        let capsules =
            canonical_player_capsules(registry, players, &mut self.warned_duplicate_players);
        // An item whose wait ends now is there to be taken now.
        let mut changed =
            spawns.is_some_and(|spawns| advance_item_points(registry, spawns, points, tick_dt));
        // A press acts on what lay there when the tick began: nothing dropped
        // now is taken now.
        find_world_items(registry, &mut self.world_items);
        self.dropped.start_tick(registry);
        let mut events = self.drop_wieldables(
            registry,
            collision_world,
            descriptors,
            &capsules,
            presses,
            rules.rule,
        );
        self.guard_dropped(registry, &capsules);
        let touched = TouchedItems::of(registry, &self.world_items, &capsules);
        let hand_outs = HandOuts::among(registry, descriptors, points, |item| touched.has(item));
        let overlaps = Overlaps::of(
            registry,
            touched,
            &capsules,
            &self.dropped,
            &hand_outs,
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
        changed |= presses.drop_pressed.values().any(|&pressed| pressed);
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
            let cost = hand_outs.cost_of(*item);
            // Nobody buys by walking over it.
            let auto = overlaps.modes[item] == TouchMode::Auto && cost.is_empty();
            let reach = |pawn, item, gives_up| Reach {
                players: &pawns,
                pawn,
                item,
                cost,
                gives_up,
            };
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
                            .and_then(|_| trades.slot_by_use(world.registry, player));
                        contests = reach(pawn, *item, slot)
                            .would_take(&mut world)
                            .map(|_| slot);
                    }
                    if contests.is_none() && traded.is_some() {
                        let slot = trades.slot(world.registry, player);
                        contests = reach(pawn, *item, slot)
                            .would_hand_over(&mut world)
                            .map(|_| slot);
                    }
                }
                evaluations.push(TouchEvaluation {
                    player,
                    pawn,
                    distance_squared: overlap.distance_squared,
                    contests,
                    tries_to_buy: !cost.is_empty() && (used.is_some() || traded.is_some()),
                });
            }

            let mut contestants: Vec<(&TouchEvaluation, Option<usize>)> = evaluations
                .iter()
                .filter_map(|evaluation| Some((evaluation, evaluation.contests?)))
                .collect();
            contestants.sort_by(|(left, _), (right, _)| {
                left.distance_squared
                    .total_cmp(&right.distance_squared)
                    .then_with(|| left.player.cmp(&right.player))
            });
            // Where each player may have one there is no contest.
            let per_player = hand_outs.per_player_point_of(*item);
            if per_player.is_none() {
                contestants.truncate(1);
            }
            // Read before a take makes the item something else.
            let wanted =
                !contestants.is_empty() || evaluations.iter().any(|player| player.tries_to_buy);
            let name = wanted.then(|| item_name(world.registry, *item)).flatten();
            // What stands there for the next of them.
            let mut standing = Some(*item);
            let mut takers = BTreeSet::new();
            for (winner, slot) in contestants {
                let Some(offered) = standing else {
                    break;
                };
                // Who is handed the weapon itself leaves a fresh one.
                let another = match per_player {
                    Some(point)
                        if reach(winner.pawn, offered, slot)
                            .would_hand_over(&mut world)
                            .is_some() =>
                    {
                        let Some(another) =
                            spawns.and_then(|spawns| another_item(world.registry, point, spawns))
                        else {
                            break;
                        };
                        Some(another)
                    }
                    _ => None,
                };
                let stays = per_player.is_some();
                let Some(settled) = reach(winner.pawn, offered, slot).take(&mut world, stays)
                else {
                    if let Some(another) = another {
                        let _ = world.registry.despawn(another);
                    }
                    continue;
                };
                standing = another.or(per_player.map(|_| offered));
                takers.insert(winner.player);
                if let Some(point) = hand_outs.point_of(*item) {
                    record_take(world.registry, point, winner.pawn, standing);
                }
                if let Some(item_name) = &name {
                    play_take(world.registry, descriptors, scripts, offered, item_name);
                    events.taken.push(ItemTaken {
                        player: winner.player,
                        pawn: winner.pawn,
                        item: item_name.clone(),
                        point: hand_outs.point_of(*item),
                    });
                }
                changed = true;
                floor.dropped.forget(offered);
                if settled.given_up.is_some()
                    && let Some(put_down) = trades.close(winner.player)
                {
                    floor.receive(world.registry, winner.pawn, put_down, &mut events);
                }
                events.repointed_pawns.extend(settled.armed);
            }
            if let (Some(scripts), Some(name)) = (scripts, &name) {
                let mut sales = scripts.sales.borrow_mut();
                for evaluation in evaluations.iter().filter(|player| player.tries_to_buy) {
                    sales.record(SaleAttempt {
                        pawn: evaluation.pawn,
                        of: SaleOf::Item(name.clone()),
                        sold: takers.contains(&evaluation.player),
                    });
                }
            }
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

    /// Keep count of who was on each dropped weapon before it was there, of those
    /// that lay there when the tick began.
    fn guard_dropped(&mut self, registry: &EntityRegistry, capsules: &PlayerCapsules) {
        let Self {
            occupants,
            dropped,
            known_pawns,
            world_items,
            ..
        } = self;
        occupants.retain(|item, _| is_world_item(registry, *item));
        let standing_on_it = |item: EntityId| {
            world_items.binary_search(&item).ok()?;
            let (touchable, center) = lying(registry, item)?;
            Some(standing_on(capsules, center, touchable.radius))
        };
        for weapon in dropped.iter() {
            // Whoever it lay under when they arrived was there before it.
            let arrived: BTreeSet<PlayerId> = standing_on_it(weapon.item)
                .into_iter()
                .flatten()
                .filter(|player| weapon.is_unseen() || !known_pawns.contains(&capsules[player].0))
                .collect();
            if !arrived.is_empty() {
                occupants.entry(weapon.item).or_default().extend(arrived);
            }
        }
        for (&item, guarded) in occupants.iter_mut() {
            if let Some(on_it) = standing_on_it(item) {
                guarded.retain(|player| on_it.contains(player));
            }
        }
        occupants.retain(|_, guarded| !guarded.is_empty());
    }
}

/// What an item's take is reported under; `None` for an enemy, which is never
/// one.
fn item_name(registry: &EntityRegistry, item: EntityId) -> Option<String> {
    if is_enemy(registry, item) {
        return None;
    }
    let provenance = registry.get_component::<DescriptorProvenance>(item).ok()?;
    Some(provenance.canonical_name.clone())
}

/// Play the sound of the take of `item`, a `name`, where it lay, for everyone.
/// Where it lay is read now: the item may go this frame, or into somebody's
/// hands.
fn play_take(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    scripts: Option<&ScriptCtx>,
    item: EntityId,
    name: &str,
) {
    let Some(scripts) = scripts else {
        return;
    };
    let sound = find_descriptor(descriptors, name)
        .and_then(|descriptor| descriptor.touchable.as_ref()?.sound.clone());
    let (Some(sound), Ok(at)) = (sound, registry.get_component::<Transform>(item)) else {
        return;
    };
    scripts
        .system_commands
        .push_to_everyone(SystemReactionCommand::PlaySound {
            audience: None,
            sound,
            bus: None,
            at: Some(Emitter::Entity {
                id: item,
                origin: at.position,
            }),
        });
}

/// The mod's rules for dropped weapons and for item points.
fn mod_rules(scripts: Option<&ScriptCtx>) -> (DroppedWieldables, ItemSpawns) {
    scripts
        .map(|ctx| {
            let data = ctx.data_registry.borrow();
            (data.dropped_wieldables, data.item_spawns)
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod held_enemy_drop_tests;

#[cfg(test)]
mod tests;
