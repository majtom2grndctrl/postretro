//! A spread's slices: in each drain with no slice out, the frame thread
//! walks the live records from its cursor, a bounded count of node ordinals
//! and rows, and names the live ones in one request the stream thread
//! records as GPU copies. The next slice waits for the last one's landing:
//! a slice can take more than one drain's landing bound, and slices sent
//! faster than they land would queue every later request behind them.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::sync::Arc;

use super::super::gpu::{GrowthSliceRequest, ShGeneration, ShStreamJob, SliceRow};
use super::super::landing::LandingNote;
use super::super::*;
use super::Phase;
use crate::render::GpuDevice;

/// Where a spread's walk resumes: the dense nodes by ordinal, then each
/// growing sparse family's rows by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct SpreadCursor {
    dense: bool,
    next_node: u32,
    families: Vec<u32>,
    family: usize,
    next_row: u32,
}

impl SpreadCursor {
    pub(in crate::render::sh_streaming) fn new(generation: &ShGeneration) -> Self {
        Self {
            dense: generation.dense.is_some(),
            next_node: 0,
            families: generation
                .sparse_families()
                .into_iter()
                .map(|(section_id, _)| section_id)
                .collect(),
            family: 0,
            next_row: 0,
        }
    }
}

/// One drain's walk: the records it names, what it walked, and the copy
/// commands its records make.
#[derive(Debug, Default)]
struct Walked {
    request: GrowthSliceRequest,
    walked: u32,
    copies: u32,
    done: bool,
}

/// What one drain's slice of a resize copies and walks at most, a record
/// larger than it alone.
#[derive(Debug, Clone, Copy)]
pub(super) struct SliceBounds {
    pub(super) slots: u32,
    pub(super) row_bytes: u64,
    /// Node ordinals and rows, live or not.
    pub(super) walk: u32,
    pub(super) copies: u32,
}

impl ShResidencyState {
    /// The bounds of a slice sent now.
    pub(super) fn slice_bounds(&self) -> SliceBounds {
        #[cfg(test)]
        let (slots, row_bytes, walk) = self.growth.slice_bound;
        #[cfg(not(test))]
        let (slots, row_bytes, walk) = (
            super::GROWTH_SLICE_SLOTS,
            super::GROWTH_SLICE_ROW_BYTES,
            super::GROWTH_SLICE_WALK,
        );
        #[cfg(test)]
        let copies = self
            .growth
            .slice_copies
            .unwrap_or(self.landing_bound().copies);
        #[cfg(not(test))]
        let copies = self.landing_bound().copies;
        SliceBounds {
            slots,
            row_bytes,
            walk,
            copies,
        }
    }

    /// Walk the cursor under the slice bound: whole records only, the first
    /// taken whatever its size. Slots, row bytes and the walk are bounded,
    /// and so are copy commands, at the base landing bound's, so one slice
    /// lands in about one drain. Returns the slice and whether it is the
    /// last.
    ///
    /// A record that ends past either generation is skipped. Only an open
    /// placement or undo holds one: a finish past the live sizes, or past a
    /// shrink's, is refused (`check_pool_room`), and a shrink creates nothing
    /// until every live range ends within its own. Nothing of an unfinished
    /// placement is in the live pool to copy, and its request, if it is ever
    /// sent, writes every generation that stands then.
    fn walk_spread(&self, cursor: &mut SpreadCursor) -> Walked {
        let SliceBounds {
            slots: slot_bound,
            row_bytes: row_bound,
            walk: walk_bound,
            copies: copy_bound,
        } = self.slice_bounds();
        // Each node copies its regions once per dense atlas pair; no pools,
        // no copies (model tests).
        let (shape, pairs) = self.gpu.as_ref().map_or((None, 0), |pools| {
            (Some(pools.shape), pools.spread_dense_pair_count())
        });
        let both = self.gpu.as_ref().and_then(StreamingGpuPools::spread_room);
        let mut out = Walked::default();
        let (mut slots, mut bytes) = (0u32, 0u64);
        let room = |slots: u32, bytes: u64, out: &Walked| {
            out.walked < walk_bound
                && slots < slot_bound
                && bytes < row_bound
                && out.copies < copy_bound
        };
        if cursor.dense {
            let nodes = self.node_slots.ordinals();
            while cursor.next_node < nodes {
                if !room(slots, bytes, &out) {
                    return out;
                }
                let ordinal = cursor.next_node;
                out.walked += 1;
                let range = self.node_slots.get(ordinal).filter(|range| {
                    let copied = both
                        .as_ref()
                        .is_none_or(|both| range.end() <= both.dense_slots);
                    debug_assert!(
                        copied || self.named_by_open_work().0.contains(&ordinal),
                        "node {ordinal} is resident past a generation"
                    );
                    copied
                });
                if let Some(range) = range {
                    let copies = shape.map_or(0, |shape| {
                        super::super::gpu::slot_region_count(shape, range.start, range.len) * pairs
                    });
                    let empty = out.request.dense.is_empty() && out.request.rows.is_empty();
                    if !empty
                        && (slots + range.len > slot_bound || out.copies + copies > copy_bound)
                    {
                        return out;
                    }
                    slots += range.len;
                    out.copies += copies;
                    out.request.dense.push(range);
                }
                cursor.next_node += 1;
            }
            cursor.dense = false;
            // A slice that copied dense slots ends with them: rows after
            // them would add their bytes to the slots' under neither bound.
            if !out.request.dense.is_empty() && cursor.family < cursor.families.len() {
                return out;
            }
        }
        while let Some(&section_id) = cursor.families.get(cursor.family) {
            if let Some(pool) = self.sparse_pools.get(&section_id) {
                for (row, entries, tiles) in pool.live_rows_from(cursor.next_row) {
                    if !room(slots, bytes, &out) {
                        cursor.next_row = row;
                        return out;
                    }
                    out.walked += 1;
                    if both
                        .as_ref()
                        .is_some_and(|both| !both.holds_row(section_id, (entries, tiles)))
                    {
                        debug_assert!(
                            self.named_by_open_work().1.contains(&(section_id, row)),
                            "id-{section_id} row {row} is resident past a generation"
                        );
                        continue;
                    }
                    let row_bytes = u64::from(entries.len) * 8 + u64::from(tiles.len) * 2 + 8;
                    let copies = if self.gpu.is_some() {
                        super::super::gpu::row_copies(entries.len, tiles.len)
                    } else {
                        0
                    };
                    let empty = out.request.dense.is_empty() && out.request.rows.is_empty();
                    if !empty && (bytes + row_bytes > row_bound || out.copies + copies > copy_bound)
                    {
                        cursor.next_row = row;
                        return out;
                    }
                    bytes += row_bytes;
                    out.copies += copies;
                    out.request.rows.push(SliceRow {
                        section_id,
                        row,
                        entries,
                        tiles,
                    });
                }
            }
            cursor.family += 1;
            cursor.next_row = 0;
        }
        out.done = true;
        out
    }

