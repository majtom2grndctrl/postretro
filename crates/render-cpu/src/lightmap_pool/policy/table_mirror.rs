// The block table as the GPU holds it after the last committed drain: each entry's addresses, the resident entries in write order, and their rects by origin.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// Each drain's table writes reach the mirror at the next drain's start,
// once that drain committed; an aborted drain clears its plan and writes
// nothing. A from-empty reset leaves every resident entry addressing its own
// texels: they are its old entries. Resident entries are listed by write,
// oldest first, so the old ones are the list's front, and a later reset folds
// the entries an earlier one left into its own in constant work. The rects by
// origin find each old entry a new pair's upload takes.

use std::collections::BTreeSet;

use postretro_level_format::lightmap_pool::{PerPool, PoolKind, mask_item};

use super::gated::count_fill;
use super::pool_state::PoolState;
use super::{BlockAddresses, BlockPlacement, BlockTableEntry, MaskAddresses, TableWrite};

/// Ends the write list, and marks an entry in none.
const NIL: u32 = u32::MAX;

/// What clearing one old entry took out of the mirror, for its undo: the
/// entry before it in write order, its addresses and the epoch it was
/// written in.
#[derive(Debug, Clone, Copy)]
pub(super) struct ClearedOld {
    prev: u32,
    addresses: BlockAddresses,
    epoch: u32,
}

/// A rect: array layer, origin, extent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub(super) struct TableMirror {
    /// Each block's addresses on the GPU, `None` while its entry is not
    /// resident.
    addresses: Vec<Option<BlockAddresses>>,
    /// The reset epoch of the drain that last wrote each entry.
    epoch: Vec<u32>,
    prev: Vec<u32>,
    next: Vec<u32>,
    head: u32,
    tail: u32,
    /// Resident entries.
    resident: usize,
    /// Resident entries written before the live epoch: the old ones.
    old: usize,
    /// Each pool's resident rects per array layer, the spare included, by
    /// origin row then column, with the item each holds.
    by_origin: PerPool<Vec<BTreeSet<(u32, u32, u32)>>>,
}

impl TableMirror {
    /// Every entry non-resident, as the table starts. Built once, with the
    /// frame thread's model.
    pub(super) fn new(blocks: usize) -> Self {
        count_fill(blocks);
        Self {
            addresses: vec![None; blocks],
            epoch: vec![0; blocks],
            prev: vec![NIL; blocks],
            next: vec![NIL; blocks],
            head: NIL,
            tail: NIL,
            resident: 0,
            old: 0,
            by_origin: PerPool::default(),
        }
    }

    /// Old entries left to clear.
    pub(super) fn old(&self) -> usize {
        self.old
    }

    /// A reset: every resident entry is old from now on. Returns the old
    /// count it replaces, for the reset's undo.
    pub(super) fn begin_reset(&mut self) -> usize {
        std::mem::replace(&mut self.old, self.resident)
    }

    pub(super) fn undo_reset(&mut self, old: usize) {
        self.old = old;
    }

    /// `block`'s addresses on the GPU.
    pub(super) fn addresses(&self, block: u32) -> Option<BlockAddresses> {
        self.addresses[block as usize]
    }

    /// The epoch `block`'s entry was last written in.
    pub(super) fn written_in(&self, block: u32) -> u32 {
        self.epoch[block as usize]
    }

    /// A committed write, in the live epoch `epoch`. Work: a constant and a
    /// logarithmic update per rect, returned.
    pub(super) fn apply(
        &mut self,
        write: &TableWrite,
        epoch: u32,
        pools: &PerPool<PoolState>,
    ) -> usize {
        let block = write.index - 1;
        let at = block as usize;
        let mut work = 1;
        if let Some(addresses) = self.addresses[at] {
            self.unlink(block);
            for (kind, item, rect) in rects(block, addresses, pools) {
                self.by_origin[kind][rect.layer as usize].remove(&(rect.y, rect.x, item));
                work += 1;
            }
            if self.epoch[at] < epoch {
                self.old -= 1;
            }
        }
        let addresses = match write.entry {
            BlockTableEntry::Resident { addresses, .. } => Some(addresses),
            _ => None,
        };
        if let Some(addresses) = addresses {
            self.push_back(block);
            for (kind, item, rect) in rects(block, addresses, pools) {
                let layers = &mut self.by_origin[kind];
                if rect.layer as usize >= layers.len() {
                    layers.resize_with(rect.layer as usize + 1, BTreeSet::new);
                }
                layers[rect.layer as usize].insert((rect.y, rect.x, item));
                work += 1;
            }
        }
        self.addresses[at] = addresses;
        self.epoch[at] = epoch;
        work
    }

    /// The oldest old entry after `after` in write order, `None` for the
    /// list's head: an old entry a drain's clearing has yet to reach.
    pub(super) fn next_old(&self, after: Option<u32>, epoch: u32) -> Option<u32> {
        let at = match after {
            None => self.head,
            Some(block) => self.next[block as usize],
        };
        (at != NIL && self.epoch[at as usize] < epoch).then_some(at)
    }

