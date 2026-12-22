// Per-cell residency for a streamed id-57 payload: each listed cell's payload
// has a fixed range of the table's pool, at its prefix offset among the
// cells, and holds it while a resident cluster carries the cell. The table
// is sized to the whole payload at load, so no cell ever waits on room, no
// range fragments, and the pool never grows in play. Streaming is residency:
// the bytes a cell holds here are the bytes a resident placement holds, only
// written while the cell is resident. wgpu-free; `gpu.rs` owns the buffer
// behind it.
// See: context/lib/rendering_pipeline.md §4 (Mover state lighting, Bounded SH pool)

use crate::render::sh_streaming::PoolRange;

/// One table's pooled payload region, in 32-bit words.
#[derive(Debug, Clone)]
pub(super) struct CellPool {
    /// Each cell's fixed range: its payload's words, at the prefix sum of
    /// the cells before it.
    ranges: Vec<PoolRange>,
    /// The session each cell was last placed in: resident while it is the
    /// pool's, so a new session forgets every cell at once.
    resident: Vec<u32>,
    session: u32,
    /// Every listed cell's payload at once: the pool's size.
    whole_words: u32,
    live_words: u64,
}

impl CellPool {
    /// A pool for cells of `cell_words` each, every cell at its prefix
    /// offset. `None` when the whole payload overflows a table's word index.
    pub(super) fn new(cell_words: &[u32]) -> Option<Self> {
        let mut ranges = Vec::with_capacity(cell_words.len());
        let mut start = 0u32;
        for &len in cell_words {
            ranges.push(PoolRange { start, len });
            start = start.checked_add(len)?;
        }
        Some(Self {
            resident: vec![0; ranges.len()],
            session: 1,
            ranges,
            whole_words: start,
            live_words: 0,
        })
    }

    /// The pool's words: the whole payload, from load.
    pub(super) fn whole_words(&self) -> u32 {
        self.whole_words
    }

    pub(super) fn live_words(&self) -> u64 {
        self.live_words
    }

    /// Cell `plan`'s range while it is resident.
    pub(super) fn range(&self, plan: usize) -> Option<PoolRange> {
        self.resident
            .get(plan)
            .filter(|&&session| session == self.session)
            .map(|_| self.ranges[plan])
    }

    /// Make cell `plan` resident at its fixed range, returning it. A cell
    /// already resident keeps it.
    pub(super) fn place(&mut self, plan: usize) -> Option<PoolRange> {
        let range = *self.ranges.get(plan)?;
        if std::mem::replace(&mut self.resident[plan], self.session) != self.session {
            self.live_words += u64::from(range.len);
        }
        Some(range)
    }

    /// Cell `plan` is resident no more: its range is free, returned.
    pub(super) fn release(&mut self, plan: usize) -> Option<PoolRange> {
        let resident = self.resident.get_mut(plan)?;
        if std::mem::replace(resident, 0) != self.session {
            return None;
        }
        let range = self.ranges[plan];
        self.live_words -= u64::from(range.len);
        Some(range)
    }

    /// Forget every placement: a new residency session starts empty. A
    /// fixed amount of work whatever the cell count: every cell's stamp
    /// names an older session. Stamps wrap only after 2³² sessions, past
    /// which a zero fill resets them.
    pub(super) fn clear(&mut self) {
        self.session = match self.session.checked_add(1) {
            Some(session) => session,
            None => {
                self.resident.fill(0);
                1
            }
        };
        self.live_words = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cell_holds_its_prefix_range_and_its_release_frees_its_words() {
        let mut pool = CellPool::new(&[4, 8, 2]).unwrap();
        assert_eq!(pool.whole_words(), 14, "the pool holds every cell");
        assert_eq!(pool.range(1), None, "nothing is resident at load");
        let first = pool.place(1).unwrap();
        assert_eq!(first, PoolRange { start: 4, len: 8 }, "at its prefix");
        assert_eq!(
            pool.place(1),
            Some(first),
            "a resident cell keeps its range"
        );
        assert_eq!(pool.live_words(), 8);
        assert_eq!(pool.release(1), Some(first));
        assert_eq!(pool.live_words(), 0);
        assert_eq!(pool.release(1), None, "a cell releases once");
        assert_eq!(pool.place(2), Some(PoolRange { start: 12, len: 2 }));
        assert_eq!(pool.place(0), Some(PoolRange { start: 0, len: 4 }));
        assert_eq!(pool.place(1), Some(first), "the same range again");
        assert_eq!(pool.live_words(), 14, "every cell at once fits");
        pool.clear();
        assert_eq!((pool.live_words(), pool.range(0)), (0, None));
    }

    #[test]
    fn a_whole_payload_past_a_word_index_has_no_pool() {
        assert!(CellPool::new(&[u32::MAX, 1]).is_none());
    }
}
