// The completion clock through the upload queue, on a real device: each marked
// frame answered once, with its own work.
// See: context/lib/rendering_pipeline.md §12

use std::time::Duration;

use super::DoneSample;
use crate::render::gpu_test_harness::gpu_or_skip;
use crate::render::uploads::UploadQueue;

const HEAVY: u64 = 3;
/// The frame whose own CPU work parts its submissions, and for how long.
const PARTED: u64 = 4;
const APART: Duration = Duration::from_millis(200);

#[test]
fn each_marked_frame_that_draws_is_timed_once_with_its_own_work() {
    let Some(ctx) = gpu_or_skip("each_marked_frame_that_draws_is_timed_once_with_its_own_work")
    else {
        return;
    };
    let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("done clock test buffer"),
        size: 64 << 20,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let submit = |clears: usize| {
        let label = wgpu::CommandEncoderDescriptor { label: None };
        let mut encoder = ctx.device.create_command_encoder(&label);
        for _ in 0..clears {
            encoder.clear_buffer(&buffer, 0, None);
        }
        queue.submit(std::iter::once(encoder.finish()));
    };
    queue.start_done_clock().unwrap();

    // Work of no marked frame.
    submit(1);
    queue.playback_post_submit();
    for frame in 0..6 {
        queue.set_frame_mark(Some(frame));
        // Two submissions a frame, as an early submit makes.
        submit(1);
        if frame == PARTED {
            std::thread::sleep(APART);
        }
        submit(if frame == HEAVY { 100 } else { 1 });
        // Frame 1 found no surface: it never made its last submission.
        if frame != 1 {
            queue.playback_post_submit();
            submit(1);
        }
    }
    queue.set_frame_mark(None);
    submit(1);
    queue.playback_post_submit();

    let mut samples: Vec<DoneSample> = Vec::new();
    let clock = queue.done_clock().take().unwrap();
    clock.finish(Duration::from_secs(10), &mut |sample| samples.push(sample));
    let frames: Vec<u64> = samples.iter().map(|sample| sample.frame).collect();
    assert_eq!(frames, [0, 2, 3, 4, 5]);
    let longest = samples.iter().max_by_key(|sample| sample.nanos).unwrap();
    // The frame queued behind it pays for its own work alone.
    assert_eq!(longest.frame, HEAVY, "{samples:?}");
    let parted = samples.iter().find(|sample| sample.frame == PARTED);
    let nanos = Duration::from_nanos(parted.unwrap().nanos);
    assert!(
        nanos < APART,
        "the wait between submissions counts: {samples:?}"
    );
}
