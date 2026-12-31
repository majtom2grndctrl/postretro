// The completion clock: what its polls and a callback can say of a frame's end,
// on made-up times; through the upload queue on a real device, each marked frame
// answered once, with its own work, whichever thread runs its callbacks; and what
// it says when it stops.
// See: context/lib/rendering_pipeline.md §12

use super::*;
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
use crate::render::uploads::UploadQueue;

/// One poll of the clock's own, in ms: begun, ended, and whether it ran the
/// callback.
type Ask = (u64, u64, bool);

fn submission(at: Instant) -> Submission {
    Submission {
        at,
        alone: true,
        ran: Word::default(),
    }
}

/// What `asks` make of a submission begun at `at`.
fn end_of(start: Instant, at: u64, asks: &[Ask]) -> End {
    let ms = |ms| start + Duration::from_millis(ms);
    let (&(began, ran, is_done), empty) = asks.split_last().unwrap();
    assert!(
        is_done && !empty.iter().any(|ask| ask.2),
        "one end, the last"
    );
    let ran = Ran {
        at: ms(ran),
        call_began: Some(ms(began)),
    };
    submission(ms(at)).end(ran, &polls(start, empty))
}

fn polls(start: Instant, asks: &[Ask]) -> Vec<EmptyPoll> {
    let ms = |ms| start + Duration::from_millis(ms);
    let polls = asks.iter().map(|&(began, ended, _)| EmptyPoll {
        began: ms(began),
        ended: ms(ended),
    });
    polls.collect()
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
fn a_callback_that_overtakes_a_held_up_one_leaves_both_frames_bounds_true() {
    // Frame 0 ended between 3 and 4, but its callback was held up until 40;
    // frame 1's ran at 20.
    let told = answers(&[
        (0, 0, &[(3, 3, false), (4, 40, true)]),
        (1, 1, &[(20, 20, true)]),
    ]);
    assert_eq!(told[0], (40, Some((37, 3, 40))));
    assert_eq!(told[1], (0, Some((17, 0, 17))));
}

#[test]
fn a_reading_good_to_the_clocks_grain_is_in_no_doubt() {
    let start = Instant::now();
    let us = |us| start + Duration::from_micros(us);
    let poll = |began, ended| EmptyPoll {
        began: us(began),
        ended: us(ended),
    };
    let mut busy = BusyTime::default();
    for (frame, at) in [(0, 0), (1, 5_000)] {
        let done = at + 9_000;
        let ran = Ran {
            at: us(done + 1),
            call_began: Some(us(done)),
        };
        let end = submission(us(at)).end(ran, &[poll(done - 300, done - 299)]);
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

// A thread that found the work done may be held up before it runs the callback.
// The clock's own polls come back empty all the while, and prove nothing.
#[test]
fn an_empty_poll_counts_only_if_it_ended_before_the_call_that_ran_the_callback_began() {
    let start = Instant::now();
    let ms = |ms| start + Duration::from_millis(ms);
    let empty = polls(
        start,
        &[(4, 5, false), (6, 8, false), (9, 9, false), (20, 20, false)],
    );
    let first = |call_began: Option<u64>, alone| {
        let ran = Ran {
            at: ms(21),
            call_began: call_began.map(ms),
        };
        let made = Submission {
            alone,
            ..submission(ms(1))
        };
        let end = made.end(ran, &empty);
        assert_eq!(end.seen, ms(21));
        end.first
    };
    assert_eq!(first(Some(7), true), ms(4), "not the one under way at 7");
    assert_eq!(first(Some(8), true), ms(6));
    assert_eq!(first(Some(2), true), ms(1), "none before it");
    assert_eq!(first(None, true), ms(1), "a call that does not say");
    assert_eq!(first(Some(21), false), ms(1), "maybe a later submission's");
}

/// A queue whose clock runs, and a buffer to keep the GPU busy with.
struct Rig {
    ctx: GpuCtx,
    queue: UploadQueue,
    buffer: wgpu::Buffer,
}

impl Rig {
    fn new(test: &str) -> Option<Self> {
        let ctx = gpu_or_skip(test)?;
        let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("done clock test buffer"),
            size: 64 << 20,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.start_done_clock().unwrap();
        Some(Self { ctx, queue, buffer })
    }

    /// Commands that clear `bytes` of the buffer, `clears` times.
    fn work(&self, clears: usize, bytes: u64) -> wgpu::CommandEncoder {
        let label = wgpu::CommandEncoderDescriptor { label: None };
        let mut encoder = self.ctx.device.create_command_encoder(&label);
        for _ in 0..clears {
            encoder.clear_buffer(&self.buffer, 0, Some(bytes));
        }
        encoder
    }

    /// Every sample still out, and why the clock had stopped.
    fn finish(self) -> (Vec<DoneSample>, Option<String>) {
        let mut samples = Vec::new();
        let clock = self.queue.done_clock().take().unwrap();
        let stopped = clock.finish(Duration::from_secs(10), &mut |sample| samples.push(sample));
        (samples, stopped)
    }
}

const HEAVY: u64 = 3;
/// The frame whose own CPU work parts its submissions, and for how long.
const PARTED: u64 = 4;
const APART: Duration = Duration::from_millis(200);

#[test]
fn each_marked_frame_that_draws_is_timed_once_with_its_own_work() {
    let Some(rig) = Rig::new("each_marked_frame_that_draws_is_timed_once_with_its_own_work") else {
        return;
    };
    let queue = &rig.queue;
    let submit = |clears| {
        queue.submit([rig.work(clears, 64 << 20).finish()]);
    };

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

    let (samples, stopped) = rig.finish();
    assert_eq!(stopped, None);
    let frames: Vec<u64> = samples.iter().map(|sample| sample.frame).collect();
    assert_eq!(frames, [0, 2, 3, 4, 5]);
    let longest = samples.iter().max_by_key(|sample| sample.nanos).unwrap();
    // The frame queued behind it pays for its own work alone.
    assert_eq!(longest.frame, HEAVY, "{samples:?}");
    // The clock's own polls bound it from below.
    let least = longest.doubt.map_or(longest.nanos, |doubt| doubt.least);
    assert!(least > longest.nanos / 2, "{samples:?}");
    let parted = samples.iter().find(|sample| sample.frame == PARTED);
    let nanos = Duration::from_nanos(parted.unwrap().nanos);
    assert!(
        nanos < APART,
        "the wait between submissions counts: {samples:?}"
    );
}

// Regression: a wait with a time limit panicked inside wgpu when another thread's
// poll emptied the queue between its two looks, and the clock's thread died of it.
#[test]
fn the_clock_times_every_frame_while_other_threads_poll() {
    const FRAMES: u64 = 4000;
    let Some(rig) = Rig::new("the_clock_times_every_frame_while_other_threads_poll") else {
        return;
    };
    let over = AtomicBool::new(false);
    let mut frames = Vec::new();
    let mut stopped = None;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    rig.ctx.device.poll(wgpu::PollType::Poll).unwrap();
                }
            });
        }
        let give_up = Instant::now() + Duration::from_secs(60);
        for frame in 0..FRAMES {
            rig.queue.set_frame_mark(Some(frame));
            rig.queue.submit([rig.work(1, 4096).finish()]);
            rig.queue.playback_post_submit();
            // A few frames in flight, as in play.
            while stopped.is_none() && frames.len() as u64 + 3 < frame && Instant::now() < give_up {
                let mut clock = rig.queue.done_clock();
                let take = &mut |sample: DoneSample| frames.push(sample.frame);
                stopped = clock.as_mut().unwrap().take(take);
                std::thread::yield_now();
            }
        }
        over.store(true, Ordering::Relaxed);
    });
    assert_eq!(stopped, None, "after {} frames", frames.len());
    let (rest, stopped) = rig.finish();
    assert_eq!(stopped, None);
    frames.extend(rest.iter().map(|sample| sample.frame));
    assert!(frames.iter().copied().eq(0..FRAMES), "{}", frames.len());
}