    /// The drain's slice, unless the last one is still out: walk on from the
    /// cursor and send what it names as one request, in order with every
    /// other. The last one makes the swap due in the drain it lands.
    pub(super) fn send_growth_slice(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
    ) -> Result<(), ShResidencyDrainError> {
        if self.growth.slices_out > 0 {
            return Ok(());
        }
        let Some(open) = self.growth.open.as_mut() else {
            return Ok(());
        };
        let Phase::Spreading { cursor } = &mut open.phase else {
            return Ok(());
        };
        let mut cursor = cursor.clone();
        let walked = self.walk_spread(&mut cursor);
        let counters = &mut self.growth.counters;
        counters.slices += 1;
        counters.records_walked += u64::from(walked.walked);
        counters.max_walked_per_drain = counters.max_walked_per_drain.max(u64::from(walked.walked));
        counters.nodes_copied += walked.request.dense.len() as u64;
        counters.slots_copied += walked
            .request
            .dense
            .iter()
            .map(|range| u64::from(range.len))
            .sum::<u64>();
        counters.rows_copied += walked.request.rows.len() as u64;
        #[cfg(test)]
        self.growth.slice_log.push(super::SliceWalk {
            walked: walked.walked,
            nodes: walked.request.dense.len() as u32,
            slots: walked.request.dense.iter().map(|range| range.len).sum(),
            rows: walked.request.rows.len() as u32,
            row_bytes: walked
                .request
                .rows
                .iter()
                .map(|row| u64::from(row.entries.len) * 8 + u64::from(row.tiles.len) * 2 + 8)
                .sum(),
            copies: walked.copies,
            last: walked.done,
        });
        let open = self.growth.open.as_mut().expect("checked open");
        open.phase = if walked.done {
            Phase::Swapping
        } else {
            Phase::Spreading { cursor }
        };
        let note = LandingNote::GrowthSlice {
            last: walked.done,
            slots: walked
                .request
                .dense
                .iter()
                .map(|range| u64::from(range.len))
                .sum(),
            rows: walked.request.rows.len() as u64,
        };
        // Out from here: a note-only slice may land before the send returns.
        self.growth.slices_out += 1;
        #[cfg(test)]
        {
            self.growth.most_slices_out = self.growth.most_slices_out.max(self.growth.slices_out);
        }
        let empty = walked.request.dense.is_empty() && walked.request.rows.is_empty();
        let Some(pools) = self.gpu.as_ref().filter(|_| !empty) else {
            return self.send_note(Some(queue), note);
        };
        let job = ShStreamJob::GrowthSlice {
            request: walked.request,
            targets: Arc::new(pools.growth_slice_targets()),
            record_cap: self.landing_bound(),
        };
        self.send_stream_job(device, queue, Box::new(job), note)
    }
}
