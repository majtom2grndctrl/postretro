// A shrink's copies and its second block table: a bounded slice of blocks a drain, and the entries that address them.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// The level is held from the layout to the swap, so a block's rects in both
// generations are its own until every slice has landed. A block evicted for
// the layout, before there was a next generation, is passed over.
//
// An entry of the second table is written by the job that copies its block's
// texels. So once the last slice lands, the second table names exactly the
// live one's blocks.

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::BlockPlacement;
use super::plan::TableWrite;
use super::{JournalOp, LightmapPoolModel, PoolShrink, placement_of};

/// A rect copied from a shrinking pool's live generation into the one replacing
/// it, at its slot-aligned extent, so every edge stays BC-aligned and divides
/// by the direction texel scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenerationCopy {
    /// In the live generation.
    pub src: BlockPlacement,
    /// In the one replacing it.
    pub dst: BlockPlacement,
    pub width: u32,
    pub height: u32,
}

/// One drain's part of a shrink's copy, one job. Its copies read the live
/// generation and write the next. No two overlap, so they run in any order.
#[cfg_attr(test, derive(Clone))]
#[derive(Debug)]
pub struct ShrinkSlice {
    pub shrink: PoolShrink,
    /// Both halves of a two-plane mask block sit in one slice.
    pub copies: Vec<GenerationCopy>,
    /// The copied blocks' entries in the second table, written with their
    /// texels.
    pub entries: Vec<TableWrite>,
    /// The last slice: once it is submitted the next generation and the second
    /// table are live, and the old ones retire behind it.
    pub swap: bool,
}

impl LightmapPoolModel {
    /// The drain's slice of the open shrink, once its generation has arrived:
    /// the next blocks of the queue, a repack's count of copies at most. Work:
    /// the blocks it passes, each passed once.
    pub(super) fn slice_shrink(&mut self) {
        let count = self.repack_copies_this_drain();
        let Some(open) = &self.resize.shrink else {
            return;
        };
        if !open.arrived || open.swap_asked || count == 0 {
            return;
        }
        let (kind, previous) = (open.kind, open.copied);
        let mut slice = ShrinkSlice {
            shrink: open.shrink,
            copies: Vec::new(),
            entries: Vec::new(),
            swap: false,
        };
        let mut left = count;
        let mut at = previous;
        while let Some(&block) = self.open_shrink().next.queue.get(at) {
            if self.is_resident(block) {
                let halves = || self.halves(block).filter(|&(half, _)| half == kind);
                // A block with nothing in the pool still takes an entry.
                let cost = halves().count().max(1);
                // One that a whole drain's count cannot hold goes alone.
                let alone = slice.entries.is_empty() && count == self.copies_per_drain;
                if cost > left && !alone {
                    break;
                }
                for (_, item) in halves() {
                    slice.copies.extend(self.generation_copy(kind, item));
                }
                slice.entries.push(self.next_table_write(block));
                left = left.saturating_sub(cost);
            }
            at += 1;
        }
        let open = self.open_shrink();
        slice.swap = at == open.next.queue.len();
        if at == previous && !slice.swap {
            // What the running level's drain left holds no whole block.
            return;
        }
        open.copied = at;
        open.swap_asked = slice.swap;
        self.plan.pools[kind].shrink_slice = Some(slice);
        self.journal.push(JournalOp::ShrinkSlice { previous });
    }

    /// The copy of `item` from its live rect to its next one.
    fn generation_copy(&self, kind: PoolKind, item: u32) -> Option<GenerationCopy> {
        let from = self.pools[kind].slot(item)?;
        let to = self.resize.next_of(kind)?.slot(item)?;
        Some(GenerationCopy {
            src: placement_of(from),
            dst: placement_of(to),
            width: from.width,
            height: from.height,
        })
    }

    /// `block`'s entry in the second table: its address in the next generation
    /// of the shrinking pool, and in the live one of the other.
    fn next_table_write(&self, block: u32) -> TableWrite {
        let slot = |kind: PoolKind, item: u32| {
            self.resize
                .next_of(kind)
                .unwrap_or(&self.pools[kind])
                .slot(item)
        };
        TableWrite {
            index: block + 1,
            entry: self.entry_of(block, self.addresses_in(block, slot)),
        }
    }

    /// Whether the last drain wrote `block`'s entry in the table now live.
    pub(super) fn wrote_entry(&self, block: u32) -> bool {
        let index = block + 1;
        match self.resize.next_table_live {
            true => self.plan.next_writes().any(|write| write.index == index),
            false => self
                .plan
                .table_writes
                .binary_search_by_key(&index, |write| write.index)
                .is_ok(),
        }
    }

    /// Undo of [`JournalOp::ShrinkSlice`].
    pub(super) fn rewind_shrink(&mut self, previous: usize) {
        let open = self.open_shrink();
        open.copied = previous;
        open.swap_asked = false;
        let kind = open.kind;
        self.plan.pools[kind].shrink_slice = None;
    }
}
