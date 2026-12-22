//! A word request lands the same bytes by span fill as by a copy per span:
//! zeroed and published words, row-pair clears in two families, released
//! mover cells, pieces whose spans overlap, and a request under the fill's
//! threshold.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::*;
use crate::render::gpu_create::GpuCreate;
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
use crate::render::sh_streaming::requests::WordSpans;
use crate::render::uploads::span_fill::SpanFillKernel;
use crate::render::uploads::{StagingPool, UploadQueue};

const WORDS: u32 = 4096;
const ROWS: u32 = 512;
const CELLS: u32 = 256;
const BACKGROUND: u32 = 0x5A5A_5A5A;

fn storage(device: &GpuDevice, label: &'static str, words: u32) -> GpuBuffer {
    device.new_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: u64::from(words) * 4,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

fn targets(device: &GpuDevice, fill: Option<SpanFill>, fill_min_spans: usize) -> ShStreamTargets {
    ShStreamTargets {
        compose_indirection: storage(device, "compose", WORDS),
        sampled_indirection: storage(device, "sampled", WORDS),
        depth_moments: device.new_texture(&wgpu::TextureDescriptor {
            label: Some("moments"),
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 16,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Uint,
            usage: wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        }),
        row_pairs: [27, 41]
            .map(|section| (section, storage(device, "row pairs", ROWS * 2)))
            .into(),
        mover_tables: [
            storage(device, "direct table", CELLS),
            storage(device, "bounce table", CELLS),
        ],
        grid: [16, 16, 16],
        fill,
        fill_min_spans,
    }
}

/// Every buffer the request writes, in a fixed order.
fn buffers(targets: &ShStreamTargets) -> Vec<&GpuBuffer> {
    let mut buffers = vec![&targets.compose_indirection, &targets.sampled_indirection];
    buffers.extend(targets.row_pairs.iter().map(|(_, buffer)| buffer));
    buffers.extend(&targets.mover_tables);
    buffers
}

fn read(device: &GpuDevice, queue: &wgpu::Queue, source: &wgpu::Buffer) -> Vec<u32> {
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("word request readback"),
        size: source.size(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &readback, 0, source.size());
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    receive.recv().unwrap().unwrap();
    let words = readback
        .slice(..)
        .get_mapped_range()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_le_bytes(*word))
        .collect();
    readback.unmap();
    words
}

/// Land `request` on fresh targets holding the background, and read back
/// every buffer; with the batch's fill count.
fn land(
    device: &GpuDevice,
    queue: &wgpu::Queue,
    request: &WordRequest,
    fill: Option<SpanFill>,
    fill_min_spans: usize,
) -> (Vec<Vec<u32>>, usize) {
    let targets = targets(device, fill, fill_min_spans);
    for buffer in buffers(&targets) {
        let words = (buffer.size() / 4) as usize;
        queue.write_buffer(buffer, 0, bytemuck::cast_slice(&vec![BACKGROUND; words]));
    }
    let cap = SliceBound {
        bytes: 4 << 20,
        copies: 2048,
    };
    let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
    uploads.set_record_cap(cap);
    write_word_request(&mut uploads, request, &targets, cap).expect("the request fits");
    let fills = uploads.fill_count();
    let mut pool = StagingPool::default();
    let upload_queue = UploadQueue::new(device, queue.clone(), true);
    let _ = uploads.submit_now(&mut pool, device, &upload_queue);
    let read = buffers(&targets)
        .into_iter()
        .map(|buffer| read(device, queue, buffer))
        .collect();
    (read, fills)
}

/// Spans of `words`: zero runs (an eviction's) between published runs.
fn mixed_spans(seed: u32) -> WordSpans {
    let mut spans = WordSpans::default();
    let mut at = seed;
    for index in 0..200u32 {
        let len = 1 + (index * 7 + seed) % 9;
        spans.spans.push((at, len));
        let value = if index % 3 == 0 { 0x8000_0000 | at } else { 0 };
        spans
            .words
            .extend((0..len).map(|word| value + word * (value & 1)));
        at += len + index % 4;
    }
    assert!(at < WORDS);
    spans
}

