// GPU proofs of installs built on the stream thread: a pair is placed, then
// sampleable only from the drain that lands its batch. Each test holds the
// thread and orders it against the drains by handshake, never by a clock.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

use super::super::install_job::payload_bytes;
use super::*;
use crate::render::stream_thread::{StreamThread, without_waiting};
use crate::render::uploads::stream_landing::LandingPolicy;
use crate::render::uploads::work_counters::{self, StreamWork};

/// Eight blocks that share one layer.
const EIGHT: [(u32, u32); 8] = [(256, 256); 8];

/// A level of [`EIGHT`] whose batches build on a thread the test holds and
/// land bounded, as play's do.
fn play_stream(test: &str) -> Option<(Stream, StreamThread)> {
    let mut stream = Stream::new(test, &EIGHT, 1)?;
    let thread = hold_thread(&mut stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    Some((stream, thread))
}

/// Build `stream`'s batches on a thread the test holds, landing in the drain
/// that asks until the test sets a policy.
pub(super) fn hold_thread(stream: &mut Stream) -> StreamThread {
    let thread = StreamThread::spawn(stream.ctx.device.clone()).expect("spawn the stream thread");
    stream.state.attach_stream(&thread);
    thread
}

impl Stream {
    pub(super) fn pairs(&self, blocks: &[u32]) -> Vec<PreparedLightmapBlock> {
        blocks.iter().map(|&block| self.prepared(block)).collect()
    }

    pub(super) fn empty(&self) -> LightmapDrainBatch {
        self.delta(vec![], vec![], vec![])
    }
}

// AC 2 (P3): a placed pair's entry stays non-resident on the GPU until its
// batch lands, then repoints with its texels; no drain waits for the build.
#[test]
fn a_placed_pair_is_sampleable_only_from_the_drain_that_lands_it() {
    let Some((mut stream, thread)) =
        play_stream("a_placed_pair_is_sampleable_only_from_the_drain_that_lands_it")
    else {
        return;
    };
    let before = stream.table();
    let park = thread.park();
    let targets = (0..8).map(mandatory).collect();
    let batch = stream.reset(targets, stream.pairs(&[0, 1]));
    let ((outcome, next), waited) = without_waiting(park, || {
        let outcome = stream.drain(batch);
        let empty = stream.empty();
        (outcome, stream.drain(empty))
    });
    assert!(!waited, "a play drain never waits for a build");
    assert_eq!(outcome.placed, vec![0, 1]);
    assert!(outcome.installed.is_empty());
    assert!(next.installed.is_empty() && next.placed.is_empty());
    assert_eq!(
        stream.table(),
        before,
        "no entry repoints before its texels"
    );
    assert_eq!(stream.state.counters().installs, 0);

    thread.wait_idle();
    let outcome = stream.drain(stream.empty());
    assert_eq!(outcome.installed, vec![0, 1]);
    assert!(outcome.placed.is_empty());
    stream.assert_samples_own_texels();
    assert_eq!(stream.state.counters().installs, 2);
}

// AC 1 (install half): at N and 4N pairs the frame thread stages no byte,
// makes no staging buffer and records nothing; the stream thread does it all.
#[test]
fn an_install_does_no_byte_work_on_the_frame_thread() {
    let Some((mut stream, thread)) =
        play_stream("an_install_does_no_byte_work_on_the_frame_thread")
    else {
        return;
    };
    stream.drain(stream.reset((0..8).map(mandatory).collect(), vec![]));
    thread.wait_idle();
    stream.drain(stream.empty());
    for blocks in [&[0u32][..], &[1, 2, 3, 4]] {
        let _ = work_counters::take();
        let _ = thread.take_work();
        stream.drain(stream.delta(vec![], vec![], stream.pairs(blocks)));
        thread.wait_idle();
        let outcome = stream.drain(stream.empty());
        assert_eq!(outcome.installed, blocks);
        assert_eq!(
            work_counters::take(),
            StreamWork::default(),
            "{} pairs: the frame thread did no byte work",
            blocks.len()
        );
        let work = thread.take_work();
        assert!(
            work.staged_bytes > 0 && work.copies_recorded > 0 && work.encoders_finished > 0,
            "{} pairs: the stream thread did it: {work:?}",
            blocks.len()
        );
        stream.assert_samples_own_texels();
    }
}

// AC 11 (P22): with builds held back, the payload bytes the stream holds are
// those of the pairs placed, at N and 4N, and return to none once all landed.
#[test]
fn the_stream_holds_the_bytes_of_the_pairs_out_and_returns_them() {
    let Some((mut stream, thread)) =
        play_stream("the_stream_holds_the_bytes_of_the_pairs_out_and_returns_them")
    else {
        return;
    };
    stream.drain(stream.reset((0..8).map(mandatory).collect(), vec![]));
    let pair = payload_bytes(&stream.fixture.payloads[0]) as u64;
    for blocks in [&[0u32][..], &[1, 2, 3, 4]] {
        let park = thread.park();
        for &block in blocks {
            stream.drain(stream.delta(vec![], vec![], stream.pairs(&[block])));
        }
        assert_eq!(
            stream.state.stream_payload_bytes(),
            pair * blocks.len() as u64
        );
        drop(park);
        while stream.state.stream_out() {
            thread.wait_idle();
            stream.drain(stream.empty());
        }
        assert_eq!(stream.state.stream_payload_bytes(), 0);
    }
    stream.assert_samples_own_texels();
}

// AC 5 and P13: a play drain lands one batch, the oldest; a settling drain
// lands every ready one, in request order.
#[test]
fn a_play_drain_lands_one_batch_and_a_settling_drain_every_ready_one() {
    let Some((mut stream, thread)) =
        play_stream("a_play_drain_lands_one_batch_and_a_settling_drain_every_ready_one")
    else {
        return;
    };
    let park = thread.park();
    stream.drain(stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0])));
    for block in 1..4 {
        stream.drain(stream.delta(vec![], vec![], stream.pairs(&[block])));
    }
    drop(park);
    thread.wait_idle();
    assert_eq!(stream.drain(stream.empty()).installed, vec![0]);
    assert_eq!(stream.drain(stream.empty()).installed, vec![1]);
    let outcome = stream.drain(LightmapDrainBatch {
        settling: true,
        ..stream.empty()
    });
    assert_eq!(outcome.installed, vec![2, 3]);
    stream.assert_samples_own_texels();
}

