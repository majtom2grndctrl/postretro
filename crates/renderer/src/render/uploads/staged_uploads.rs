//! One shared staging allocation per frame or residency upload batch.
//!
//! `Queue::write_buffer` and `Queue::write_texture` allocate a driver staging
//! buffer per call, roughly 40 µs each on Metal. A real cluster install issues
//! thousands of small writes (tile spans, scattered probe words, sparse CSR
//! pairs), so per-call allocation, not bytes, dominated its CPU cost. A batch
//! packs every write into one mapped staging buffer and records ordered copies
//! into one command buffer, so upload cost scales with copied bytes and copy
//! count.
//!
//! Copies preserve write order, including overlapping ranges. `UploadQueue`
//! consumes pending frame writes before the first subsequent scene or drain
//! submission. Raw queue writes execute ahead of submitted copies, so a raw
//! write must never follow a pending staged write to the same resource; the
//! upload chokepoint asserts this and the source drift gate owns raw escapes.
//!
//! A streamed batch is also cut into slices that land a bounded amount per
//! drain (`stream_thread`). Its writer marks records, the units no slice
//! splits, and stages the writes that name other writes' data (row pairs,
//! words) apart, so they land in the batch's last slice, after what they name.

use super::UploadError;
use super::span_fill::{
    FillRecord, FillSpans, SPAN_FILL_ENTRY_BYTES, SPAN_FILL_LIST_ENTRIES, SpanFill, fill_charge,
};
use super::staging_pool::StagingPool;
use crate::render::{GpuBuffer, GpuDevice};

#[inline]
fn gpu_call<T>(call: impl FnOnce() -> T) -> T {
    #[cfg(test)]
    {
        super::allocation_tests::exclude_wgpu(call)
    }
    #[cfg(not(test))]
    {
        call()
    }
}

const TEXTURE_ROW_ALIGNMENT: usize = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
const BUFFER_ALIGNMENT: usize = wgpu::COPY_BUFFER_ALIGNMENT as usize;

// A staged copy holds a plain handle clone of its target, taken from any
// buffer or texture reference, tracked or not. It lives only until the batch
// records into a submit. A frame batch submits before the frame closes its
// memory epoch, so a target dropped meanwhile still leaves the ledger only
// after the work that copies into it completes. A streamed batch records on
// the stream thread and lands drains later: its job holds the tracked
// handles of its targets until it is built, and a target's owner keeps it
// until every request naming it has landed and that submission completed (an
// SH growth's retired generation drops behind a fence armed then).
enum StagedCopy {
    Buffer {
        target: wgpu::Buffer,
        source_offset: u64,
        target_offset: u64,
        size: u64,
    },
    Texture {
        target: wgpu::Texture,
        mip_level: u32,
        source_offset: u64,
        bytes_per_row: u32,
        rows_per_image: u32,
        origin: wgpu::Origin3d,
        extent: wgpu::Extent3d,
    },
    /// One span-fill dispatch: its list of `entries` (header included) at
    /// `source_offset`, copied into `fill`'s list buffer, then dispatched
    /// into `target`. Counts `charge` copies against a slice's bound.
    Fill {
        target: wgpu::Buffer,
        fill: SpanFill,
        source_offset: u64,
        entries: u32,
        charge: u32,
    },
    /// A region of one texture copied into the same region of another, on
    /// the GPU: a growth slice's record. Stages nothing.
    TextureToTexture {
        source: wgpu::Texture,
        target: wgpu::Texture,
        origin: wgpu::Origin3d,
        extent: wgpu::Extent3d,
    },
    /// A range of one buffer copied into another, on the GPU: a growth
    /// slice's record. Stages nothing.
    BufferToBuffer {
        source: wgpu::Buffer,
        source_offset: u64,
        target: wgpu::Buffer,
        target_offset: u64,
        size: u64,
    },
}

/// The most a streamed batch lands in one slice: staged bytes and copy
/// commands, a span fill counted at its copy equivalent (`fill_charge`). A
/// record larger than either is a slice of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SliceBound {
    pub(crate) bytes: u64,
    pub(crate) copies: u32,
}

/// The end of one record: copies and bytes staged up to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecordMark {
    copies_end: usize,
    bytes_end: usize,
    /// Copy commands charged up to it, a fill at its equivalent.
    charge_end: u64,
    /// Bytes GPU-to-GPU copies move up to it: they stage none, but count
    /// against a slice's bytes as staged ones do.
    gpu_bytes_end: u64,
    /// A write that names other writes' data: it lands in the last slice.
    naming: bool,
}

