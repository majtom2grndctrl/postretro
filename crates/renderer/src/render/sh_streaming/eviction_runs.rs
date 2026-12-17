//! Eviction's reusable working storage, and the affinity-row counts it steps
//! along each released run of probe words.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::ShResidencyDrainError;
use super::allocator::{PoolRange, SparseEvictScratch};
use super::gpu::WordRun;

/// What one eviction builds and drops, kept between evictions so a cohort
/// allocates it once.
#[derive(Debug, Default)]
pub(super) struct EvictionScratch {
    /// The cluster's words whose last reference left: half-open runs,
    /// ascending.
    pub(super) released: Vec<WordRun>,
    /// Their moment pairs, run after run.
    pub(super) released_moments: Vec<(u16, u16)>,
    pub(super) rows: AffinityRowCounts,
    /// `(affinity row, released words in it)`, ascending.
    pub(super) row_list: Vec<(u32, u32)>,
    /// Dense ranges of the nodes whose last reference left.
    pub(super) node_ranges: Vec<PoolRange>,
    /// `(family, row)` of the sparse rows whose last reference left.
    pub(super) sparse_rows: Vec<(u32, u32)>,
    pub(super) sparse: SparseEvictScratch,
    /// The last dirty row each compose-wait check found resident: checked
    /// first, so a family that stays busy is not rescanned per eviction.
    pub(super) indirect_witness: Option<u32>,
    pub(super) direct_witness: Option<u32>,
    /// Evict per word, as before runs: the equivalence tests' reference.
    #[cfg(test)]
    pub(super) per_word_reference: bool,
}

impl EvictionScratch {
    /// Put the released runs in ascending order, each keeping its moment
    /// pairs. They come out ascending unless a chunk named a probe twice:
    /// that probe's second run then releases it after higher words.
    pub(super) fn order_released(&mut self) {
        if self.released.is_sorted_by(|a, b| a.1 <= b.0) {
            return;
        }
        let mut at = 0usize;
        let mut runs: Vec<(WordRun, usize)> = self
            .released
            .iter()
            .map(|&run| {
                let offset = at;
                at += (run.1 - run.0) as usize;
                (run, offset)
            })
            .collect();
        runs.sort_by_key(|&((begin, _), _)| begin);
        let moments = std::mem::take(&mut self.released_moments);
        self.released.clear();
        for ((begin, end), offset) in runs {
            self.released.push((begin, end));
            self.released_moments
                .extend_from_slice(&moments[offset..offset + (end - begin) as usize]);
        }
    }
}

/// Released words counted per affinity row: the 4×4×4 cell of the probe
/// grid a word lies in, numbered as `affinity_row_for_dense` numbers it.
#[derive(Debug, Default)]
pub(super) struct AffinityRowCounts {
    /// Indexed by row; zero outside the rows touched since the last take.
    counts: Vec<u32>,
    touched: Vec<u32>,
}

impl AffinityRowCounts {
    /// Count each word of `[start, end)` against its row. The work is per
    /// grid row the run crosses and per affinity row it touches, never per
    /// word: along x a row holds four consecutive words.
    pub(super) fn add_run(
        &mut self,
        grid: [u32; 3],
        start: u32,
        end: u32,
    ) -> Result<(), ShResidencyDrainError> {
        let [width, height, depth] = grid;
        let xy = width
            .checked_mul(height)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let total = xy
            .checked_mul(depth)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if end > total || start > end {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        if start == end {
            return Ok(());
        }
        let affinity_width = width.div_ceil(4);
        let affinity_slice = affinity_width
            .checked_mul(height.div_ceil(4))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let rows = affinity_slice
            .checked_mul(depth.div_ceil(4))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if self.counts.len() < rows as usize {
            self.counts.resize(rows as usize, 0);
        }
        let (mut x, mut y, mut z) = (start % width, (start / width) % height, start / xy);
        let mut left = end - start;
        while left > 0 {
            let span = left.min(width - x);
            let stop = x + span;
            // Below `rows`, so no product here overflows.
            let base = (y / 4) * affinity_width + (z / 4) * affinity_slice;
            while x < stop {
                let to = (x | 3).saturating_add(1).min(stop);
                let row = base + x / 4;
                let count = &mut self.counts[row as usize];
                if *count == 0 {
                    self.touched.push(row);
                }
                *count += to - x;
                x = to;
            }
            left -= span;
            x = 0;
            y += 1;
            if y == height {
                y = 0;
                z += 1;
            }
        }
        Ok(())
    }

    /// Every row counted since the last take with its count, ascending, into
    /// `out`; the counts start over.
    pub(super) fn take_sorted(&mut self, out: &mut Vec<(u32, u32)>) {
        out.clear();
        self.touched.sort_unstable();
        for &row in &self.touched {
            out.push((row, std::mem::take(&mut self.counts[row as usize])));
        }
        self.touched.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::super::row_refs::row_counts;
    use super::*;

    fn word_row(grid: [u32; 3], dense: u32) -> u32 {
        let [width, height, _] = grid;
        let (x, y, z) = (
            dense % width,
            (dense / width) % height,
            dense / (width * height),
        );
        x / 4 + (y / 4) * width.div_ceil(4) + (z / 4) * width.div_ceil(4) * height.div_ceil(4)
    }

    // A probe named twice releases out of order; ordering puts each run
    // back with its own moment pairs.
    #[test]
    fn released_runs_are_put_in_order_with_their_moments() {
        let mut scratch = EvictionScratch {
            released: vec![(3, 4), (5, 7), (4, 5)],
            released_moments: vec![(3, 3), (5, 5), (6, 6), (4, 4)],
            ..EvictionScratch::default()
        };
        scratch.order_released();
        assert_eq!(scratch.released, [(3, 4), (4, 5), (5, 7)]);
        assert_eq!(scratch.released_moments, [(3, 3), (4, 4), (5, 5), (6, 6)]);
    }

    // Stepping a run row by row counts what one affinity row per word,
    // sorted and grouped, counts: runs that wrap a grid row and a z slice,
    // on grids whose sides are not multiples of four.
    #[test]
    fn run_counts_match_per_word_rows() {
        for grid in [[8, 4, 4], [7, 5, 3], [13, 9, 6], [1, 1, 9]] {
            let total = grid[0] * grid[1] * grid[2];
            let runs: Vec<(u32, u32)> = (0..total)
                .step_by(5)
                .map(|start| (start, (start + 1 + start % 17).min(total)))
                .chain([(0, total)])
                .collect();
            let mut counts = AffinityRowCounts::default();
            let mut out = Vec::new();
            for &(start, end) in &runs {
                counts.add_run(grid, start, end).unwrap();
                counts.take_sorted(&mut out);
                let expected =
                    row_counts((start..end).map(|dense| word_row(grid, dense)).collect());
                assert_eq!(out, expected, "{grid:?} [{start}, {end})");
            }
        }
        let mut counts = AffinityRowCounts::default();
        assert_eq!(
            counts.add_run([4, 4, 4], 60, 65),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }
}
