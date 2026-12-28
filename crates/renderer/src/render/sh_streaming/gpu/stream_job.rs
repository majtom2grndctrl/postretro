//! SH's stream jobs: the target handles a request names, and each job's
//! build into a batch of records on the stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

use std::sync::Arc;

use super::install_job::write_install;
use super::upload::{MomentUploadSpan, WordUploadSpan, pack_word_request};
use super::*;
use crate::render::mover_channel::{MoverChannelResources, NO_BASE};
use crate::render::sh_streaming::requests::{InstallRequest, MoverTable, WordRequest};
use crate::render::stream_thread::{BuiltBatch, PayloadHold, StreamJob};
use crate::render::uploads::SliceBound;
use crate::render::uploads::span_fill::{FillSpans, SPAN_FILL_MIN_SPANS, SpanFill};

/// The handles an SH request's targets resolve to, taken when it is sent:
/// the generation it names. Tracked handles, so their ledger rows stay
/// while the job waits to build.
pub(in crate::render::sh_streaming) struct ShStreamTargets {
    compose_indirection: GpuBuffer,
    depth_moments: GpuTexture,
    /// Each sparse family's row-pair buffer, and, while a growth of that
    /// family spreads, its arrived generation's after it: a clear lands in
    /// both.
    row_pairs: Vec<(u32, GpuBuffer)>,
    mover_tables: [GpuBuffer; 2],
    grid: [u32; 3],
    /// The span fill zeroing dispatches through; `None` zeroes with a copy
    /// per span (the test reference).
    fill: Option<SpanFill>,
    /// The fewest one-value spans a request fills rather than copies.
    fill_min_spans: usize,
}

impl StreamingGpuPools {
    /// The current generation's targets for a request.
    pub(in crate::render::sh_streaming) fn stream_targets(
        &self,
        mover_channel: &MoverChannelResources,
        grid: [u32; 3],
    ) -> Arc<ShStreamTargets> {
        let mut row_pairs: Vec<(u32, GpuBuffer)> =
            [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
                .into_iter()
                .filter_map(|section| {
                    self.row_pair_target(section, 0)
                        .ok()
                        .map(|buffer| (section, buffer.clone()))
                })
                .collect();
        if let Some(spread) = self.spread_targets() {
            row_pairs.extend(
                spread
                    .sparse
                    .into_iter()
                    .map(|(section, family)| (section, family.row_pairs)),
            );
        }
        Arc::new(ShStreamTargets {
            compose_indirection: self.compose_indirection.clone(),
            depth_moments: self.depth_moments.clone(),
            row_pairs,
            mover_tables: mover_channel.table_buffers(),
            grid,
            fill: self.span_fill.clone(),
            fill_min_spans: self.span_fill_min_spans,
        })
    }

    /// Zero with a copy per span from here on, as before span fills: the
    /// reference the fill's GPU result is tested against.
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn zero_with_copies(&mut self) {
        self.span_fill = None;
    }

    /// Fill a request's one-value spans once it has `spans` of them (tests:
    /// small fixtures fill at 1).
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn set_span_fill_min_spans(&mut self, spans: usize) {
        self.span_fill_min_spans = spans;
    }
}

/// The fewest one-value spans a level's requests fill rather than copy.
pub(in crate::render::sh_streaming) const DEFAULT_SPAN_FILL_MIN_SPANS: usize = SPAN_FILL_MIN_SPANS;

/// One SH batch to build on the stream thread.
pub(in crate::render::sh_streaming) enum ShStreamJob {
    /// A promotion and eviction pass's words, or a victim round's: packed
    /// here from the values the request captured.
    Words {
        request: WordRequest,
        targets: Arc<ShStreamTargets>,
        /// The landing bound: no record it stages is larger.
        record_cap: SliceBound,
    },
    /// A placed install: its payload parsed, packed and staged here, and
    /// dropped here once built.
    Install {
        request: InstallRequest,
        targets: Arc<ShInstallTargets>,
        /// The landing bound: no record it stages is larger.
        record_cap: SliceBound,
        /// The payload's bytes on the stream's host row, until it drops.
        held: PayloadHold,
    },
    /// One drain's growth slice: whole live records copied from the live
    /// generation into the arrived one, on the GPU. Stages nothing.
    GrowthSlice {
        request: super::GrowthSliceRequest,
        targets: Arc<super::GrowthSliceTargets>,
        /// The landing bound: no record it copies is larger, but one alone.
        record_cap: SliceBound,
    },
    /// A shrink's moves in one drain: whole live records copied below the
    /// pool's new size in the live generation, then the words naming them.
    Move {
        request: super::MoveRequest,
        targets: Arc<super::MoveTargets>,
        /// The landing bound: no record it copies is larger, but one alone.
        record_cap: SliceBound,
    },
    /// A batch a test packed with its targets' handles: staged, recorded and
    /// finished here; its byte vector goes back to the frame.
    #[cfg(test)]
    Packed(StagedUploads),
    /// A build that fails (tests: a failed build is fatal).
    #[cfg(test)]
    Fail(String),
}

impl StreamJob for ShStreamJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        match *self {
            Self::Words {
                request,
                targets,
                record_cap,
            } => {
                let mut uploads = StagedUploads::from_scratch(scratch, 0);
                // Fill records split at the bound; copies are a record each.
                uploads.set_record_cap(record_cap);
                write_word_request(&mut uploads, &request, &targets, record_cap)
                    .map_err(|error| error.to_string())?;
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: false,
                })
            }
            Self::Install {
                request,
                targets,
                record_cap,
                held,
            } => {
                let mut uploads = StagedUploads::from_scratch(scratch, request.chunk.bytes.len());
                uploads.set_record_cap(record_cap);
                let written = write_install(&mut uploads, &request, &targets);
                // The payload's bytes free here, on the stream thread.
                drop(request);
                drop(held);
                written.map_err(|error| error.to_string())?;
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: false,
                })
            }
            Self::GrowthSlice {
                request,
                targets,
                record_cap,
            } => {
                let mut uploads = StagedUploads::from_scratch(scratch, 0);
                uploads.set_record_cap(record_cap);
                super::growth::write_growth_slice(&mut uploads, &request, &targets)
                    .map_err(|error| error.to_string())?;
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: false,
                })
            }
            Self::Move {
                request,
                targets,
                record_cap,
            } => {
                let mut uploads = StagedUploads::from_scratch(scratch, 0);
                uploads.set_record_cap(record_cap);
                super::growth::write_moves(&mut uploads, &request, &targets)
                    .map_err(|error| error.to_string())?;
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: false,
                })
            }
            #[cfg(test)]
            Self::Packed(uploads) => {
                drop(scratch);
                Ok(BuiltBatch {
                    uploads,
                    return_scratch: true,
                })
            }
            #[cfg(test)]
            Self::Fail(reason) => {
                drop(scratch);
                Err(reason)
            }
        }
    }
}

