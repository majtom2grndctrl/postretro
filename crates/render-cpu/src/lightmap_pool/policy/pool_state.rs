// One pool's placements, allocator, reserved room and generation. The lightmap
// pool and the mask pool are two of these under one model.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::sync::atomic::AtomicBool;

use postretro_level_format::lightmap_pool::{PerPool, PoolDemand, PoolKind};
use postretro_level_loader::PoolReport;

use super::super::{BlockPool, Slot, place_all_resident};
use super::gated::Gated;
use super::reservation::DemandRoom;
use super::roomless::{Roomless, RoomlessLists};
use super::victims::BandVictims;
use super::worker_chain::refused_by_cancel;

/// Marks an item absent from `resident`.
const NOT_RESIDENT: u32 = u32::MAX;

/// One pool's live usable layers as
/// [`LightmapPoolModel::occupancy`](super::LightmapPoolModel::occupancy)
/// reads them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PoolOccupancy {
    /// Texels of one layer.
    pub layer_texels: u64,
    /// Texels placements take, each slot-aligned.
    pub live_texels: u64,
    /// Texels reserved for demand not yet placed.
    pub held_texels: u64,
    /// Usable layers with no placement and no held room.
    pub free_whole_layers: u32,
    /// Free texels in the usable layers, held room left out.
    pub band_headroom_texels: u64,
}

/// A pool knows items, not blocks: a lightmap pool item is a block id, and a
/// mask pool item is one plane of one block, so a block's two planes are told
/// apart everywhere a placement is. Absent planes have no item.
///
/// A pool with layers carries `layers() + 1` array layers: the last is the
/// spare a repack stages moves through, never a second pool. `layers()`
/// never passes the device limit the model was built with.
#[derive(Debug)]
pub struct PoolState {
    kind: PoolKind,
    edge: u32,
    alignment: u32,
    /// True extents by item, `(0, 0)` for a plane the block does not store;
    /// allocations round each up to `alignment`.
    extents: Vec<(u32, u32)>,
    /// Every item this pool can hold, ascending.
    items: Vec<u32>,
    slots: Gated<Option<Slot>>,
    pub(super) resident: Vec<u32>,
    /// Index into `resident`, [`NOT_RESIDENT`] when absent.
    resident_pos: Gated<u32>,
    pub(super) allocator: BlockPool,
    /// Allocated texels per allocator layer, for band headroom.
    used_texels: Vec<u64>,
    /// The tallest slot any item takes, for a search of rects by origin.
    tallest: u32,
    pub(super) room: DemandRoom,
    /// Wanted items with neither a place nor room, for the room a changed
    /// drain holds.
    pub(super) roomless: Roomless,
    /// Resident band blocks, farthest lead on top: the lightmap pool's only.
    pub(super) band: BandVictims,
    pub(super) layers: u32,
    /// Layers every item placed at once fills: no growth reserves past it.
    pub(super) all_resident_layers: u32,
    /// Usable layers the device can hold beside the spare. Growth never
    /// plans past it; a pair that would need it is deferred.
    pub(super) max_layers: u32,
    pub(super) texture_allocations: u32,
}

// A pool is never copied on the frame thread: a plan request lends it to the
// planning worker by reference count, and only the worker builds a scratch
// pool from it (`worker_copy`).
const _: () = {
    trait NotClone<Marker> {
        fn check() {}
    }
    impl<T: ?Sized> NotClone<()> for T {}
    struct IsClone;
    impl<T: Clone> NotClone<IsClone> for T {}
    // Ambiguous, so a compile error, once `PoolState: Clone`.
    #[allow(dead_code)]
    fn assert_pool_state_is_not_clone() {
        <PoolState as NotClone<_>>::check();
    }
};

