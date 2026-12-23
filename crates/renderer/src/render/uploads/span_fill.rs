// Span fill: one compute dispatch writes a value over many word spans of a buffer (SH eviction zeroing).
// See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use crate::render::gpu_create::GpuCreate;
use crate::render::install_pipelines::new_install_compute_pipeline;
use crate::render::{GpuBuffer, GpuDevice};

pub(crate) const SPAN_FILL_WGSL: &str = include_str!("../../shaders/span_fill.wgsl");

/// `fill_main`'s workgroup size.
const WORKGROUP: u32 = 64;

/// The longest span one invocation writes: a longer run splits into entries
/// of at most this many words, so one long run does not serialize a
/// dispatch on one invocation. One invocation per span, looping its words,
/// measured against splits of 16 and 64 words on 2,000 runs of 256 words
/// (`sh_eviction_clear_cost`, Mac): 256 was fastest (0.70 ms against 1.22
/// and 1.42), so no prefix sum over words.
pub(crate) const SPAN_FILL_MAX_WORDS: u32 = 256;

/// Entries one dispatch's list holds, its value header included: the list
/// buffer's size, 128 KiB.
pub(crate) const SPAN_FILL_LIST_ENTRIES: u32 = 16_384;

/// Bytes of one list entry: `(first word, word count)`, or the header.
pub(crate) const SPAN_FILL_ENTRY_BYTES: u64 = 8;

/// The fill pipeline and its group layout: built once per renderer with the
/// SH streaming pipelines.
///
/// A copy per span costs the GPU about the same whatever the span's length,
/// so a batch of tens of thousands of short spans is bound by its command
/// count; one dispatch over the span list is not. A fill is a record of a
/// streamed batch (`StagedUploads::write_span_fill`): its list is staged like
/// any write, copied into the kit's list buffer and read by a compute pass,
/// in the batch's encoder, in order with its copies. The bind group naming
/// the target is made when the record is recorded, from the handle the
/// request named.
#[derive(Clone)]
pub(crate) struct SpanFillKernel {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

impl SpanFillKernel {
    pub(crate) fn new(device: &GpuDevice) -> Self {
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Span Fill BGL"),
            entries: &[storage(0, false), storage(1, true)],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Span Fill Pipeline Layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Span Fill Shader"),
            source: wgpu::ShaderSource::Wgsl(SPAN_FILL_WGSL.into()),
        });
        let pipeline = new_install_compute_pipeline(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("Span Fill Pipeline"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some("fill_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            },
        );
        Self { layout, pipeline }
    }
}

/// The kernel with the list buffer its dispatches read. Consecutive fill
/// records of a slice record as one group: each list copied to its own
/// offset, then one compute pass with a dispatch per list. A group starts at
/// the buffer's start, so records share it in any submission order: wgpu
/// orders a group's copies after any earlier pass's reads of it.
#[derive(Clone)]
pub(crate) struct SpanFill {
    kernel: SpanFillKernel,
    list: GpuBuffer,
    /// Where a list may start in the list buffer: the device's storage
    /// binding offset alignment.
    alignment: u64,
}

/// One fill record of a group: its list in staging, and its target.
pub(super) struct FillRecord<'a> {
    pub(super) source_offset: u64,
    pub(super) target: &'a wgpu::Buffer,
    pub(super) entries: u32,
}

