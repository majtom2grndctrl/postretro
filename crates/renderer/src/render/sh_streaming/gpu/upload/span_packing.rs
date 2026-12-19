//! Packing changed probe words and depth-moment texels into copy spans.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use super::*;
use crate::render::sh_streaming::requests::{MomentTexel, WordRequest, WordSpans};
use postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences;

/// One copy region of the depth-moment volume: `rows` texel rows of equal
/// width stacked in y, tightly packed.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct MomentUploadSpan {
    pub(in crate::render::sh_streaming) origin: wgpu::Origin3d,
    pub(in crate::render::sh_streaming) rows: u32,
    pub(in crate::render::sh_streaming) bytes: Vec<u8>,
}

impl MomentUploadSpan {
    pub(in crate::render::sh_streaming) fn row_bytes(&self) -> usize {
        self.bytes.len() / self.rows as usize
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct WordUploadSpan {
    pub(in crate::render::sh_streaming) dense_start: u32,
    pub(in crate::render::sh_streaming) bytes: Vec<u8>,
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
#[cfg(test)]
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

#[cfg(test)]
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
    pub(in crate::render::sh_streaming) compose: Vec<WordUploadSpan>,
    pub(in crate::render::sh_streaming) sampled: Vec<WordUploadSpan>,
    pub(in crate::render::sh_streaming) moments: Vec<MomentUploadSpan>,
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

/// Pack one request's captured words and texels into copy spans: each
/// mirror's spans as captured, and the texels last-per-probe, stacked.
pub(in crate::render::sh_streaming) fn pack_word_request(
    request: &WordRequest,
    grid: [u32; 3],
) -> Result<PackedWordChanges, ShResidencyDrainError> {
    let spans = |words: &WordSpans| {
        words
            .iter()
            .map(|(start, values)| WordUploadSpan {
                dense_start: start,
                bytes: u32_bytes(values),
            })
            .collect()
    };
    Ok(PackedWordChanges {
        compose: spans(&request.compose),
        sampled: spans(&request.sampled),
        moments: stack_moment_texels(&request.moments, grid)?,
    })
}

/// Every streamed moment texel packs here: R the update's id-34 `E[d]`, G
/// from the load's tile references (a tiled probe's reference, otherwise the
/// update's `E[d²]`), B/A the probe's word in `words`. Looking G up as the
/// batch is asked means a reference rewritten before then reaches every
/// texel it writes, whatever order its writers ran in.
#[cfg(test)]
pub(super) fn pack_moment_upload_spans(
    words: &[u32],
    updates: &[(u32, u16, u16)],
    grid: [u32; 3],
    references: &ProbeDepthTileReferences,
) -> Result<Vec<MomentUploadSpan>, ShResidencyDrainError> {
    let texels = capture_moment_texels(words, updates, grid, references)?;
    stack_moment_texels(&texels, grid)
}

/// Each update's texel, in update order, from `words` and `references` as
/// they stand: what a request carries. Every update gets a texel, a probe
/// with no tile reference taking its own `E[d²]` for G. Updates come in
/// ascending runs (a cluster's released words), so G's lookup walks the
/// reference table along each run and searches only where a run starts.
pub(in crate::render::sh_streaming) fn capture_moment_texels(
    words: &[u32],
    updates: &[(u32, u16, u16)],
    grid: [u32; 3],
    references: &ProbeDepthTileReferences,
) -> Result<Vec<MomentTexel>, ShResidencyDrainError> {
    let total = grid_probes(grid)?;
    // A probe past the grid finds no word.
    let words = &words[..(total as usize).min(words.len())];
    let mut second = references.cursor();
    let mut texels = Vec::with_capacity(updates.len());
    for &(dense, mean, mean_sq) in updates {
        let word = *words
            .get(dense as usize)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let second = second.second_channel(dense, mean_sq);
        texels.push((dense, [mean, second, word as u16, (word >> 16) as u16]));
    }
    Ok(texels)
}

fn grid_probes(grid: [u32; 3]) -> Result<u32, ShResidencyDrainError> {
    grid[0]
        .checked_mul(grid[1])
        .filter(|&value| value != 0)
        .and_then(|xy| xy.checked_mul(grid[2]))
        .ok_or(ShResidencyDrainError::SlotOverflow)
}

/// Copy regions for `texels`: the last per probe wins, as ordered per-probe
/// writes would leave it; one row per run of consecutive probes along x;
/// equal rows on consecutive y stack into one region.
pub(in crate::render::sh_streaming) fn stack_moment_texels(
    texels: &[MomentTexel],
    grid: [u32; 3],
) -> Result<Vec<MomentUploadSpan>, ShResidencyDrainError> {
    let total = grid_probes(grid)?;
    let xy = grid[0] * grid[1];
    if texels.iter().any(|&(dense, _)| dense >= total) {
        return Err(ShResidencyDrainError::SlotOverflow);
    }
    // A stable sort keeps duplicates in request order.
    let mut latest = texels.to_vec();
    latest.sort_by_key(|&(dense, _)| dense);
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
    for (dense, texel) in latest {
        let x = dense % grid[0];
        let y = (dense / grid[0]) % grid[1];
        let z = dense / xy;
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
        for value in texel {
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