// AC 10 (P21): a pair that leaves the targets while its batch is out is
// installed, then freed, in the outcome of its own landing; a pair placed
// over its rect lands after it and samples its own texels.
#[test]
fn a_pair_untargeted_while_out_is_installed_then_freed_at_its_landing() {
    let Some((mut stream, thread)) =
        play_stream("a_pair_untargeted_while_out_is_installed_then_freed_at_its_landing")
    else {
        return;
    };
    let park = thread.park();
    stream.drain(stream.reset(vec![mandatory(0), mandatory(1)], stream.pairs(&[0, 1])));
    let outcome = stream.drain(stream.delta(vec![mandatory(2)], vec![0], stream.pairs(&[2])));
    assert!(
        outcome.evicted.is_empty(),
        "its install is not reported yet"
    );
    assert_eq!(outcome.placed, vec![2]);
    drop(park);
    thread.wait_idle();
    let outcome = stream.drain(stream.empty());
    assert_eq!((outcome.installed, outcome.evicted), (vec![0, 1], vec![0]));
    let outcome = stream.drain(stream.empty());
    assert_eq!((outcome.installed, outcome.evicted), (vec![2], vec![]));
    stream.assert_samples_own_texels();
}

// AC 9 (P35): a new controller's reset arrives with the old one's batches
// out. They land first, in order, and no outcome of the new one names them.
#[test]
fn an_old_controllers_batches_land_before_a_reset_and_report_nothing_to_it() {
    let Some((mut stream, thread)) =
        play_stream("an_old_controllers_batches_land_before_a_reset_and_report_nothing_to_it")
    else {
        return;
    };
    let park = thread.park();
    stream.drain(stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0, 1])));
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[2])));
    stream.generation = 2;
    let outcome = stream.drain(stream.reset(vec![mandatory(1), mandatory(5)], stream.pairs(&[5])));
    assert_eq!(outcome.placed, vec![5]);
    drop(park);
    let mut installed = outcome.installed;
    let mut evicted = outcome.evicted;
    while stream.state.model().reset_spreading() || stream.state.stream_out() {
        thread.wait_idle();
        let outcome = stream.drain(stream.empty());
        installed.extend(outcome.installed);
        evicted.extend(outcome.evicted);
    }
    assert_eq!((installed, evicted), (vec![5], vec![]));
    assert_eq!(
        work_counters::take(),
        StreamWork::default(),
        "the old entries cleared on the stream thread"
    );
    stream.assert_samples_own_texels();
}

