// A shrink's copies and its second block table: a bounded slice of blocks a drain, and the entries that address them.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)
//
// A slice names each block by its id and reads where it sits when the drain
// is planned, in both generations, after the drain's own frees and places.
// Jobs land in the order drains asked for them. So the live rect a slice
// reads still holds that block when the copy runs: whatever takes the rect is
// uploaded by a later drain's job. The next rect it writes is that block's
// too: whatever held it before was evicted, and gets no copy. A block evicted
// before its turn is passed over, and one installed since the generation
// arrived is already in it, by its own second write.
//
// An entry of the second table is written with its block's texels, by the
// slice's job or the install's. An eviction blanks it. So once the last slice
// lands, the second table names exactly the live one's blocks.

use postretro_level_format::lightmap_pool::PoolKind;

use super::plan::TableWrite;
use super::{GenerationCopy, JournalOp, LightmapPoolModel, PoolShrink, placement_of};

/// One drain's part of a shrink's copy, one job, after the drain's own. Its
/// copies read the live generation and write the next. No two overlap, nor
/// does one overlap the drain's second writes, so they run in any order.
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
    /// The drain's part of the open shrink, its pairs and evictions final.
    /// Blocks installed before the generation arrives join the queue.
    pub(super) fn copy_shrink(&mut self) {
        let Some(open) = &mut self.resize.shrink else {
            return;
        };
        if !open.arrived {
            let previous = open.next.queue.len();
            let installed = self.plan.uploads.iter().map(|upload| upload.block);
            open.next.queue.extend(installed);
            if open.next.queue.len() > previous {
                self.journal.push(JournalOp::QueueShrinkCopies { previous });
            }
            return;
        }
        self.rebuild_next_table_writes();
        self.slice_shrink();
    }

    /// The next blocks of the queue, a repack's count of copies at most. Work:
    /// the blocks it passes, each passed once, those evicted since among them.
    fn slice_shrink(&mut self) {
        let count = self.repack_copies_this_drain();
        let Some(open) = &self.resize.shrink else {
            return;
        };
        if open.swap_asked || count == 0 {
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
            if self.is_resident(block) && !self.in_next_table(block) {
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
                self.mark_in_next_table(block);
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
    pub(super) fn generation_copy(&self, kind: PoolKind, item: u32) -> Option<GenerationCopy> {
        let from = self.pools[kind].slot(item)?;
        let to = self.resize.next_of(kind)?.slot(item)?;
        Some(GenerationCopy {
            src: placement_of(from),
            dst: placement_of(to),
            width: from.width,
            height: from.height,
        })
    }

    /// The drain's own writes to the second table, once it exists: its
    /// installs, whose second writes land in the same job, and the blocks that
    /// left. A block evicted before its copy has no entry to blank; the write
    /// changes nothing.
    pub(super) fn rebuild_next_table_writes(&mut self) {
        self.plan.next_table_writes.clear();
        if !self.resize.shrink.as_ref().is_some_and(|open| open.arrived) {
            return;
        }
        for at in 0..self.plan.uploads.len() {
            let block = self.plan.uploads[at].block;
            let write = self.next_table_write(block);
            self.plan.next_table_writes.push(write);
            self.mark_in_next_table(block);
        }
        for touched in &self.touched {
            if touched.start[0].is_some() && !self.is_resident(touched.block) {
                self.plan.next_table_writes.push(TableWrite {
                    index: touched.block + 1,
                    entry: self.entry_of(touched.block, None),
                });
            }
        }
        self.plan
            .next_table_writes
            .sort_unstable_by_key(|write| write.index);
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

    /// Whether the second table names `block`, or a write already asked for
    /// makes it. An aborted drain's marks name a drain that never was.
    fn in_next_table(&self, block: u32) -> bool {
        self.resize.shrink.as_ref().is_some_and(|open| {
            open.next.written[block as usize] == self.drain
                || open.next.table.addresses(block).is_some()
        })
    }

    fn mark_in_next_table(&mut self, block: u32) {
        let drain = self.drain;
        self.open_shrink().next.written[block as usize] = drain;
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

    /// Undo of [`JournalOp::QueueShrinkCopies`].
    pub(super) fn unqueue_shrink_copies(&mut self, previous: usize) {
        self.open_shrink().next.queue.truncate(previous);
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
