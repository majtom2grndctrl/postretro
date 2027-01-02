//! How a point hands its item out: to whom, what a take leaves behind, and the
//! `respawn_ms` wait that undoes one.
//! See: context/lib/items.md §3

use std::collections::BTreeMap;

use postretro_entities::components::item_spawn::{ItemSpawnComponent, ItemTake, PointPrice};
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, EntityTypeDescriptor, SlotTable, Taker,
};
use postretro_foundation::defense::HandleRef;
use postretro_foundation::{AuthoredHandle, Credits, GiveDescriptor, ItemSpawns, NumberOrIr};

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
/// any. Runs every tick over every point: until a take is due, it copies none.
pub(crate) fn advance_item_points(
    registry: &mut EntityRegistry,
    context: &SpawnContext,
    game: ItemSpawns,
    tick_dt: f32,
) -> bool {
    let is_due = |take: &ItemTake, respawn_ms: f32| {
        take.released || (respawn_ms > 0.0 && ticks_last(take.waited_ticks, tick_dt, respawn_ms))
    };
    let mut due = Vec::new();
    registry.for_each_acting_with_kind_mut(ComponentKind::ItemSpawn, |id, value| {
        let ComponentValue::ItemSpawn(point) = value else {
            return;
        };
        let respawn_ms = point.keys.over(game).respawn_ms;
        // Counted without a `respawn_ms` too: a hot reload can give it one.
        for take in &mut point.takes {
            take.waited_ticks = take.waited_ticks.saturating_add(1);
        }
        if point.takes.iter().any(|take| is_due(take, respawn_ms)) {
            due.push(id);
        }
    });
    let mut undone = false;
    for id in due {
        let Ok(mut point) = registry.get_component::<ItemSpawnComponent>(id).cloned() else {
            continue;
        };
        // A full registry leaves the take as it was, to try again next tick.
        if fill(registry, id, &mut point, context) {
            let respawn_ms = point.keys.over(game).respawn_ms;
            point.takes.retain(|take| !is_due(take, respawn_ms));
            let _ = registry.set_component(id, point);
            undone = true;
        }
    }
    undone
}

/// Whether every player may take `point`'s item once. What one take gives to
/// everyone is there to take once.
pub(crate) fn hands_to_each(
    point: &ItemSpawnComponent,
    descriptor: Option<&EntityTypeDescriptor>,
    game: ItemSpawns,
) -> bool {
    let credits_everyone = descriptor
        .and_then(|descriptor| descriptor.touchable.as_ref())
        .is_some_and(|touchable| touchable.credits == Credits::Everyone);
    point.keys.over(game).per_player && !credits_everyone
}

/// [`hands_to_each`], which looks the item up by name only for a point that could.
fn hands_one_to_each(
    point: &ItemSpawnComponent,
    descriptors: &[EntityTypeDescriptor],
    game: ItemSpawns,
) -> bool {
    point.keys.over(game).per_player
        && hands_to_each(point, find_descriptor(descriptors, &point.item_name), game)
}

/// Every item that stands on its point for the others and is gone for somebody,
/// with who took it. Asked every rendered frame: a point nobody took from costs
/// no lookup and no allocation.
pub(crate) fn taken_items(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    game: ItemSpawns,
) -> impl Iterator<Item = (EntityId, Vec<Taker>)> {
    points(registry).filter_map(move |(_, point)| {
        let item = point.active_item.filter(|_| !point.takes.is_empty())?;
        (item_remains_on_point(registry, Some(item)) && hands_one_to_each(point, descriptors, game))
            .then(|| {
                let takers = point.takes.iter().map(|take| take.taker).collect();
                (item, takers)
            })
    })
}

/// Forget what `player` took and is no longer held by anybody, now that their
/// seat is released, and see that it stands there again, now or once the registry
/// has room. That is an item that gives only slots which went with the seat, even
/// where the same take credited others too. What else a character took stays
/// taken. A player with no character cannot be known again, so points that hand
/// one to each forget all their takes.
pub(crate) fn forget_takes_of(
    registry: &mut EntityRegistry,
    context: &SpawnContext,
    descriptors: &[EntityTypeDescriptor],
    slots: &SlotTable,
    game: ItemSpawns,
    player: Taker,
) {
    let known = matches!(player, Taker::Character(_));
    let forgotten: Vec<EntityId> = points(registry)
        .filter(|(_, point)| point.takes.iter().any(|take| take.taker == player))
        .filter(|(_, point)| {
            let descriptor = find_descriptor(descriptors, &point.item_name);
            let went_with_the_seat = !point.keys.over(game).keep_taken
                && descriptor.is_some_and(|item| gives_go_with_the_seat(item, slots));
            went_with_the_seat || (!known && hands_to_each(point, descriptor, game))
        })
        .map(|(id, _)| id)
        .collect();
    for id in forgotten {
        let Ok(mut point) = registry.get_component::<ItemSpawnComponent>(id).cloned() else {
            continue;
        };
        if fill(registry, id, &mut point, context) {
            point.takes.retain(|take| take.taker != player);
        } else {
            for take in &mut point.takes {
                take.released |= take.taker == player;
            }
        }
        let _ = registry.set_component(id, point);
    }
}