#[test]
fn a_callback_held_up_on_another_thread_leaves_its_frame_in_doubt() {
    const HELD: Duration = Duration::from_millis(30);
    let Some(rig) = Rig::new("a_callback_held_up_on_another_thread_leaves_its_frame_in_doubt")
    else {
        return;
    };
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                rig.ctx.device.poll(wgpu::PollType::Poll).unwrap();
            }
        });
        for frame in 0..8 {
            rig.queue.set_frame_mark(Some(frame));
            let work = rig.work(1, 4096);
            // Asked for with the submit, so it runs ahead of the clock's.
            work.on_submitted_work_done(|| std::thread::sleep(HELD));
            rig.queue.submit([work.finish()]);
            rig.queue.playback_post_submit();
            std::thread::sleep(2 * HELD);
        }
        over.store(true, Ordering::Relaxed);
    });
    let (samples, stopped) = rig.finish();
    assert_eq!((samples.len(), stopped), (8, None));
    // Work done before its callback was asked for was held up by nothing.
    let held = HELD.as_nanos() as u64;
    let samples: Vec<_> = samples.iter().filter(|s| s.nanos >= held).collect();
    assert!(samples.len() >= 4, "{samples:?}");
    for sample in samples {
        let doubt = sample.doubt.expect("it reads the hold as work");
        assert!(doubt.late >= held, "{sample:?}");
        assert!(sample.nanos - doubt.least >= held, "{sample:?}");
    }
}