/// Stage a word request. None of its records names another's data, so its
/// slices may end between any two.
///
/// With a span fill, and at least `fill_min_spans` one-value spans (fewer
/// cost less as copies: `SPAN_FILL_MIN_SPANS`), every write of one value goes
/// first, as one fill per buffer (more only past a record's size), and
/// consecutive fills record as one compute pass: row-pair clears, the
/// compose spans whose captured words are all zero (an eviction's), and
/// released mover cells.
/// Then the copies: the other compose spans, then moment texels. The compose
/// spans are disjoint whenever a request captured them at once, so their
/// fill and their copies touch different words and their order within the
/// request is free; spans that overlap (pieces appended unmerged) keep a
/// copy each, in order, and no fill.
///
/// With no fill (the test reference), as before span fills: row-pair clears,
/// compose spans, moment texels, mover releases, each run of one value a copy
/// of adjacent slots cut at `record_cap`.
pub(super) fn write_word_request(
    uploads: &mut StagedUploads,
    request: &WordRequest,
    targets: &ShStreamTargets,
    record_cap: SliceBound,
) -> Result<(), ShResidencyDrainError> {
    let packed = pack_word_request(request, targets.grid)?;
    let fills = disjoint(&packed.compose);
    let filled = |span: &WordUploadSpan| fills && is_zero(span);
    let one_value_spans = request.row_clears.len()
        + request.mover_releases.len()
        + packed.compose.iter().filter(|span| filled(span)).count();
    let fill = targets
        .fill
        .as_ref()
        .filter(|_| one_value_spans >= targets.fill_min_spans.max(1));
    let Some(fill) = fill else {
        write_row_clear_copies(uploads, request, targets, record_cap)?;
        write_word_copies(uploads, &targets.compose_indirection, packed.compose.iter())?;
        write_moments(uploads, targets, &packed.moments)?;
        return write_mover_release_copies(uploads, request, targets, record_cap);
    };
    let mut spans = FillSpans::default();
    for (section_id, rows) in fill_runs(row_clear_slots(request), 1, usize::MAX)
        .chunk_by(|a, b| a.0 == b.0)
        .map(|family| (family[0].0, family))
    {
        spans.clear();
        for &(_, row, count) in rows {
            spans.push(
                word_index(row * ROW_PAIR_WORDS)?,
                word_index(count as u64 * ROW_PAIR_WORDS)?,
            );
        }
        for buffer in targets.row_pairs_of(section_id)? {
            uploads.write_span_fill(buffer, fill, 0, &spans)?;
        }
    }
    spans.clear();
    for span in packed.compose.iter().filter(|span| filled(span)) {
        spans.push(span.dense_start, word_index(span.bytes.len() as u64 / 4)?);
    }
    if !spans.is_empty() {
        uploads.write_span_fill(&targets.compose_indirection, fill, 0, &spans)?;
    }
    for (table, cells) in fill_runs(mover_release_slots(request), 4, usize::MAX)
        .chunk_by(|a, b| a.0 == b.0)
        .map(|table| (table[0].0, table))
    {
        spans.clear();
        for &(_, offset, count) in cells {
            spans.push(word_index(offset / 4)?, word_index(count as u64)?);
        }
        uploads.write_span_fill(targets.mover_table(table), fill, NO_BASE, &spans)?;
    }
    write_word_copies(
        uploads,
        &targets.compose_indirection,
        packed.compose.iter().filter(|span| !filled(span)),
    )?;
    write_moments(uploads, targets, &packed.moments)
}