/// What `from` took was `to`'s take. Where `to` has one already, the later of
/// the two counts.
pub(crate) fn reattribute_takes(registry: &mut EntityRegistry, from: Taker, to: Taker) {
    let taken: Vec<EntityId> = points(registry)
        .filter(|(_, point)| point.takes.iter().any(|take| take.taker == from))
        .map(|(id, _)| id)
        .collect();
    for id in taken {
        let Ok(mut point) = registry.get_component::<ItemSpawnComponent>(id).cloned() else {
            continue;
        };
        let (own, mut others): (Vec<ItemTake>, Vec<ItemTake>) = std::mem::take(&mut point.takes)
            .into_iter()
            .partition(|take| [from, to].contains(&take.taker));
        let waited_ticks = own.iter().map(|take| take.waited_ticks).min();
        let released = own.iter().all(|take| take.released);
        others.extend(waited_ticks.map(|waited_ticks| ItemTake {
            taker: to,
            waited_ticks,
            released,
        }));
        point.takes = others;
        let _ = registry.set_component(id, point);
    }
}

/// Whether all that `item` gives are values a released seat loses: per-player
/// slots that no save keeps.
fn gives_go_with_the_seat(item: &EntityTypeDescriptor, slots: &SlotTable) -> bool {
    let gives = item
        .touchable
        .as_ref()
        .map_or(&[][..], |touchable| touchable.gives.as_slice());
    item.weapon.is_none()
        && !gives.is_empty()
        && gives.iter().all(|give| match give {
            GiveDescriptor::Slot { slot, .. } => slots
                .get(slot)
                .is_some_and(|record| record.schema.per_owner && !record.schema.persist),
            _ => false,
        })
}

fn points(registry: &EntityRegistry) -> impl Iterator<Item = (EntityId, &ItemSpawnComponent)> {
    registry
        .iter_with_kind(ComponentKind::ItemSpawn)
        .filter_map(|(id, value)| match value {
            ComponentValue::ItemSpawn(point) => Some((id, point)),
            _ => None,
        })
}

/// What a point asks for its item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    pub amount: u32,
    /// The place of its resource in the mod's list.
    pub resource: u16,
}

/// Items that stand on a point, whom each is still for, and its price.
#[derive(Debug, Default)]
pub(crate) struct HandOuts(BTreeMap<EntityId, HandOut>);

#[derive(Debug)]
struct HandOut {
    point: EntityId,
    /// Every player may take it once.
    per_player: bool,
    takers: Vec<Taker>,
    price: Option<Price>,
    /// The price as a sale pays it; empty for a free item.
    cost: Vec<GiveDescriptor>,
    /// A hot reload took away the resource it costs. Nobody can have it.
    unpayable: bool,
}

impl HandOuts {
    /// Of the items on a point that are among `wanted`. Another costs no
    /// allocation.
    pub(crate) fn among(
        registry: &EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
        game: ItemSpawns,
        wanted: impl Fn(EntityId) -> bool,
    ) -> Self {
        let standing = points(registry).filter_map(|(id, point)| {
            let item = point.active_item.filter(|&item| wanted(item))?;
            if !item_remains_on_point(registry, Some(item)) {
                return None;
            }
            let per_player = hands_one_to_each(point, descriptors, game);
            let takers = if per_player {
                point.takes.iter().map(|take| take.taker).collect()
            } else {
                Vec::new()
            };
            let (price, cost) = priced(registry, &point.price);
            Some((
                item,
                HandOut {
                    point: id,
                    per_player,
                    takers,
                    unpayable: price.is_none() && point.price != PointPrice::Free,
                    price,
                    cost,
                },
            ))
        });
        Self(standing.collect())
    }

    /// Whether `player` may still have `item`.
    pub(crate) fn is_for(&self, item: EntityId, player: Taker) -> bool {
        self.0
            .get(&item)
            .is_none_or(|hand_out| !hand_out.unpayable && !hand_out.takers.contains(&player))
    }

    /// What `item` costs where it stands; `None` when it is free, as it is
    /// anywhere but on its point.
    pub(crate) fn price_of(&self, item: EntityId) -> Option<Price> {
        self.0.get(&item)?.price
    }

    /// [`Self::price_of`] as a sale pays it.
    pub(crate) fn cost_of(&self, item: EntityId) -> &[GiveDescriptor] {
        self.0
            .get(&item)
            .map_or(&[], |hand_out| hand_out.cost.as_slice())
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

fn priced(registry: &EntityRegistry, price: &PointPrice) -> (Option<Price>, Vec<GiveDescriptor>) {
    let PointPrice::Asks { amount, resource } = price else {
        return (None, Vec::new());
    };
    let Some(index) = registry.resources().index_of(resource) else {
        return (None, Vec::new());
    };
    let price = Price {
        amount: *amount,
        // `MAX_DECLARED_RESOURCES` fits.
        resource: index as u16,
    };
    let cost = GiveDescriptor::Resource {
        resource: AuthoredHandle::from_handle(&HandleRef::Resource {
            name: resource.clone(),
        }),
        amount: NumberOrIr::Literal(*amount as f32),
    };
    (Some(price), vec![cost])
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
        released: false,
    };
    if let Ok(mut component) = registry.get_component::<ItemSpawnComponent>(point).cloned() {
        component.active_item = left;
        component.takes.push(take);
        let _ = registry.set_component(point, component);
    }
}