#[test]
fn a_submission_another_thread_followed_at_once_may_have_ended_at_any_time_before() {
    let Some(rig) =
        Rig::new("a_submission_another_thread_followed_at_once_may_have_ended_at_any_time_before")
    else {
        return;
    };
    let raw = &rig.ctx.queue;
    for followed in [false, true] {
        let mut clock = rig.queue.done_clock();
        let clock = clock.as_mut().unwrap();
        clock.mark(Some(u64::from(followed)));
        clock.submitting();
        raw.submit([rig.work(1, 4096).finish()]);
        if followed {
            // Some milliseconds: well past the doubt's limit, and short beside the
            // heavy frame of the test above, which may share the GPU.
            let heavy = rig.work(10, 64 << 20).finish();
            let submit = || raw.submit([heavy]);
            rig.ctx.device.callbacks().submit_beside(submit);
        }
        clock.submitted(raw);
        clock.close_frame();
    }
    let (samples, stopped) = rig.finish();
    assert_eq!((samples.len(), stopped), (2, None));
    let doubt = samples[1].doubt.expect("the heavy one's end stands for it");
    assert_eq!(doubt.least, 0, "{samples:?}");
}

#[test]
fn a_clock_that_stops_says_why_once_and_one_told_to_stop_says_nothing() {
    let Some(rig) = Rig::new("a_clock_that_stops_says_why_once_and_one_told_to_stop_says_nothing")
    else {
        return;
    };
    // wgpu lost the callback.
    let lost = submission(Instant::now());
    drop(Telling(Arc::clone(&lost.ran)));
    let mut clock = rig.queue.done_clock().take().unwrap();
    assert!(clock.tell(Made::Submission {
        frame: 0,
        made: lost
    }));
    let give_up = Instant::now() + Duration::from_secs(10);
    let mut why = None;
    while why.is_none() && Instant::now() < give_up {
        why = clock.take(&mut |sample| panic!("{sample:?}"));
        std::thread::yield_now();
    }
    assert!(why.unwrap().contains("dropped a submission's callback"));

    rig.queue.start_done_clock().unwrap();
    let mut clock = rig.queue.done_clock().take().unwrap();
    let (hung_up, done) = sync_channel(0);
    clock.done = done;
    clock.thread = Some(std::thread::spawn(move || {
        let _answers: SyncSender<DoneSample> = hung_up;
        panic!("the made-up fault");
    }));
    let why = clock.finish(Duration::from_secs(10), &mut |sample| panic!("{sample:?}"));
    assert_eq!(why.as_deref(), Some("the made-up fault"));

    rig.queue.start_done_clock().unwrap();
    assert_eq!(rig.finish(), (Vec::new(), None));
}

// Regression: dropping the clock waited for a callback that never came.
#[test]
fn a_clock_whose_callback_never_comes_ends_when_it_is_told_to() {
    let Some(rig) = Rig::new("a_clock_whose_callback_never_comes_ends_when_it_is_told_to") else {
        return;
    };
    let made = submission(Instant::now());
    let _never_runs = Telling(Arc::clone(&made.ran));
    let mut clock = rig.queue.done_clock().take().unwrap();
    assert!(clock.tell(Made::Submission { frame: 0, made }));
    let thread = clock.thread.take().unwrap();
    let wait = Duration::from_millis(50);
    let why = clock.finish(wait, &mut |sample| panic!("{sample:?}"));
    assert_eq!(why, None);
    let give_up = Instant::now() + Duration::from_secs(10);
    while !thread.is_finished() && Instant::now() < give_up {
        std::thread::yield_now();
    }
    assert!(thread.is_finished(), "it waits on");
}

// Regression: a clock still running waited for ever, and said nothing.
#[test]
fn a_wait_for_a_callback_that_never_comes_ends_with_why() {
    let Some(ctx) = gpu_or_skip("a_wait_for_a_callback_that_never_comes_ends_with_why") else {
        return;
    };
    let made = submission(Instant::now());
    let _never_runs = Telling(Arc::clone(&made.ran));
    let limit = Duration::from_millis(20);
    let ended = wait_until_done(&ctx.device, &made, &AtomicBool::new(false), limit);
    assert!(ended.unwrap_err().contains("no word of a submission"));
}
