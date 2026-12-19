//! SH streaming's write requests: plain data, captured in the drain that asks.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)
//!
//! A request names its targets and carries the values to write: the words
//! and moment texels as the mirrors and the tile-reference table hold them at
//! the request. The stream thread packs and stages it later; by then the
//! mirrors have moved on, but they move in request order, so what the GPU
//! holds once a request lands is what the mirrors held when it was asked.
//! Nothing here names a GPU type (grep gate in `stream_tests.rs`).

use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;

use super::ShResidencyDrainError;
use super::patches::SlotRun;
use super::payload::SparseInstallPlan;
use crate::render::mover_channel::ChannelCellWrites;

/// Mover-channel table a cell release writes, by its index in the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum MoverTable {
    Direct,
    Bounce,
}

impl MoverTable {
    pub(super) fn from_index(index: usize) -> Self {
        if index == 0 {
            Self::Direct
        } else {
            Self::Bounce
        }
    }
}

/// Word spans of one indirection buffer: each a start index into the dense
/// grid and its length, with every word's value in `words`, in span order.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct WordSpans {
    pub(super) spans: Vec<(u32, u32)>,
    pub(super) words: Vec<u32>,
}

impl WordSpans {
    /// Each span with its values.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, &[u32])> {
        let mut at = 0usize;
        self.spans.iter().map(move |&(start, len)| {
            let words = &self.words[at..at + len as usize];
            at += len as usize;
            (start, words)
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Append the mirror's words over each merged run.
    pub(super) fn capture(
        &mut self,
        mirror: &[u32],
        runs: &[(u32, u32)],
    ) -> Result<(), ShResidencyDrainError> {
        for &(start, end) in runs {
            let words = mirror
                .get(start as usize..end as usize)
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
            self.spans.push((start, end - start));
            self.words.extend_from_slice(words);
        }
        Ok(())
    }
}

/// One probe's moment texel as the sampler reads it: `E[d]`, the second
/// channel (its tile reference or `E[d²]`), and its sampled word in B/A.
pub(super) type MomentTexel = (u32, [u16; 4]);

/// One promotion and eviction pass's writes, or one victim round's: the
/// zeroed and published words, the moment texels, the cleared row pairs and
/// the released mover cells. Packed into copies on the stream thread.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct WordRequest {
    /// `(sparse family, row)`: each pair zeroed. Checked against the row
    /// table at request.
    pub(super) row_clears: Vec<(u32, u32)>,
    pub(super) compose: WordSpans,
    pub(super) sampled: WordSpans,
    /// In request order: the last texel per probe wins.
    pub(super) moments: Vec<MomentTexel>,
    /// A released cell's base word, by table and byte offset.
    pub(super) mover_releases: Vec<(MoverTable, u64)>,
}

impl WordRequest {
    pub(super) fn is_empty(&self) -> bool {
        self.row_clears.is_empty()
            && self.compose.is_empty()
            && self.sampled.is_empty()
            && self.moments.is_empty()
            && self.mover_releases.is_empty()
    }

    /// Append a captured piece's words and texels after this request's own,
    /// keeping their order. A list this request has nothing in yet takes the
    /// piece's whole, so a request's one capture moves rather than copies.
    pub(super) fn append(&mut self, piece: WordRequest) {
        let WordRequest {
            row_clears,
            compose,
            sampled,
            moments,
            mover_releases,
        } = piece;
        append_or_take(&mut self.row_clears, row_clears);
        append_or_take(&mut self.compose.spans, compose.spans);
        append_or_take(&mut self.compose.words, compose.words);
        append_or_take(&mut self.sampled.spans, sampled.spans);
        append_or_take(&mut self.sampled.words, sampled.words);
        append_or_take(&mut self.moments, moments);
        append_or_take(&mut self.mover_releases, mover_releases);
    }
}

fn append_or_take<T>(list: &mut Vec<T>, piece: Vec<T>) {
    if list.is_empty() {
        *list = piece;
    } else {
        list.extend(piece);
    }
}

/// One placed install's writes, captured in the drain that placed it: its
/// payload, which moves here at the send and is dropped on the stream thread
/// once built, and everything placement decided about where it goes. The
/// stream thread parses the payload's sparse bodies, packs its tiles and
/// stages it all; nothing here can refuse it any more.
#[derive(Debug)]
pub(super) struct InstallRequest {
    pub(super) chunk: DecodedClusterShPayload,
    /// The live slots each node it writes first lands on.
    pub(super) local_slots: Vec<SlotRun>,
    /// The sparse rows it writes first: row headers and placed ranges.
    pub(super) sparse: Vec<SparseInstallPlan>,
    /// The compose words it publishes, bridged words included, as the mirror
    /// held them at placement.
    pub(super) compose: WordSpans,
    /// Its mover-channel cells: where each lands, which the stream thread
    /// builds from the payload's rows, and each pooled cell's base.
    pub(super) mover_cells: ChannelCellWrites,
}

/// Merge `runs` (any order, overlaps allowed) where at most `max_gap` words
/// separate them, in place: what one copy per merged run writes. A batch's
/// runs arrive as one ascending list per cluster, which the stable sort
/// merges as sorted runs rather than sorting them whole.
pub(super) fn merge_word_runs(runs: &mut Vec<(u32, u32)>, max_gap: u32) {
    runs.sort();
    let mut merged = 0usize;
    for at in 0..runs.len() {
        let (start, end) = runs[at];
        if let Some((_, last_end)) = merged.checked_sub(1).map(|last| &mut runs[last])
            && start.saturating_sub(*last_end) <= max_gap
        {
            *last_end = (*last_end).max(end);
            continue;
        }
        runs[merged] = (start, end);
        merged += 1;
    }
    runs.truncate(merged);
}
