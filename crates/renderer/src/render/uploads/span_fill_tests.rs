//! The span fill writes its value over exactly its spans, grouped or not,
//! and a batch's slices count a fill at its charge.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::*;
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
use crate::render::uploads::staged_uploads::StagedUploads;
use crate::render::uploads::staging_pool::StagingPool;
use crate::render::uploads::{SliceBound, UploadQueue};

const BACKGROUND: u32 = 0xA5A5_A5A5;

#[test]
fn span_fill_wgsl_validates() {
    let module = naga::front::wgsl::parse_str(SPAN_FILL_WGSL).expect("span_fill.wgsl parses");
    assert!(
        module
            .entry_points
            .iter()
            .any(|entry| entry.name == "fill_main" && entry.stage == naga::ShaderStage::Compute)
    );
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("span_fill.wgsl validates");
}

#[test]
fn a_long_run_splits_into_entries_of_the_most_words() {
    let mut spans = FillSpans::default();
    spans.push(10, SPAN_FILL_MAX_WORDS * 2 + 3);
    spans.push(5_000, 1);
    assert_eq!(
        spans.entries(),
        [
            [10, SPAN_FILL_MAX_WORDS],
            [10 + SPAN_FILL_MAX_WORDS, SPAN_FILL_MAX_WORDS],
            [10 + 2 * SPAN_FILL_MAX_WORDS, 3],
            [5_000, 1]
        ]
    );
    assert_eq!(spans.words, u64::from(SPAN_FILL_MAX_WORDS) * 2 + 4);
}

#[test]
fn the_charge_grows_with_entries_and_words_from_its_base() {
    assert_eq!(fill_charge(1, 1), 18);
    assert!(fill_charge(1_000, 1) > fill_charge(1, 1));
    assert!(fill_charge(1, 100_000) > fill_charge(1, 1));
    // The burst cohort's words, 31,000 spans in two fills: far under the
    // 31,000 copies it took as copies.
    assert!(2 * fill_charge(15_500, 272_000) < 1_000);
}

fn buffer(device: &crate::render::GpuDevice, words: usize) -> crate::render::GpuBuffer {
    use crate::render::gpu_create::GpuCreate;
    device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("span fill test target"),
        size: (words * 4) as u64,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

fn read(device: &crate::render::GpuDevice, queue: &wgpu::Queue, source: &wgpu::Buffer) -> Vec<u32> {
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("span fill test readback"),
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

/// Two targets, each filled in records that group into passes: short spans,
/// a run past the split, one-word spans, a value other than zero, and more
/// entries than one list holds (several groups from the list's start). Each
/// target holds the value on exactly its spans, a copy between fills lands
/// in order, and the frame side's raw writes never touched a span.
#[test]
fn fills_write_their_value_over_exactly_their_spans() {
    let Some(GpuCtx { device, queue }) = gpu_or_skip("span fill spans") else {
        return;
    };
    let kernel = SpanFillKernel::new(&device);
    let fill = SpanFill::new(&device, &kernel);
    const WORDS: usize = 300_000;
    let targets = [buffer(&device, WORDS), buffer(&device, WORDS)];
    for target in &targets {
        queue.write_buffer(target, 0, bytemuck::cast_slice(&vec![BACKGROUND; WORDS]));
    }
    // Target 0: short spans, a long run, one-word spans past a list's
    // entries. Target 1: a few runs of another value.
    let mut zeros = FillSpans::default();
    let mut expected = [vec![BACKGROUND; WORDS], vec![BACKGROUND; WORDS]];
    let mut at = 3u32;
    for len in (0..4_000u32).map(|i| 1 + i % 31) {
        zeros.push(at, len);
        at += len + 1 + at % 5;
    }
    zeros.push(at, 3 * SPAN_FILL_MAX_WORDS + 7);
    at += 3 * SPAN_FILL_MAX_WORDS + 9;
    for _ in 0..SPAN_FILL_LIST_ENTRIES + 100 {
        zeros.push(at, 1);
        at += 2;
    }
    assert!((at as usize) < WORDS);
    for &[first, len] in zeros.entries() {
        expected[0][first as usize..(first + len) as usize].fill(0);
    }
    let mut others = FillSpans::default();
    for (first, len) in [(0u32, 5u32), (100, 700), (299_990, 10)] {
        others.push(first, len);
        expected[1][first as usize..(first + len) as usize].fill(0xFFFF_FFFF);
    }
    let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
    uploads
        .write_span_fill(&targets[0], &fill, 0, &zeros)
        .unwrap();
    uploads
        .write_span_fill(&targets[1], &fill, 0xFFFF_FFFF, &others)
        .unwrap();
    // A copy after the fills, over words a fill wrote: it lands after them.
    uploads
        .write_buffer(&targets[1], 400, &7u32.to_le_bytes())
        .unwrap();
    expected[1][100] = 7;
    assert!(uploads.fill_count() >= 3, "the long list splits");
    let mut pool = StagingPool::new(&device);
    let upload_queue = UploadQueue::new(&device, queue.clone(), true);
    let _ = uploads.submit_now(&mut pool, &device, &upload_queue);
    for (target, expected) in targets.iter().zip(&expected) {
        assert!(
            read(&device, &queue, target) == *expected,
            "exactly its spans"
        );
    }
}

/// Planned slices count a fill at its charge, cut on whole records, and a
/// fill whose charge passes the bound lands alone.
#[test]
fn slices_count_a_fill_at_its_charge() {
    let Some(GpuCtx { device, queue }) = gpu_or_skip("span fill slices") else {
        return;
    };
    let fill = SpanFill::new(&device, &SpanFillKernel::new(&device));
    let target = buffer(&device, 4096);
    let mut small = FillSpans::default();
    small.push(0, 4);
    let mut large = FillSpans::default();
    for at in (0..4000).step_by(2) {
        large.push(at, 1);
    }
    let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
    uploads.write_span_fill(&target, &fill, 0, &small).unwrap();
    for word in 0..20u64 {
        uploads
            .write_buffer(&target, word * 8, &[1, 0, 0, 0])
            .unwrap();
        uploads.end_record();
    }
    uploads.write_span_fill(&target, &fill, 0, &large).unwrap();
    let small_charge = u64::from(fill_charge(1, 4));
    let large_charge = u64::from(fill_charge(2000, 2000));
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: (small_charge + 10) as u32,
    };
    let plans = uploads.plan_slices(bound);
    let charges: Vec<u32> = plans
        .iter()
        .map(|plan| uploads.slice_size(plan).1)
        .collect();
    assert_eq!(charges, [small_charge as u32 + 10, 10, large_charge as u32]);
    assert!(
        u64::from(bound.copies) < large_charge,
        "the large fill lands alone"
    );
    for pair in plans.windows(2) {
        assert_eq!(pair[0].records.end, pair[1].records.start);
    }
    drop(queue);
}
