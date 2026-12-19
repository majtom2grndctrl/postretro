//! A spread's slices: each drain, the frame thread walks the live records
//! from its cursor, a bounded count of node ordinals and rows, and names the
//! live ones in one request the stream thread records as GPU copies.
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

/// One drain's walk: the records it names and what it walked.
#[derive(Debug, Default)]
struct Walked {
    request: GrowthSliceRequest,
    walked: u32,
    done: bool,
}

impl ShResidencyState {
    /// Walk the cursor under the slice bound: whole records only, the first
    /// taken whatever its size. Returns the slice and whether it is the last.
    fn walk_spread(&self, cursor: &mut SpreadCursor) -> Walked {
        #[cfg(test)]
        let (slot_bound, row_bound, walk_bound) = self.growth.slice_bound;
        #[cfg(not(test))]
        let (slot_bound, row_bound, walk_bound) = (
            super::GROWTH_SLICE_SLOTS,
            super::GROWTH_SLICE_ROW_BYTES,
            super::GROWTH_SLICE_WALK,
        );
        let mut out = Walked::default();
        let (mut slots, mut bytes) = (0u32, 0u64);
        let room = |slots: u32, bytes: u64, out: &Walked| {
            out.walked < walk_bound && slots < slot_bound && bytes < row_bound
        };
        if cursor.dense {
            let nodes = self.node_slots.ordinals();
            while cursor.next_node < nodes {
                if !room(slots, bytes, &out) {
                    return out;
                }
                let ordinal = cursor.next_node;
                out.walked += 1;
                if let Some(range) = self.node_slots.get(ordinal) {
                    let empty = out.request.dense.is_empty() && out.request.rows.is_empty();
                    if !empty && slots + range.len > slot_bound {
                        return out;
                    }
                    slots += range.len;
                    out.request.dense.push(range);
                }
                cursor.next_node += 1;
            }
            cursor.dense = false;
        }
        while let Some(&section_id) = cursor.families.get(cursor.family) {
            if let Some(pool) = self.sparse_pools.get(&section_id) {
                for (row, entries, tiles) in pool.live_rows_from(cursor.next_row) {
                    if !room(slots, bytes, &out) {
                        cursor.next_row = row;
                        return out;
                    }
                    out.walked += 1;
                    let row_bytes = u64::from(entries.len) * 8 + u64::from(tiles.len) * 2 + 8;
                    let empty = out.request.dense.is_empty() && out.request.rows.is_empty();
                    if !empty && bytes + row_bytes > row_bound {
                        cursor.next_row = row;
                        return out;
                    }
                    bytes += row_bytes;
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

    /// The drain's slice: walk on from the cursor and send what it names as
    /// one request, in order with every other. The last one makes the swap
    /// due in the drain it lands.
    pub(super) fn send_growth_slice(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
    ) -> Result<(), ShResidencyDrainError> {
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