impl SpanFill {
    /// A level's fill kit: its list buffer is created here, under the
    /// caller's memory claim.
    pub(crate) fn new(device: &GpuDevice, kernel: &SpanFillKernel) -> Self {
        let list = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Span Fill List"),
            size: u64::from(SPAN_FILL_LIST_ENTRIES) * SPAN_FILL_ENTRY_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            kernel: kernel.clone(),
            list,
            alignment: u64::from(device.limits().min_storage_buffer_offset_alignment).max(8),
        }
    }

    #[cfg(test)]
    pub(crate) fn list(&self) -> &GpuBuffer {
        &self.list
    }

    /// Zero the list buffer, before anything writes it.
    pub(crate) fn zero_new(&self, writes: &dyn crate::render::queue_writes::QueueWrites) {
        writes.zero_new_buffer(&self.list, 0..self.list.size());
    }

    /// Whether `other` dispatches through the same list buffer, so their
    /// records group.
    pub(super) fn shares_list(&self, other: &SpanFill) -> bool {
        self.list == other.list
    }

    /// Record consecutive fill records from `staging` (offsets less
    /// `rebase`): their lists copied side by side into the list buffer, then
    /// one compute pass. A group past the list buffer's size is cut into
    /// several, each from the buffer's start.
    pub(super) fn record_group(
        &self,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
        staging: &wgpu::Buffer,
        rebase: u64,
        records: &[FillRecord<'_>],
    ) {
        let capacity = self.list.size();
        let mut at = 0usize;
        while at < records.len() {
            let mut placed: Vec<(u64, u64)> = Vec::new();
            let mut offset = 0u64;
            let mut end = at;
            while let Some(record) = records.get(end) {
                let size = u64::from(record.entries) * SPAN_FILL_ENTRY_BYTES;
                if end > at && offset + size > capacity {
                    break;
                }
                encoder.copy_buffer_to_buffer(
                    staging,
                    record.source_offset - rebase,
                    &self.list,
                    offset,
                    size,
                );
                placed.push((offset, size));
                offset = (offset + size).next_multiple_of(self.alignment);
                end += 1;
            }
            let groups: Vec<wgpu::BindGroup> = records[at..end]
                .iter()
                .zip(&placed)
                .map(|(record, &(offset, size))| {
                    device.new_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Span Fill Bind Group"),
                        layout: &self.kernel.layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: record.target.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &self.list,
                                    offset,
                                    size: std::num::NonZeroU64::new(size),
                                }),
                            },
                        ],
                    })
                })
                .collect();
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Span Fill"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.kernel.pipeline);
            for (record, group) in records[at..end].iter().zip(&groups) {
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups((record.entries - 1).div_ceil(WORKGROUP), 1, 1);
            }
            drop(pass);
            at = end;
        }
    }
}

/// Word spans one fill writes, as list entries: each run split at
/// `SPAN_FILL_MAX_WORDS`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct FillSpans {
    entries: Vec<[u32; 2]>,
    words: u64,
}

impl FillSpans {
    /// Add the run of `len` words from `first`.
    pub(crate) fn push(&mut self, first: u32, len: u32) {
        self.push_split(first, len, SPAN_FILL_MAX_WORDS);
    }

    /// Add the run of `len` words from `first` in entries of at most
    /// `max_words` (measurement compares splits).
    pub(crate) fn push_split(&mut self, first: u32, len: u32, max_words: u32) {
        let mut at = first;
        let end = first + len;
        while at < end {
            let take = (end - at).min(max_words);
            self.entries.push([at, take]);
            at += take;
        }
        self.words += u64::from(len);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn entries(&self) -> &[[u32; 2]] {
        &self.entries
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.words = 0;
    }
}

/// What one fill of `entries` list entries over `words` words counts against
/// the landing bound, in copy commands: the GPU time it takes, in copies of
/// the time a staged copy takes. Fitted to the GTX 1660 Super's timestamps
/// (`sh_eviction_clear_cost`, Vulkan): 31,000 spans of 4–31 words (about
/// 542,000 words) took 0.207 ms of GPU as fills, against 0.74 µs a staged
/// zero copy, so they cost about 280 copies. Under about 16 spans a fill is
/// slower than copying them, so a fill's base is 16 copies (its list's copy
/// and its dispatch). The rest, about 264 copies over 31,000 entries, is
/// one copy per 117 entries; the charge takes one per 128 entries and, to
/// err high on longer spans, one per 8,192 words: 16 + 243 + 67 = 326
/// copies for that cohort, about 16% over its reading. On the Mac (wall
/// time, no timestamps) the same fills cost 2.6–2.8 ms against 4.0–4.4 µs a
/// copy, about 660 copies: Metal's fill is dearer against its copies, and
/// the landing bound is held to the 1660's GPU share. Provisional.
pub(crate) fn fill_charge(entries: u32, words: u64) -> u32 {
    const BASE: u64 = 16;
    const ENTRIES_PER_COPY: u64 = 128;
    const WORDS_PER_COPY: u64 = 8192;
    let charge =
        BASE + u64::from(entries).div_ceil(ENTRIES_PER_COPY) + words.div_ceil(WORDS_PER_COPY);
    u32::try_from(charge).unwrap_or(u32::MAX)
}

/// The fewest spans a batch zeroes with fills rather than copies. A lone
/// fill's pass costs about as much as 24 copies on the Mac (one batch per
/// submit: 16 spans' copies 0.095 ms, one fill 0.131 ms; 64 spans' copies
/// 0.259 ms, one fill 0.129 ms), so a batch with fewer copies each.
pub(crate) const SPAN_FILL_MIN_SPANS: usize = 24;

#[cfg(test)]
#[path = "span_fill_tests.rs"]
mod tests;
