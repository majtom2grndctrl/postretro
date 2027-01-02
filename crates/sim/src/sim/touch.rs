//! Host-authoritative touch evaluation for world items.
//! See: context/lib/entity_model.md §7 · context/lib/items.md §2

mod drop;
mod dropped;
mod geometry;
mod policy;
mod presses;
mod trade;

#[cfg(test)]
use std::collections::HashMap;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use glam::Vec3;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::{
    ComponentKind, EntityId, EntityRegistry, EntityTypeDescriptor, ScriptCtx, TouchMode, Transform,
};
use postretro_foundation::{DroppedRule, DroppedWieldables};

use drop::{Floor, place_in_world};
use dropped::DroppedWeapons;
pub use dropped::{DroppedWeapon, Dropper};
pub(crate) use geometry::{sphere_capsule_distance_squared, sphere_overlaps_capsule};
use policy::{OverlapPair, Overlaps, nearest, take, would_hand_over, would_take};
pub use presses::TouchPresses;
use trade::Trades;
pub(crate) use trade::may_give_up_weapon;

use super::settlement::{SettlementWarnings, SettlementWorld};
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::wieldable_inventory::settle_picked_up;
use crate::trigger_system::{AuthoritativePlayer, PlayerId, canonical_player_capsules};

/// A player's pawn, capsule centre, radius and half height.
type PlayerCapsule = (EntityId, Vec3, f32, f32);
type PlayerCapsules = BTreeMap<PlayerId, PlayerCapsule>;

/// What one fixed tick's touch pass reads beside the registry.
pub(crate) struct TouchInputs<'a> {
    pub(crate) collision_world: &'a CombinedCollisionWorld<'a>,
    pub(crate) descriptors: &'a [EntityTypeDescriptor],
    pub(crate) players: &'a [AuthoritativePlayer],
    pub(crate) presses: &'a TouchPresses,
    pub(crate) capabilities: &'a super::player_life::TriggerStageCapabilities,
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
    /// A `press` of `use` would take it, were this player to get it.
    prompted: bool,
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

/// Per-level state for deterministic item touch, touch edges, and prompts.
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
    /// What `use` would take for each player.
    pub(crate) prompts: Vec<(PlayerId, EntityId)>,
    /// What `trade_wieldable` would take for each player's weapon in hand.
    pub(crate) trade_prompts: Vec<(PlayerId, EntityId)>,
}

impl TouchSystem {
    pub fn clear(&mut self) {
        self.occupants.clear();
        self.dropped.clear();
        self.known_pawns.clear();
        self.warned_duplicate_players.clear();
        self.warned_non_touchable_descriptors.clear();
        self.warnings.clear();
        self.prompts.clear();
        self.trade_prompts.clear();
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

    /// Run a tick with every player's capabilities as they stand now.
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
        self.run_authoritative_tick_with_capabilities(
            registry,
            TouchInputs {
                collision_world,
                descriptors,
                players,
                presses: &presses,
                capabilities: &capabilities,
                scripts,
                tick_dt: 1.0 / 60.0,
            },
        )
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
            scripts,
            tick_dt,
        } = inputs;
        self.prompts.clear();
        self.trade_prompts.clear();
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
        let (modes, overlaps) = self.overlaps(registry, &items, &capsules);

        let pawns: Vec<EntityId> = capsules.values().map(|&(pawn, ..)| pawn).collect();
        let mut trades = Trades::of(registry, collision_world, descriptors, &capsules, &overlaps);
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
        let claims = nearest(&overlaps, &capsules, |player, pawn, item| {
            modes.get(&item) == Some(&TouchMode::Press)
                && presses.uses(player)
                && capabilities.permits_seam_touch(player)
                && would_take(&mut world, &pawns, pawn, item, trades.slot_by_use(player))
        });
        let targets = trades.targets(
            &mut world,
            &pawns,
            capabilities,
            &modes,
            &overlaps,
            &capsules,
        );
        for (&player, &item) in &targets {
            let (pawn, ..) = capsules[&player];
            let slot = trades.slot(player);
            if would_hand_over(&mut world, &pawns, pawn, item, slot)
                .is_some_and(|settled| settled.given_up.is_some())
            {
                self.trade_prompts.push((player, item));
            }
        }

