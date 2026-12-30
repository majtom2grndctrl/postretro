// A sealed streamed batch's slices: record boundaries, the landing bound, and recording one slice.
// See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::record::record_slice_copies;
use super::*;
use crate::render::copy_encoders::CopyEncoders;

impl StagedUploads {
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
        let mut start = (0usize, 0usize, 0u64, 0u64);
        let naming_from = self
            .records
            .iter()
            .position(|record| record.naming)
            .unwrap_or(self.records.len());
        // GPU-to-GPU copies stage nothing but count against the bytes.
        let size = |from: (usize, usize, u64, u64), to: &RecordMark| {
            (
                (to.bytes_end - from.1) as u64 + (to.gpu_bytes_end - from.3),
                to.charge_end - from.2,
            )
        };
        let close = |slice: SlicePlan, slices: &mut Vec<SlicePlan>| {
            slices.push(SlicePlan {
                bytes: align_down(slice.bytes.start, TEXTURE_ROW_ALIGNMENT)..slice.bytes.end,
                ..slice
            });
        };
        let push = |index: usize,
                    from: (usize, usize, u64, u64),
                    record: &RecordMark,
                    open: &mut Option<SlicePlan>,
                    open_bytes: &mut u64,
                    open_copies: &mut u64,
                    slices: &mut Vec<SlicePlan>,
                    bytes: u64,
                    copies: u64| {
            let gpu = record.gpu_bytes_end - from.3;
            if let Some(slice) = open.as_mut() {
                if *open_bytes + bytes <= bound.bytes
                    && *open_copies + copies <= u64::from(bound.copies)
                {
                    slice.copies.end = record.copies_end;
                    slice.bytes.end = record.bytes_end;
                    slice.records.end = index + 1;
                    slice.charge += copies;
                    slice.gpu_bytes += gpu;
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
                charge: copies,
                gpu_bytes: gpu,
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
            start = (
                record.copies_end,
                record.bytes_end,
                record.charge_end,
                record.gpu_bytes_end,
            );
        }
        if let Some(last) = self.records[naming_from..].last() {
            // One group: every naming record lands in the same last slice.
            let group = RecordMark {
                copies_end: last.copies_end,
                bytes_end: last.bytes_end,
                charge_end: last.charge_end,
                gpu_bytes_end: last.gpu_bytes_end,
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
    pub(super) fn seal(&mut self) {
        self.end_record();
        if let Some(mut naming) = self.naming.take() {
            naming.end_record();
            if !naming.copies.is_empty() {
                let base = self.bytes.len().next_multiple_of(TEXTURE_ROW_ALIGNMENT);
                self.bytes.resize(base, 0);
                let copy_base = self.copies.len();
                let charge_base = self.charge;
                self.charge += naming.charge;
                let gpu_base = self.gpu_bytes;
                self.gpu_bytes += naming.gpu_bytes;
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
                        StagedCopy::Fill {
                            target,
                            fill,
                            source_offset,
                            entries,
                            charge,
                        } => StagedCopy::Fill {
                            target,
                            fill,
                            source_offset: source_offset + base as u64,
                            entries,
                            charge,
                        },
                        copy @ (StagedCopy::TextureToTexture { .. }
                        | StagedCopy::BufferToBuffer { .. }) => copy,
                    });
                }
                self.bytes.extend_from_slice(&naming.bytes);
                for record in &naming.records {
                    self.records.push(RecordMark {
                        copies_end: record.copies_end + copy_base,
                        bytes_end: record.bytes_end + base,
                        charge_end: record.charge_end + charge_base,
                        gpu_bytes_end: record.gpu_bytes_end + gpu_base,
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

    /// Record `slice` of a sealed batch into `encoders` through one staging
    /// buffer holding just its bytes, or none when it stages no byte (GPU
    /// copies alone). The caller submits what the encoders hold as one, and
    /// recycles the buffer after that submission.
    pub(crate) fn record_slice(
        &self,
        slice: &SlicePlan,
        pool: &mut StagingPool,
        device: &GpuDevice,
        encoders: &mut CopyEncoders,
    ) -> Option<GpuBuffer> {
        let bytes = &self.bytes[slice.bytes.clone()];
        let len = bytes.len() as u64;
        if len == 0 {
            record_slice_copies(
                device,
                encoders,
                None,
                &self.copies[slice.copies.clone()],
                0,
            );
            return None;
        }
        let staging = pool.acquire(device, len);
        let calls = device.calls();
        let mut mapped = gpu_call(|| {
            calls.time("get_mapped_range", || staging.get_mapped_range_mut(..len)).expect(
                "the staging pool hands out mapped buffers of at least `len` bytes; fails only after device loss (no recovery contract)",
            )
        });
        mapped.copy_from_slice(bytes);
        gpu_call(|| drop(mapped));
        gpu_call(|| calls.time("unmap", || staging.unmap()));
        let rebase = slice.bytes.start as u64;
        record_slice_copies(
            device,
            encoders,
            Some(&staging),
            &self.copies[slice.copies.clone()],
            rebase,
        );
        Some(staging)
    }

    /// Bytes and charged copies of a planned slice, each fill at its
    /// equivalent; its GPU-to-GPU copies' bytes count with its staged ones.
    pub(crate) fn slice_size(&self, slice: &SlicePlan) -> (u64, u32) {
        (
            slice.bytes.len() as u64 + slice.gpu_bytes,
            u32::try_from(slice.charge).unwrap_or(u32::MAX),
        )
    }
}

fn align_down(value: usize, alignment: usize) -> usize {
    value - value % alignment
}
