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
pub(in crate::render::sh_streaming) const WORD_SPAN_MAX_GAP: u32 = 256;

/// A half-open dense range a word upload copies whole from its mirror.
pub(in crate::render::sh_streaming) type WordRun = (u32, u32);

/// Append the runs of `changed` to `runs`: two changed words share a run when
/// at most `max_gap` unchanged words lie between them. `changed` is sorted and
/// deduplicated in place; an index past `words_len` is refused.
pub(in crate::render::sh_streaming) fn bridge_word_runs(
    changed: &mut Vec<u32>,
    max_gap: u32,
    words_len: usize,
    runs: &mut Vec<WordRun>,
) -> Result<(), ShResidencyDrainError> {
    changed.sort_unstable();
    changed.dedup();
    let first = runs.len();
    for &dense in changed.iter() {
        if dense as usize >= words_len {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        match runs[first..].last_mut() {
            Some((_, end)) if dense - *end <= max_gap => *end = dense + 1,
            _ => runs.push((dense, dense + 1)),
        }
    }
    Ok(())
}

/// One span per group of `runs` (any order, overlaps allowed) at most
/// `max_gap` words apart, each copied from `words`: a word several runs name
/// is copied once.
fn word_spans_from_runs(words: &[u32], runs: &mut [WordRun], max_gap: u32) -> Vec<WordUploadSpan> {
    runs.sort_unstable();
    let mut merged: Vec<WordRun> = Vec::with_capacity(runs.len());
    for &(start, end) in runs.iter() {
        match merged.last_mut() {
            Some((_, last_end)) if start.saturating_sub(*last_end) <= max_gap => {
                *last_end = (*last_end).max(end);
            }
            _ => merged.push((start, end)),
        }
    }
    merged
        .into_iter()
        .map(|(start, end)| WordUploadSpan {
            dense_start: start,
            bytes: u32_bytes(&words[start as usize..end as usize]),
        })
        .collect()
}

pub(super) fn pack_word_upload_spans(
    words: &[u32],
    changed: impl IntoIterator<Item = u32>,
) -> Result<Vec<WordUploadSpan>, ShResidencyDrainError> {
    let mut changed: Vec<u32> = changed.into_iter().collect();
    let mut runs = Vec::new();
    bridge_word_runs(&mut changed, WORD_SPAN_MAX_GAP, words.len(), &mut runs)?;
    Ok(word_spans_from_runs(words, &mut runs, WORD_SPAN_MAX_GAP))
}

/// One batch's compose words, sampled words and moment texels, packed from
/// the mirrors as they stand when packed.
pub(in crate::render::sh_streaming) struct PackedWordChanges {
    pub(super) compose: Vec<WordUploadSpan>,
    pub(super) sampled: Vec<WordUploadSpan>,
    pub(super) moments: Vec<MomentUploadSpan>,
}

#[cfg(test)]
impl PackedWordChanges {
    pub(in crate::render::sh_streaming) fn staged_bytes(&self) -> u64 {
        let words = self.compose.iter().chain(&self.sampled);
        let moments = self.moments.iter().map(|span| span.bytes.len());
        (words.map(|span| span.bytes.len()).sum::<usize>() + moments.sum::<usize>()) as u64
    }

    pub(in crate::render::sh_streaming) fn copy_count(&self) -> u64 {
        (self.compose.len() + self.sampled.len() + self.moments.len()) as u64
    }

    pub(in crate::render::sh_streaming) fn moment_copy_count(&self) -> u64 {
        self.moments.len() as u64
    }

    /// Land these copies on CPU stand-ins for the compose and sampled word
    /// buffers and the moment texture (one texel per dense index).
    pub(in crate::render::sh_streaming) fn apply_to(
        &self,
        compose: &mut [u32],
        sampled: &mut [u32],
        moments: &mut [[u16; 4]],
        grid: [u32; 3],
    ) {
        let land = |spans: &[WordUploadSpan], words: &mut [u32]| {
            for span in spans {
                for (index, word) in span.bytes.as_chunks::<4>().0.iter().enumerate() {
                    words[span.dense_start as usize + index] = u32::from_le_bytes(*word);
                }
            }
        };
        land(&self.compose, compose);
        land(&self.sampled, sampled);
        for span in &self.moments {
            let width = span.row_bytes() / 8;
            for (index, texel) in span.bytes.as_chunks::<8>().0.iter().enumerate() {
                let (row, x) = ((index / width) as u32, (index % width) as u32);
                let dense = span.origin.x
                    + x
                    + (span.origin.y + row) * grid[0]
                    + span.origin.z * grid[0] * grid[1];
                let half = |at: usize| u16::from_le_bytes([texel[at], texel[at + 1]]);
                moments[dense as usize] = [half(0), half(2), half(4), half(6)];
            }
        }
    }
}

/// Pack a batch's changed words once per mirror: each mirror's runs join
/// where at most `across_gap` words separate them, and `samples` (dense,
/// `E[d]`, `E[d²]`, last one per probe winning) become moment texels.
#[allow(clippy::too_many_arguments)]
pub(in crate::render::sh_streaming) fn pack_word_changes(
    compose_words: &[u32],
    sampled_words: &[u32],
    compose_runs: &mut [WordRun],
    sampled_runs: &mut [WordRun],
    samples: &[(u32, u16, u16)],
    across_gap: u32,
    grid: [u32; 3],
    references: &ProbeDepthTileReferences,
) -> Result<PackedWordChanges, ShResidencyDrainError> {
    let moments = pack_moment_upload_spans(sampled_words, samples, grid, references)?;
    let fits =
        |runs: &[WordRun], words: &[u32]| runs.iter().all(|&(_, end)| end as usize <= words.len());
    if !fits(compose_runs, compose_words) || !fits(sampled_runs, sampled_words) {
        return Err(ShResidencyDrainError::SlotOverflow);
    }
    Ok(PackedWordChanges {
        compose: word_spans_from_runs(compose_words, compose_runs, across_gap),
        sampled: word_spans_from_runs(sampled_words, sampled_runs, across_gap),
        moments,
    })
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
