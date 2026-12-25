// The planning worker's side of a shrink: a pool's residents packed from scratch into fewer layers.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// Mandatory and visible residents must all fit, or the shrink does not begin.
// Then the room held for targets whose pairs are to come, then band blocks,
// nearest lead first, each whole or not at all. The layout is the next
// generation's whole model: allocator, slots, room, waiting targets and band
// order, as the live pool's stand while the level is held for it. The frame
// thread takes it as it is and walks nothing the worker walked.

use postretro_level_format::lightmap_pool::PoolKind;

use super::LightmapPoolModel;
use super::pool_state::PoolState;
use super::table_mirror::TableMirror;

/// A pool's next generation and its second block table, as the model tracks
/// them.
#[derive(Debug)]
pub(super) struct NextGeneration {
    pub(super) pool: PoolState,
    /// The second table as the GPU holds it after the last committed drain.
    pub(super) table: TableMirror,
    /// Blocks to copy, each with an entry to write: at first every resident
    /// one, those with no half in the pool included; then each installed
    /// before the generation arrives. A slice passes over one that has left.
    pub(super) queue: Vec<u32>,
    /// The drain that last wrote each block's entry in the second table.
    pub(super) written: Vec<u64>,
}

/// What the worker planned for a shrink.
#[derive(Debug)]
pub(super) struct ShrinkLayout {
    pub(super) kind: PoolKind,
    pub(super) to_layers: u32,
    /// `None` when the mandatory and visible residents do not fit.
    pub(super) next: Option<Box<NextGeneration>>,
    /// Resident band blocks with no place in it, nearest lead first.
    pub(super) left_out: Vec<u32>,
    /// Of those, the farthest, already evicted for it (`shrink`).
    pub(super) evicted: usize,
    /// Items whose held room has no place in it.
    pub(super) room_lost: Vec<u32>,
}

impl LightmapPoolModel {
    /// Lay `kind`'s pool out in `to_layers`. `None` when the request was
    /// dropped: the worker checks before each item it reads, sorts or places.
    pub(super) fn lay_out_shrink(&self, kind: PoolKind, to_layers: u32) -> Option<ShrinkLayout> {
        let live = &self.pools[kind];
        let mut pool = live.clean_twin();
        pool.layers = to_layers;
        let mut layout = ShrinkLayout {
            kind,
            to_layers,
            next: None,
            left_out: Vec::new(),
            evicted: 0,
            room_lost: Vec::new(),
        };
        let (mut keep, mut held, mut waiting, mut band) = (vec![], vec![], vec![], vec![]);
        for &item in live.items() {
            if self.cancelled_before_step() {
                return None;
            }
            let block = kind.block_of(item);
            let resident = live.slot(item).is_some();
            if self.is_never_refused(block) {
                pool.set_wanted(item, true);
                match (resident, live.room.slot(item).is_some()) {
                    (true, _) => keep.push(item),
                    (_, true) => held.push(item),
                    _ => waiting.push(item),
                }
                continue;
            }
            let Some(target) = self.target(block) else {
                continue;
            };
            if kind == PoolKind::Lightmap {
                pool.set_band_lead(item, Some(target.lead));
            }
            // A block's planes are neighbours in the item order.
            if resident && band.last() != Some(&(target.lead, block)) {
                band.push((target.lead, block));
            }
        }
        let cancel = self.plan_state.cancel.as_deref();
        let sorted = self.sort_tallest_first_checked(kind, &mut keep)
            && self.sort_tallest_first_checked(kind, &mut held)
            && self.sort_checked(&mut band, |entry| entry);
        if !sorted {
            return None;
        }
        for &item in &keep {
            if self.cancelled_before_step() {
                return None;
            }
            let (width, height) = pool.alloc_extent(item);
            let Some(slot) = pool.allocate_in_layers(width, height, cancel) else {
                // A dropped request's allocation finds no room either.
                return (!self.cancelled()).then_some(layout);
            };
            pool.attach(item, slot);
        }
        for &item in &held {
            if self.cancelled_before_step() {
                return None;
            }
            let (width, height) = pool.alloc_extent(item);
            match pool.allocate_in_layers(width, height, cancel) {
                Some(slot) => pool.hold_room(item, slot),
                None => layout.room_lost.push(item),
            }
        }
        for &(_, block) in &band {
            if self.cancelled_before_step() {
                return None;
            }
            if !self.seat_whole(&mut pool, kind, block) {
                layout.left_out.push(block);
            }
        }
        // The rest found no room, tallest first: the swap retries them a
        // bounded number at a time, and need not sort them.
        waiting.extend_from_slice(&layout.room_lost);
        if !self.sort_tallest_first_checked(kind, &mut waiting) {
            return None;
        }
        for &item in &waiting {
            pool.roomless.mark_tried(item);
        }
        let blocks = self.block_count() as usize;
        layout.next = Some(Box::new(NextGeneration {
            pool,
            table: TableMirror::new(blocks),
            queue: self.resident_blocks().to_vec(),
            written: vec![0; blocks],
        }));
        Some(layout)
    }

    /// Place every half `block` has in `kind`, or none.
    fn seat_whole(&self, pool: &mut PoolState, kind: PoolKind, block: u32) -> bool {
        let cancel = self.plan_state.cancel.as_deref();
        let halves = || self.halves(block).filter(|&(half, _)| half == kind);
        for (_, item) in halves() {
            let (width, height) = pool.alloc_extent(item);
            match pool.allocate_in_layers(width, height, cancel) {
                Some(slot) => pool.attach(item, slot),
                None => {
                    for (_, placed) in halves().take_while(|&(_, placed)| placed != item) {
                        let slot = pool.detach(placed);
                        pool.free_slot(slot, cancel);
                    }
                    return false;
                }
            }
        }
        true
    }
}
