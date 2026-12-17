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
// handles of its targets until it is built, and a target's owner lands every
// slice still out before it drops one (an SH growth's flush).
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
}

/// The most a streamed batch lands in one slice: staged bytes and copy
/// commands. A record larger than either is a slice of its own.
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
}

/// Recorded residency writes awaiting one staging allocation and submission.
#[derive(Default)]
pub(crate) struct StagedUploads {
    bytes: Vec<u8>,
    copies: Vec<StagedCopy>,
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
            merge_contiguous: true,
            records: Vec::new(),
            open_record: 0,
            naming: None,
            record_cap: None,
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
        let open_bytes =
            (self.bytes.len() - self.records.last().map_or(0, |mark| mark.bytes_end)) as u64;
        let open_copies = (self.copies.len() - self.open_record) as u64;
        open_copies > 0
            && (open_bytes + bytes > cap.bytes
                || open_copies + u64::from(copies) > u64::from(cap.copies))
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

    /// Seal the batch and cut it into slices of at most `bound`, on record
    /// boundaries. Records fill slices in order; a record larger than the
    /// bound is a slice of its own; the naming writes, one group, ride the
    /// last slice, alone when they do not fit beside its records. An empty
    /// batch has no slice.
    pub(crate) fn plan_slices(&mut self, bound: SliceBound) -> Vec<SlicePlan> {
        self.seal();
        let mut slices = Vec::new();
        let mut open: Option<SlicePlan> = None;
        let mut open_bytes = 0u64;
        let mut open_copies = 0u64;
        let mut start = (0usize, 0usize);
        let naming_from = self
            .records
            .iter()
            .position(|record| record.naming)
            .unwrap_or(self.records.len());
        let size = |from: (usize, usize), to: &RecordMark| {
            (
                (to.bytes_end - from.1) as u64,
                (to.copies_end - from.0) as u64,
            )
        };
        let close = |slice: SlicePlan, slices: &mut Vec<SlicePlan>| {
            slices.push(SlicePlan {
                bytes: align_down(slice.bytes.start, TEXTURE_ROW_ALIGNMENT)..slice.bytes.end,
                ..slice
            });
        };
        let push = |index: usize,
                    from: (usize, usize),
                    record: &RecordMark,
                    open: &mut Option<SlicePlan>,
                    open_bytes: &mut u64,
                    open_copies: &mut u64,
                    slices: &mut Vec<SlicePlan>,
                    bytes: u64,
                    copies: u64| {
            if let Some(slice) = open.as_mut() {
                if *open_bytes + bytes <= bound.bytes
                    && *open_copies + copies <= u64::from(bound.copies)
                {
                    slice.copies.end = record.copies_end;
                    slice.bytes.end = record.bytes_end;
                    slice.records.end = index + 1;
                    *open_bytes += bytes;
                    *open_copies += copies;
                    return;
                }
                close(open.take().expect("checked open"), slices);
            }
            *open = Some(SlicePlan {
                copies: from.0..record.copies_end,
                bytes: from.1..record.bytes_end,
                records: index..index + 1,
            });
            *open_bytes = bytes;
            *open_copies = copies;
        };
        for (index, record) in self.records[..naming_from].iter().enumerate() {
            let (bytes, copies) = size(start, record);
            push(
                index,
                start,
                record,
                &mut open,
                &mut open_bytes,
                &mut open_copies,
                &mut slices,
                bytes,
                copies,
            );
            start = (record.copies_end, record.bytes_end);
        }
        if let Some(last) = self.records[naming_from..].last() {
            // One group: every naming record lands in the same last slice.
            let group = RecordMark {
                copies_end: last.copies_end,
                bytes_end: last.bytes_end,
                naming: true,
            };
            let (bytes, copies) = size(start, &group);
            push(
                self.records.len() - 1,
                start,
                &group,
                &mut open,
                &mut open_bytes,
                &mut open_copies,
                &mut slices,
                bytes,
                copies,
            );
            if let Some(slice) = open.as_mut() {
                // The group's records all belong to the slice it joined.
                slice.records.start = slice.records.start.min(naming_from);
            }
        }
        if let Some(slice) = open {
            close(slice, &mut slices);
        }
        slices
    }

