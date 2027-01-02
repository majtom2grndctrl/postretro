// Recording staged copies and span fills into an encoder, from one staging buffer.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads), §4 (Bounded SH pool, Write stream)

use super::*;
use crate::render::copy_encoders::{CopyEncoders, ENCODER_COPIES};

/// What one span fill takes to encode, in plain copies.
const FILL_ENCODED_COPIES: u32 = 2;

/// Record `copies` in order from `staging`, source offsets less `rebase`:
/// each consecutive run of fills through one list buffer as one group.
/// `staging` is `None` only when no copy reads it (GPU copies alone).
pub(super) fn record_copies(
    device: &GpuDevice,
    encoder: &mut wgpu::CommandEncoder,
    staging: Option<&wgpu::Buffer>,
    copies: &[StagedCopy],
    rebase: u64,
) {
    let mut at = 0;
    while let Some(copy) = copies.get(at) {
        let StagedCopy::Fill { fill, .. } = copy else {
            record_copy(device, encoder, staging, copy, rebase);
            at += 1;
            continue;
        };
        let records: Vec<FillRecord<'_>> = copies[at..]
            .iter()
            .map_while(|copy| match copy {
                StagedCopy::Fill {
                    target,
                    fill: other,
                    source_offset,
                    entries,
                    ..
                } if other.shares_list(fill) => Some(FillRecord {
                    source_offset: *source_offset,
                    target,
                    entries: *entries,
                }),
                _ => None,
            })
            .collect();
        let staging = staging.expect("a span fill reads its list from staging");
        record_fills(device, encoder, staging, fill, &records, rebase);
        at += records.len();
    }
}

/// [`record_copies`] into as many encoders as hold `copies` in order, each a
/// bounded number of them.
pub(super) fn record_slice_copies(
    device: &GpuDevice,
    encoders: &mut CopyEncoders,
    staging: Option<&wgpu::Buffer>,
    copies: &[StagedCopy],
    rebase: u64,
) {
    let mut from = 0;
    while from < copies.len() {
        let mut held = 0;
        let run = copies[from..]
            .iter()
            .take_while(|copy| {
                held += encoded_copies(copy);
                held <= ENCODER_COPIES
            })
            .count();
        let run = &copies[from..from + run];
        let encoder = encoders.with_room(device, run.iter().map(encoded_copies).sum());
        record_copies(device, encoder, staging, run, rebase);
        from += run.len();
    }
}

/// What `copy` takes to encode, in plain copies. A fill copies its list, binds
/// it and dispatches.
fn encoded_copies(copy: &StagedCopy) -> u32 {
    match copy {
        StagedCopy::Fill { .. } => FILL_ENCODED_COPIES,
        _ => 1,
    }
}

pub(super) fn record_fills(
    device: &GpuDevice,
    encoder: &mut wgpu::CommandEncoder,
    staging: &wgpu::Buffer,
    fill: &SpanFill,
    records: &[FillRecord<'_>],
    rebase: u64,
) {
    gpu_call(|| fill.record_group(device, encoder, staging, rebase, records));
    #[cfg(test)]
    for _ in records {
        crate::render::uploads::work_counters::recorded(1);
        crate::render::uploads::work_counters::dispatched();
    }
}

/// Record one staged copy from `staging`, its source offset less `rebase`; a
/// fill as a group of one.
fn record_copy(
    device: &GpuDevice,
    encoder: &mut wgpu::CommandEncoder,
    staging: Option<&wgpu::Buffer>,
    copy: &StagedCopy,
    rebase: u64,
) {
    let staged = || staging.expect("a staged copy reads staging");
    #[cfg(test)]
    if !matches!(copy, StagedCopy::Fill { .. }) {
        crate::render::uploads::work_counters::recorded(1);
    }
    match copy {
        StagedCopy::Fill {
            target,
            fill,
            source_offset,
            entries,
            ..
        } => {
            let record = FillRecord {
                source_offset: *source_offset,
                target,
                entries: *entries,
            };
            record_fills(device, encoder, staged(), fill, &[record], rebase);
        }
        StagedCopy::Buffer {
            target,
            source_offset,
            target_offset,
            size,
        } => gpu_call(|| {
            encoder.copy_buffer_to_buffer(
                staged(),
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
                    buffer: staged(),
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
        StagedCopy::TextureToTexture {
            source,
            target,
            source_origin,
            target_origin,
            extent,
        } => gpu_call(|| {
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: source,
                    mip_level: 0,
                    origin: *source_origin,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: target,
                    mip_level: 0,
                    origin: *target_origin,
                    aspect: wgpu::TextureAspect::All,
                },
                *extent,
            )
        }),
        StagedCopy::BufferToBuffer {
            source,
            source_offset,
            target,
            target_offset,
            size,
        } => gpu_call(|| {
            encoder.copy_buffer_to_buffer(source, *source_offset, target, *target_offset, *size)
        }),
    }
}
