// New staging buffers: what one map zero-fills stays bounded for every size a copy takes, reuse maps nothing new, the ledger counts each once, and one that cannot be made fails its caller with the reason.
// See: context/lib/testing_guide.md §3 (GPU tests)

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use postretro_memory::{Family, Lifetime};

use super::*;
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip, try_init_gpu_with_limits};
use crate::render::queue_writes::QueueWrites;
use crate::render::upload_thread::tests::wait_for;
use crate::render::upload_writes::STAGING_BLOCK_BYTES;
use crate::render::upload_writes::tests::writer;
use crate::render::uploads::{StagingPool, UploadQueue};
use crate::render::{UploadContext, UploadError, UploadThread};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

thread_local! {
    /// Every map of a buffer made here that this thread asked for, oldest first.
    static MAPPED: RefCell<Vec<Map>> = const { RefCell::new(Vec::new()) };
}

/// A buffer's name and the range mapped. No handle: a buffer dropped with its
/// thread's locals would reach wgpu's, already gone.
type Map = (u64, Range<u64>);

fn name(buffer: &wgpu::Buffer) -> u64 {
    let mut hasher = DefaultHasher::new();
    buffer.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn note_mapped(buffer: &wgpu::Buffer, range: Range<u64>) {
    MAPPED.with_borrow_mut(|mapped| mapped.push((name(buffer), range)));
}

fn take_mapped() -> Vec<Map> {
    MAPPED.take()
}

/// What each map of one buffer zero-fills, as wgpu does it: the part of its
/// range that no earlier map covered. The maps climb the buffer in order, or
/// take the whole of it.
fn fills(maps: &[Map], buffer: u64) -> Vec<u64> {
    let mut filled = 0;
    maps.iter()
        .filter(|(mapped, _)| *mapped == buffer)
        .map(|(_, range)| {
            assert!(range.start <= filled, "a map skipped {filled}..{range:?}");
            let fill = range.end.saturating_sub(filled);
            filled += fill;
            fill
        })
        .collect()
}

fn staging(device: &GpuDevice, size: u64) -> GpuBuffer {
    new_mapped_staging(device, "mapped staging proof", size, FirstFill::InPieces)
}

/// Write a pattern over all of `buffer`, copy it out on the GPU, and compare.
fn assert_carries_its_bytes(ctx: &GpuCtx, buffer: &wgpu::Buffer) {
    let size = buffer.size();
    {
        let mut view = buffer.slice(..).get_mapped_range_mut().unwrap();
        let bytes: Vec<u8> = (0..size as u32).map(|at| (at % 251) as u8).collect();
        view.copy_from_slice(&bytes);
    }
    buffer.unmap();
    let readback = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mapped staging readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &readback, 0, size);
    ctx.queue.submit([encoder.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
    let done = wgpu::PollType::wait_indefinitely();
    ctx.device.poll(done).unwrap();
    let read = readback.slice(..).get_mapped_range().unwrap();
    let whole = read
        .iter()
        .enumerate()
        .all(|(at, &byte)| byte == (at as u32 % 251) as u8);
    assert!(whole, "{size} bytes: what was written is what was copied");
}

// The fill holds a lock a frame's present waits for. 0.4 ms is the longest a
// 128 KiB fill took on the development Mac.
#[test]
fn a_piece_fills_in_under_a_millisecond_on_a_machine_twice_as_slow() {
    const { assert!(FIRST_FILL_BYTES * 400 / (128 * KIB) * 2 < 1000) };
}

#[test]
fn no_map_of_a_new_buffer_fills_more_than_a_piece_whatever_its_size() {
    let test = "no_map_of_a_new_buffer_fills_more_than_a_piece_whatever_its_size";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let edges = [4, 8, FIRST_FILL_BYTES - 4, FIRST_FILL_BYTES];
    let past = [FIRST_FILL_BYTES + 4, 3 * FIRST_FILL_BYTES + 12];
    // The pools' classes, an 18 MB batch's among them, and the upload block.
    let classes = [1, 2, 4, 8, 12, 20].map(|mib| mib * MIB);
    for size in edges
        .into_iter()
        .chain(past)
        .chain(classes)
        .chain([STAGING_BLOCK_BYTES])
    {
        take_mapped();
        let buffer = staging(&ctx.device, size);
        let maps = take_mapped();
        let fills = fills(&maps, name(&buffer));
        assert!(
            fills.iter().all(|&fill| fill <= FIRST_FILL_BYTES),
            "{size} bytes: {fills:?}"
        );
        assert_eq!(fills.iter().sum::<u64>(), size, "all of it is filled");
        assert_eq!(maps.last().unwrap().1, 0..size, "all of it is left mapped");
        let zeroed = buffer.slice(..).get_mapped_range().unwrap();
        assert!(zeroed.iter().all(|&byte| byte == 0), "{size} bytes: zeros");
        drop(zeroed);
        assert_carries_its_bytes(&ctx, &buffer);
    }
}

/// Both background allocators, each asked for every size it hands out; the
/// frame's own pool maps in one call and polls for nothing.
#[test]
fn every_background_allocator_fills_in_pieces_and_reuse_fills_nothing() {
    let test = "every_background_allocator_fills_in_pieces_and_reuse_fills_nothing";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let wait = || {
        let done = wgpu::PollType::wait_indefinitely();
        ctx.device.poll(done).unwrap();
    };
    let mut pool = StagingPool::new(&ctx.device);
    for len in [4, MIB, MIB + 1, 3 * MIB, 5 * MIB, 18_000_000] {
        take_mapped();
        let buffer = pool.acquire(&ctx.device, len);
        let made = fills(&take_mapped(), name(&buffer));
        assert!(made.iter().all(|&fill| fill <= FIRST_FILL_BYTES), "{len}");
        assert_eq!(made.iter().sum::<u64>(), buffer.size(), "{len}");
        buffer.unmap();
        pool.recycle(buffer.clone());
        wait();
        let again = pool.acquire(&ctx.device, len);
        assert_eq!(again, buffer, "{len}: the same buffer comes back");
        assert!(take_mapped().is_empty(), "{len}: nothing maps in the call");
        // Out for good, so the next length makes its own.
        again.unmap();
    }
    pool.warm(&ctx.device, 3 * MIB, 1);
    let warmed = take_mapped();
    let made = fills(&warmed, warmed[0].0);
    assert!(made.iter().all(|&fill| fill <= FIRST_FILL_BYTES), "warmed");

    // Twice the whole set, so every block is used again.
    let writes = writer(&ctx.device, &ctx.queue);
    let target = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mapped staging target"),
        size: 64 * MIB,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    writes.write_buffer(&target, 0, &vec![7; 64 * MIB as usize]);
    writes.flush();
    assert_eq!(writes.take_failure(), None);
    let maps = take_mapped();
    let mut blocks: Vec<u64> = maps.iter().map(|(block, _)| *block).collect();
    blocks.dedup();
    let again = blocks.len();
    blocks.sort_unstable();
    blocks.dedup();
    assert_eq!(blocks.len(), 8, "the whole set");
    for &block in &blocks {
        let made = fills(&maps, block);
        assert!(made.iter().all(|&fill| fill <= FIRST_FILL_BYTES));
        assert_eq!(made.iter().sum::<u64>(), STAGING_BLOCK_BYTES);
    }
    assert!(again > 8, "blocks came back and were used again");

    let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    queue.write_buffer(&target, 0, &[1; 16]);
    queue.submit([]);
    assert_eq!(take_mapped().len(), 1, "the frame's pool maps at creation");
}

// Any thread's poll or submit may do the map this thread waits for.
#[test]
fn a_new_buffer_maps_while_another_thread_polls() {
    let Some(ctx) = gpu_or_skip("a_new_buffer_maps_while_another_thread_polls") else {
        return;
    };
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                ctx.device.poll(wgpu::PollType::Poll).unwrap();
            }
        });
        for _ in 0..8 {
            let buffer = staging(&ctx.device, MIB);
            let mapped = buffer.slice(..).get_mapped_range();
            assert!(mapped.is_ok());
        }
        done.store(true, Ordering::Relaxed);
    });
}