impl PoolState {
    /// `None` for a zero-sized item or one larger than an `edge`² layer.
    pub(super) fn new(
        kind: PoolKind,
        demand: &PoolDemand,
        edge: u32,
        first_generation: u32,
        max_layers: u32,
    ) -> Option<Self> {
        let items = demand.items(kind);
        let count = match kind {
            PoolKind::Lightmap => demand.block_count(),
            PoolKind::Mask => demand.block_count() * 2,
        };
        let mut extents = vec![(0, 0); count];
        for &item in &items {
            extents[item as usize] = demand.item_extent(kind, item);
        }
        let alignment = demand.alignment();
        let present: Vec<(u32, u32)> = items.iter().map(|&i| extents[i as usize]).collect();
        let tallest = present
            .iter()
            .map(|&(_, height)| height.next_multiple_of(alignment))
            .max()
            .unwrap_or(0);
        let all_resident_layers = place_all_resident(&present, alignment, edge)?.layer_count;
        let layers = match all_resident_layers {
            0 => 0,
            // Floor of one layer: a nonzero pool with a bound of 0 still needs room
            // (see `first_generation_layers`).
            _ => first_generation.max(1).min(max_layers),
        };
        Some(Self {
            kind,
            edge,
            alignment,
            extents,
            items,
            slots: Gated::new(count, None),
            resident: Vec::new(),
            resident_pos: Gated::new(count, NOT_RESIDENT),
            allocator: BlockPool::new(edge, None),
            used_texels: Vec::new(),
            tallest,
            room: DemandRoom::new(count),
            roomless: Roomless::new(count),
            band: BandVictims::new(count),
            layers,
            all_resident_layers,
            max_layers,
            texture_allocations: u32::from(all_resident_layers > 0),
        })
    }

    pub fn kind(&self) -> PoolKind {
        self.kind
    }

    /// Usable layers of the model's generation; its texture has one more.
    /// While a growth holds the level through its swap, the model holds the
    /// grown count and the live textures the old one: this matches the live generation only with no
    /// growth pending. For the live count, see
    /// [`LightmapPoolModel::live_layers`].
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// Array index of the spare layer in the model's generation's texture,
    /// which is the live texture's only with no growth pending (see
    /// [`layers`](Self::layers)).
    pub fn spare_layer(&self) -> u32 {
        self.layers
    }

    /// Pool textures this pool has asked for: the first generation plus one
    /// per growth. A repack never adds one. None for a pool with nothing to
    /// hold.
    pub fn texture_allocations(&self) -> u32 {
        self.texture_allocations
    }

    /// The planning worker's own copy of this pool, to run a chain on. Only
    /// the worker calls it: the frame thread never copies a pool.
    pub(super) fn worker_copy(&self) -> Self {
        #[cfg(test)]
        super::worker_chain::count_pool_copy();
        Self {
            kind: self.kind,
            edge: self.edge,
            alignment: self.alignment,
            extents: self.extents.clone(),
            items: self.items.clone(),
            slots: self.slots.clone(),
            resident: self.resident.clone(),
            resident_pos: self.resident_pos.clone(),
            allocator: self.allocator.clone(),
            used_texels: self.used_texels.clone(),
            tallest: self.tallest,
            room: self.room.worker_copy(),
            roomless: self.roomless.clone(),
            band: self.band.clone(),
            layers: self.layers,
            all_resident_layers: self.all_resident_layers,
            max_layers: self.max_layers,
            texture_allocations: self.texture_allocations,
        }
    }

    /// This pool's shape with nothing placed, no room held and no item
    /// wanted: the standby a reset swaps in while the live pools are lent.
    /// Built with the model, never by a reset.
    pub(super) fn clean_twin(&self) -> Self {
        let count = self.slots.len();
        Self {
            kind: self.kind,
            edge: self.edge,
            alignment: self.alignment,
            extents: self.extents.clone(),
            items: self.items.clone(),
            slots: Gated::new(count, None),
            resident: Vec::new(),
            resident_pos: Gated::new(count, NOT_RESIDENT),
            allocator: self.allocator.emptied(),
            used_texels: Vec::new(),
            tallest: self.tallest,
            room: DemandRoom::new(count),
            roomless: Roomless::new(count),
            band: BandVictims::new(count),
            layers: self.layers,
            all_resident_layers: self.all_resident_layers,
            max_layers: self.max_layers,
            texture_allocations: self.texture_allocations,
        }
    }