    /// Close the open record and append the naming writes as the batch's
    /// last records, their bytes starting on the texture row alignment so
    /// each rebased source offset keeps its own.
    fn seal(&mut self) {
        self.end_record();
        if let Some(mut naming) = self.naming.take() {
            naming.end_record();
            if !naming.copies.is_empty() {
                let base = self.bytes.len().next_multiple_of(TEXTURE_ROW_ALIGNMENT);
                self.bytes.resize(base, 0);
                let copy_base = self.copies.len();
                for copy in naming.copies.drain(..) {
                    self.copies.push(match copy {
                        StagedCopy::Buffer {
                            target,
                            source_offset,
                            target_offset,
                            size,
                        } => StagedCopy::Buffer {
                            target,
                            source_offset: source_offset + base as u64,
                            target_offset,
                            size,
                        },
                        StagedCopy::Texture {
                            target,
                            mip_level,
                            source_offset,
                            bytes_per_row,
                            rows_per_image,
                            origin,
                            extent,
                        } => StagedCopy::Texture {
                            target,
                            mip_level,
                            source_offset: source_offset + base as u64,
                            bytes_per_row,
                            rows_per_image,
                            origin,
                            extent,
                        },
                    });
                }
                self.bytes.extend_from_slice(&naming.bytes);
                for record in &naming.records {
                    self.records.push(RecordMark {
                        copies_end: record.copies_end + copy_base,
                        bytes_end: record.bytes_end + base,
                        naming: true,
                    });
                }
                self.open_record = self.copies.len();
            }
        }
        self.bytes
            .resize(self.bytes.len().next_multiple_of(BUFFER_ALIGNMENT), 0);
        if let Some(last) = self.records.last_mut() {
            last.bytes_end = self.bytes.len();
        }
    }

    /// Record `slice` of a sealed batch into `encoder` through one staging
    /// buffer holding just its bytes. The caller submits the encoder and
    /// recycles the buffer after that submission.
    pub(crate) fn record_slice(
        &self,
        slice: &SlicePlan,
        pool: &mut StagingPool,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
    ) -> GpuBuffer {
        let bytes = &self.bytes[slice.bytes.clone()];
        let len = bytes.len() as u64;
        let staging = pool.acquire(device, len);
        let mut mapped = gpu_call(|| {
            staging.get_mapped_range_mut(..len).expect(
                "the staging pool hands out mapped buffers of at least `len` bytes; fails only after device loss (no recovery contract)",
            )
        });
        mapped.copy_from_slice(bytes);
        gpu_call(|| drop(mapped));
        gpu_call(|| staging.unmap());
        let rebase = slice.bytes.start as u64;
        for copy in &self.copies[slice.copies.clone()] {
            record_copy(encoder, &staging, copy, rebase);
        }
        #[cfg(test)]
        super::work_counters::recorded(slice.copies.len() as u64);
        staging
    }

