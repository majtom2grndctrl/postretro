// Copies split across encoders: no encoder passes its bound on either background thread, and the copies still land in order.
// See: context/lib/testing_guide.md §3 (GPU tests)

use std::cell::RefCell;
use std::sync::mpsc;

use super::{CopyEncoders, ENCODER_COPIES};
use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
use crate::render::queue_writes::QueueWrites;
use crate::render::upload_writes::tests::writer;
use crate::render::uploads::span_fill::{FillSpans, SpanFill, SpanFillKernel};
use crate::render::uploads::{SliceBound, StagedUploads, StagingPool};

thread_local! {
    /// What each encoder this thread finished held, oldest first.
    static FINISHED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn note_finished(held: u32) {
    FINISHED.with_borrow_mut(|finished| finished.push(held));
}

/// What each encoder this thread finished held, emptied.
fn take_finished() -> Vec<u32> {
    FINISHED.take()
}

fn target(device: &GpuDevice, size: u64) -> wgpu::Buffer {
    let buffer = device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("copy encoders target"),
        size,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    (*buffer).clone()
}

fn words(ctx: &GpuCtx, source: &wgpu::Buffer) -> Vec<u32> {
    let readback = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("copy encoders readback"),
        size: source.size(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &readback, 0, source.size());
    ctx.queue.submit([encoder.finish()]);
    let (send, receive) = mpsc::channel();
    readback.map_async(wgpu::MapMode::Read, .., move |result| {
        send.send(result).unwrap();
    });
    let done = wgpu::PollType::wait_indefinitely();
    ctx.device.poll(done).unwrap();
    receive.recv().unwrap().unwrap();
    let bytes = readback.slice(..).get_mapped_range().unwrap();
    bytemuck::cast_slice(&bytes).to_vec()
}

// A frame's present waits while one encoder's copies encode. 13 us is the
// longest a copy took in play on the development Mac.
#[test]
fn a_full_encoder_finishes_in_half_a_millisecond_at_the_worst_seen() {
    const { assert!(ENCODER_COPIES * 13 < 500) };
}

// Each copy overwrites the last: only the order they were recorded in, across
// every encoder, leaves the final value.
#[test]
fn the_upload_threads_copies_split_and_land_in_order() {
    let Some(ctx) = gpu_or_skip("the_upload_threads_copies_split_and_land_in_order") else {
        return;
    };
    let writes = writer(&ctx.device, &ctx.queue);
    let buffer = target(&ctx.device, 16);
    let count = 3 * ENCODER_COPIES + 5;
    let _ = take_finished();
    for value in 1..=count {
        writes.write_buffer(&buffer, u64::from(value % 2) * 4, &value.to_le_bytes());
    }
    writes.flush();
    assert_eq!(writes.take_failure(), None);
    let full = ENCODER_COPIES;
    assert_eq!(take_finished(), [full, full, full, 5]);
    assert_eq!(writes.take_batches().len(), 1, "one submit carries them");
    // An odd count: the last write went to the second word.
    assert_eq!(words(&ctx, &buffer), [count - 1, count, 0, 0]);
    writes.flush();
    assert!(take_finished().is_empty(), "an empty batch has no encoder");
}

#[test]
fn a_streamed_slice_splits_its_copies_and_fills_and_lands_them_in_order() {
    let test = "a_streamed_slice_splits_its_copies_and_fills_and_lands_them_in_order";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let device = &ctx.device;
    let buffer = target(device, 1024);
    let fill = SpanFill::new(device, &SpanFillKernel::new(device));
    let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
    let mut expected = vec![0u32; 256];
    let mut write = |uploads: &mut StagedUploads, value: u32| {
        // Never the word after the last write's, which would join its copy.
        let word = value * 3 % 7;
        uploads
            .write_buffer(&buffer, u64::from(word) * 4, &value.to_le_bytes())
            .unwrap();
        expected[word as usize] = value;
    };
    let copies = 2 * ENCODER_COPIES + 9;
    for value in 1..=copies {
        write(&mut uploads, value);
    }
    // Fills over words the copies wrote, then copies over words they filled.
    let fills = ENCODER_COPIES;
    for index in 0..fills {
        let mut spans = FillSpans::default();
        spans.push(3 + index, 2);
        uploads.write_span_fill(&buffer, &fill, 9, &spans).unwrap();
    }
    for value in copies + 1..=copies + 2 {
        write(&mut uploads, value);
    }
    uploads.end_record();
    let filled = 3..(3 + fills + 1) as usize;
    let late: Vec<usize> = (copies + 1..=copies + 2)
        .map(|value| (value * 3 % 7) as usize)
        .collect();
    for word in filled.filter(|word| !late.contains(word)) {
        expected[word] = 9;
    }

    let whole = SliceBound {
        bytes: u64::MAX,
        copies: u32::MAX,
    };
    let plans = uploads.plan_slices(whole);
    assert_eq!(plans.len(), 1, "one slice, however many encoders");
    let mut pool = StagingPool::new(device);
    let mut encoders = CopyEncoders::new("copy encoders proof");
    let _ = take_finished();
    let staging = uploads.record_slice(&plans[0], &mut pool, device, &mut encoders);
    ctx.queue.submit(encoders.finish(device));
    let finished = take_finished();
    assert!(finished.iter().all(|&held| held <= ENCODER_COPIES));
    // A fill counts as two copies.
    assert_eq!(finished.iter().sum::<u32>(), copies + 2 * fills + 2);
    assert_eq!(words(&ctx, &buffer), expected);
    pool.recycle(staging.unwrap());
}