/// One slice of a sealed batch: its copies, and the staged bytes they read.
/// `bytes.start` is aligned down to the texture row alignment, so every
/// copy's source offset keeps its alignment once rebased.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SlicePlan {
    pub(crate) copies: std::ops::Range<usize>,
    pub(crate) bytes: std::ops::Range<usize>,
    /// The records it lands, by index in the batch: no slice ends inside one.
    pub(crate) records: std::ops::Range<usize>,
    /// Copy commands it counts against the bound, a fill at its equivalent.
    pub(crate) charge: u64,
    /// Bytes its GPU-to-GPU copies move.
    pub(crate) gpu_bytes: u64,
}

/// Recorded residency writes awaiting one staging allocation and submission.
#[derive(Default)]
pub(crate) struct StagedUploads {
    bytes: Vec<u8>,
    copies: Vec<StagedCopy>,
    /// Copy commands charged so far, each fill at its equivalent.
    charge: u64,
    /// Bytes GPU-to-GPU copies move so far.
    gpu_bytes: u64,
    merge_contiguous: bool,
    /// Closed records; a batch never marked is one record per copy.
    records: Vec<RecordMark>,
    /// The first copy of the open record: a write merges only into a copy of
    /// its own record.
    open_record: usize,
    /// The writes that name other writes' data, staged apart and appended as
    /// the batch's last records when it is sealed.
    naming: Option<Box<StagedUploads>>,
    /// Where a writer that groups its units into records closes one: the
    /// landing bound, so a slice of whole records fits it.
    record_cap: Option<SliceBound>,
    /// Copies one writer staged into a shared batch, timed apart where they
    /// record ([`Self::mark_copies`]).
    marked: Option<std::ops::Range<usize>>,
    #[cfg(test)]
    record_windows: u64,
    #[cfg(test)]
    record_allocs: u64,
}

impl StagedUploads {
    /// An empty batch that stages into `scratch` (its contents are
    /// discarded), with room for about `reserve` bytes. Reusing one scratch
    /// vector keeps large cluster uploads from reallocating and faulting in
    /// fresh pages every drain.
    pub(crate) fn from_scratch(mut scratch: Vec<u8>, reserve: usize) -> Self {
        scratch.clear();
        scratch.reserve(reserve);
        Self {
            bytes: scratch,
            copies: Vec::new(),
            charge: 0,
            gpu_bytes: 0,
            merge_contiguous: true,
            records: Vec::new(),
            open_record: 0,
            naming: None,
            record_cap: None,
            marked: None,
            #[cfg(test)]
            record_windows: 0,
            #[cfg(test)]
            record_allocs: 0,
        }
    }

    /// Close the open record: no slice of this batch lands part of it. An
    /// empty record closes nothing.
    pub(crate) fn end_record(&mut self) {
        if self.copies.len() > self.open_record {
            self.records.push(RecordMark {
                copies_end: self.copies.len(),
                bytes_end: self.bytes.len(),
                charge_end: self.charge,
                gpu_bytes_end: self.gpu_bytes,
                naming: false,
            });
            self.open_record = self.copies.len();
        }
    }

    /// Group this batch's units into records of at most `cap`.
    pub(crate) fn set_record_cap(&mut self, cap: SliceBound) {
        self.record_cap = Some(cap);
    }

    pub(crate) fn record_cap(&self) -> Option<SliceBound> {
        self.record_cap
    }

    /// Whether a unit of `bytes` and `copies` would carry the open, nonempty
    /// record past the record cap.
    pub(crate) fn would_pass_record_cap(&self, bytes: u64, copies: u32) -> bool {
        let Some(cap) = self.record_cap else {
            return false;
        };
        let last = self.records.last();
        let open_bytes = (self.bytes.len() - last.map_or(0, |mark| mark.bytes_end)) as u64
            + (self.gpu_bytes - last.map_or(0, |mark| mark.gpu_bytes_end));
        let open_charge = self.charge - last.map_or(0, |mark| mark.charge_end);
        self.copies.len() > self.open_record
            && (open_bytes + bytes > cap.bytes
                || open_charge + u64::from(copies) > u64::from(cap.copies))
    }