    /// Clear `block`'s old entry now, in the live epoch `epoch`: what its
    /// non-resident write will make true on the GPU. Returns what an undo
    /// restores. Work: a constant and a logarithmic update per rect.
    pub(super) fn clear_old(
        &mut self,
        block: u32,
        epoch: u32,
        pools: &PerPool<PoolState>,
    ) -> ClearedOld {
        let at = block as usize;
        let addresses = self.addresses[at].expect("an old entry is resident");
        let cleared = ClearedOld {
            prev: self.prev[at],
            addresses,
            epoch: self.epoch[at],
        };
        self.unlink(block);
        for (kind, item, rect) in rects(block, addresses, pools) {
            self.by_origin[kind][rect.layer as usize].remove(&(rect.y, rect.x, item));
        }
        self.old -= 1;
        self.addresses[at] = None;
        self.epoch[at] = epoch;
        cleared
    }

    /// Undo of [`Self::clear_old`]: `block`'s old entry back where it stood
    /// in write order, its rects indexed again. Undone newest-first, so the
    /// entry before it is where it was.
    pub(super) fn restore_old(
        &mut self,
        block: u32,
        cleared: ClearedOld,
        pools: &PerPool<PoolState>,
    ) {
        let at = block as usize;
        let next = match cleared.prev {
            NIL => self.head,
            prev => self.next[prev as usize],
        };
        self.prev[at] = cleared.prev;
        self.next[at] = next;
        match cleared.prev {
            NIL => self.head = block,
            prev => self.next[prev as usize] = block,
        }
        match next {
            NIL => self.tail = block,
            next => self.prev[next as usize] = block,
        }
        self.resident += 1;
        self.old += 1;
        for (kind, item, rect) in rects(block, cleared.addresses, pools) {
            self.by_origin[kind][rect.layer as usize].insert((rect.y, rect.x, item));
        }
        self.addresses[at] = Some(cleared.addresses);
        self.epoch[at] = cleared.epoch;
    }

    /// Every block whose old entry has a rect in `kind`'s pool overlapping
    /// `rect`, into `found`. Resident entries address disjoint rects. Work:
    /// the distinct origin rows within the tallest slot above `rect` and
    /// across it, a logarithmic search in each, returned.
    pub(super) fn old_overlapping(
        &self,
        kind: PoolKind,
        rect: Rect,
        epoch: u32,
        pools: &PerPool<PoolState>,
        found: &mut Vec<u32>,
    ) -> usize {
        let Some(origins) = self.by_origin[kind].get(rect.layer as usize) else {
            return 0;
        };
        let (x0, x1) = (rect.x, rect.x + rect.width);
        let y1 = rect.y + rect.height;
        let mut y = rect.y.saturating_sub(pools[kind].tallest());
        let mut work = 0;
        while let Some(&(row, _, _)) = origins.range((y, 0, 0)..(y1, 0, 0)).next() {
            work += 1;
            // The one origin at or left of `x0` in this row may reach into
            // the rect; disjoint rects in one row leave none before it that
            // does.
            let left = origins.range((row, 0, 0)..=(row, x0, u32::MAX)).next_back();
            let right = origins.range((row, x0 + 1, 0)..(row, x1, 0));
            for &(_, x, item) in left.into_iter().chain(right) {
                work += 1;
                let block = kind.block_of(item);
                let (width, height) = pools[kind].alloc_extent(item);
                if x < x1
                    && x0 < x + width
                    && rect.y < row + height
                    && self.epoch[block as usize] < epoch
                {
                    found.push(block);
                }
            }
            y = row + 1;
        }
        work
    }

    fn push_back(&mut self, block: u32) {
        let at = block as usize;
        self.prev[at] = self.tail;
        self.next[at] = NIL;
        match self.tail {
            NIL => self.head = block,
            tail => self.next[tail as usize] = block,
        }
        self.tail = block;
        self.resident += 1;
    }

    fn unlink(&mut self, block: u32) {
        let at = block as usize;
        let (prev, next) = (self.prev[at], self.next[at]);
        match prev {
            NIL => self.head = next,
            prev => self.next[prev as usize] = next,
        }
        match next {
            NIL => self.tail = prev,
            next => self.prev[next as usize] = prev,
        }
        self.prev[at] = NIL;
        self.next[at] = NIL;
        self.resident -= 1;
    }
}

/// The rects `addresses` names for `block`, per pool, with each item.
fn rects(
    block: u32,
    addresses: BlockAddresses,
    pools: &PerPool<PoolState>,
) -> impl Iterator<Item = (PoolKind, u32, Rect)> + '_ {
    let planes = match addresses.masks {
        MaskAddresses::Planes(planes) => planes,
        MaskAddresses::NoPool => [None, None],
    };
    let halves = [
        Some((PoolKind::Lightmap, block, addresses.lightmap)),
        planes[0].map(|at| (PoolKind::Mask, mask_item(block, 0), at)),
        planes[1].map(|at| (PoolKind::Mask, mask_item(block, 1), at)),
    ];
    halves.into_iter().flatten().map(move |(kind, item, at)| {
        let BlockPlacement { layer, x, y } = at;
        let (width, height) = pools[kind].alloc_extent(item);
        (
            kind,
            item,
            Rect {
                layer,
                x,
                y,
                width,
                height,
            },
        )
    })
}