    /// Bytes and copies of a planned slice.
    pub(crate) fn slice_size(&self, slice: &SlicePlan) -> (u64, u32) {
        (
            slice.bytes.len() as u64,
            u32::try_from(slice.copies.len()).unwrap_or(u32::MAX),
        )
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

    #[cfg(debug_assertions)]
    pub(crate) fn touches_buffer(&self, buffer: &wgpu::Buffer) -> bool {
        self.copies
            .iter()
            .any(|copy| matches!(copy, StagedCopy::Buffer { target, .. } if target == buffer))
    }

    /// Keep both CPU vectors allocated across frame submissions.
    pub(crate) fn record_reusing(
        &mut self,
        pool: &mut StagingPool,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Option<GpuBuffer> {
        #[cfg(test)]
        {
            let (result, allocs) = super::allocation_tests::measure_storage(|| {
                self.record_reusing_inner(pool, device, encoder)
            });
            self.record_windows += 1;
            self.record_allocs += allocs as u64;
            result
        }
        #[cfg(not(test))]
        {
            self.record_reusing_inner(pool, device, encoder)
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
    ) -> Option<GpuBuffer> {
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
        for copy in &self.copies {
            record_copy(encoder, &staging, copy, 0);
        }
        #[cfg(test)]
        super::work_counters::recorded(self.copies.len() as u64);
        self.bytes.clear();
        self.copies.clear();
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

fn align_down(value: usize, alignment: usize) -> usize {
    value - value % alignment
}

/// Record one staged copy from `staging`, its source offset less `rebase`.
fn record_copy(
    encoder: &mut wgpu::CommandEncoder,
    staging: &wgpu::Buffer,
    copy: &StagedCopy,
    rebase: u64,
) {
    match copy {
        StagedCopy::Buffer {
            target,
            source_offset,
            target_offset,
            size,
        } => gpu_call(|| {
            encoder.copy_buffer_to_buffer(
                staging,
                *source_offset - rebase,
                target,
                *target_offset,
                *size,
            )
        }),
        StagedCopy::Texture {
            target,
            mip_level,
            source_offset,
            bytes_per_row,
            rows_per_image,
            origin,
            extent,
        } => gpu_call(|| {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: *source_offset - rebase,
                        bytes_per_row: Some(*bytes_per_row),
                        rows_per_image: Some(*rows_per_image),
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: target,
                    mip_level: *mip_level,
                    origin: *origin,
                    aspect: wgpu::TextureAspect::All,
                },
                *extent,
            )
        }),
    }
}

/// Append f16 halves packed two per little-endian word, the low half first;
/// an odd tail pads its word with zero.
pub(crate) fn append_f16_words(bytes: &mut Vec<u8>, halves: &[u16]) {
    if cfg!(target_endian = "little") {
        bytes.extend_from_slice(bytemuck::cast_slice(halves));
    } else {
        bytes.extend(halves.iter().flat_map(|half| half.to_le_bytes()));
    }
    if halves.len() % 2 == 1 {
        bytes.extend_from_slice(&[0, 0]);
    }
}

/// Append `rows` tightly packed rows of `row_bytes` to `staging`, each padded
/// to the buffer-to-texture row alignment and starting on an aligned offset.
/// Returns the region's start offset and padded row pitch.
fn stage_texture_rows(
    staging: &mut Vec<u8>,
    data: &[u8],
    row_bytes: usize,
    rows: usize,
) -> Result<(usize, usize), UploadError> {
    if row_bytes == 0 || rows == 0 || row_bytes.checked_mul(rows) != Some(data.len()) {
        return Err(UploadError::TexturePayload);
    }
    let padded_row = row_bytes.next_multiple_of(TEXTURE_ROW_ALIGNMENT);
    let start = staging.len().next_multiple_of(TEXTURE_ROW_ALIGNMENT);
    let end = padded_row
        .checked_mul(rows)
        .and_then(|bytes| bytes.checked_add(start))
        .ok_or(UploadError::Bounds)?;
    staging.resize(start, 0);
    staging.reserve(end - start);
    for row in data.chunks_exact(row_bytes) {
        staging.extend_from_slice(row);
        staging.resize(staging.len() + padded_row - row_bytes, 0);
    }
    Ok((start, padded_row))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_halves_pack_low_half_first_and_pad_an_odd_tail() {
        let mut bytes = Vec::new();
        append_f16_words(&mut bytes, &[0x0201, 0x0403, 0x0605]);
        assert_eq!(bytes, [1, 2, 3, 4, 5, 6, 0, 0]);
    }

    #[test]
    fn texture_rows_start_aligned_and_pad_each_row_to_the_copy_pitch() {
        let mut staging = vec![7u8; 12];
        let data: Vec<u8> = (0..64).collect();
        let (start, pitch) = stage_texture_rows(&mut staging, &data, 32, 2).unwrap();
        assert_eq!((start, pitch), (256, 256));
        assert_eq!(staging.len(), 256 + 512);
        assert!(staging[12..256].iter().all(|&byte| byte == 0));
        assert_eq!(&staging[256..288], &data[..32]);
        assert!(staging[288..512].iter().all(|&byte| byte == 0));
        assert_eq!(&staging[512..544], &data[32..]);
    }

    #[test]
    fn texture_rows_keep_an_already_aligned_pitch_tight() {
        let mut staging = Vec::new();
        let data = vec![1u8; 512 * 3];
        let (start, pitch) = stage_texture_rows(&mut staging, &data, 512, 3).unwrap();
        assert_eq!((start, pitch), (0, 512));
        assert_eq!(staging, data);
    }

    #[test]
    fn texture_rows_reject_a_payload_that_does_not_fill_its_rows() {
        let mut staging = Vec::new();
        assert!(stage_texture_rows(&mut staging, &[0; 63], 32, 2).is_err());
        assert!(stage_texture_rows(&mut staging, &[], 0, 0).is_err());
        assert!(staging.is_empty());
    }
}
