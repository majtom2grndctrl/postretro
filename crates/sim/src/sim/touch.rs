//! Host-authoritative touch evaluation for world items.
//! See: context/lib/entity_model.md §7 · context/lib/items.md §2

mod drop;
mod geometry;
mod policy;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::{
    ComponentKind, EntityId, EntityRegistry, EntityTypeDescriptor, ScriptCtx, TouchMode, Transform,
};

pub(crate) use geometry::{sphere_capsule_distance_squared, sphere_overlaps_capsule};
use policy::{OverlapPair, press_claims, take, would_take};

use super::settlement::{SettlementWarnings, SettlementWorld};
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::wieldable_inventory::settle_picked_up;
use crate::trigger_system::{AuthoritativePlayer, PlayerId, canonical_player_capsules};

/// Each player's pawn, capsule centre, radius and half height.
type PlayerCapsules = BTreeMap<PlayerId, (EntityId, glam::Vec3, f32, f32)>;

/// What one fixed tick's touch pass reads beside the registry.
pub(crate) struct TouchInputs<'a> {
    pub(crate) collision_world: &'a CombinedCollisionWorld<'a>,
    pub(crate) descriptors: &'a [EntityTypeDescriptor],
    pub(crate) players: &'a [AuthoritativePlayer],
    pub(crate) use_pressed: &'a HashMap<PlayerId, bool>,
    pub(crate) drop_pressed: &'a HashMap<PlayerId, bool>,
    pub(crate) capabilities: &'a super::player_life::TriggerStageCapabilities,
    /// The slots and expressions items read and give.
    pub(crate) scripts: Option<&'a ScriptCtx>,
}

/// One player who overlaps an item.
struct TouchEvaluation {
    player: PlayerId,
    pawn: EntityId,
    distance_squared: f32,
    /// The item would be taken, were this player to get it.
    wants: bool,
    /// They reach for it this tick. One who would not take it never contests,
    /// and so cannot keep it from another.
    contests: bool,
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
    occupants: BTreeMap<EntityId, BTreeSet<PlayerId>>,
    warned_duplicate_players: HashSet<PlayerId>,
    warned_non_touchable_descriptors: HashSet<String>,
    warnings: SettlementWarnings,
    pub(crate) prompts: Vec<(PlayerId, EntityId)>,
}

impl TouchSystem {
    pub fn clear(&mut self) {
        self.occupants.clear();
        self.warned_duplicate_players.clear();
        self.warned_non_touchable_descriptors.clear();
        self.warnings.clear();
        self.prompts.clear();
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
        let capabilities = super::player_life::TriggerStageCapabilities::capture(registry, players);
        self.run_authoritative_tick_with_capabilities(
            registry,
            TouchInputs {
                collision_world,
                descriptors,
                players,
                use_pressed,
                drop_pressed,
                capabilities: &capabilities,
                scripts,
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
            use_pressed,
            drop_pressed,
            capabilities,
            scripts,
        } = inputs;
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

        let pawns: Vec<EntityId> = player_capsules.values().map(|&(pawn, ..)| pawn).collect();
        let mut world = SettlementWorld {
            registry,
            descriptors,
            scripts,
            warnings: &mut self.warnings,
        };
        let claims = press_claims(
            &mut world,
            &pawns,
            capabilities,
            use_pressed,
            &modes,
            &overlaps,
            &player_capsules,
        );
        let mut repointed = BTreeSet::new();

        for (item, item_overlaps) in &overlaps {
            let mode = modes[item];
            let mut evaluations = Vec::with_capacity(item_overlaps.len());
            for (&player, overlap) in item_overlaps {
                let Some(&(pawn, ..)) = player_capsules.get(&player) else {
                    continue;
                };
                let eligible = match mode {
                    TouchMode::Auto => !overlap.drop_guarded,
                    TouchMode::Press => claims.get(&player) == Some(item),
                };
                // A `press` item prompts whoever it would serve.
                let wants = (eligible || mode == TouchMode::Press)
                    && capabilities.permits_seam_touch(player)
                    && would_take(&mut world, &pawns, pawn, *item);
                evaluations.push(TouchEvaluation {
                    player,
                    pawn,
                    distance_squared: overlap.distance_squared,
                    wants,
                    contests: eligible && wants,
                });
            }

            let taken = evaluations
                .iter()
                .filter(|evaluation| evaluation.contests)
                .min_by(|left, right| {
                    left.distance_squared
                        .total_cmp(&right.distance_squared)
                        .then_with(|| left.player.cmp(&right.player))
                })
                .and_then(|winner| take(&mut world, &pawns, winner.pawn, *item));

            match taken {
                Some(armed) => repointed.extend(armed),
                // An item that was taken is gone, and prompts nobody.
                None if mode == TouchMode::Press => self.prompts.extend(
                    evaluations
                        .iter()
                        .filter(|evaluation| evaluation.wants)
                        .map(|evaluation| (evaluation.player, *item)),
                ),
                None => {}
            }
        }

        // A weapon can reach a pawn by other routes than a touch.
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
