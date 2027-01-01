// GPU proofs for the stream thread and its landing queue: slicing, order, failure and discard.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

mod ranks;

use std::sync::mpsc;

use super::{BuiltBatch, StreamJob, StreamThread};
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
use crate::render::uploads::stream_landing::{LandingPolicy, StreamFailed, StreamLanding};
use crate::render::uploads::work_counters::{self, StreamWork};
use crate::render::uploads::{MarkSite, SliceBound, StagedUploads, StagingPool, UploadQueue};

/// One buffer write; `record` closes a record after it.
struct Write {
    offset: u64,
    bytes: Vec<u8>,
    record: bool,
}

enum Behaviour {
    Build,
    Fail,
    Panic,
    /// Signal `started`, then build once `release` answers: a build held
    /// running by handshake.
    Hold {
        started: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    },
}

struct TestJob {
    target: wgpu::Buffer,
    writes: Vec<Write>,
    /// Writes that name the others: they land in the batch's last slice.
    naming: Vec<Write>,
    behaviour: Behaviour,
}

impl StreamJob for TestJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        match self.behaviour {
            Behaviour::Fail => return Err("injected failure".to_owned()),
            Behaviour::Panic => panic!("injected panic"),
            Behaviour::Build => {}
            Behaviour::Hold { started, release } => {
                started.send(()).unwrap();
                let _ = release.recv();
            }
        }
        let mut uploads = StagedUploads::from_scratch(scratch, 0);
        for write in &self.writes {
            uploads
                .write_buffer(&self.target, write.offset, &write.bytes)
                .map_err(|error| error.to_string())?;
            if write.record {
                uploads.end_record();
            }
        }
        for write in &self.naming {
            uploads
                .naming()
                .write_buffer(&self.target, write.offset, &write.bytes)
                .map_err(|error| error.to_string())?;
        }
        uploads.end_record();
        Ok(BuiltBatch {
            uploads,
            return_scratch: false,
        })
    }
}

const TARGET_BYTES: u64 = 4096;

fn target(ctx: &GpuCtx, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("stream thread proof target"),
        size: TARGET_BYTES,
        usage,
        mapped_at_creation: false,
    })
}

fn writable(ctx: &GpuCtx) -> wgpu::Buffer {
    target(
        ctx,
        wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
    )
}

fn read(queue: &UploadQueue, ctx: &GpuCtx, source: &wgpu::Buffer) -> Vec<u8> {
    let output = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("stream thread proof readback"),
        size: source.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &output, 0, source.size());
    queue.submit([encoder.finish()]);
    let (send, recv) = mpsc::channel();
    output
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    recv.recv().unwrap().unwrap();
    let bytes = output
        .slice(..)
        .get_mapped_range()
        .expect("buffer mapped for readback")
        .to_vec();
    output.unmap();
    bytes
}

/// Every job sent so far has been built and its slices sent.
fn wait_idle(thread: &StreamThread) {
    let (send, recv) = mpsc::channel();
    thread.run_on_thread(move || send.send(()).unwrap());
    recv.recv().expect("the stream thread answers");
}

/// Hold the thread until the returned sender is dropped or sent to.
fn park(thread: &StreamThread) -> mpsc::Sender<()> {
    let (send, recv) = mpsc::channel::<()>();
    thread.run_on_thread(move || {
        let _ = recv.recv();
    });
    send
}

fn job(target: &wgpu::Buffer, writes: Vec<Write>, naming: Vec<Write>) -> Box<TestJob> {
    Box::new(TestJob {
        target: target.clone(),
        writes,
        naming,
        behaviour: Behaviour::Build,
    })
}

fn record(offset: u64, value: u8, len: usize) -> Write {
    Write {
        offset,
        bytes: vec![value; len],
        record: true,
    }
}

