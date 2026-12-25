//! A live sparse row given ranges nearer its pool's start, for a shrink.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::{LiveSparseRanges, PoolRange, SparsePool};
use crate::render::sh_streaming::ShResidencyDrainError;

/// One live row given ranges nearer the pool's start ([`SparsePool::move_row_below`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct SparseRowMove {
    pub(in crate::render::sh_streaming) row: u32,
    /// Entries, then tiles; a part that already ends by the cap stays where
    /// it is.
    pub(in crate::render::sh_streaming) from: (PoolRange, PoolRange),
    pub(in crate::render::sh_streaming) to: (PoolRange, PoolRange),
    /// Tile halves each entry holds: a row's entries lie one after another,
    /// each as long as the next.
    pub(in crate::render::sh_streaming) tile_f16_per_entry: u32,
}

impl SparseRowMove {
    pub(in crate::render::sh_streaming) fn moves_entries(&self) -> bool {
        self.from.0 != self.to.0
    }

    pub(in crate::render::sh_streaming) fn moves_tiles(&self) -> bool {
        self.from.1 != self.to.1
    }
}

impl SparsePool {
    /// Give each part of live `row` that ends past `cap` (entries, tiles) a
    /// range that ends by it, and point its pair at them. The old ranges stay
    /// allocated until [`Self::release_moved`]. `None`, the pool as it was,
    /// when no free range below the cap holds one of the parts.
    pub(in crate::render::sh_streaming) fn move_row_below(
        &mut self,
        row: u32,
        cap: (u32, u32),
    ) -> Result<Option<SparseRowMove>, ShResidencyDrainError> {
        let live = *self
            .live
            .get(&row)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let (entries, undo) = if live.entries.end() <= cap.0 {
            (live.entries, None)
        } else if let Some((entries, undo)) =
            self.entries.allocate_below(live.entries.len, cap.0)?
        {
            (entries, Some(undo))
        } else {
            return Ok(None);
        };
        let tiles = if live.tiles.end() <= cap.1 {
            live.tiles
        } else if let Some((tiles, _)) = self.tiles.allocate_below(live.tiles.len, cap.1)? {
            tiles
        } else {
            if let Some(undo) = undo {
                self.entries.undo_allocation(undo);
            }
            return Ok(None);
        };
        self.row_pairs[row as usize] = [entries.start, entries.end()];
        self.live.insert(
            row,
            LiveSparseRanges {
                entries,
                tiles,
                logical_tile_f16: live.logical_tile_f16,
            },
        );
        Ok(Some(SparseRowMove {
            row,
            from: (live.entries, live.tiles),
            to: (entries, tiles),
            tile_f16_per_entry: live
                .logical_tile_f16
                .checked_div(live.entries.len)
                .unwrap_or(0),
        }))
    }

    /// Return what `moved` left, once the copies out of it are asked for.
    pub(in crate::render::sh_streaming) fn release_moved(
        &mut self,
        moved: &SparseRowMove,
    ) -> Result<(), ShResidencyDrainError> {
        if moved.moves_entries() {
            self.entries.release(moved.from.0)?;
        }
        if moved.moves_tiles() {
            self.tiles.release(moved.from.1)?;
        }
        Ok(())
    }

    /// Every range it holds, one an open placement took included, ends by
    /// `cap` (entries, tiles).
    pub(in crate::render::sh_streaming) fn ends_within(&self, cap: (u32, u32)) -> bool {
        self.entries.capacity <= cap.0 && self.tiles.capacity <= cap.1
    }
}

#[cfg(test)]
mod tests {
    use super::super::FirstFitRanges;
    use super::*;

    // The lowest hole decides: one below the end is taken, one that only a
    // higher address could answer is refused and leaves the pool as it was.
    #[test]
    fn an_allocation_below_an_end_takes_a_hole_there_or_nothing() {
        let mut pool = FirstFitRanges::default();
        let hole = pool.allocate(3).unwrap();
        pool.allocate(5).unwrap();
        pool.release(hole).unwrap();
        let before = pool.clone();
        for (len, end) in [(4, 8), (4, 11), (3, 2)] {
            assert!(pool.allocate_below(len, end).unwrap().is_none());
            assert_eq!(pool, before, "{len} by {end}");
        }
        let (range, _) = pool.allocate_below(3, 3).unwrap().unwrap();
        assert_eq!(range, PoolRange { start: 0, len: 3 });
        let (range, _) = pool.allocate_below(4, 12).unwrap().unwrap();
        assert_eq!(range, PoolRange { start: 8, len: 4 });
    }

    /// Rows 0, 1 and 2, of two entries and six tile halves each, row 0 gone.
    fn hole_then_two() -> SparsePool {
        let mut pool = SparsePool::new(3);
        for row in 0..3 {
            pool.install(row, 2, 6).unwrap();
        }
        pool.evict(0).unwrap();
        pool
    }

    // Entries start at 1 and tiles at 2, past the missing-row sentinel. Row 2
    // holds entries 5..7 and tiles 14..20.
    #[test]
    fn a_row_past_the_cap_moves_the_parts_that_are_and_no_others() {
        let range = |start, len| PoolRange { start, len };
        for (cap, to) in [
            ((5, 14), (range(1, 2), range(2, 6))),
            ((7, 14), (range(5, 2), range(2, 6))),
            ((5, 20), (range(1, 2), range(14, 6))),
        ] {
            let mut pool = hole_then_two();
            let moved = pool.move_row_below(2, cap).unwrap().unwrap();
            assert_eq!(moved.from, (range(5, 2), range(14, 6)));
            assert_eq!(moved.to, to, "{cap:?}");
            assert_eq!(moved.moves_entries(), cap.0 < 7);
            assert_eq!(moved.moves_tiles(), cap.1 < 20);
            assert_eq!(moved.tile_f16_per_entry, 3);
            assert_eq!(pool.row_pairs[2], [to.0.start, to.0.end()]);
            // The old ranges come back only once the copy is asked for.
            assert!(!pool.ends_within(cap));
            pool.release_moved(&moved).unwrap();
            assert!(pool.ends_within(cap));
            assert_eq!(pool.live_rows_from(2).next(), Some((2, to.0, to.1)));
        }
    }

    // Its entries fit below the cap and its tiles do not: neither moves.
    #[test]
    fn a_row_one_part_of_which_finds_no_room_stays_whole() {
        let mut pool = hole_then_two();
        let before = pool.clone();
        assert_eq!(pool.move_row_below(2, (5, 7)).unwrap(), None);
        assert_eq!(pool, before);
        assert!(pool.move_row_below(0, (5, 7)).is_err(), "no such row");
    }
}