    /// Nothing placed, no room held and no item wanted, in work
    /// proportional to the layers: every per-item value gated out and the
    /// allocator emptied, its owner ids running on. The layers, limits,
    /// textures and compaction gate stand. `in_place` keeps what the drain
    /// overwrites for [`undo_reset`](Self::undo_reset); returned is what
    /// the reset took out.
    pub(super) fn reset(&mut self, in_place: bool) -> PoolReset {
        self.slots.reset(in_place);
        self.resident_pos.reset(in_place);
        let emptied = self.allocator.emptied();
        PoolReset {
            resident: std::mem::take(&mut self.resident),
            used_texels: std::mem::take(&mut self.used_texels),
            allocator: std::mem::replace(&mut self.allocator, emptied),
            held_texels: self.room.reset(in_place),
            lists: self.roomless.reset(in_place),
            heap: self.band.reset(in_place),
        }
    }

    /// Undo of an in-place [`reset`](Self::reset), once the drain's later
    /// writes are undone. Work: the per-item values the drain wrote.
    pub(super) fn undo_reset(&mut self, taken: PoolReset) {
        self.slots.undo_reset();
        self.resident_pos.undo_reset();
        self.resident = taken.resident;
        self.used_texels = taken.used_texels;
        self.allocator = taken.allocator;
        self.room.undo_reset(taken.held_texels);
        self.roomless.undo_reset(taken.lists);
        self.band.undo_reset(taken.heap);
    }

    /// The drain after a reset: what it kept for its undo goes.
    pub(super) fn settle_reset(&mut self) {
        self.slots.settle();
        self.resident_pos.settle();
        self.room.settle();
        self.roomless.settle();
        self.band.settle();
    }

    /// Fit this reset standby to `live`'s generation: its layers, limits
    /// and textures, an empty allocator whose owner ids continue `live`'s,
    /// and its compaction gate, which stands. Work: the layers.
    pub(super) fn take_generation_from(&mut self, live: &PoolState) {
        self.allocator = live.allocator.emptied();
        self.layers = live.layers;
        self.all_resident_layers = live.all_resident_layers;
        self.max_layers = live.max_layers;
        self.texture_allocations = live.texture_allocations;
        self.room.compaction_spent = live.room.compaction_spent;
    }

    /// Allocator layers a reset empties: its work.
    #[cfg(test)]
    pub(super) fn emptied_layers(&self) -> u32 {
        self.allocator.layer_count() as u32
    }

    /// The tallest slot any item takes.
    pub(super) fn tallest(&self) -> u32 {
        self.tallest
    }

    /// Every item's placement, for a test's comparison.
    #[cfg(test)]
    pub(super) fn slots_vec(&self) -> Vec<Option<Slot>> {
        self.slots.to_vec()
    }

    /// Layers holding at least one item: one past the highest non-empty.
    pub fn occupied_layers(&self) -> u32 {
        self.allocator.extent() as u32
    }

    /// Resident items, in no particular order.
    pub fn resident_items(&self) -> &[u32] {
        &self.resident
    }

    pub(super) fn edge(&self) -> u32 {
        self.edge
    }

    pub(super) fn items(&self) -> &[u32] {
        &self.items
    }

    pub(super) fn slot(&self, item: u32) -> Option<Slot> {
        self.slots.get(item as usize)
    }

    pub(super) fn alloc_extent(&self, item: u32) -> (u32, u32) {
        let (width, height) = self.extents[item as usize];
        (
            width.next_multiple_of(self.alignment),
            height.next_multiple_of(self.alignment),
        )
    }