    /// The writes that name other writes' data in this batch: compose words,
    /// sparse row pairs, a mover cell's base. They are appended last when the
    /// batch is sealed, so they land in its last slice, after what they name.
    pub(crate) fn naming(&mut self) -> &mut StagedUploads {
        let merge = self.merge_contiguous;
        self.naming.get_or_insert_with(|| {
            Box::new(StagedUploads {
                merge_contiguous: merge,
                ..StagedUploads::default()
            })
        })
    }

    /// Stage `data` for `target[offset..]`. Offset and length follow the
    /// `Queue::write_buffer` rules (multiples of four bytes). In `from_scratch`
    /// residency batches, a write continuing the previous one in the same
    /// buffer extends its copy. Default reusable frame batches keep one copy
    /// per write.
    pub(crate) fn write_buffer(
        &mut self,
        target: &wgpu::Buffer,
        offset: u64,
        data: &[u8],
    ) -> Result<(), UploadError> {
        self.stage_buffer(target, offset, data.len(), |bytes| {
            bytes.extend_from_slice(data)
        })
    }

    /// Stage `count` repeats of `pattern` from `offset`: one copy for a run
    /// of equal values, such as cleared row pairs or released mover cells.
    pub(crate) fn write_buffer_fill(
        &mut self,
        target: &wgpu::Buffer,
        offset: u64,
        pattern: &[u8],
        count: usize,
    ) -> Result<(), UploadError> {
        let len = pattern
            .len()
            .checked_mul(count)
            .ok_or(UploadError::Bounds)?;
        self.stage_buffer(target, offset, len, |bytes| {
            for _ in 0..count {
                bytes.extend_from_slice(pattern);
            }
        })
    }

    /// Write `value` over every span of `spans` in `target` (a buffer of
    /// u32 words with `STORAGE` usage) by span-fill dispatches, each a record
    /// of its own: its list staged here, copied and dispatched when recorded.
    /// A list holds at most what one dispatch's list buffer and, with a
    /// record cap set, one record's bytes and charged copies take; a longer
    /// one splits across records. Closes the open record first.
    pub(crate) fn write_span_fill(
        &mut self,
        target: &wgpu::Buffer,
        fill: &SpanFill,
        value: u32,
        spans: &FillSpans,
    ) -> Result<(), UploadError> {
        let target_words = target.size() / BUFFER_ALIGNMENT as u64;
        if spans
            .entries()
            .iter()
            .any(|&[first, len]| u64::from(first) + u64::from(len) > target_words)
        {
            return Err(UploadError::Bounds);
        }
        self.end_record();
        let mut rest = spans.entries();
        while !rest.is_empty() {
            let take = self.fill_record_entries(rest);
            let (piece, later) = rest.split_at(take);
            rest = later;
            let words: u64 = piece.iter().map(|&[_, len]| u64::from(len)).sum();
            let source_offset = self.bytes.len() as u64;
            self.bytes.extend_from_slice(&value.to_le_bytes());
            self.bytes.extend_from_slice(&0u32.to_le_bytes());
            for &[first, len] in piece {
                self.bytes.extend_from_slice(&first.to_le_bytes());
                self.bytes.extend_from_slice(&len.to_le_bytes());
            }
            #[cfg(test)]
            super::work_counters::staged(self.bytes.len() as u64 - source_offset);
            let charge = fill_charge(take as u32, words);
            self.charge += u64::from(charge);
            self.copies.push(StagedCopy::Fill {
                target: target.clone(),
                fill: fill.clone(),
                source_offset,
                entries: take as u32 + 1,
                charge,
            });
            self.end_record();
        }
        Ok(())
    }

    /// How many of `entries` (at least one) the next fill record takes: as
    /// many as its list buffer holds and, with a record cap, as fit the cap's
    /// bytes and charged copies.
    fn fill_record_entries(&self, entries: &[[u32; 2]]) -> usize {
        let most = entries.len().min(SPAN_FILL_LIST_ENTRIES as usize - 1);
        let Some(cap) = self.record_cap else {
            return most;
        };
        let max_by_bytes = (cap.bytes / SPAN_FILL_ENTRY_BYTES).saturating_sub(1) as usize;
        let mut words = 0u64;
        let mut take = 0usize;
        for &[_, len] in &entries[..most.min(max_by_bytes).max(1)] {
            let next = words + u64::from(len);
            if take > 0 && fill_charge(take as u32 + 1, next) > cap.copies {
                break;
            }
            words = next;
            take += 1;
        }
        take
    }

