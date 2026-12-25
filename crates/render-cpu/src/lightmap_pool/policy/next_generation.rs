// The two generations a pool keeps in step while it shrinks: every place, free and held rect goes to both.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// A shrink packs its pool's residents from scratch, so a block sits at one
// address in the live generation and at another in the next. Until the swap
// the pool has a second allocator and a second set of slots, and both hold the
// same items: the same residents, the same room. An item takes a rect in both
// or in neither, so a pair whose half fits only one of them is short there.
// Each change is journaled for its generation, so an undo reaches both.

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::pool_state::PoolState;
use super::resize::ResizeState;
use super::shared::Shared;
use super::{JournalOp, LightmapPoolModel, Slot};

/// Which of a pool's generations a change is to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Generation {
    Live,
    /// The smaller one a shrink copies into.
    Next,
}

/// Rects allocated for one item: in the live generation, and in the next
/// while its pool shrinks.
#[derive(Debug, Clone, Copy)]
pub(super) struct Seat {
    live: Slot,
    next: Option<Slot>,
}

/// `kind`'s pool in `generation`. Takes the fields apart so a caller can
/// still read the cancel flag.
pub(super) fn pool_in<'a>(
    pools: &'a mut Shared<PerPool<PoolState>>,
    resize: &'a mut ResizeState,
    generation: Generation,
    kind: PoolKind,
) -> &'a mut PoolState {
    match generation {
        Generation::Live => &mut pools[kind],
        Generation::Next => resize
            .next_pool(kind)
            .expect("a change to the next generation is made while its pool shrinks"),
    }
}

impl LightmapPoolModel {
    /// Rects for `item` in every generation of `kind`'s pool, or none. The
    /// next one, the smaller, is asked first.
    pub(super) fn allocate_seat(&mut self, kind: PoolKind, item: u32) -> Option<Seat> {
        let cancel = self.plan_state.cancel.as_deref();
        let live = &mut self.pools[kind];
        let (width, height) = live.alloc_extent(item);
        let Some(next) = self.resize.next_pool(kind) else {
            let live = live.allocate_in_layers(width, height, cancel)?;
            return Some(Seat { live, next: None });
        };
        let in_next = next.allocate_in_layers(width, height, cancel)?;
        let Some(in_live) = live.allocate_in_layers(width, height, cancel) else {
            // Never seated, so no free a waiting item could take.
            next.allocator
                .free(in_next)
                .expect("the rect was allocated above");
            return None;
        };
        Some(Seat {
            live: in_live,
            next: Some(in_next),
        })
    }

    /// Place `item` at `seat`.
    pub(super) fn place_seat(&mut self, kind: PoolKind, item: u32, seat: Seat) {
        self.place(kind, item, seat.live);
        if let Some(slot) = seat.next {
            self.place_in(Generation::Next, kind, item, slot);
        }
    }

    /// Hold `seat` as `item`'s room.
    pub(super) fn reserve_seat(&mut self, kind: PoolKind, item: u32, seat: Seat) {
        self.reserve(kind, item, seat.live);
        if let Some(slot) = seat.next {
            self.reserve_in(Generation::Next, kind, item, slot);
        }
    }

    /// The generations of `kind`'s pool: the live one, then the next while
    /// it shrinks.
    pub(super) fn generations(&self, kind: PoolKind) -> impl Iterator<Item = Generation> + use<> {
        let next = self.resize.shrinks(kind).then_some(Generation::Next);
        [Some(Generation::Live), next].into_iter().flatten()
    }

    pub(super) fn place_in(
        &mut self,
        generation: Generation,
        kind: PoolKind,
        item: u32,
        slot: Slot,
    ) {
        self.touch(kind.block_of(item));
        let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
        let tried = pool.roomless.tried_stamp(item);
        pool.attach(item, slot);
        self.journal.push(JournalOp::Place {
            generation,
            kind,
            item,
            slot,
            tried,
        });
    }

    pub(super) fn reserve_in(
        &mut self,
        generation: Generation,
        kind: PoolKind,
        item: u32,
        slot: Slot,
    ) {
        self.touch(kind.block_of(item));
        let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
        let tried = pool.roomless.tried_stamp(item);
        pool.hold_room(item, slot);
        self.journal.push(JournalOp::Reserve {
            generation,
            kind,
            item,
            slot,
            tried,
        });
    }

    /// `item` found no room: it waits for a free, in every generation.
    pub(super) fn mark_tried(&mut self, kind: PoolKind, item: u32) {
        self.pools[kind].roomless.mark_tried(item);
        if let Some(next) = self.resize.next_pool(kind) {
            next.roomless.mark_tried(item);
        }
    }
}