    /// First fit in the pool's layers, grown ones included. `cancel` is a
    /// planning worker's request flag, which the allocator checks before each
    /// layer, shelf and span: a dropped request's call finds no room.
    pub(super) fn allocate_in_layers(
        &mut self,
        width: u32,
        height: u32,
        cancel: Option<&AtomicBool>,
    ) -> Option<Slot> {
        self.allocator
            .allocate_within(width, height, Some(self.layers as usize), cancel)
    }

    pub(super) fn attach(&mut self, item: u32, slot: Slot) {
        let at = item as usize;
        debug_assert!(self.slots.get(at).is_none(), "item {item} placed twice");
        self.slots.set(at, Some(slot));
        self.resident_pos.set(at, self.resident.len() as u32);
        self.resident.push(item);
        let layer = slot.layer as usize;
        if layer >= self.used_texels.len() {
            self.used_texels.resize(layer + 1, 0);
        }
        self.used_texels[layer] += u64::from(slot.width) * u64::from(slot.height);
        self.sync_item(item);
    }

    /// Hold `slot`, already allocated, as `item`'s room.
    pub(super) fn hold_room(&mut self, item: u32, slot: Slot) {
        self.room.hold(item, slot);
        self.sync_item(item);
    }

    /// Let go of `item`'s room record, leaving the allocator alone.
    pub(super) fn take_room(&mut self, item: u32) -> Option<Slot> {
        let slot = self.room.take(item);
        self.sync_item(item);
        slot
    }

    /// Free `slot` in the allocator: room a roomless item may now take. On a
    /// planning worker the allocator checks `cancel` before each shelf and
    /// span: a dropped request's free stops there, the allocator untouched,
    /// and its scratch model is never landed.
    pub(super) fn free_slot(&mut self, slot: Slot, cancel: Option<&AtomicBool>) {
        if self.allocator.free_checked(slot, cancel).is_err() {
            assert!(
                refused_by_cancel(cancel),
                "a freed slot names its live allocation"
            );
            return;
        }
        self.roomless.note_freed();
    }

    /// Whether `item`'s block is a mandatory or visible target, as the model
    /// last set it.
    pub(super) fn set_wanted(&mut self, item: u32, wanted: bool) {
        self.roomless.set_wanted(item, wanted);
        self.sync_item(item);
    }

    /// `item`'s band lead, `None` when its block is no band target.
    pub(super) fn set_band_lead(&mut self, item: u32, lead: Option<u32>) {
        let resident = self.slot(item).is_some();
        self.band.set_lead(item, lead, resident);
    }

    fn sync_item(&mut self, item: u32) {
        self.band.sync(item, self.slot(item).is_some());
        let member = self.roomless.is_wanted(item)
            && self.slot(item).is_none()
            && self.room.slot(item).is_none();
        self.roomless.sync(item, member);
    }

    pub(super) fn detach(&mut self, item: u32) -> Slot {
        let at = item as usize;
        let slot = self.slots.get(at).expect("detach a resident item");
        self.slots.set(at, None);
        let pos = self.resident_pos.get(at) as usize;
        self.resident.swap_remove(pos);
        if let Some(&moved) = self.resident.get(pos) {
            self.resident_pos.set(moved as usize, pos as u32);
        }
        self.resident_pos.set(at, NOT_RESIDENT);
        self.used_texels[slot.layer as usize] -= u64::from(slot.width) * u64::from(slot.height);
        self.sync_item(item);
        slot
    }

    /// Move resident `item`'s placement to `slot` and return the one it held,
    /// leaving the allocator alone: a compaction's hop, or its undo.
    pub(super) fn repoint(&mut self, item: u32, slot: Slot) -> Slot {
        let previous = self.slot(item).expect("repoint a resident item");
        self.slots.set(item as usize, Some(slot));
        self.used_texels[previous.layer as usize] -=
            u64::from(previous.width) * u64::from(previous.height);
        let layer = slot.layer as usize;
        if layer >= self.used_texels.len() {
            self.used_texels.resize(layer + 1, 0);
        }
        self.used_texels[layer] += u64::from(slot.width) * u64::from(slot.height);
        previous
    }

