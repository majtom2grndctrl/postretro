//! How a point hands its item out: to whom, what a take leaves behind, and the
//! `respawn_ms` wait that undoes one.
//! See: context/lib/items.md §3

use std::collections::BTreeMap;

use postretro_entities::components::item_spawn::{ItemSpawnComponent, ItemTake};
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, EntityTypeDescriptor, Taker,
};
use postretro_foundation::{Credits, ItemSpawns};

use super::{fill, item_remains_on_point, make_item};
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::spawner::SpawnContext;

/// Whether `ticks` of `tick_dt` seconds last `ms` milliseconds.
pub(crate) fn ticks_last(ticks: u32, tick_dt: f32, ms: f32) -> bool {
    // The tick's length is inexact, and a whole number of them must not fall
    // just short.
    const SLACK: f64 = 1.0e-6;
    f64::from(ticks) * f64::from(tick_dt) * 1000.0 >= f64::from(ms) * (1.0 - SLACK)
}

/// Count one tick of every take's wait, and undo those whose `respawn_ms` is
/// over. A point of a level held still waits with it. Returns whether it undid
/// any.
pub(crate) fn advance_item_points(
    registry: &mut EntityRegistry,
    context: &SpawnContext,
    game: ItemSpawns,
    tick_dt: f32,
) -> bool {
    let mut undone = false;
    let waiting: Vec<EntityId> = points(registry)
        .filter(|(id, point)| !point.takes.is_empty() && !registry.is_held(*id))
        .map(|(id, _)| id)
        .collect();
    for id in waiting {
        let Ok(mut point) = registry.get_component::<ItemSpawnComponent>(id).cloned() else {
            continue;
        };
        let respawn_ms = point.keys.over(game).respawn_ms;
        for take in &mut point.takes {
            take.waited_ticks = take.waited_ticks.saturating_add(1);
        }
        let due = |take: &ItemTake| {
            respawn_ms > 0.0 && ticks_last(take.waited_ticks, tick_dt, respawn_ms)
        };
        // A full registry leaves the take as it was, to try again next tick.
        if point.takes.iter().any(due) && fill(registry, id, &mut point, context) {
            point.takes.retain(|take| !due(take));
            undone = true;
        }
        let _ = registry.set_component(id, point);
    }
    undone
}

fn points(registry: &EntityRegistry) -> impl Iterator<Item = (EntityId, &ItemSpawnComponent)> {
    registry
        .iter_with_kind(ComponentKind::ItemSpawn)
        .filter_map(|(id, value)| match value {
            ComponentValue::ItemSpawn(point) => Some((id, point)),
            _ => None,
        })
}

/// The items that stand on a point, and whom each is still for.
#[derive(Debug, Default)]
pub(crate) struct HandOuts(BTreeMap<EntityId, HandOut>);

#[derive(Debug)]
struct HandOut {
    point: EntityId,
    /// Every player may take it once.
    per_player: bool,
    takers: Vec<Taker>,
}

impl HandOuts {
    pub(crate) fn of(
        registry: &EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
        game: ItemSpawns,
    ) -> Self {
        let standing = points(registry).filter_map(|(id, point)| {
            let item = point.active_item?;
            if !item_remains_on_point(registry, Some(item)) {
                return None;
            }
            // What one take gives to everyone is there to take once.
            let credits_everyone = find_descriptor(descriptors, &point.item_name)
                .and_then(|descriptor| descriptor.touchable.as_ref())
                .is_some_and(|touchable| touchable.credits == Credits::Everyone);
            let per_player = point.keys.over(game).per_player && !credits_everyone;
            let takers = if per_player {
                point.takes.iter().map(|take| take.taker).collect()
            } else {
                Vec::new()
            };
            Some((
                item,
                HandOut {
                    point: id,
                    per_player,
                    takers,
                },
            ))
        });
        Self(standing.collect())
    }

    /// Whether the player of `pawn` may still have `item`.
    pub(crate) fn is_for(&self, registry: &EntityRegistry, item: EntityId, pawn: EntityId) -> bool {
        self.0.get(&item).is_none_or(|hand_out| {
            hand_out.takers.is_empty() || !hand_out.takers.contains(&Taker::of(registry, pawn))
        })
    }

    pub(crate) fn point_of(&self, item: EntityId) -> Option<EntityId> {
        self.0.get(&item).map(|hand_out| hand_out.point)
    }

    /// The point, where every player may take `item` from it once.
    pub(crate) fn per_player_point_of(&self, item: EntityId) -> Option<EntityId> {
        self.0
            .get(&item)
            .filter(|hand_out| hand_out.per_player)
            .map(|hand_out| hand_out.point)
    }
}

/// Another of `point`'s item, for the players who have yet to take theirs.
pub(crate) fn another_item(
    registry: &mut EntityRegistry,
    point: EntityId,
    context: &SpawnContext,
) -> Option<EntityId> {
    let name = registry
        .get_component::<ItemSpawnComponent>(point)
        .ok()?
        .item_name
        .clone();
    make_item(registry, point, &name, context)
}

/// The player of `pawn` has taken `point`'s item, and `left` stands there now.
pub(crate) fn record_take(
    registry: &mut EntityRegistry,
    point: EntityId,
    pawn: EntityId,
    left: Option<EntityId>,
) {
    let take = ItemTake {
        taker: Taker::of(registry, pawn),
        waited_ticks: 0,
    };
    if let Ok(mut component) = registry.get_component::<ItemSpawnComponent>(point).cloned() {
        component.active_item = left;
        component.takes.push(take);
        let _ = registry.set_component(point, component);
    }
}
