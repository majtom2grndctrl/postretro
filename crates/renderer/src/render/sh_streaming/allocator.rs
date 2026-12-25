//! Deterministic CPU mirrors for renderer-owned streamed SH pool ranges.

use std::collections::BTreeMap;

use postretro_level_format::sh_pool_size::reserved_tile_f16;

use super::ShResidencyDrainError;
use super::free_ranges::FreeRanges;

mod row_move;

pub(super) use row_move::SparseRowMove;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) struct PoolRange {
    pub(in crate::render) start: u32,
    pub(in crate::render) len: u32,
}

impl PoolRange {
    /// One past its last unit; zero for an empty range, which holds none.
    pub(in crate::render) const fn end(self) -> u32 {
        self.start.saturating_add(self.len)
    }
}

/// First-fit allocation is deliberately deterministic: residency policy never
/// observes addresses, but deterministic reuse makes stale-address regressions
/// reproducible in CPU tests.
#[derive(Debug, Clone, Default)]
pub(in crate::render) struct FirstFitRanges {
    /// The address high-water: the end of the highest live range, or of a
    /// reserved sentinel. No free range ends here: a range coming back at
    /// the top lowers it instead, so a pool's room check never counts
    /// addresses nothing holds.
    pub(in crate::render) capacity: u32,
    /// Indexed, so first fit costs one descent however fragmented the pool
    /// is (`free_ranges.rs`).
    free: FreeRanges,
    /// A range has come back since this pool was empty. Until then every
    /// allocation extended the high-water, so no hole exists. An undo is no
    /// release: it restores the pool exactly.
    released: bool,
    /// Units allocations hold now: what the pool's live row and high-water
    /// read, without walking the free list.
    live: u32,
    /// Bumped whenever a range returns other than by an exact undo. An
    /// undo is exact only while this has not moved since its allocation: a
    /// placement open across drains checks it (`InstallJournal`).
    epoch: u64,
}

/// Pools compare by what they hold, not by how often ranges came back.
impl PartialEq for FirstFitRanges {
    fn eq(&self, other: &Self) -> bool {
        self.capacity == other.capacity
            && self.free == other.free
            && self.released == other.released
            && self.live == other.live
    }
}

impl Eq for FirstFitRanges {}

/// The exact inverse of one [`FirstFitRanges::allocate_undoable`]: it
/// restores the free list, the address high-water and the live count as they
/// stood, and counts no release.
#[derive(Debug, Clone, Copy)]
pub(in crate::render) struct AllocationUndo {
    previous_capacity: u32,
    consumed_free: Option<(u32, u32)>,
    remainder_start: Option<u32>,
    len: u32,
}

impl FirstFitRanges {
    #[cfg(test)]
    pub(super) fn allocate(&mut self, len: u32) -> Result<PoolRange, ShResidencyDrainError> {
        self.allocate_undoable(len).map(|(range, _)| range)
    }

    pub(in crate::render) fn allocate_undoable(
        &mut self,
        len: u32,
    ) -> Result<(PoolRange, AllocationUndo), ShResidencyDrainError> {
        let mut undo = AllocationUndo {
            previous_capacity: self.capacity,
            consumed_free: None,
            remainder_start: None,
            len,
        };
        if len == 0 {
            return Ok((PoolRange { start: 0, len: 0 }, undo));
        }
        if let Some((start, available)) = self.free.first_fit(len) {
            self.free.remove(start);
            undo.consumed_free = Some((start, available));
            if available > len {
                self.free.insert(start + len, available - len);
                undo.remainder_start = Some(start + len);
            }
            self.live += len;
            return Ok((PoolRange { start, len }, undo));
        }

        // No free range ends at the high-water (`capacity`), so a range no
        // hole fits starts there.
        let start = self.capacity;
        self.capacity = start
            .checked_add(len)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        self.live += len;
        Ok((PoolRange { start, len }, undo))
    }

    /// [`Self::allocate_undoable`] for a range that ends by `end`. First fit
    /// takes the lowest range that holds `len`, so when that one ends past
    /// it, none lies below: `None`, the pool as it was.
    pub(super) fn allocate_below(
        &mut self,
        len: u32,
        end: u32,
    ) -> Result<Option<(PoolRange, AllocationUndo)>, ShResidencyDrainError> {
        let (range, undo) = self.allocate_undoable(len)?;
        if range.end() > end {
            self.undo_allocation(undo);
            return Ok(None);
        }
        Ok(Some((range, undo)))
    }