    /// Placed texels per allocator layer, trailing empty layers left out.
    #[cfg(test)]
    pub(super) fn used_texels(&self) -> Vec<u64> {
        let used = self.used_texels.iter().rposition(|&texels| texels > 0);
        self.used_texels[..used.map_or(0, |last| last + 1)].to_vec()
    }

    /// What the pool's first `layers` hold now, in texels of its `edge`²
    /// layers: placements slot-aligned, room held for demand, and the free
    /// room either leaves. The spare layer is never counted. Callers pass the
    /// live generation's layers
    /// ([`LightmapPoolModel::occupancy`](super::LightmapPoolModel::occupancy)):
    /// a growing pool's layers past them have no texture yet.
    pub(super) fn occupancy(&self, layers: u32) -> PoolOccupancy {
        let mut occupancy = PoolOccupancy {
            layer_texels: u64::from(self.edge) * u64::from(self.edge),
            band_headroom_texels: self.band_headroom_texels(layers),
            ..PoolOccupancy::default()
        };
        for layer in 0..layers as usize {
            let used = self.used_texels.get(layer).copied().unwrap_or(0);
            let held = self.room.held_texels_in(layer);
            occupancy.live_texels += used;
            occupancy.held_texels += held;
            occupancy.free_whole_layers += u32::from(used == 0 && held == 0);
        }
        occupancy
    }

    /// Texels free in the pool, reserved room left out. A reserved pair the
    /// controller holds in hand is charged here and not again there: the
    /// plan's `room_reserved` tells it which. While a repack spreads, a
    /// layer can hold both a block not yet copied out and room reserved in
    /// the finished layout; such a layer counts as full. Over the first
    /// `layers`: a growing pool's live generation's.
    fn band_headroom_texels(&self, layers: u32) -> u64 {
        let layer_texels = u64::from(self.edge) * u64::from(self.edge);
        (0..layers as usize)
            .map(|layer| {
                let used = self.used_texels.get(layer).copied().unwrap_or(0);
                layer_texels.saturating_sub(used + self.room.held_texels_in(layer))
            })
            .sum()
    }

    /// The pool as its first `layers` stand: the live generation's.
    pub(super) fn report(
        &self,
        layers: u32,
        repacked: bool,
        grew: bool,
        retiring: bool,
    ) -> PoolReport {
        PoolReport {
            layers,
            band_headroom_texels: self.band_headroom_texels(layers),
            repacked,
            grew,
            retiring,
        }
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> Vec<usize> {
        let mut capacities = vec![self.resident.capacity(), self.used_texels.capacity()];
        capacities.extend(self.room.capacities());
        capacities.extend(self.roomless.capacities());
        capacities.extend(self.band.capacities());
        capacities
    }
}

/// What a pool's [`PoolState::reset`] took out, kept through its drain for
/// the undo of a reset in place.
#[derive(Debug)]
pub(super) struct PoolReset {
    resident: Vec<u32>,
    used_texels: Vec<u64>,
    allocator: BlockPool,
    held_texels: Vec<u64>,
    lists: RoomlessLists,
    heap: Vec<u32>,
}

/// Both pools, for a model of `demand`. `None` as [`PoolState::new`].
pub(super) fn new_pools(
    demand: &PoolDemand,
    edge: u32,
    first_generation: PerPool<u32>,
    max_layers: u32,
) -> Option<PerPool<PoolState>> {
    let pool = |kind| PoolState::new(kind, demand, edge, first_generation[kind], max_layers);
    Some(PerPool {
        lightmap: pool(PoolKind::Lightmap)?,
        mask: pool(PoolKind::Mask)?,
    })
}
