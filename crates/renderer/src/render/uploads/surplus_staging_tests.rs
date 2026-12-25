// Proofs that a pool's surplus staging is freed on the stream thread, never in a map callback.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use postretro_memory::Family;

use super::{Freed, SurplusStaging};
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip, offscreen_renderer_or_skip};
use crate::render::stream_thread::{StreamThread, without_waiting};
use crate::render::uploads::{FRAME_STAGING_MAX_BYTES, SliceBound, StagingPool};
use crate::render::{GpuBuffer, GpuDevice};

const MIB: u64 = 1024 * 1024;

/// Copy from every one of `buffers` on the GPU, as batches do, then give them
/// back. The one submit comes first, so none returns before the test polls.
fn use_and_recycle(ctx: &GpuCtx, pool: &StagingPool, buffers: Vec<GpuBuffer>) {
    let target = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("surplus staging proof target"),
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    for buffer in &buffers {
        buffer.unmap();
        encoder.copy_buffer_to_buffer(buffer, 0, &target, 0, 256);
    }
    ctx.queue.submit([encoder.finish()]);
    for buffer in buffers {
        pool.recycle(buffer);
    }
}

/// Buffers of `sizes`, all out at once, used and given back.
fn round(ctx: &GpuCtx, pool: &mut StagingPool, sizes: &[u64]) {
    let buffers = sizes
        .iter()
        .map(|&size| pool.acquire(&ctx.device, size))
        .collect();
    use_and_recycle(ctx, pool, buffers);
}

/// Fire every map callback due, on this thread, as a frame's submit does.
fn fire_callbacks(ctx: &GpuCtx) {
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
}

/// Hold `thread` until the sender is sent to or dropped, from here on: it is
/// past its last look at the surplus.
fn hold(thread: &StreamThread) -> mpsc::Sender<()> {
    let (started, on_start) = mpsc::channel();
    let (release, on_release) = mpsc::channel();
    thread.run_on_thread(move || {
        started.send(()).unwrap();
        let _ = on_release.recv();
    });
    on_start.recv().expect("the stream thread answers");
    release
}

fn on_stream_thread(sizes: &[u64]) -> Vec<Freed> {
    let mut freed: Vec<_> = sizes
        .iter()
        .map(|&bytes| Freed {
            bytes,
            thread: Some("render-stream".to_owned()),
        })
        .collect();
    freed.sort_by_key(|freed| freed.bytes);
    freed
}

/// What the thread has freed, smallest first.
fn freed(surplus: &SurplusStaging) -> Vec<Freed> {
    let mut freed = surplus.freed.lock().unwrap().clone();
    freed.sort_by_key(|freed| freed.bytes);
    freed
}

fn freed_unserved(surplus: &SurplusStaging) -> u64 {
    surplus
        .freed_unserved
        .load(std::sync::atomic::Ordering::Relaxed)
}