    /// Copy `extent` at `origin` of `source` into the same region of
    /// `target` on the GPU: one copy command, no staged byte. Both textures
    /// share a format and that region.
    pub(crate) fn copy_texture_region(
        &mut self,
        source: &wgpu::Texture,
        target: &wgpu::Texture,
        origin: wgpu::Origin3d,
        extent: wgpu::Extent3d,
    ) {
        if extent.width == 0 || extent.height == 0 || extent.depth_or_array_layers == 0 {
            return;
        }
        self.charge += 1;
        self.gpu_bytes += region_bytes(source.format(), extent);
        self.copies.push(StagedCopy::TextureToTexture {
            source: source.clone(),
            target: target.clone(),
            origin,
            extent,
        });
    }

    /// Copy `size` bytes of `source` from `source_offset` into `target` at
    /// `target_offset` on the GPU: one copy command, no staged byte.
    pub(crate) fn copy_buffer_range(
        &mut self,
        source: &wgpu::Buffer,
        source_offset: u64,
        target: &wgpu::Buffer,
        target_offset: u64,
        size: u64,
    ) -> Result<(), UploadError> {
        if size == 0 {
            return Ok(());
        }
        let align = BUFFER_ALIGNMENT as u64;
        if !source_offset.is_multiple_of(align)
            || !target_offset.is_multiple_of(align)
            || !size.is_multiple_of(align)
        {
            return Err(UploadError::Alignment);
        }
        if source_offset
            .checked_add(size)
            .is_none_or(|end| end > source.size())
            || target_offset
                .checked_add(size)
                .is_none_or(|end| end > target.size())
        {
            return Err(UploadError::Bounds);
        }
        self.charge += 1;
        self.gpu_bytes += size;
        self.copies.push(StagedCopy::BufferToBuffer {
            source: source.clone(),
            source_offset,
            target: target.clone(),
            target_offset,
            size,
        });
        Ok(())
    }

    /// Stage f16 halves packed two per little-endian word, the low half
    /// first, with an odd tail padded by zero. Writes the halves straight
    /// into staging; sparse tile payloads are most of a cluster's bytes.
    pub(crate) fn write_buffer_f16(
        &mut self,
        target: &wgpu::Buffer,
        offset: u64,
        halves: &[u16],
    ) -> Result<(), UploadError> {
        let len = halves.len().div_ceil(2) * BUFFER_ALIGNMENT;
        self.stage_buffer(target, offset, len, |bytes| append_f16_words(bytes, halves))
    }

    fn stage_buffer(
        &mut self,
        target: &wgpu::Buffer,
        offset: u64,
        len: usize,
        append: impl FnOnce(&mut Vec<u8>),
    ) -> Result<(), UploadError> {
        if len == 0 {
            return Ok(());
        }
        if !offset.is_multiple_of(BUFFER_ALIGNMENT as u64) || !len.is_multiple_of(BUFFER_ALIGNMENT)
        {
            return Err(UploadError::Alignment);
        }
        let size = len as u64;
        let end = offset
            .checked_add(size)
            .filter(|&end| end <= target.size())
            .ok_or(UploadError::Bounds)?;
        let source_offset = self.bytes.len() as u64;
        if self.merge_contiguous
            && self.copies.len() > self.open_record
            && let Some(StagedCopy::Buffer {
                target: last_target,
                source_offset: last_source,
                target_offset: last_offset,
                size: last_size,
            }) = self.copies.last_mut()
            && *last_target == *target
            && *last_source + *last_size == source_offset
            && *last_offset + *last_size == offset
        {
            *last_size = end - *last_offset;
        } else {
            self.charge += 1;
            self.copies.push(StagedCopy::Buffer {
                target: target.clone(),
                source_offset,
                target_offset: offset,
                size,
            });
        }
        append(&mut self.bytes);
        debug_assert_eq!(self.bytes.len() as u64, source_offset + size);
        #[cfg(test)]
        super::work_counters::staged(size);
        Ok(())
    }

    /// Stage one texture region. `data` is tightly packed exactly as
    /// `Queue::write_texture` takes it: `rows_per_image` block rows of
    /// `bytes_per_row` bytes per depth slice.
    pub(crate) fn write_texture(
        &mut self,
        target: &wgpu::Texture,
        origin: wgpu::Origin3d,
        data: &[u8],
        bytes_per_row: u32,
        rows_per_image: u32,
        extent: wgpu::Extent3d,
    ) -> Result<(), UploadError> {
        self.write_texture_mip(
            target,
            0,
            origin,
            data,
            bytes_per_row,
            rows_per_image,
            extent,
        )
    }