    /// Reverse one allocation. Undos must be applied newest-first.
    pub(super) fn undo_allocation(&mut self, undo: AllocationUndo) {
        if let Some(start) = undo.remainder_start {
            self.free.remove(start);
        }
        if let Some((start, available)) = undo.consumed_free {
            self.free.insert(start, available);
        }
        self.capacity = undo.previous_capacity;
        self.live -= undo.len;
    }

    pub(super) fn has_released(&self) -> bool {
        self.released
    }

    /// Units allocations hold now.
    pub(super) const fn live_units(&self) -> u32 {
        self.live
    }

    /// Every free range below the address high-water as `(start, len)`, in
    /// address order. None ends at the high-water.
    pub(super) fn free_ranges(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.free.iter()
    }

    /// The release epoch an undo checks (`epoch`).
    pub(super) const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Give back `range`, which an allocation took, without counting a
    /// release: the undo of an allocation whose exact inverse no longer
    /// applies because ranges came back since (`epoch`). A range at the top
    /// lowers the high-water as a release does, so an undone allocation that
    /// ran past the pool leaves the high-water inside it again.
    pub(super) fn return_range(&mut self, range: PoolRange) -> Result<(), ShResidencyDrainError> {
        let released = self.released;
        self.release(range)?;
        self.released = released;
        Ok(())
    }

    /// Give back `range`, joining its free neighbours. A free run that then
    /// ends at the high-water is dropped and the high-water falls to its
    /// start.
    pub(in crate::render) fn release(
        &mut self,
        range: PoolRange,
    ) -> Result<(), ShResidencyDrainError> {
        if range.len == 0 {
            return Ok(());
        }
        self.released = true;
        self.epoch += 1;
        debug_assert!(self.live >= range.len, "released more than is live");
        // An allocation lies below the high-water; a range past it would
        // raise the high-water as it came back.
        debug_assert!(
            range
                .start
                .checked_add(range.len)
                .is_some_and(|end| end <= self.capacity),
            "released a range past the high-water"
        );
        self.live = self.live.saturating_sub(range.len);
        let mut start = range.start;
        let mut len = range.len;
        if let Some((previous_start, previous_len)) = self.free.before(start)
            && previous_start.checked_add(previous_len) == Some(start)
        {
            self.free.remove(previous_start);
            start = previous_start;
            len = len
                .checked_add(previous_len)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
        }
        if let Some((next_start, next_len)) = self.free.at_or_after(start)
            && start.checked_add(len) == Some(next_start)
        {
            self.free.remove(next_start);
            len = len
                .checked_add(next_len)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
        }
        let end = start
            .checked_add(len)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if end >= self.capacity {
            // The run below is live, or it would have joined this one.
            self.capacity = start;
        } else {
            self.free.insert(start, len);
        }
        Ok(())
    }
}

/// Release every range of `ranges` (any order, disjoint), touching ones
/// joined first, and leave the joined ranges in `ranges`, ascending. Every
/// release joins its free neighbours, so the free list ends exactly as
/// releasing each range alone leaves it, in fewer map operations: ranges a
/// cluster took together lie together.
pub(super) fn release_ranges(
    pool: &mut FirstFitRanges,
    ranges: &mut Vec<PoolRange>,
) -> Result<(), ShResidencyDrainError> {
    ranges.retain(|range| range.len != 0);
    ranges.sort_unstable_by_key(|range| range.start);
    let mut joined = 0usize;
    for at in 0..ranges.len() {
        let range = ranges[at];
        if let Some(last) = joined.checked_sub(1).map(|last| &mut ranges[last])
            && last.start.checked_add(last.len) == Some(range.start)
        {
            last.len = last
                .len
                .checked_add(range.len)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            continue;
        }
        ranges[joined] = range;
        joined += 1;
    }
    ranges.truncate(joined);
    for &range in ranges.iter() {
        pool.release(range)?;
    }
    Ok(())
}