/// Wait until the thread has freed `count` buffers, sending it nothing.
fn wait_freed(surplus: &SurplusStaging, count: usize) {
    let started = Instant::now();
    while freed(surplus).len() < count {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the stream thread freed {:?} of {count}",
            freed(surplus)
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Wait until no thread serves the surplus.
fn wait_unserved(surplus: &SurplusStaging) {
    let started = Instant::now();
    while surplus.lock().server.is_some() {
        assert!(started.elapsed() < Duration::from_secs(20), "it ends");
        std::thread::yield_now();
    }
}

fn serving(surplus: &SurplusStaging) -> Option<std::thread::ThreadId> {
    surplus.lock().server.as_ref().map(std::thread::Thread::id)
}

fn id_of(thread: &StreamThread) -> std::thread::ThreadId {
    let (send, receive) = mpsc::channel();
    thread.run_on_thread(move || send.send(std::thread::current().id()).unwrap());
    receive.recv().expect("the stream thread answers")
}

fn staging_bytes(device: &GpuDevice) -> u64 {
    device.ledger().summary().family_bytes(Family::Staging)
}

/// Evictions and an overflow wait out of the callback, each counted in the
/// memory ledger, while the stream thread is busy, and drop on it once it is
/// not. A buffer the pool keeps is neither.
#[test]
fn evicted_and_overflowing_buffers_drop_on_the_stream_thread_and_kept_ones_stay() {
    let Some(ctx) =
        gpu_or_skip("evicted_and_overflowing_buffers_drop_on_the_stream_thread_and_kept_ones_stay")
    else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    thread.wait_idle();
    let mut pool = StagingPool::bounded(&ctx.device, MIB, 4 * MIB, 4);
    round(&ctx, &mut pool, &[MIB; 4]);
    fire_callbacks(&ctx);
    assert_eq!(pool.free_storage().2, 4 * MIB);
    thread.wait_idle();
    assert_eq!(surplus.waiting(), (0, 0));
    assert_eq!(freed(&surplus), [], "a full pool keeps all it holds");

    let release = hold(&thread);
    let larger = pool.acquire(&ctx.device, 2 * MIB);
    let kept = larger.clone();
    use_and_recycle(&ctx, &pool, vec![larger]);
    round(&ctx, &mut pool, &[8 * MIB]);
    fire_callbacks(&ctx);
    assert_eq!(
        surplus.waiting(),
        (3, 10 * MIB),
        "two 1 MiB buffers evicted, and the 8 MiB one past the pool's bound"
    );
    assert_eq!(freed(&surplus), [], "the callbacks freed nothing");
    assert_eq!(
        staging_bytes(&ctx.device),
        14 * MIB,
        "what waits still counts"
    );
    assert_eq!(
        pool.allocation_counts().callback_allocs,
        0,
        "handing over allocates nothing"
    );

    release.send(()).unwrap();
    thread.wait_idle();
    assert_eq!(surplus.waiting(), (0, 0));
    assert_eq!(freed(&surplus), on_stream_thread(&[MIB, MIB, 8 * MIB]));
    assert_eq!(freed_unserved(&surplus), 0);
    assert_eq!(pool.free_storage().0, 3);
    assert_eq!(pool.free_storage().2, 4 * MIB);
    assert_eq!(pool.acquire(&ctx.device, 2 * MIB), kept, "kept and reused");
    // A freed row leaves once the work submitted before its drop is done.
    crate::render::gpu_device::close_memory_epoch(ctx.device.ledger(), &ctx.queue);
    fire_callbacks(&ctx);
    assert_eq!(staging_bytes(&ctx.device), 4 * MIB);
}

/// An idle thread frees at once, round after round, with no command, acquire
/// or load to prompt it: also when work that ran ahead of the queue, blocked
/// on a channel, took the wake.
#[test]
fn surplus_wakes_an_idle_stream_thread() {
    let Some(ctx) = gpu_or_skip("surplus_wakes_an_idle_stream_thread") else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    thread.wait_idle();
    let mut pool = StagingPool::bounded(&ctx.device, MIB, MIB, 1);
    for rounds in 1..=8 {
        round(&ctx, &mut pool, &[2 * MIB]);
        fire_callbacks(&ctx);
        wait_freed(&surplus, rounds);
        assert_eq!(surplus.waiting(), (0, 0), "round {rounds} left nothing");
    }

    let lane = thread.open_lane(
        StagingPool::new(&ctx.device),
        SliceBound {
            bytes: 1,
            copies: 1,
        },
        "surplus staging proof",
        postretro_memory::HostRow::new("surplus staging proof", "lane scratch"),
        &Default::default(),
    );
    thread.wait_idle();
    let (started, on_start) = mpsc::channel();
    let (release, on_release) = mpsc::channel::<()>();
    lane.run_ahead(Box::new(move || {
        started.send(()).unwrap();
        let _ = on_release.recv();
    }))
    .unwrap();
    on_start.recv().unwrap();
    round(&ctx, &mut pool, &[2 * MIB]);
    fire_callbacks(&ctx);
    assert_eq!(surplus.waiting().0, 1, "the thread is busy");
    release.send(()).unwrap();
    wait_freed(&surplus, 9);
    assert_eq!(freed(&surplus), on_stream_thread(&[2 * MIB; 9]));
    assert_eq!(freed_unserved(&surplus), 0);
}

/// The two other ways a live pool gives a buffer up: an acquire that finds a
/// free one too large to keep beside its own class, and a map that fails.
#[test]
fn an_oversized_free_buffer_and_a_failed_map_drop_on_the_stream_thread() {
    let Some(ctx) =
        gpu_or_skip("an_oversized_free_buffer_and_a_failed_map_drop_on_the_stream_thread")
    else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    thread.wait_idle();
    let mut pool = StagingPool::bounded(&ctx.device, MIB, 8 * MIB, 4);
    round(&ctx, &mut pool, &[8 * MIB]);
    fire_callbacks(&ctx);
    assert_eq!(pool.free_storage().2, 8 * MIB);

    let release = hold(&thread);
    let small = pool.acquire(&ctx.device, MIB);
    assert_eq!(small.size(), MIB);
    assert_eq!(surplus.waiting(), (1, 8 * MIB), "the acquire freed nothing");

    let refused = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    small.unmap();
    small.destroy();
    pool.recycle(small);
    assert!(pollster::block_on(refused.pop()).is_some(), "no map");
    fire_callbacks(&ctx);
    assert_eq!(surplus.waiting(), (2, 9 * MIB), "nor did the callback");

    release.send(()).unwrap();
    thread.wait_idle();
    assert_eq!(freed(&surplus), on_stream_thread(&[MIB, 8 * MIB]));
    assert_eq!(freed_unserved(&surplus), 0);
    assert_eq!(pool.counts().2, 0);
}

/// A pool dropped with buffers free and buffers on the GPU, as at a level's
/// unload: both kinds drop on the stream thread, the second once each
/// returns, and its last callback frees none.
#[test]
fn a_pool_dropped_with_buffers_in_flight_frees_them_all_on_the_stream_thread() {
    let Some(ctx) =
        gpu_or_skip("a_pool_dropped_with_buffers_in_flight_frees_them_all_on_the_stream_thread")
    else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    thread.wait_idle();
    let mut pool = StagingPool::new(&ctx.device);
    pool.warm(&ctx.device, 4 * MIB, 2);
    round(&ctx, &mut pool, &[8 * MIB; 2]);
    drop(pool);
    wait_freed(&surplus, 2);
    assert_eq!(freed(&surplus), on_stream_thread(&[4 * MIB; 2]));

    let release = hold(&thread);
    fire_callbacks(&ctx);
    assert_eq!(surplus.waiting(), (2, 16 * MIB));
    release.send(()).unwrap();
    wait_freed(&surplus, 4);
    assert_eq!(
        freed(&surplus),
        on_stream_thread(&[4 * MIB, 4 * MIB, 8 * MIB, 8 * MIB])
    );
    assert_eq!(freed_unserved(&surplus), 0);
}

/// The thread ends with surplus waiting: it frees that on its way out, and
/// what a callback gives up after that drops there, since nothing serves.
#[test]
fn an_ending_stream_thread_leaves_no_buffer_waiting() {
    let Some(ctx) = gpu_or_skip("an_ending_stream_thread_leaves_no_buffer_waiting") else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    thread.wait_idle();
    let mut pool = StagingPool::bounded(&ctx.device, MIB, MIB, 1);
    let release = hold(&thread);
    thread.exit();
    round(&ctx, &mut pool, &[2 * MIB]);
    fire_callbacks(&ctx);
    round(&ctx, &mut pool, &[4 * MIB]);
    drop(thread);
    assert_eq!(surplus.waiting(), (1, 2 * MIB));
    release.send(()).unwrap();
    wait_freed(&surplus, 1);
    wait_unserved(&surplus);
    fire_callbacks(&ctx);
    assert_eq!(surplus.waiting(), (0, 0));
    assert_eq!(freed(&surplus), on_stream_thread(&[2 * MIB]));
    assert_eq!(freed_unserved(&surplus), 1);
}

/// A renderer dropped while its stream thread is busy and staging both waits
/// and is on the GPU: the drop waits for neither, and the thread, once free,
/// ends with nothing left.
#[test]
fn a_renderer_drops_without_waiting_for_the_thread_that_frees_its_staging() {
    let Some(renderer) = offscreen_renderer_or_skip(
        "a_renderer_drops_without_waiting_for_the_thread_that_frees_its_staging",
        16,
        16,
    ) else {
        return;
    };
    let surplus = Arc::clone(renderer.device.surplus_staging());
    let release = hold(&renderer.full().stream_thread);
    let target = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("surplus staging proof target"),
        size: 2 * FRAME_STAGING_MAX_BYTES,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let oversized = vec![1; FRAME_STAGING_MAX_BYTES as usize + 4];
    renderer.queue.write_buffer(&target, 0, &oversized);
    renderer.queue.flush_skipped_frame();
    renderer
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    assert_eq!(surplus.waiting().0, 1, "the frame's own poll freed nothing");
    renderer.queue.write_buffer(&target, 0, &oversized);
    renderer.queue.flush_skipped_frame();
    let (send, on_release) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = on_release.recv();
        let _ = release.send(());
    });
    let ((), waited) = without_waiting(send, move || drop(renderer));
    assert!(!waited, "the drop waited for the stream thread");
    let started = Instant::now();
    while surplus.lock().server.is_some() || surplus.waiting().0 > 0 {
        assert!(started.elapsed() < Duration::from_secs(20), "it ends");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!freed(&surplus).is_empty());
    assert!(
        freed(&surplus)
            .iter()
            .all(|freed| freed.thread.as_deref() == Some("render-stream"))
    );
}