// AC 12 (P23): a level whose streaming declines drops the batches out: none
// lands, and every entry still addresses its own texels. A level dropped with
// batches out releases their payloads on the stream thread.
#[test]
fn a_decline_and_an_unload_drop_the_batches_out() {
    let Some((mut stream, thread)) = play_stream("a_decline_and_an_unload_drop_the_batches_out")
    else {
        return;
    };
    stream.drain(stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0])));
    thread.wait_idle();
    stream.drain(stream.empty());
    let landed = TableView::of(&stream.state);
    let park = thread.park();
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[1, 2])));
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[3])));
    let submits = stream.queue.counts().submits;
    stream.state.drop_batches();
    assert!(!stream.state.stream_out());
    assert!(
        stream.state.stream_payload_bytes() > 0,
        "the frame thread released nothing"
    );
    drop(park);
    thread.wait_idle();
    assert_eq!(stream.state.stream_payload_bytes(), 0);
    assert_eq!(stream.queue.counts().submits, submits);
    assert_samples_view(&stream.ctx, &stream.state, &stream.fixture, &landed);

    let park = thread.park();
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[4])));
    let payloads = stream.state.payload_row();
    let held = payloads.reserved();
    assert!(held > 0);
    drop(stream);
    assert_eq!(
        payloads.reserved(),
        held,
        "the unload released nothing here"
    );
    drop(park);
    thread.wait_idle();
    assert_eq!(payloads.reserved(), 0);
}

// AC 5 (P6): a stream thread that is gone fails the next drain for good, and
// nothing lands after it, nor does a refused drain send anything.
#[test]
fn a_gone_stream_thread_is_a_fatal_drain_error() {
    let Some((mut stream, thread)) = play_stream("a_gone_stream_thread_is_a_fatal_drain_error")
    else {
        return;
    };
    stream.drain(stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0])));
    thread.wait_idle();
    stream.drain(stream.empty());
    let landed = TableView::of(&stream.state);
    stream.state.fail_next_execute = true;
    let refused = stream.try_drain(stream.delta(vec![], vec![], stream.pairs(&[1])));
    assert!(matches!(
        refused,
        Err(LightmapResidencyDrainError::GpuCapacity { .. })
    ));
    assert!(
        !stream.state.stream_out(),
        "a refused drain asks for nothing"
    );

    thread.exit();
    let batch = stream.delta(vec![], vec![], stream.pairs(&[1]));
    let mut results = vec![stream.try_drain(batch)];
    // The thread may take the request before it ends; the drain that finds
    // it gone waits on nothing.
    while results.last().is_some_and(Result::is_ok) {
        std::thread::yield_now();
        results.push(stream.try_drain(stream.empty()));
    }
    for _ in 0..2 {
        assert!(matches!(
            stream.try_drain(stream.empty()),
            Err(LightmapResidencyDrainError::Stream(_))
        ));
    }
    assert_samples_view(&stream.ctx, &stream.state, &stream.fixture, &landed);
}