/// Entry pair zero: the missing-row sentinel every sparse pool holds.
pub(super) const SENTINEL_ENTRIES: u32 = 1;
/// The dummy f16 word every sparse tile pool holds, so live rows start even.
pub(super) const SENTINEL_TILE_F16: u32 = 2;

/// Sparse compose rows hold a pair into entry metadata and a separate f16-tile
/// range. Pair zero remains the sole missing-row sentinel and is reset before
/// either allocation is returned for reuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SparsePool {
    pub(super) entries: FirstFitRanges,
    pub(super) tiles: FirstFitRanges,
    pub(super) row_pairs: Vec<[u32; 2]>,
    live: BTreeMap<u32, LiveSparseRanges>,
}

/// The f16 backing range is deliberately rounded to a full packed-u32 word.
/// Keep the source payload length separately so the renderer's logical
/// occupancy ledger stays in lockstep with the codec's byte accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LiveSparseRanges {
    entries: PoolRange,
    tiles: PoolRange,
    logical_tile_f16: u32,
}

/// The exact inverse of one [`SparsePool::install_undoable`].
#[derive(Debug, Clone, Copy)]
pub(super) struct SparseInstallUndo {
    row: u32,
    previous_pair: [u32; 2],
    entries: AllocationUndo,
    tiles: AllocationUndo,
}