/// A lost device fails the maps out and ends no wait: what the pool held and
/// what the GPU held both drop on the stream thread, which lives on.
#[test]
fn a_lost_device_s_staging_drops_on_the_stream_thread() {
    let Some(ctx) = gpu_or_skip("a_lost_device_s_staging_drops_on_the_stream_thread") else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    thread.wait_idle();
    let mut pool = StagingPool::new(&ctx.device);
    pool.warm(&ctx.device, MIB, 1);
    round(&ctx, &mut pool, &[2 * MIB]);
    ctx.device.destroy();
    let _ = ctx.device.poll(wgpu::PollType::Poll);
    drop(pool);
    thread.wait_idle();
    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    wait_freed(&surplus, 2);
    assert_eq!(freed(&surplus), on_stream_thread(&[MIB, 2 * MIB]));
    assert_eq!(freed_unserved(&surplus), 0);
}

/// Nothing is sent to a parked thread when its last sender goes, so only the
/// drop's own wake lets it end.
#[test]
fn a_parked_stream_thread_ends_when_its_last_sender_drops() {
    let Some(ctx) = gpu_or_skip("a_parked_stream_thread_ends_when_its_last_sender_drops") else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    let other = thread.clone();
    thread.wait_parked();
    drop(thread);
    other.wait_parked();
    assert_eq!(serving(&surplus), Some(id_of(&other)), "a sender is left");
    other.wait_parked();
    drop(other);
    wait_unserved(&surplus);
}

