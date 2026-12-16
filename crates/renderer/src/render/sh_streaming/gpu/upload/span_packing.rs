//! Packing changed probe words and depth-moment texels into copy spans.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use super::*;
use postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences;

/// One copy region of the depth-moment volume: `rows` texel rows of equal
/// width stacked in y, tightly packed.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MomentUploadSpan {
    pub(super) origin: wgpu::Origin3d,
    pub(super) rows: u32,
    pub(super) bytes: Vec<u8>,
}

impl MomentUploadSpan {
    pub(super) fn row_bytes(&self) -> usize {
        self.bytes.len() / self.rows as usize
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct WordUploadSpan {
    pub(super) dense_start: u32,
    pub(super) bytes: Vec<u8>,
}

/// Longest run of unchanged words a span re-uploads to join its neighbors.
/// Each word mirror equals its GPU buffer outside the changed set (every
/// mutation is uploaded in the drain that makes it, and a rolled-back install
/// uploads nothing), so a filled gap rewrites identical values. One copy
/// command costs far more than a kilobyte of staging.
pub(super) const WORD_SPAN_MAX_GAP: u32 = 256;

pub(super) fn pack_word_upload_spans(
    words: &[u32],
    changed: impl IntoIterator<Item = u32>,
) -> Result<Vec<WordUploadSpan>, ShResidencyDrainError> {
    let mut changed: Vec<u32> = changed.into_iter().collect();
    changed.sort_unstable();
    changed.dedup();
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for dense in changed {
        if dense as usize >= words.len() {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        match ranges.last_mut() {
            Some((_, end)) if dense - *end <= WORD_SPAN_MAX_GAP => *end = dense + 1,
            _ => ranges.push((dense, dense + 1)),
        }
    }
    Ok(ranges
        .into_iter()
        .map(|(start, end)| WordUploadSpan {
            dense_start: start,
            bytes: u32_bytes(&words[start as usize..end as usize]),
        })
        .collect())
}

/// Every streamed moment texel packs here: R the update's id-34 `E[d]`, G
/// from the load's tile references (a tiled probe's reference, otherwise the
/// update's `E[d²]`), B/A the probe's word in `words`. Looking G up at pack
/// time means a reference rewritten before the batch packs reaches every
/// texel the batch writes, whatever order its writers ran in.
pub(super) fn pack_moment_upload_spans(
    words: &[u32],
    updates: &[(u32, u16, u16)],
    grid: [u32; 3],
    references: &ProbeDepthTileReferences,
) -> Result<Vec<MomentUploadSpan>, ShResidencyDrainError> {
    let xy = grid[0]
        .checked_mul(grid[1])
        .filter(|&value| value != 0)
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let total = xy
        .checked_mul(grid[2])
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    // The last update wins exactly as it did with ordered per-probe queue
    // writes. A stable sort keeps duplicates in update order.
    for &(dense, _, _) in updates {
        if dense >= total || dense as usize >= words.len() {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
    }
    let mut latest = updates.to_vec();
    latest.sort_by_key(|&(dense, _, _)| dense);
    latest.dedup_by(|later, earlier| {
        if later.0 == earlier.0 {
            *earlier = *later;
            true
        } else {
            false
        }
    });
    // Texel rows first: one per run of consecutive probes along x.
    let mut row_spans: Vec<MomentUploadSpan> = Vec::new();
    let mut previous_dense: Option<u32> = None;
    for (dense, mean, mean_sq) in latest {
        let x = dense % grid[0];
        let y = (dense / grid[0]) % grid[1];
        let z = dense / xy;
        let word = words[dense as usize];
        let contiguous =
            previous_dense.is_some_and(|previous| previous.checked_add(1) == Some(dense)) && x != 0;
        if !contiguous {
            row_spans.push(MomentUploadSpan {
                origin: wgpu::Origin3d { x, y, z },
                rows: 1,
                bytes: Vec::new(),
            });
        }
        let span = row_spans.last_mut().expect("the first probe starts a span");
        let second = references.second_channel(dense, mean_sq);
        for value in [mean, second, word as u16, (word >> 16) as u16] {
            span.bytes.extend_from_slice(&value.to_le_bytes());
        }
        previous_dense = Some(dense);
    }
    // Then stack rows of equal x extent on consecutive y into one region; a
    // cluster's box of probes becomes about one copy per z slice.
    let mut spans: Vec<MomentUploadSpan> = Vec::new();
    let mut open = std::collections::HashMap::<(u32, u32, usize), usize>::new();
    for row in row_spans {
        let key = (row.origin.z, row.origin.x, row.bytes.len());
        if let Some(&index) = open.get(&key) {
            let region = &mut spans[index];
            if region.origin.y + region.rows == row.origin.y {
                region.rows += 1;
                region.bytes.extend_from_slice(&row.bytes);
                continue;
            }
        }
        open.insert(key, spans.len());
        spans.push(row);
    }
    Ok(spans)
}