impl SparsePool {
    /// Each live row from `row` on, ascending, with its entry and tile
    /// ranges: what a growth slice copies.
    pub(super) fn live_rows_from(
        &self,
        row: u32,
    ) -> impl Iterator<Item = (u32, PoolRange, PoolRange)> + '_ {
        self.live
            .range(row..)
            .map(|(&row, ranges)| (row, ranges.entries, ranges.tiles))
    }

    pub(super) fn has_released(&self) -> bool {
        self.entries.has_released() || self.tiles.has_released()
    }

    pub(super) fn logical_occupancy(&self) -> (u32, u32) {
        self.live
            .values()
            .try_fold((0u32, 0u32), |(entries, tiles), ranges| {
                Some((
                    entries.checked_add(ranges.entries.len)?,
                    tiles.checked_add(ranges.logical_tile_f16)?,
                ))
            })
            .expect("validated streamed sparse ranges must fit the u32 logical ledger")
    }

    pub(super) fn new(row_count: usize) -> Self {
        Self {
            entries: FirstFitRanges {
                capacity: SENTINEL_ENTRIES,
                free: FreeRanges::default(),
                released: false,
                live: 0,
                epoch: 0,
            },
            tiles: FirstFitRanges {
                // Two f16 halves form one storage word. Reserve the dummy
                // word so every live row starts on an even half offset; its
                // entries may still have odd internal offsets.
                capacity: SENTINEL_TILE_F16,
                free: FreeRanges::default(),
                released: false,
                live: 0,
                epoch: 0,
            },
            row_pairs: vec![[0, 0]; row_count],
            live: BTreeMap::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn install(
        &mut self,
        row: u32,
        entries: u32,
        tile_f16: u32,
    ) -> Result<(PoolRange, PoolRange), ShResidencyDrainError> {
        self.install_undoable(row, entries, tile_f16)
            .map(|(entries, tiles, _)| (entries, tiles))
    }

    /// Install one row and return the exact inverse alongside its ranges. A
    /// refused row leaves the pool untouched.
    pub(super) fn install_undoable(
        &mut self,
        row: u32,
        entries: u32,
        tile_f16: u32,
    ) -> Result<(PoolRange, PoolRange, SparseInstallUndo), ShResidencyDrainError> {
        let row_index =
            usize::try_from(row).map_err(|_| ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "sparse row does not fit platform index",
            })?;
        let Some(&previous_pair) = self.row_pairs.get(row_index) else {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "sparse row exceeds metadata",
            });
        };
        if self.live.contains_key(&row) {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "sparse row is already live",
            });
        }
        let reserved_tile_f16 = reserved_tile_f16(tile_f16)?;
        let (entry_range, entries_undo) = self.entries.allocate_undoable(entries)?;
        let (tile_range, tiles_undo) = match self.tiles.allocate_undoable(reserved_tile_f16) {
            Ok(allocated) => allocated,
            Err(error) => {
                self.entries.undo_allocation(entries_undo);
                return Err(error);
            }
        };
        let Some(end) = entry_range.start.checked_add(entry_range.len) else {
            self.tiles.undo_allocation(tiles_undo);
            self.entries.undo_allocation(entries_undo);
            return Err(ShResidencyDrainError::SlotOverflow);
        };
        self.row_pairs[row_index] = [entry_range.start, end];
        self.live.insert(
            row,
            LiveSparseRanges {
                entries: entry_range,
                tiles: tile_range,
                logical_tile_f16: tile_f16,
            },
        );
        let undo = SparseInstallUndo {
            row,
            previous_pair,
            entries: entries_undo,
            tiles: tiles_undo,
        };
        Ok((entry_range, tile_range, undo))
    }

    /// Reverse one installed row. Undos must be applied newest-first.
    #[cfg(test)]
    pub(super) fn undo_install(&mut self, undo: SparseInstallUndo) {
        self.live.remove(&undo.row);
        self.row_pairs[undo.row as usize] = undo.previous_pair;
        self.tiles.undo_allocation(undo.tiles);
        self.entries.undo_allocation(undo.entries);
    }

    /// [`Self::undo_install`] once ranges may have come back since: each
    /// allocator whose release epoch moved since `epochs` takes its range
    /// back as a return, not an exact undo.
    pub(super) fn undo_install_since(
        &mut self,
        undo: SparseInstallUndo,
        (entries, tiles): (PoolRange, PoolRange),
        (entries_epoch, tiles_epoch): (u64, u64),
    ) {
        self.live.remove(&undo.row);
        self.row_pairs[undo.row as usize] = undo.previous_pair;
        if self.tiles.epoch() == tiles_epoch {
            self.tiles.undo_allocation(undo.tiles);
        } else {
            self.tiles
                .return_range(tiles)
                .expect("an undo returns only the range it took");
        }
        if self.entries.epoch() == entries_epoch {
            self.entries.undo_allocation(undo.entries);
        } else {
            self.entries
                .return_range(entries)
                .expect("an undo returns only the range it took");
        }
    }

    /// Evict every live row of `rows`, clearing each pair, and release their
    /// entry and tile ranges together (`release_ranges`). Returns whether
    /// any was live. `scratch` is reused storage.
    pub(super) fn evict_rows(
        &mut self,
        rows: impl IntoIterator<Item = u32>,
        scratch: &mut SparseEvictScratch,
    ) -> Result<bool, ShResidencyDrainError> {
        scratch.entries.clear();
        scratch.tiles.clear();
        for row in rows {
            let Some(ranges) = self.live.remove(&row) else {
                continue;
            };
            if let Some(pair) = self.row_pairs.get_mut(row as usize) {
                *pair = [0, 0];
            }
            scratch.entries.push(ranges.entries);
            scratch.tiles.push(ranges.tiles);
        }
        let any = !scratch.entries.is_empty();
        release_ranges(&mut self.entries, &mut scratch.entries)?;
        release_ranges(&mut self.tiles, &mut scratch.tiles)?;
        Ok(any)
    }

    /// One row at a time: the per-word eviction reference and the tests.
    #[cfg(test)]
    pub(super) fn evict(
        &mut self,
        row: u32,
    ) -> Result<Option<(PoolRange, PoolRange)>, ShResidencyDrainError> {
        let Some(ranges) = self.live.remove(&row) else {
            return Ok(None);
        };
        if let Some(pair) = self.row_pairs.get_mut(row as usize) {
            *pair = [0, 0];
        }
        self.entries.release(ranges.entries)?;
        self.tiles.release(ranges.tiles)?;
        Ok(Some((ranges.entries, ranges.tiles)))
    }
}

