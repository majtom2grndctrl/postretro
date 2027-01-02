//! What lies in the world to be touched, who stands on it, and how each of them
//! sees it.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Taker, TouchMode, Transform};

use super::dropped::DroppedWeapons;
use super::sight::{Looks, Sight};
use super::{PlayerCapsules, sphere_capsule_distance_squared, sphere_overlaps_capsule};
use crate::item_spawner::HandOuts;
use crate::trigger_system::PlayerId;

#[derive(Debug, Clone, Copy)]
pub(super) struct OverlapPair {
    pub(super) drop_guarded: bool,
    pub(super) distance_squared: f32,
    /// How far the item's centre is from the player's line of sight, in
    /// radians. `None` while nobody knows where they look.
    pub(super) off_sight: Option<f32>,
}

/// The items that somebody is on, leaving out those hidden from them: another's
/// dropped weapon, and what they have taken from its point.
#[derive(Debug, Default)]
pub(super) struct Overlaps {
    pub(super) modes: BTreeMap<EntityId, TouchMode>,
    pub(super) players: BTreeMap<EntityId, BTreeMap<PlayerId, OverlapPair>>,
}

/// One item that somebody is on.
struct TouchedItem {
    item: EntityId,
    mode: TouchMode,
    center: Vec3,
    players: BTreeSet<PlayerId>,
}

/// The items that somebody is on, in entity order. One that nobody is on is
/// looked at and left: a level full of them allocates nothing.
pub(super) struct TouchedItems(Vec<TouchedItem>);

impl TouchedItems {
    /// `items` are in entity order.
    pub(super) fn of(
        registry: &EntityRegistry,
        items: &[EntityId],
        capsules: &PlayerCapsules,
    ) -> Self {
        let touched = items.iter().filter_map(|&item| {
            let (touchable, center) = lying(registry, item)?;
            let players = standing_on(capsules, center, touchable.radius);
            (!players.is_empty()).then_some(TouchedItem {
                item,
                mode: touchable.mode,
                center,
                players,
            })
        });
        Self(touched.collect())
    }

    pub(super) fn has(&self, item: EntityId) -> bool {
        self.0
            .binary_search_by_key(&item, |touched| touched.item)
            .is_ok()
    }
}

impl Overlaps {
    pub(super) fn of(
        registry: &EntityRegistry,
        touched: TouchedItems,
        capsules: &PlayerCapsules,
        dropped: &DroppedWeapons,
        hand_outs: &HandOuts,
        occupants: &BTreeMap<EntityId, BTreeSet<PlayerId>>,
        looks: Looks<'_>,
    ) -> Self {
        let sights: BTreeMap<PlayerId, Sight> = capsules
            .iter()
            .filter_map(|(&player, &(pawn, ..))| Some((player, looks.sight_of(registry, pawn)?)))
            .collect();
        let mut overlaps = Self::default();
        for TouchedItem {
            item,
            mode,
            center,
            players,
        } in touched.0
        {
            let weapon = dropped.get(item);
            let guarded = occupants.get(&item);
            let on_it: BTreeMap<PlayerId, OverlapPair> = players
                .into_iter()
                .filter(|player| {
                    let taker = Taker::of(registry, capsules[player].0);
                    weapon.is_none_or(|weapon| weapon.is_for(taker))
                        && hand_outs.is_for(item, taker)
                })
                .map(|player| {
                    let (_, capsule_center, _, half_height) = capsules[&player];
                    let overlap = OverlapPair {
                        drop_guarded: guarded.is_some_and(|guarded| guarded.contains(&player)),
                        distance_squared: sphere_capsule_distance_squared(
                            center,
                            capsule_center,
                            half_height,
                        ),
                        off_sight: sights.get(&player).map(|sight| sight.angle_to(center)),
                    };
                    (player, overlap)
                })
                .collect();
            if !on_it.is_empty() {
                overlaps.modes.insert(item, mode);
                overlaps.players.insert(item, on_it);
            }
        }
        overlaps
    }
}

/// Make `items` what lies in the world to be touched, in entity order.
pub(super) fn find_world_items(registry: &EntityRegistry, items: &mut Vec<EntityId>) {
    items.clear();
    let lying = registry
        .iter_with_kind(ComponentKind::Touchable)
        .map(|(id, _)| id)
        .filter(|id| !registry.is_held(*id));
    items.extend(lying);
    items.sort_unstable();
}

pub(super) fn is_world_item(registry: &EntityRegistry, item: EntityId) -> bool {
    registry.has_component_kind(item, ComponentKind::Touchable) == Ok(true)
        && !registry.is_held(item)
        && !registry
            .is_marked_for_end_of_frame_removal(item)
            .unwrap_or(true)
}

/// How `item` is touched, and its centre, while it lies in the world.
pub(super) fn lying(
    registry: &EntityRegistry,
    item: EntityId,
) -> Option<(TouchableComponent, Vec3)> {
    if !is_world_item(registry, item) {
        return None;
    }
    let touchable = registry.get_component::<TouchableComponent>(item).ok()?;
    let transform = registry.get_component::<Transform>(item).ok()?;
    Some((*touchable, transform.position))
}

/// The players whose capsule meets a sphere.
pub(super) fn standing_on(
    capsules: &PlayerCapsules,
    center: Vec3,
    radius: f32,
) -> BTreeSet<PlayerId> {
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