thread_local! {
    /// Drops as its thread exits, after the thread's own work is over.
    static AT_EXIT: std::cell::RefCell<Option<mpsc::Sender<()>>> =
        const { std::cell::RefCell::new(None) };
}

/// A renderer rebuild's order: the newer thread is spawned, then the older
/// ends.
#[test]
fn an_older_stream_thread_s_end_leaves_the_newer_one_serving() {
    let Some(ctx) = gpu_or_skip("an_older_stream_thread_s_end_leaves_the_newer_one_serving") else {
        return;
    };
    let surplus = Arc::clone(ctx.device.surplus_staging());
    let older = StreamThread::spawn(ctx.device.clone()).unwrap();
    let registered = serving(&surplus);
    assert_eq!(registered, Some(id_of(&older)), "registered at its spawn");
    let newer = StreamThread::spawn(ctx.device.clone()).unwrap();
    let registered = serving(&surplus);
    let (alive, ended) = mpsc::channel::<()>();
    older.run_on_thread(move || AT_EXIT.with(|exit| *exit.borrow_mut() = Some(alive)));
    drop(older);
    assert_eq!(
        ended.recv_timeout(Duration::from_secs(20)),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "the older thread ends"
    );
    assert_eq!(serving(&surplus), registered);
    assert_eq!(registered, Some(id_of(&newer)));

    let mut pool = StagingPool::bounded(&ctx.device, MIB, MIB, 1);
    round(&ctx, &mut pool, &[2 * MIB]);
    fire_callbacks(&ctx);
    wait_freed(&surplus, 1);
    assert_eq!(freed(&surplus), on_stream_thread(&[2 * MIB]));
    assert_eq!(freed_unserved(&surplus), 0);
}