/// Range lists `SparsePool::evict_rows` reuses.
#[derive(Debug, Default)]
pub(super) struct SparseEvictScratch {
    entries: Vec<PoolRange>,
    tiles: Vec<PoolRange>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // A range coming back at the top joins the free run below it, and the
    // run leaves the free list: the high-water falls to its start, so an
    // allocation no hole fits starts there.
    #[test]
    fn a_range_coming_back_at_the_top_lowers_the_high_water() {
        let mut pool = FirstFitRanges::default();
        pool.allocate(3).unwrap();
        let hole = pool.allocate(2).unwrap();
        let tail = pool.allocate(2).unwrap();
        pool.release(hole).unwrap();
        assert_eq!(pool.capacity, 7);
        pool.release(tail).unwrap();
        assert_eq!(pool.capacity, 3);
        assert_eq!(pool.free_ranges().count(), 0);
        let before = pool.clone();

        let (range, undo) = pool.allocate_undoable(4).unwrap();
        assert_eq!(range, PoolRange { start: 3, len: 4 });
        assert_eq!(pool.capacity, 7);
        pool.undo_allocation(undo);
        assert_eq!(pool, before);
    }

    // An undo that can no longer be exact, a release having moved the epoch
    // since its allocation, still takes the high-water back down: an
    // allocation that ran past a pool's size leaves the high-water inside it
    // again, and a demand that fits a hole leaves it there.
    #[test]
    fn an_inexact_undo_lowers_the_high_water_its_allocation_raised() {
        let mut pool = FirstFitRanges::default();
        let hole = pool.allocate(2).unwrap();
        pool.allocate(4).unwrap();
        let epoch = pool.epoch();
        let (past, _exact) = pool.allocate_undoable(5).unwrap();
        assert_eq!(pool.capacity, 11);
        pool.release(hole).unwrap();
        assert_ne!(pool.epoch(), epoch, "the exact undo no longer applies");
        pool.return_range(past).unwrap();
        assert_eq!(pool.capacity, 6);
        assert_eq!(pool.free_ranges().collect::<Vec<_>>(), [(0, 2)]);
        assert_eq!(pool.live_units(), 4);
        let (fits, undo) = pool.allocate_undoable(2).unwrap();
        assert_eq!(fits, PoolRange { start: 0, len: 2 });
        assert_eq!(pool.capacity, 6, "a hole holds the demand");
        pool.undo_allocation(undo);

        // A sparse row undone after its family released: both parts.
        let mut sparse = SparsePool::new(2);
        sparse.install(0, 2, 4).unwrap();
        let epochs = (sparse.entries.epoch(), sparse.tiles.epoch());
        let (entries, tiles, undo) = sparse.install_undoable(1, 3, 6).unwrap();
        assert_eq!((sparse.entries.capacity, sparse.tiles.capacity), (6, 12));
        sparse.evict(0).unwrap();
        sparse.undo_install_since(undo, (entries, tiles), epochs);
        assert_eq!(
            (sparse.entries.capacity, sparse.tiles.capacity),
            (SENTINEL_ENTRIES, SENTINEL_TILE_F16),
            "the evicted row's hole joins the returned row's range"
        );
        assert_eq!(sparse.entries.free_ranges().count(), 0);
        assert_eq!(sparse.tiles.free_ranges().count(), 0);
        assert_eq!(sparse.row_pairs, [[0, 0], [0, 0]]);
    }

    #[test]
    fn dense_growth_and_eviction_reuse_a_stale_slot_without_relocating_live_slots() {
        let mut pool = FirstFitRanges::default();
        let a = pool.allocate(3).unwrap();
        let b = pool.allocate(2).unwrap();
        pool.release(a).unwrap();
        assert_eq!(pool.allocate(2).unwrap(), PoolRange { start: 0, len: 2 });
        pool.release(b).unwrap();
        pool.release(PoolRange { start: 0, len: 2 }).unwrap();
        assert_eq!(pool.allocate(5).unwrap(), PoolRange { start: 0, len: 5 });
    }

    #[test]
    fn allocation_undo_restores_the_free_list_and_high_water_exactly() {
        let mut pool = FirstFitRanges::default();
        let a = pool.allocate(4).unwrap();
        pool.allocate(2).unwrap();
        pool.release(a).unwrap();
        let before = pool.clone();

        // Newest-first undo of a split free range, an exact fit, and a tail
        // extension restores the original allocator, not a released copy.
        let (_, split) = pool.allocate_undoable(1).unwrap();
        let (_, exact) = pool.allocate_undoable(3).unwrap();
        let (tail, extend) = pool.allocate_undoable(5).unwrap();
        assert_eq!(tail, PoolRange { start: 6, len: 5 });
        pool.undo_allocation(extend);
        pool.undo_allocation(exact);
        pool.undo_allocation(split);
        assert_eq!(pool, before);
    }