    /// [`Self::write_texture`] into mip `mip_level`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_texture_mip(
        &mut self,
        target: &wgpu::Texture,
        mip_level: u32,
        origin: wgpu::Origin3d,
        data: &[u8],
        bytes_per_row: u32,
        rows_per_image: u32,
        extent: wgpu::Extent3d,
    ) -> Result<(), UploadError> {
        let rows = usize::try_from(rows_per_image)
            .ok()
            .and_then(|rows| rows.checked_mul(extent.depth_or_array_layers as usize))
            .ok_or(UploadError::Bounds)?;
        let before = self.bytes.len();
        let (source_offset, padded_row) =
            stage_texture_rows(&mut self.bytes, data, bytes_per_row as usize, rows)?;
        #[cfg(test)]
        super::work_counters::staged((self.bytes.len() - before) as u64);
        #[cfg(not(test))]
        let _ = before;
        self.charge += 1;
        self.copies.push(StagedCopy::Texture {
            target: target.clone(),
            mip_level,
            source_offset: source_offset as u64,
            bytes_per_row: u32::try_from(padded_row).map_err(|_| UploadError::Bounds)?,
            rows_per_image,
            origin,
            extent,
        });
        Ok(())
    }

    /// Record, finish and submit every staged write at once, then recycle
    /// its staging: tests with no stream.
    #[cfg(test)]
    pub(crate) fn submit_now(
        mut self,
        pool: &mut StagingPool,
        device: &GpuDevice,
        queue: &super::UploadQueue,
    ) -> Vec<u8> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Test Upload Copies"),
        });
        let staging = self.record_reusing(pool, device, &mut encoder);
        queue.submit(std::iter::once(encoder.finish()));
        RecordedUploads {
            scratch: std::mem::take(&mut self.bytes),
            staging,
        }
        .finish(pool)
    }

    /// Record every staged write into `encoder` after whatever it already
    /// holds, through one recycled staging buffer. The caller submits the
    /// encoder, then hands the result back with [`RecordedUploads::finish`].
    /// An empty batch acquires no staging buffer.
    pub(crate) fn record(
        mut self,
        pool: &mut StagingPool,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
    ) -> RecordedUploads {
        let staging = self.record_reusing(pool, device, encoder);
        RecordedUploads {
            scratch: self.bytes,
            staging,
        }
    }

    /// Discard the staged writes unrecorded and hand back the scratch vector,
    /// so a batch abandoned on an error keeps its allocation for the next.
    pub(crate) fn into_scratch(self) -> Vec<u8> {
        self.bytes
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.copies.is_empty() && self.naming.as_ref().is_none_or(|naming| naming.is_empty())
    }
    pub(crate) fn byte_len(&self) -> usize {
        self.bytes.len()
    }
    pub(crate) fn copy_count(&self) -> usize {
        self.copies.len()
    }

    /// Span fills staged, each one of `copy_count`'s.
    #[cfg(test)]
    pub(crate) fn fill_count(&self) -> usize {
        self.copies
            .iter()
            .filter(|copy| matches!(copy, StagedCopy::Fill { .. }))
            .count()
    }

    #[cfg(debug_assertions)]
    pub(crate) fn touches_buffer(&self, buffer: &wgpu::Buffer) -> bool {
        self.copies.iter().any(|copy| match copy {
            StagedCopy::Buffer { target, .. }
            | StagedCopy::Fill { target, .. }
            | StagedCopy::BufferToBuffer { target, .. } => target == buffer,
            StagedCopy::Texture { .. } | StagedCopy::TextureToTexture { .. } => false,
        })
    }

    /// Keep both CPU vectors allocated across frame submissions.
    pub(crate) fn record_reusing(
        &mut self,
        pool: &mut StagingPool,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Option<GpuBuffer> {
        self.record_marked(pool, device, encoder, |_, _| {})
    }

    /// Mark the nonempty copies `range` for [`Self::record_marked`]; a batch
    /// marks one range. A batch that merges contiguous writes may fold the
    /// range's first copy into the one before, so only an unmerged batch,
    /// as the frame's is, marks.
    #[cfg(feature = "dev-tools")]
    pub(super) fn mark_copies(&mut self, range: std::ops::Range<usize>) {
        debug_assert!(!self.merge_contiguous);
        self.marked = Some(range);
    }

    /// [`Self::record_reusing`], calling `edge` as the marked copies begin
    /// (`true`) and end (`false`).
    pub(super) fn record_marked(
        &mut self,
        pool: &mut StagingPool,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
        edge: impl FnMut(&mut wgpu::CommandEncoder, bool),
    ) -> Option<GpuBuffer> {
        #[cfg(test)]
        {
            let (result, allocs) = super::allocation_tests::measure_storage(|| {
                self.record_reusing_inner(pool, device, encoder, edge)
            });
            self.record_windows += 1;
            self.record_allocs += allocs as u64;
            result
        }
        #[cfg(not(test))]
        {
            self.record_reusing_inner(pool, device, encoder, edge)
        }
    }

    #[cfg(test)]
    pub(super) fn storage_capacities(&self) -> (usize, usize) {
        (self.bytes.capacity(), self.copies.capacity())
    }

    #[cfg(test)]
    pub(super) fn record_allocation_counts(&self) -> (u64, u64) {
        (self.record_windows, self.record_allocs)
    }

    #[inline]
    fn record_reusing_inner(
        &mut self,
        pool: &mut StagingPool,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
        mut edge: impl FnMut(&mut wgpu::CommandEncoder, bool),
    ) -> Option<GpuBuffer> {
        let marked = self.marked.take();
        if self.naming.is_some() {
            // Its naming writes go last, as its slices would land them.
            self.seal();
        }
        if self.copies.is_empty() {
            return None;
        }
        self.bytes
            .resize(self.bytes.len().next_multiple_of(BUFFER_ALIGNMENT), 0);
        let len = self.bytes.len() as u64;
        if len == 0 {
            // GPU-to-GPU copies alone stage nothing.
            record_copies(device, encoder, None, &self.copies, 0);
            self.copies.clear();
            self.charge = 0;
            self.gpu_bytes = 0;
            self.records.clear();
            self.open_record = 0;
            return None;
        }
        let staging = pool.acquire(device, len);
        let mut mapped = gpu_call(|| {
            staging
                .get_mapped_range_mut(..len)
                .expect(
                    "the staging pool hands out mapped buffers of at least `len` bytes; fails only after device loss (no recovery contract)",
                )
        });
        mapped.copy_from_slice(&self.bytes);
        gpu_call(|| drop(mapped));
        gpu_call(|| staging.unmap());
        match marked {
            Some(range) => {
                let (before, rest) = self.copies.split_at(range.start);
                let (named, after) = rest.split_at(range.len());
                record_copies(device, encoder, Some(&staging), before, 0);
                edge(encoder, true);
                record_copies(device, encoder, Some(&staging), named, 0);
                edge(encoder, false);
                record_copies(device, encoder, Some(&staging), after, 0);
            }
            None => record_copies(device, encoder, Some(&staging), &self.copies, 0),
        }
        self.bytes.clear();
        self.copies.clear();
        self.charge = 0;
        self.gpu_bytes = 0;
        self.records.clear();
        self.open_record = 0;
        Some(staging)
    }
}