/// Stage the compose words, then the moment texels, that repoint moved nodes:
/// a copy a span.
pub(super) fn write_moved_words(
    uploads: &mut StagedUploads,
    request: &WordRequest,
    targets: &ShStreamTargets,
) -> Result<(), ShResidencyDrainError> {
    let packed = pack_word_request(request, targets.grid)?;
    write_word_copies(uploads, &targets.compose_indirection, packed.compose.iter())?;
    write_moments(uploads, targets, &packed.moments)
}

/// A row pair's bytes, and its words.
const ROW_PAIR: [u8; 8] = [0; 8];
const ROW_PAIR_WORDS: u64 = (ROW_PAIR.len() / std::mem::size_of::<u32>()) as u64;

fn row_clear_slots(request: &WordRequest) -> impl Iterator<Item = (u32, u64)> + '_ {
    request
        .row_clears
        .iter()
        .map(|&(section_id, row)| (section_id, u64::from(row)))
}

fn mover_release_slots(request: &WordRequest) -> impl Iterator<Item = (MoverTable, u64)> + '_ {
    request.mover_releases.iter().copied()
}

impl ShStreamTargets {
    /// Every row-pair buffer a clear of a `section_id` row writes: the live
    /// generation's, then a spread's.
    fn row_pairs_of(
        &self,
        section_id: u32,
    ) -> Result<impl Iterator<Item = &GpuBuffer>, ShResidencyDrainError> {
        if !self
            .row_pairs
            .iter()
            .any(|(section, _)| *section == section_id)
        {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "a cleared sparse row names no row-pair buffer",
            });
        }
        Ok(self
            .row_pairs
            .iter()
            .filter(move |(section, _)| *section == section_id)
            .map(|(_, buffer)| buffer))
    }

    fn mover_table(&self, table: MoverTable) -> &GpuBuffer {
        match table {
            MoverTable::Direct => &self.mover_tables[0],
            MoverTable::Bounce => &self.mover_tables[1],
        }
    }
}

/// Each run of adjacent cleared row pairs as a zero copy, cut at
/// `record_cap`.
fn write_row_clear_copies(
    uploads: &mut StagedUploads,
    request: &WordRequest,
    targets: &ShStreamTargets,
    record_cap: SliceBound,
) -> Result<(), ShResidencyDrainError> {
    let max_rows = max_run(record_cap, ROW_PAIR.len());
    for (section_id, row, rows) in fill_runs(row_clear_slots(request), 1, max_rows) {
        for buffer in targets.row_pairs_of(section_id)? {
            uploads.write_buffer_fill(buffer, row * 8, &ROW_PAIR, rows)?;
            uploads.end_record();
        }
    }
    Ok(())
}

/// Each run of adjacent released mover cells as a copy of their no-base
/// word, cut at `record_cap`.
fn write_mover_release_copies(
    uploads: &mut StagedUploads,
    request: &WordRequest,
    targets: &ShStreamTargets,
    record_cap: SliceBound,
) -> Result<(), ShResidencyDrainError> {
    let base = NO_BASE.to_le_bytes();
    let max_cells = max_run(record_cap, base.len());
    for (table, offset, cells) in fill_runs(mover_release_slots(request), 4, max_cells) {
        uploads.write_buffer_fill(targets.mover_table(table), offset, &base, cells)?;
        uploads.end_record();
    }
    Ok(())
}

