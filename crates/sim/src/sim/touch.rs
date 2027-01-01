//! Host-authoritative touch evaluation for world wieldables.
//! See: context/lib/entity_model.md §7.

mod drop;
mod geometry;
mod policy;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::{
    ComponentKind, EntityId, EntityRegistry, EntityTypeDescriptor, TouchMode, Transform,
};

pub(crate) use geometry::{sphere_capsule_distance_squared, sphere_overlaps_capsule};
use policy::{
    OverlapPair, TouchEvaluation, apply_effects, evaluate_item_effects, press_claims, touch_facts,
};

use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::wieldable_inventory::settle_picked_up;
use crate::trigger_system::{AuthoritativePlayer, PlayerId, canonical_player_capsules};

/// Policy inputs computed for every overlapping player/item pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TouchFacts {
    pub(crate) owned_count: u32,
    pub(crate) free_slots: u32,
    pub(crate) magazine: u32,
    pub(crate) reserve: u32,
    pub(crate) pressed: bool,
}

/// Closed effect vocabulary returned by an item-touch policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TouchEffect {
    Acquire,
    Give,
}

/// Default policy for the first touchable-wieldable behavior.
pub(crate) fn default_touch_policy(facts: &TouchFacts) -> Vec<TouchEffect> {
    if facts.owned_count == 0 && facts.free_slots > 0 {
        vec![TouchEffect::Acquire]
    } else {
        Vec::new()
    }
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
/// orderings. The policy remains pure; the pass mutates the registry only after
/// reducing one item's contestants to at most one winner.
#[derive(Debug)]
pub struct TouchSystem {
    occupants: BTreeMap<EntityId, BTreeSet<PlayerId>>,
    warned_duplicate_players: HashSet<PlayerId>,
    warned_non_touchable_descriptors: HashSet<String>,
    policy: fn(&TouchFacts) -> Vec<TouchEffect>,
    pub(crate) prompts: Vec<(PlayerId, EntityId)>,
}

impl Default for TouchSystem {
    fn default() -> Self {
        Self {
            occupants: BTreeMap::new(),
            warned_duplicate_players: HashSet::new(),
            warned_non_touchable_descriptors: HashSet::new(),
            policy: default_touch_policy,
            prompts: Vec::new(),
        }
    }
}

impl TouchSystem {
    pub fn clear(&mut self) {
        self.occupants.clear();
        self.warned_duplicate_players.clear();
        self.warned_non_touchable_descriptors.clear();
        self.prompts.clear();
    }

    /// Runs after trigger dispatch and before AI on every host/single-player
    /// fixed tick. Drop placement shares this pass so release, occupancy
    /// seeding, and touch evaluation use one authoritative ordering.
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
    ) -> TouchTickEvents {
        let capabilities = super::player_life::TriggerStageCapabilities::capture(registry, players);
        self.run_authoritative_tick_with_capabilities(
            registry,
            collision_world,
            descriptors,
            players,
            use_pressed,
            drop_pressed,
            &capabilities,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_authoritative_tick_with_capabilities(
        &mut self,
        registry: &mut EntityRegistry,
        collision_world: &CombinedCollisionWorld<'_>,
        descriptors: &[EntityTypeDescriptor],
        players: &[AuthoritativePlayer],
        use_pressed: &HashMap<PlayerId, bool>,
        drop_pressed: &HashMap<PlayerId, bool>,
        capabilities: &super::player_life::TriggerStageCapabilities,
    ) -> TouchTickEvents {
        self.prompts.clear();

        let player_capsules =
            canonical_player_capsules(registry, players, &mut self.warned_duplicate_players);
        let mut tick_events = self.drop_wieldables(
            registry,
            collision_world,
            descriptors,
            &player_capsules,
            drop_pressed,
        );
        let mut item_ids: Vec<EntityId> = registry
            .iter_with_kind(ComponentKind::Touchable)
            .map(|(id, _)| id)
            .filter(|id| !registry.is_held(*id))
            .collect();
        item_ids.sort_unstable();

        let current_items: BTreeSet<EntityId> = item_ids.iter().copied().collect();
        self.occupants
            .retain(|item, _| current_items.contains(item));

        let mut overlaps: BTreeMap<EntityId, BTreeMap<PlayerId, OverlapPair>> = BTreeMap::new();
        let mut modes = BTreeMap::new();

        for item in &item_ids {
            if registry
                .is_marked_for_end_of_frame_removal(*item)
                .unwrap_or(true)
            {
                self.occupants.remove(item);
                continue;
            }
            let (Ok(touchable), Ok(transform)) = (
                registry.get_component::<TouchableComponent>(*item),
                registry.get_component::<Transform>(*item),
            ) else {
                self.occupants.remove(item);
                continue;
            };

            let current_overlaps: BTreeMap<PlayerId, f32> = player_capsules
                .iter()
                .filter_map(|(&player, &(_, center, capsule_radius, half_height))| {
                    sphere_overlaps_capsule(
                        transform.position,
                        touchable.radius,
                        center,
                        capsule_radius,
                        half_height,
                    )
                    .then_some((
                        player,
                        sphere_capsule_distance_squared(transform.position, center, half_height),
                    ))
                })
                .collect();

            if let Some(guarded) = self.occupants.get_mut(item) {
                guarded.retain(|player| current_overlaps.contains_key(player));
                if guarded.is_empty() {
                    self.occupants.remove(item);
                }
            }
            if current_overlaps.is_empty() {
                continue;
            }

            modes.insert(*item, touchable.mode);
            let mut item_overlaps = BTreeMap::new();
            for (player, distance_squared) in current_overlaps {
                let drop_guarded = self
                    .occupants
                    .get(item)
                    .is_some_and(|guarded| guarded.contains(&player));
                item_overlaps.insert(
                    player,
                    OverlapPair {
                        drop_guarded,
                        distance_squared,
                    },
                );
            }
            overlaps.insert(*item, item_overlaps);
        }

        let claims = press_claims(
            registry,
            descriptors,
            self.policy,
            capabilities,
            use_pressed,
            &modes,
            &overlaps,
            &player_capsules,
        );
        let mut repointed = BTreeSet::new();

        for item in item_ids {
            let Some(mode) = modes.get(&item).copied() else {
                continue;
            };
            let Some(item_overlaps) = overlaps.get(&item) else {
                continue;
            };

            let mut evaluations = Vec::with_capacity(item_overlaps.len());
            for (&player, overlap) in item_overlaps {
                let Some(&(pawn, _, _, _)) = player_capsules.get(&player) else {
                    continue;
                };
                let facts = touch_facts(registry, pawn, item, player, use_pressed);
                let effects = if capabilities.permits_seam_touch(player) {
                    evaluate_item_effects(registry, descriptors, pawn, item, &facts, self.policy)
                } else {
                    Vec::new()
                };
                let eligible = match mode {
                    TouchMode::Auto => !overlap.drop_guarded,
                    TouchMode::Press => claims.get(&player) == Some(&item),
                };
                evaluations.push(TouchEvaluation {
                    player,
                    pawn,
                    distance_squared: overlap.distance_squared,
                    // A player whose policy declined the item is not a wanter
                    // and therefore cannot block another player's acquisition.
                    contests: eligible && !effects.is_empty(),
                    effects,
                });
            }

            let winner = evaluations
                .iter()
                .filter(|evaluation| evaluation.contests)
                .min_by(|left, right| {
                    left.distance_squared
                        .total_cmp(&right.distance_squared)
                        .then_with(|| left.player.cmp(&right.player))
                });
            let effects_applied = winner.is_some_and(|winner| {
                let outcome =
                    apply_effects(registry, descriptors, winner.pawn, item, &winner.effects);
                if outcome.repointed_inventory {
                    repointed.insert(winner.pawn);
                }
                outcome.consumed
            });

            // A successfully acquired item no longer exists in the world, so
            // no player may receive a prompt for its removed affordance.
            if !effects_applied && mode == TouchMode::Press {
                for evaluation in &evaluations {
                    if !evaluation.effects.is_empty() {
                        self.prompts.push((evaluation.player, item));
                    }
                }
            }
        }

        settle_picked_up(registry, descriptors);
        tick_events.repointed_pawns.extend(repointed);
        tick_events.repointed_pawns.sort_unstable();
        tick_events.repointed_pawns.dedup();
        tick_events.dropped_item_meshes.sort_unstable();
        tick_events.dropped_item_meshes.dedup();
        tick_events
    }
}

#[cfg(test)]
mod held_enemy_drop_tests;

#[cfg(test)]
mod tests;