/// A batch recorded into a caller's encoder. Its staging buffer rejoins the
/// pool only after the submission that reads it.
#[must_use = "finish after submitting the encoder, or the staging buffer is lost"]
pub(crate) struct RecordedUploads {
    scratch: Vec<u8>,
    staging: Option<GpuBuffer>,
}

impl RecordedUploads {
    /// Recycle the staging buffer (call after `Queue::submit`) and hand back
    /// the scratch vector.
    pub(crate) fn finish(self, pool: &StagingPool) -> Vec<u8> {
        if let Some(staging) = self.staging {
            pool.recycle(staging);
        }
        self.scratch
    }
}

/// Bytes a texture region of `extent` holds in `format`.
fn region_bytes(format: wgpu::TextureFormat, extent: wgpu::Extent3d) -> u64 {
    let (block_width, block_height) = format.block_dimensions();
    let block_bytes = u64::from(format.block_copy_size(None).unwrap_or(0));
    u64::from(extent.width.div_ceil(block_width))
        * u64::from(extent.height.div_ceil(block_height))
        * u64::from(extent.depth_or_array_layers)
        * block_bytes
}

mod packing;
mod record;
mod slices;

pub(crate) use packing::append_f16_words;
use packing::stage_texture_rows;
use record::record_copies;