        for (item, item_overlaps) in &overlaps {
            let mode = modes[item];
            let mut evaluations = Vec::with_capacity(item_overlaps.len());
            for (&player, overlap) in item_overlaps {
                let (pawn, ..) = capsules[&player];
                let by_use = match mode {
                    TouchMode::Auto => None,
                    TouchMode::Press => trades.slot_by_use(player),
                };
                let reaches = match mode {
                    TouchMode::Auto => !overlap.drop_guarded,
                    TouchMode::Press => claims.get(&player) == Some(item),
                };
                // A `press` item prompts whoever it would serve.
                let wants = (reaches || mode == TouchMode::Press)
                    && capabilities.permits_seam_touch(player)
                    && would_take(&mut world, &pawns, pawn, *item, by_use);
                let contests = if reaches && wants {
                    Some(by_use)
                } else if presses.trades(player) && targets.get(&player) == Some(item) {
                    let slot = trades.slot(player);
                    would_hand_over(&mut world, &pawns, pawn, *item, slot).map(|_| slot)
                } else {
                    None
                };
                evaluations.push(TouchEvaluation {
                    player,
                    pawn,
                    distance_squared: overlap.distance_squared,
                    prompted: wants && mode == TouchMode::Press,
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
            // An item that was taken is gone, and prompts nobody.
            let Some((winner, settled)) = taken else {
                let prompted = evaluations.iter().filter(|evaluation| evaluation.prompted);
                self.prompts
                    .extend(prompted.map(|evaluation| (evaluation.player, *item)));
                continue;
            };
            floor.dropped.forget(*item);
            self.trade_prompts.retain(|&(player, prompted)| {
                prompted != *item && (settled.given_up.is_none() || player != winner.player)
            });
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
            self.prompts.retain(|&(_, item)| item != gone);
            self.trade_prompts.retain(|&(_, item)| item != gone);
        }
        self.dropped.mark_seen(registry);
        self.known_pawns = pawns.into_iter().collect();

        // A weapon can reach a pawn by other routes than a touch.
        settle_picked_up(registry, descriptors);
        events.repointed_pawns.sort_unstable();
        events.repointed_pawns.dedup();
        events.dropped_item_meshes.sort_unstable();
        events.dropped_item_meshes.dedup();
        events
    }

    /// Who is on each of `items`, leaving out those hidden from them.
    fn overlaps(
        &mut self,
        registry: &EntityRegistry,
        items: &[EntityId],
        capsules: &PlayerCapsules,
    ) -> (BTreeMap<EntityId, TouchMode>, Overlaps) {
        let dropped = self.dropped.by_item();
        self.occupants
            .retain(|item, _| is_world_item(registry, *item));
        let mut modes = BTreeMap::new();
        let mut overlaps = Overlaps::new();
        for item in items {
            let (true, Ok(touchable), Ok(transform)) = (
                is_world_item(registry, *item),
                registry.get_component::<TouchableComponent>(*item),
                registry.get_component::<Transform>(*item),
            ) else {
                continue;
            };
            let weapon = dropped.get(item);
            let on_it = standing_on(capsules, transform.position, touchable.radius);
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

            let guarded = self.occupants.get(item);
            let item_overlaps: BTreeMap<PlayerId, OverlapPair> = on_it
                .into_iter()
                .filter(|player| weapon.is_none_or(|it| it.is_for(registry, capsules[player].0)))
                .map(|player| {
                    let (_, center, _, half_height) = capsules[&player];
                    let overlap = OverlapPair {
                        drop_guarded: guarded.is_some_and(|guarded| guarded.contains(&player)),
                        distance_squared: sphere_capsule_distance_squared(
                            transform.position,
                            center,
                            half_height,
                        ),
                    };
                    (player, overlap)
                })
                .collect();
            if !item_overlaps.is_empty() {
                modes.insert(*item, touchable.mode);
                overlaps.insert(*item, item_overlaps);
            }
        }
        (modes, overlaps)
    }
}

/// What lies in the world to be touched, in entity order.
fn world_items(registry: &EntityRegistry) -> Vec<EntityId> {
    let mut items: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::Touchable)
        .map(|(id, _)| id)
        .filter(|id| !registry.is_held(*id))
        .collect();
    items.sort_unstable();
    items
}

fn is_world_item(registry: &EntityRegistry, item: EntityId) -> bool {
    registry.has_component_kind(item, ComponentKind::Touchable) == Ok(true)
        && !registry.is_held(item)
        && !registry
            .is_marked_for_end_of_frame_removal(item)
            .unwrap_or(true)
}

/// The players whose capsule meets a sphere.
fn standing_on(capsules: &PlayerCapsules, center: Vec3, radius: f32) -> BTreeSet<PlayerId> {
    capsules
        .iter()
        .filter(|(_, (_, capsule_center, capsule_radius, half_height))| {
            sphere_overlaps_capsule(
                center,
                radius,
                *capsule_center,
                *capsule_radius,
                *half_height,
            )
        })
        .map(|(player, _)| *player)
        .collect()
}

#[cfg(test)]
mod held_enemy_drop_tests;

#[cfg(test)]
mod tests;
