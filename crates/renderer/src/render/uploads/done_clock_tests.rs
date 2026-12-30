// The completion clock: what its asks can say of a frame's end, on made-up
// times; and through the upload queue on a real device, each marked frame
// answered once, with its own work.
// See: context/lib/rendering_pipeline.md §12

use super::*;
use crate::render::gpu_test_harness::gpu_or_skip;
use crate::render::uploads::UploadQueue;

/// One ask of the device, in ms: asked, answered, and whether it was done.
type Ask = (u64, u64, bool);

/// What `asks` make of a submission begun at `at`.
fn end_of(start: Instant, at: u64, asks: &[Ask]) -> End {
    let ms = |ms| start + Duration::from_millis(ms);
    let mut told = Asks::from(ms(at));
    let ends = asks
        .iter()
        .filter_map(|&(asked, answered, is_done)| told.answered(ms(asked), ms(answered), is_done));
    let ends: Vec<End> = ends.collect();
    assert_eq!(ends.len(), 1, "one end a submission");
    ends[0]
}

/// The clock's answers for frames of submissions, each `(frame, at, asks)`: the
/// reading in ms, and any doubt as (late, least, most).
type Told = (u64, Option<(u64, u64, u64)>);
fn answers(submissions: &[(u64, u64, &[Ask])]) -> Vec<Told> {
    let start = Instant::now();
    let mut busy = BusyTime::default();
    let mut told: Vec<(u64, Told)> = Vec::new();
    for &(frame, at, asks) in submissions {
        let begun = start + Duration::from_millis(at);
        busy.add(frame, begun, end_of(start, at, asks));
        let sample = busy.sample(frame);
        let ms = |nanos: u64| nanos / 1_000_000;
        let doubt = sample.doubt;
        let doubt = doubt.map(|doubt| (ms(doubt.late), ms(doubt.least), ms(doubt.most)));
        told.retain(|(of, _)| *of != frame);
        told.push((frame, (ms(sample.nanos), doubt)));
    }
    told.into_iter().map(|(_, told)| told).collect()
}

#[test]
fn an_end_first_seen_by_an_ask_that_was_held_up_is_in_doubt_and_so_is_the_next_frame() {
    // Frame 0's end came between the ask at 9 and the answer at 15; frame 1's
    // work, 8 ms of it, is counted from that late answer.
    let told = answers(&[
        (0, 0, &[(8, 8, false), (9, 9, false), (10, 15, true)]),
        (1, 1, &[(15, 15, false), (17, 17, false), (18, 18, true)]),
        (2, 16, &[(18, 18, false), (26, 26, false), (26, 26, true)]),
    ]);
    assert_eq!(told[0], (15, Some((6, 9, 15))));
    assert_eq!(told[1], (3, Some((1, 2, 9))), "short, for the same end");
    assert_eq!(told[2], (8, Some((0, 8, 9))), "the last end's own grain");
}

#[test]
fn an_end_seen_late_after_an_ask_that_was_held_up_is_in_doubt_too() {
    // The ask at 5 looked at the GPU some time before 11: the end may have come
    // the moment after it did.
    let told = answers(&[(0, 0, &[(5, 11, false), (11, 11, true)])]);
    assert_eq!(told, [(11, Some((6, 5, 11)))]);
}

#[test]
fn a_reading_good_to_the_clocks_grain_is_in_no_doubt() {
    let start = Instant::now();
    let us = |us| start + Duration::from_micros(us);
    let mut busy = BusyTime::default();
    for (frame, at) in [(0, 0), (1, 5_000)] {
        let mut asks = Asks::from(us(at));
        let done = at + 9_000;
        assert_eq!(asks.answered(us(done - 300), us(done - 299), false), None);
        let end = asks.answered(us(done), us(done + 1), true).unwrap();
        busy.add(frame, us(at), end);
        assert_eq!(busy.sample(frame).doubt, None);
    }
}

#[test]
fn a_frames_own_early_submission_seen_late_leaves_its_whole_time_in_no_doubt() {
    // The early submit's late end is where the frame's next work counts from:
    // what one gained the other lost. The gap at the start has none before it.
    let whole: &[Ask] = &[(16, 16, false), (16, 16, true)];
    let told = answers(&[(0, 0, &[(1, 1, false), (2, 8, true)]), (0, 1, whole)]);
    assert_eq!(told, [(16, None)]);
    // With the queue empty between them, the late end is time of its own.
    let apart: &[Ask] = &[(26, 26, false), (26, 26, true)];
    let told = answers(&[(0, 0, &[(1, 1, false), (2, 8, true)]), (0, 20, apart)]);
    assert_eq!(told, [(14, Some((0, 7, 14)))]);
}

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