fn request() -> WordRequest {
    WordRequest {
        row_clears: [
            (27, 3),
            (27, 4),
            (27, 5),
            (41, 500),
            (27, 100),
            (41, 0),
            (27, 4),
        ]
        .into(),
        compose: mixed_spans(0),
        sampled: mixed_spans(5),
        moments: (0..40u32).map(|dense| (dense * 3, [1, 2, 3, 4])).collect(),
        mover_releases: [
            (MoverTable::Direct, 0),
            (MoverTable::Direct, 4),
            (MoverTable::Bounce, 1020),
            (MoverTable::Direct, 400),
        ]
        .into(),
    }
}

// The fill path and the copy path land the same bytes in every buffer, and
// both match the request as plain writes in order.
#[test]
fn a_word_request_lands_the_same_bytes_by_fill_or_by_copies() {
    let Some(GpuCtx { device, queue }) = gpu_or_skip("SH word request fill") else {
        return;
    };
    let kernel = SpanFillKernel::new(&device);
    let fill = SpanFill::new(&device, &kernel);
    let request = request();
    let (filled, fills) = land(&device, &queue, &request, Some(fill.clone()), 1);
    let (copied, no_fills) = land(&device, &queue, &request, None, 1);
    // Row pairs of two families, both words buffers, both mover tables.
    assert_eq!((fills, no_fills), (6, 0));
    assert!(filled == copied, "fill and copies land the same bytes");

    let mut expected: Vec<Vec<u32>> = [WORDS, WORDS, ROWS * 2, ROWS * 2, CELLS, CELLS]
        .map(|words| vec![BACKGROUND; words as usize])
        .into();
    for (buffer, spans) in [(0, &request.compose), (1, &request.sampled)] {
        for (start, words) in spans.iter() {
            expected[buffer][start as usize..start as usize + words.len()].copy_from_slice(words);
        }
    }
    for &(section, row) in &request.row_clears {
        let buffer = if section == 27 { 2 } else { 3 };
        expected[buffer][row as usize * 2..row as usize * 2 + 2].fill(0);
    }
    for &(table, offset) in &request.mover_releases {
        let buffer = if table == MoverTable::Direct { 4 } else { 5 };
        expected[buffer][offset as usize / 4] = NO_BASE;
    }
    assert!(filled == expected, "the request's writes, in order");
}

// Pieces appended unmerged may overlap: a later piece's span rewrites an
// earlier one's words. Their buffer keeps a copy per span, in order, and no
// fill; a request under the threshold has no fill at all.
#[test]
fn overlapping_pieces_and_few_spans_keep_their_copies() {
    let Some(GpuCtx { device, queue }) = gpu_or_skip("SH word request overlap") else {
        return;
    };
    let fill = SpanFill::new(&device, &SpanFillKernel::new(&device));
    let mut request = WordRequest::default();
    // Piece one publishes words 10..20; piece two zeroes 12..15, then piece
    // three publishes 13 again.
    request.compose.spans = vec![(10, 10), (12, 3), (13, 1)];
    request.compose.words = (0..10)
        .map(|word| 100 + word)
        .chain([0, 0, 0, 77])
        .collect();
    request.sampled.spans = vec![(40, 2)];
    request.sampled.words = vec![0, 0];
    let (filled, fills) = land(&device, &queue, &request, Some(fill.clone()), 1);
    let (copied, _) = land(&device, &queue, &request, None, 1);
    assert_eq!(fills, 1, "only the sampled buffer's zeroes fill");
    assert!(filled == copied);
    assert_eq!(
        &filled[0][10..20],
        [100, 101, 0, 77, 0, 105, 106, 107, 108, 109]
    );

    let (_, fills) = land(&device, &queue, &request, Some(fill), 4);
    assert_eq!(fills, 0, "one zero span is under a threshold of four");
}