fn rig(ctx: &GpuCtx, bound: SliceBound) -> (StreamThread, StreamLanding<u32>, UploadQueue) {
    let thread = StreamThread::spawn(ctx.device.clone()).expect("spawn the stream thread");
    let lane = thread.open_lane(
        StagingPool::new(&ctx.device),
        bound,
        "stream thread proof",
        postretro_memory::HostRow::new("stream thread proof", "lane scratch"),
        &Default::default(),
    );
    let landing = StreamLanding::new(Some(lane), bound, MarkSite::ShUploads);
    let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    (thread, landing, queue)
}

/// A batch lands in slices cut on record boundaries, each drain at most the
/// bound (one slice when a single one is larger), every slice in order, and
/// the naming writes in the last slice.
#[test]
fn a_batch_lands_in_bounded_whole_record_slices_with_naming_last() {
    let Some(ctx) = gpu_or_skip("a_batch_lands_in_bounded_whole_record_slices_with_naming_last")
    else {
        return;
    };
    let bound = SliceBound {
        bytes: 512,
        copies: 3,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    // Eight 256-byte records at distinct offsets, one of them two copies.
    let mut writes: Vec<Write> = (0..8u64)
        .map(|index| record(index * 256, index as u8 + 1, 256))
        .collect();
    writes[3].record = false;
    writes.insert(
        4,
        Write {
            offset: 3 * 256 + 128,
            bytes: vec![0xAA; 64],
            record: true,
        },
    );
    let naming = vec![record(3072, 0xEE, 16), record(3584, 0xEF, 16)];
    landing
        .request(Some(job(&buffer, writes, naming)), 7)
        .unwrap();
    wait_idle(&thread);

    let mut landed = Vec::new();
    let mut drains = 0;
    while landed.is_empty() {
        drains += 1;
        assert!(drains < 64, "the batch lands");
        landed = landing
            .land(Some(&queue), LandingPolicy::Bounded, false)
            .unwrap();
    }
    assert_eq!(landed, [7]);
    assert!(drains > 1, "a bound smaller than the batch spreads it");
    let log = landing.log.clone();
    for (drain, slices) in (1..=drains as u64).map(|drain| {
        (
            drain,
            log.iter()
                .filter(|slice| slice.drain == drain)
                .collect::<Vec<_>>(),
        )
    }) {
        let bytes: u64 = slices.iter().map(|slice| slice.bytes).sum();
        let copies: u32 = slices.iter().map(|slice| slice.copies).sum();
        assert!(
            slices.len() == 1 || (bytes <= bound.bytes && copies <= bound.copies),
            "drain {drain} lands {bytes} B / {copies} copies over {} slices",
            slices.len()
        );
    }
    // In order, with no gap or overlap of records.
    for pair in log.windows(2) {
        assert_eq!(pair[1].index, pair[0].index + 1);
        assert_eq!(pair[1].records.start, pair[0].records.end);
    }
    let last = log.last().unwrap();
    assert!(last.last);
    let records = last.records.end;
    assert_eq!(records, 9, "eight data records, then the naming group");
    assert!(
        log[..log.len() - 1]
            .iter()
            .all(|slice| slice.records.end < records),
        "the naming group is in the last slice only"
    );
    let bytes = read(&queue, &ctx, &buffer);
    for index in 0..8usize {
        let expected = index as u8 + 1;
        let range = index * 256..index * 256 + 256;
        if index == 3 {
            assert!(bytes[3 * 256..3 * 256 + 128].iter().all(|&b| b == 4));
            assert!(
                bytes[3 * 256 + 128..3 * 256 + 192]
                    .iter()
                    .all(|&b| b == 0xAA)
            );
            continue;
        }
        assert!(
            bytes[range.clone()].iter().all(|&b| b == expected),
            "record {index}"
        );
    }
    assert_eq!(&bytes[3072..3088], &[0xEE; 16]);
    assert_eq!(&bytes[3584..3600], &[0xEF; 16]);
    eprintln!("[StreamThreadProof] {drains} drains landed one batch in order; ran on GPU");
}

/// A record larger than the bound is a slice of its own, landing alone in
/// its drain; the records around it share slices under the bound.
#[test]
fn a_record_larger_than_the_bound_lands_alone() {
    let Some(ctx) = gpu_or_skip("a_record_larger_than_the_bound_lands_alone") else {
        return;
    };
    let bound = SliceBound {
        bytes: 512,
        copies: 4,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    let writes = vec![
        record(0, 1, 256),
        record(256, 2, 1024),
        record(1280, 3, 256),
    ];
    landing
        .request(Some(job(&buffer, writes, Vec::new())), 0)
        .unwrap();
    wait_idle(&thread);
    let mut landed = Vec::new();
    while landed.is_empty() {
        landed = landing
            .land(Some(&queue), LandingPolicy::Bounded, false)
            .unwrap();
    }
    let log = &landing.log;
    let big = log
        .iter()
        .find(|slice| slice.bytes > bound.bytes)
        .expect("the oversized record is a slice");
    assert_eq!(big.records, 1..2, "it holds that record alone");
    assert_eq!(
        log.iter().filter(|slice| slice.drain == big.drain).count(),
        1,
        "and lands alone in its drain"
    );
    let bytes = read(&queue, &ctx, &buffer);
    assert!(bytes[256..1280].iter().all(|&b| b == 2));
}

/// A Settling drain lifts the bound: everything built lands at once.
#[test]
fn a_settling_drain_lands_everything_built() {
    let Some(ctx) = gpu_or_skip("a_settling_drain_lands_everything_built") else {
        return;
    };
    let bound = SliceBound {
        bytes: 256,
        copies: 1,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    for ticket in 0..3u32 {
        let writes = (0..4u64)
            .map(|index| record((u64::from(ticket) * 4 + index) * 256, 9, 256))
            .collect();
        landing
            .request(Some(job(&buffer, writes, Vec::new())), ticket)
            .unwrap();
    }
    wait_idle(&thread);
    let landed = landing
        .land(Some(&queue), LandingPolicy::Bounded, true)
        .unwrap();
    assert_eq!(landed, [0, 1, 2]);
    assert_eq!(landing.log.len(), 12);
    assert!(read(&queue, &ctx, &buffer)[..3072].iter().all(|&b| b == 9));
}

/// A Bounded drain never waits: with nothing built it lands nothing, and a
/// later request never lands ahead of an earlier one. Overlapping writes end
/// with the later request's bytes.
#[test]
fn bounded_landing_never_waits_and_keeps_request_order() {
    let Some(ctx) = gpu_or_skip("bounded_landing_never_waits_and_keeps_request_order") else {
        return;
    };
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: 1024,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    let release = park(&thread);
    landing
        .request(Some(job(&buffer, vec![record(0, 1, 256)], Vec::new())), 0)
        .unwrap();
    landing
        .request(Some(job(&buffer, vec![record(0, 2, 256)], Vec::new())), 1)
        .unwrap();
    // A note-only request behind them lands in its turn, never first.
    landing.request(None, 2).unwrap();
    let started = std::time::Instant::now();
    let landed = landing
        .land(Some(&queue), LandingPolicy::Bounded, false)
        .unwrap();
    assert!(landed.is_empty(), "nothing is built yet; nothing lands");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "a bounded landing does not wait for the parked thread"
    );
    release.send(()).unwrap();
    wait_idle(&thread);
    let landed = landing
        .land(Some(&queue), LandingPolicy::Bounded, false)
        .unwrap();
    assert_eq!(landed, [0, 1, 2]);
    let tickets: Vec<u64> = landing.log.iter().map(|slice| slice.ticket).collect();
    assert_eq!(tickets, [0, 1]);
    assert!(read(&queue, &ctx, &buffer)[..256].iter().all(|&b| b == 2));
}

/// FixedCount lands each batch whole the given number of drains after its
/// request, waiting for its build.
#[test]
fn fixed_count_lands_each_batch_after_its_count() {
    let Some(ctx) = gpu_or_skip("fixed_count_lands_each_batch_after_its_count") else {
        return;
    };
    let bound = SliceBound {
        bytes: 256,
        copies: 1,
    };
    let (_thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    let policy = LandingPolicy::FixedCount(2);
    assert!(
        landing
            .land(Some(&queue), policy, false)
            .unwrap()
            .is_empty()
    );
    let writes = (0..3u64).map(|index| record(index * 256, 5, 256)).collect();
    landing
        .request(Some(job(&buffer, writes, Vec::new())), 0)
        .unwrap();
    assert!(
        landing
            .land(Some(&queue), policy, false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(landing.land(Some(&queue), policy, false).unwrap(), [0]);
    assert_eq!(landing.log.len(), 3, "whole, past the bound");
    assert!(read(&queue, &ctx, &buffer)[..768].iter().all(|&b| b == 5));
}

/// A build that fails, panics or raises a wgpu error is fatal: the landing
/// reports it, and nothing lands after it.
#[test]
fn a_failed_build_is_fatal_and_nothing_after_it_lands() {
    let Some(ctx) = gpu_or_skip("a_failed_build_is_fatal_and_nothing_after_it_lands") else {
        return;
    };
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: 1024,
    };
    let no_copy_dst = target(&ctx, wgpu::BufferUsages::COPY_SRC);
    for case in ["error", "panic", "wgpu"] {
        let (_thread, mut landing, queue) = rig(&ctx, bound);
        let buffer = writable(&ctx);
        let failing = match case {
            "error" => Box::new(TestJob {
                behaviour: Behaviour::Fail,
                ..*job(&buffer, Vec::new(), Vec::new())
            }),
            "panic" => Box::new(TestJob {
                behaviour: Behaviour::Panic,
                ..*job(&buffer, Vec::new(), Vec::new())
            }),
            _ => job(&no_copy_dst, vec![record(0, 1, 256)], Vec::new()),
        };
        landing.request(Some(failing), 0).unwrap();
        landing
            .request(Some(job(&buffer, vec![record(0, 3, 256)], Vec::new())), 1)
            .unwrap();
        let failed = landing.land_all(Some(&queue));
        assert!(
            matches!(&failed, Err(StreamFailed(_))),
            "{case}: the build failure reaches the landing"
        );
        assert!(landing.log.is_empty(), "{case}: nothing lands");
        assert!(
            landing.request(None, 2).is_err(),
            "{case}: the stream stays failed"
        );
        assert!(read(&queue, &ctx, &buffer)[..256].iter().all(|&b| b == 0));
    }
}

/// Work handed to the lane that panics, in order or ahead of the queue,
/// fails the lane as a failed build does: the landing reports it, and the
/// thread lives on to serve another lane.
#[test]
fn handed_off_work_that_panics_fails_its_lane_and_the_thread_lives_on() {
    let Some(ctx) =
        gpu_or_skip("handed_off_work_that_panics_fails_its_lane_and_the_thread_lives_on")
    else {
        return;
    };
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: 1024,
    };
    for ahead in [false, true] {
        let (thread, mut landing, queue) = rig(&ctx, bound);
        // The lane is open on the thread before the work can reach it.
        wait_idle(&thread);
        let work: Box<dyn FnOnce() + Send> = Box::new(|| panic!("injected panic"));
        if ahead {
            landing.run_ahead(work).unwrap();
        } else {
            landing.hand_off(work).unwrap();
        }
        wait_idle(&thread);
        let reason = landing
            .land_all(Some(&queue))
            .expect_err("the panic reaches the landing")
            .0;
        assert!(reason.contains("panicked"), "ahead {ahead}: {reason}");
        assert!(landing.request(None, 0).is_err(), "the lane stays failed");
        // The thread still builds for a lane opened after.
        let lane = thread.open_lane(
            StagingPool::new(&ctx.device),
            bound,
            "stream thread proof",
            postretro_memory::HostRow::new("stream thread proof", "lane scratch"),
            &Default::default(),
        );
        let mut other = StreamLanding::new(Some(lane), bound, MarkSite::ShUploads);
        let buffer = writable(&ctx);
        other
            .request(Some(job(&buffer, vec![record(0, 6, 256)], Vec::new())), 7)
            .unwrap();
        assert_eq!(other.land_all(Some(&queue)).unwrap(), [7]);
        assert!(read(&queue, &ctx, &buffer)[..256].iter().all(|&b| b == 6));
    }
}

/// Once the thread is gone, handed-off and run-ahead work never runs on the
/// frame thread: the landing reports the fatal error instead.
#[test]
fn a_gone_thread_never_runs_handed_off_work_here() {
    let Some(ctx) = gpu_or_skip("a_gone_thread_never_runs_handed_off_work_here") else {
        return;
    };
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: 1024,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let lane = thread.open_lane(
        StagingPool::new(&ctx.device),
        bound,
        "stream thread proof",
        postretro_memory::HostRow::new("stream thread proof", "lane scratch"),
        &Default::default(),
    );
    let mut witness = StreamLanding::<u32>::new(Some(lane), bound, MarkSite::ShUploads);
    thread.exit();
    // The witness lane's landing waits until the thread has gone: its
    // command channel closes before any lane's.
    let buffer = writable(&ctx);
    let gone = witness
        .request(Some(job(&buffer, vec![record(0, 1, 256)], Vec::new())), 0)
        .and_then(|()| witness.land_all(Some(&queue)).map(drop));
    assert!(gone.is_err(), "the thread is gone");
    let here = std::thread::current().id();
    let ran_on = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = std::sync::Arc::clone(&ran_on);
    let handed = landing.hand_off(Box::new(move || {
        log.lock().unwrap().push(std::thread::current().id());
    }));
    let log = std::sync::Arc::clone(&ran_on);
    let ahead = landing.run_ahead(Box::new(move || {
        log.lock().unwrap().push(std::thread::current().id());
    }));
    assert!(handed.is_err() && ahead.is_err(), "a gone thread is fatal");
    assert!(
        !ran_on.lock().unwrap().contains(&here),
        "nothing ran on the frame thread"
    );
}

/// A gone thread fails the next request or landing rather than hanging.
#[test]
fn a_gone_thread_fails_the_stream() {
    let Some(ctx) = gpu_or_skip("a_gone_thread_fails_the_stream") else {
        return;
    };
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: 1024,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    thread.exit();
    // Queued behind the exit, or refused once the thread is gone: never built.
    let failed = landing
        .request(Some(job(&buffer, vec![record(0, 1, 256)], Vec::new())), 0)
        .and_then(|()| landing.land_all(Some(&queue)).map(drop));
    let reason = failed.expect_err("a gone thread fails the stream").0;
    assert!(reason.contains("gone"), "{reason}");
}

/// A reset drops every request out: none of it lands, even what was built,
/// and the stream goes on with later requests.
#[test]
fn a_reset_drops_every_request_out() {
    let Some(ctx) = gpu_or_skip("a_reset_drops_every_request_out") else {
        return;
    };
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: 1024,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    // One built before the reset, one still queued behind a park.
    landing
        .request(Some(job(&buffer, vec![record(0, 1, 256)], Vec::new())), 0)
        .unwrap();
    wait_idle(&thread);
    let release = park(&thread);
    landing
        .request(Some(job(&buffer, vec![record(256, 1, 256)], Vec::new())), 1)
        .unwrap();
    assert_eq!(landing.reset(), [0, 1]);
    release.send(()).unwrap();
    landing
        .request(Some(job(&buffer, vec![record(512, 2, 256)], Vec::new())), 2)
        .unwrap();
    assert_eq!(landing.land_all(Some(&queue)).unwrap(), [2]);
    let tickets: Vec<u64> = landing.log.iter().map(|slice| slice.ticket).collect();
    assert_eq!(tickets, [2], "nothing from before the reset lands");
    wait_idle(&thread);
    let live = landing.staging_counts().unwrap().2;
    assert_eq!(live, 1, "a dropped slice's staging counts no more");
    let bytes = read(&queue, &ctx, &buffer);
    assert!(bytes[..512].iter().all(|&b| b == 0));
    assert!(bytes[512..768].iter().all(|&b| b == 2));
}

/// What the frame thread hands back drops on the stream thread.
#[test]
fn discarded_work_drops_on_the_stream_thread() {
    let Some(ctx) = gpu_or_skip("discarded_work_drops_on_the_stream_thread") else {
        return;
    };
    struct Witness(mpsc::Sender<Option<String>>);
    impl Drop for Witness {
        fn drop(&mut self) {
            let _ = self
                .0
                .send(std::thread::current().name().map(str::to_owned));
        }
    }
    let thread = StreamThread::spawn(ctx.device.clone()).unwrap();
    let lane = thread.open_lane(
        StagingPool::new(&ctx.device),
        SliceBound {
            bytes: 1,
            copies: 1,
        },
        "stream thread proof",
        postretro_memory::HostRow::new("stream thread proof", "lane scratch"),
        &Default::default(),
    );
    let (send, recv) = mpsc::channel();
    lane.discard(Witness(send));
    assert_eq!(recv.recv().unwrap().as_deref(), Some("render-stream"));
}

/// Staging, copy recording and encoder finish happen on the stream thread:
/// the frame thread, counting inside a streaming scope, counts none.
#[test]
fn the_byte_work_happens_on_the_stream_thread() {
    let Some(ctx) = gpu_or_skip("the_byte_work_happens_on_the_stream_thread") else {
        return;
    };
    let bound = SliceBound {
        bytes: 512,
        copies: 2,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    let _ = work_counters::take();
    let _scope = work_counters::scope();
    let writes = (0..6u64).map(|index| record(index * 256, 4, 256)).collect();
    landing
        .request(Some(job(&buffer, writes, Vec::new())), 0)
        .unwrap();
    assert_eq!(landing.land_all(Some(&queue)).unwrap(), [0]);
    assert_eq!(work_counters::take(), StreamWork::default());
    let (send, recv) = mpsc::channel();
    thread.run_on_thread(move || send.send(work_counters::take()).unwrap());
    let stream = recv.recv().unwrap();
    assert_eq!(stream.staged_bytes, 6 * 256);
    assert_eq!(stream.copies_recorded, 6);
    assert_eq!((stream.slices_built, stream.encoders_finished), (3, 3));
    assert!(stream.buffers_created >= 1);
}

/// The lane's build clock counts a build while it runs, not when its batch
/// lands, and stands still while the thread idles; the landing counts the
/// slices it submitted, and a request is out until its last slice lands.
#[test]
fn the_build_clock_runs_while_a_build_runs_and_slices_count_where_they_land() {
    let Some(ctx) =
        gpu_or_skip("the_build_clock_runs_while_a_build_runs_and_slices_count_where_they_land")
    else {
        return;
    };
    let bound = SliceBound {
        bytes: 512,
        copies: 2,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    wait_idle(&thread);
    assert_eq!(landing.build_busy_nanos(), Some(0));
    assert!(!landing.has_out());

    let (started, on_start) = mpsc::channel();
    let (release, on_release) = mpsc::channel();
    let writes = (0..4u64).map(|index| record(index * 256, 9, 256)).collect();
    let held = Box::new(TestJob {
        target: buffer.clone(),
        writes,
        naming: Vec::new(),
        behaviour: Behaviour::Hold {
            started,
            release: on_release,
        },
    });
    landing.request(Some(held), 1).unwrap();
    on_start.recv().expect("the build started");
    assert!(landing.has_out());
    let running = landing.build_busy_nanos().unwrap();
    // Nothing is built yet, so a bounded landing submits nothing.
    assert!(
        landing
            .land(Some(&queue), LandingPolicy::Bounded, false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(landing.take_landed_slices().slices, 0);
    release.send(()).unwrap();
    wait_idle(&thread);
    let built = landing.build_busy_nanos().unwrap();
    assert!(built > 0 && built >= running, "{running} then {built}");
    wait_idle(&thread);
    assert_eq!(
        landing.build_busy_nanos().unwrap(),
        built,
        "an idle thread adds nothing"
    );

    assert_eq!(landing.land_all(Some(&queue)).unwrap(), [1]);
    assert!(!landing.has_out());
    let slices = landing.take_landed_slices();
    assert_eq!(slices.slices, 2, "four 256-byte records at 512 B a slice");
    assert_eq!(
        (slices.bytes, slices.copies),
        (1024, 4),
        "the slices count what each staged"
    );
    assert_eq!(
        landing.take_landed_slices(),
        Default::default(),
        "taken once"
    );
    let batch = landing.take_landed_batches();
    assert_eq!(batch.len(), 1);
    assert!(batch[0].build_nanos <= built);
    assert_eq!(
        (batch[0].bytes, batch[0].copies),
        (1024, 4),
        "the batch's own total, for build time per byte"
    );
}

/// AC 41 (P50): run-ahead work, a growth's sizing, is picked up ahead of
/// every build queued behind the one running, and the running build is the
/// most it waits behind. Order is fixed by handshake, never a sleep.
#[test]
fn run_ahead_work_goes_ahead_of_every_queued_build_and_behind_the_running_one() {
    let Some(ctx) =
        gpu_or_skip("run_ahead_work_goes_ahead_of_every_queued_build_and_behind_the_running_one")
    else {
        return;
    };
    let bound = SliceBound {
        bytes: 1 << 20,
        copies: 1024,
    };
    let (thread, mut landing, queue) = rig(&ctx, bound);
    let buffer = writable(&ctx);
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
    let (started, started_rx) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    // A build running, held by handshake.
    landing
        .request(
            Some(Box::new(TestJob {
                target: buffer.clone(),
                writes: vec![record(0, 1, 256)],
                naming: Vec::new(),
                behaviour: Behaviour::Hold {
                    started,
                    release: release_rx,
                },
            })),
            0,
        )
        .unwrap();
    started_rx.recv().expect("the held build started");
    // Builds and work queued behind it.
    let queued = std::sync::Arc::clone(&log);
    landing
        .hand_off(Box::new(move || queued.lock().unwrap().push("queued 1")))
        .unwrap();
    landing
        .request(Some(job(&buffer, vec![record(0, 2, 256)], Vec::new())), 1)
        .unwrap();
    let queued = std::sync::Arc::clone(&log);
    landing
        .hand_off(Box::new(move || queued.lock().unwrap().push("queued 2")))
        .unwrap();
    // Run-ahead work sent last.
    let ahead = std::sync::Arc::clone(&log);
    landing
        .run_ahead(Box::new(move || ahead.lock().unwrap().push("ahead")))
        .unwrap();
    log.lock().unwrap().push("running build released");
    release.send(()).unwrap();
    wait_idle(&thread);
    assert_eq!(
        *log.lock().unwrap(),
        ["running build released", "ahead", "queued 1", "queued 2"],
        "the running build is all the run-ahead work waited behind"
    );
    let landed = landing
        .land(Some(&queue), LandingPolicy::Bounded, false)
        .unwrap();
    assert_eq!(landed, [0, 1], "the queued builds still land, in order");
}