/// Each word span a copy and a record.
fn write_word_copies<'a>(
    uploads: &mut StagedUploads,
    buffer: &GpuBuffer,
    spans: impl Iterator<Item = &'a WordUploadSpan>,
) -> Result<(), ShResidencyDrainError> {
    for span in spans {
        uploads.write_buffer(
            buffer,
            u64::from(span.dense_start) * std::mem::size_of::<u32>() as u64,
            &span.bytes,
        )?;
        uploads.end_record();
    }
    Ok(())
}

/// Each stacked moment region a copy and a record.
fn write_moments(
    uploads: &mut StagedUploads,
    targets: &ShStreamTargets,
    moments: &[MomentUploadSpan],
) -> Result<(), ShResidencyDrainError> {
    for span in moments {
        let row_bytes =
            u32::try_from(span.row_bytes()).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
        uploads.write_texture(
            &targets.depth_moments,
            span.origin,
            &span.bytes,
            row_bytes,
            span.rows,
            wgpu::Extent3d {
                width: row_bytes / 8,
                height: span.rows,
                depth_or_array_layers: 1,
            },
        )?;
        uploads.end_record();
    }
    Ok(())
}

/// A u32 word index or count, refused past `u32::MAX`.
fn word_index(value: u64) -> Result<u32, ShResidencyDrainError> {
    u32::try_from(value).map_err(|_| ShResidencyDrainError::SlotOverflow)
}

/// Whether every captured word of `span` is zero.
fn is_zero(span: &WordUploadSpan) -> bool {
    span.bytes.iter().all(|&byte| byte == 0)
}

/// Whether `spans` run in ascending order with no word in two of them.
fn disjoint(spans: &[WordUploadSpan]) -> bool {
    let mut end = 0u64;
    spans.iter().all(|span| {
        let start = u64::from(span.dense_start);
        let fits = start >= end;
        end = start + span.bytes.len() as u64 / 4;
        fits
    })
}

/// The most slots of `slot_bytes` one fill record holds under `record_cap`.
fn max_run(record_cap: SliceBound, slot_bytes: usize) -> usize {
    (record_cap.bytes / slot_bytes as u64).max(1) as usize
}

/// Sorted, deduplicated `(key, slot)` writes as `(key, first slot, count)`
/// runs, a run's slots `step` apart and at most `max_run` of them.
fn fill_runs<K: Ord + Copy>(
    writes: impl Iterator<Item = (K, u64)>,
    step: u64,
    max_run: usize,
) -> Vec<(K, u64, usize)> {
    let mut writes: Vec<(K, u64)> = writes.collect();
    writes.sort_unstable();
    writes.dedup();
    let mut runs: Vec<(K, u64, usize)> = Vec::new();
    for (key, slot) in writes {
        match runs.last_mut() {
            Some((last_key, first, count))
                if *last_key == key
                    && *count < max_run
                    && *first + *count as u64 * step == slot =>
            {
                *count += 1;
            }
            _ => runs.push((key, slot, 1)),
        }
    }
    runs
}

#[cfg(test)]
#[path = "stream_job_fill_tests.rs"]
mod fill_tests;

#[cfg(test)]
mod tests {
    use super::*;

    // Adjacent row clears are one copy however the request ordered them, a
    // repeat adds nothing, and a run stops at a gap, a family change or the
    // record cap.
    #[test]
    fn fill_runs_join_adjacent_slots_per_key_up_to_the_cap() {
        let writes = [(27, 29), (27, 27), (41, 28), (27, 28), (27, 29), (27, 31)];
        assert_eq!(
            fill_runs(writes.into_iter(), 1, 8),
            [(27, 27, 3), (27, 31, 1), (41, 28, 1)]
        );
        assert_eq!(
            fill_runs(writes.into_iter(), 1, 2),
            [(27, 27, 2), (27, 29, 1), (27, 31, 1), (41, 28, 1)]
        );
        let releases = [
            (MoverTable::Bounce, 8),
            (MoverTable::Bounce, 4),
            (MoverTable::Direct, 8),
        ];
        assert_eq!(
            fill_runs(releases.into_iter(), 4, 8),
            [(MoverTable::Direct, 8, 1), (MoverTable::Bounce, 4, 2)]
        );
    }
}