// A poll that comes back before the map does leaves it still to wait for. The
// GPU reads this buffer behind long copies, so the first poll always does.
#[test]
fn a_map_that_a_poll_leaves_undone_is_waited_for() {
    let Some(ctx) = gpu_or_skip("a_map_that_a_poll_leaves_undone_is_waited_for") else {
        return;
    };
    let plain = |size| {
        ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mapped staging long copy"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    let (from, to) = (plain(64 * MIB), plain(64 * MIB));
    let buffer = staging(&ctx.device, 1024);
    buffer.unmap();
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    for _ in 0..32 {
        encoder.copy_buffer_to_buffer(&from, 0, &to, 0, 64 * MIB);
    }
    encoder.copy_buffer_to_buffer(&buffer, 0, &to, 0, 1024);
    ctx.queue.submit([encoder.finish()]);
    map_and_wait(&ctx.device, &buffer, 0..1024).unwrap();
    assert!(buffer.slice(..).get_mapped_range().is_ok());
}

#[test]
fn a_new_buffer_counts_once_in_the_ledger_at_its_own_size() {
    let test = "a_new_buffer_counts_once_in_the_ledger_at_its_own_size";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let ledger = ctx.device.ledger();
    let held = || ledger.bytes_of(Family::Staging, Lifetime::Device);
    let (staged, all) = (held(), ledger.held_bytes());
    let writes = writer(&ctx.device, &ctx.queue);
    let target = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mapped staging target"),
        size: 64 * MIB,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    writes.write_buffer(&target, 0, &vec![7; 64 * MIB as usize]);
    writes.flush();
    // The fit guard prices the upload thread's staging at this constant.
    let priced = postretro_level_format::memory_target::SHARED_UPLOAD_BLOCK_BYTES;
    assert_eq!(held() - staged, priced);
    assert_eq!(ledger.held_bytes() - all, priced, "and nothing beside it");

    let _claim = postretro_memory::scope(Family::Staging, Lifetime::Device);
    let before = held();
    let mut pool = StagingPool::new(&ctx.device);
    let buffer = pool.acquire(&ctx.device, 3 * MIB);
    assert_eq!(held() - before, 4 * MIB);
    drop(buffer);
}

/// A device that makes no buffer as large as a staging block or the smallest
/// pooled one.
fn small_buffers_only() -> Option<GpuCtx> {
    let defaults = wgpu::Limits::default();
    let most = 512 * KIB;
    try_init_gpu_with_limits(wgpu::Limits {
        max_buffer_size: most,
        max_storage_buffer_binding_size: defaults.max_storage_buffer_binding_size.min(most as _),
        ..defaults
    })
}

#[test]
fn a_block_that_cannot_be_made_fails_its_job_with_the_reason_and_the_thread_serves_on() {
    let Some(ctx) = small_buffers_only() else {
        return;
    };
    let thread = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
    let target = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mapped staging target"),
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    for _ in 0..2 {
        let target = target.clone();
        let started = Instant::now();
        let failed = wait_for(thread.submit(move |context: &UploadContext| {
            context.writes.write_buffer(&target, 0, &[1; 16]);
            Ok(())
        }));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "no wait runs out"
        );
        match failed {
            Err(UploadError::Wgpu(error)) => {
                assert!(error.contains("Upload Thread Staging Block"), "{error}");
                assert!(!error.contains("map_async"), "{error}");
            }
            other => panic!("the job cannot have uploaded: {other:?}"),
        }
        wait_for(thread.submit(|_: &UploadContext| Ok(()))).expect("the thread serves on");
    }
}