    // The whole-map report rests on this: only a real free can open a hole.
    #[test]
    fn only_a_real_release_counts_as_one() {
        let mut pool = FirstFitRanges::default();
        let (_, undo) = pool.allocate_undoable(3).unwrap();
        pool.undo_allocation(undo);
        let live = pool.allocate(3).unwrap();
        pool.release(PoolRange { start: 0, len: 0 }).unwrap();
        assert!(!pool.has_released(), "nothing has come back yet");
        pool.release(live).unwrap();
        assert!(pool.has_released());

        let mut sparse = SparsePool::new(1);
        let (_, _, undo) = sparse.install_undoable(0, 1, 2).unwrap();
        sparse.undo_install(undo);
        sparse.install(0, 1, 2).unwrap();
        assert!(!sparse.has_released());
        sparse.evict(0).unwrap();
        assert!(sparse.has_released());
    }

    // Releasing a cluster's ranges together leaves the free list, the live
    // count and the released flag as releasing them one by one does, in any
    // order, touching ranges and empty ones included.
    #[test]
    fn releasing_ranges_together_matches_releasing_each() {
        let mut one_by_one = FirstFitRanges::default();
        let ranges: Vec<PoolRange> = [4, 2, 0, 3, 5, 1, 2]
            .into_iter()
            .map(|len| one_by_one.allocate(len).unwrap())
            .collect();
        let freed = [ranges[5], ranges[1], ranges[2], ranges[0], ranges[3]];
        let mut together = one_by_one.clone();
        for range in freed {
            one_by_one.release(range).unwrap();
        }
        let mut list = freed.to_vec();
        release_ranges(&mut together, &mut list).unwrap();
        assert_eq!(together, one_by_one);
        assert_eq!(
            list,
            [
                PoolRange { start: 0, len: 9 },
                PoolRange { start: 14, len: 1 }
            ]
        );

        let mut untouched = FirstFitRanges::default();
        untouched.allocate(3).unwrap();
        release_ranges(&mut untouched, &mut vec![PoolRange { start: 0, len: 0 }]).unwrap();
        assert!(!untouched.has_released());
    }

    #[test]
    fn evicting_rows_together_matches_evicting_each() {
        let mut each = SparsePool::new(6);
        for row in 0..6 {
            each.install(row, row % 3, 2 * row + 1).unwrap();
        }
        let mut together = each.clone();
        for row in [4, 1, 2, 5] {
            each.evict(row).unwrap();
        }
        let mut scratch = SparseEvictScratch::default();
        assert!(together.evict_rows([4, 1, 2, 5, 5], &mut scratch).unwrap());
        assert_eq!(together, each);
        assert!(!together.evict_rows([1], &mut scratch).unwrap());
    }

    #[test]
    fn sparse_install_undo_restores_the_pool_exactly() {
        let mut pool = SparsePool::new(3);
        pool.install(0, 2, 3).unwrap();
        let before = pool.clone();
        let (_, _, first) = pool.install_undoable(1, 1, 5).unwrap();
        let (_, _, second) = pool.install_undoable(2, 4, 2).unwrap();
        pool.undo_install(second);
        pool.undo_install(first);
        assert_eq!(pool, before);
    }

    #[test]
    fn sparse_eviction_clears_a_reachable_pair_before_same_drain_reuse() {
        let mut pool = SparsePool::new(2);
        let (_, first_tiles) = pool.install(0, 1, 3).unwrap();
        assert_eq!(pool.row_pairs[0], [1, 2]);
        assert_eq!(first_tiles, PoolRange { start: 2, len: 4 });
        assert_eq!(pool.logical_occupancy(), (1, 3));
        pool.evict(0).unwrap();
        assert_eq!(pool.row_pairs[0], [0, 0]);
        let (_, second_tiles) = pool.install(1, 1, 1).unwrap();
        assert_eq!(pool.row_pairs[1], [1, 2]);
        assert_eq!(second_tiles.start % 2, 0);
        assert_eq!(pool.logical_occupancy(), (1, 1));
    }
}