#[test]
fn a_pooled_buffer_that_cannot_be_made_comes_back_unmapped_with_the_reason_raised() {
    let Some(ctx) = small_buffers_only() else {
        return;
    };
    let raised = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let buffer = StagingPool::new(&ctx.device).acquire(&ctx.device, MIB);
    let error = pollster::block_on(raised.pop()).expect("the creation failed");
    let error = error.to_string();
    assert!(error.contains("Renderer Upload Staging"), "{error}");
    assert!(buffer.slice(..).get_mapped_range().is_err());

    // Regression: a pool warmed with one kept it for a batch to fail on.
    let raised = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut pool = StagingPool::new(&ctx.device);
    pool.warm(&ctx.device, MIB, 2);
    assert!(pollster::block_on(raised.pop()).is_some());
    let (_, created, live) = pool.counts();
    assert_eq!((created, live), (1, 0), "the first failure ends it");
}

// Out of memory reads in a scope of its own, which a refused map's validation
// error would report ahead of.
#[test]
fn a_buffer_that_cannot_map_raises_no_error_of_its_own() {
    let Some(ctx) = gpu_or_skip("a_buffer_that_cannot_map_raises_no_error_of_its_own") else {
        return;
    };
    let buffer = ctx.device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("mapped staging broken"),
        size: MIB,
        usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    buffer.destroy();
    let raised = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    take_mapped();
    first_map(&ctx.device, "mapped staging broken", &buffer);
    assert_eq!(take_mapped().len(), 1, "the first refusal ends it");
    assert!(pollster::block_on(raised.pop()).is_none());
    assert!(buffer.slice(..).get_mapped_range().is_err());
}
