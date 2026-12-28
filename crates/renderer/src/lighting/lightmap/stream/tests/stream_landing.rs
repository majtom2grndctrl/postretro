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
    stream.state.attach_stream(&thread, &Default::default());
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

// AC 40: a drain's fixed work splits into exclusive phases, apart from its
// budgeted steps, so the two together never pass the drain's own wall time,
// and its target units are counted.
#[test]
fn a_drains_phases_and_steps_stay_within_its_wall_time() {
    use super::super::LightmapDrainPhase as Phase;
    let Some((mut stream, thread)) =
        play_stream("a_drains_phases_and_steps_stay_within_its_wall_time")
    else {
        return;
    };
    let batch = stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0, 1]));
    let empty = stream.empty();
    let mut wall = 0;
    for (drain, batch) in [batch, empty].into_iter().enumerate() {
        thread.wait_idle();
        let before = stream.state.counters();
        let started = std::time::Instant::now();
        stream.drain(batch);
        wall += started.elapsed().as_nanos() as u64;
        let counters = stream.state.counters();
        let ran =
            |phase: Phase| counters.phase_ns[phase as usize] > before.phase_ns[phase as usize];
        // Drain 0 has nothing to land, so a coarse clock may read its submit
        // as zero.
        assert!(drain == 0 || ran(Phase::Submit), "drain {drain}");
        assert_eq!(ran(Phase::Targets), drain == 0, "drain {drain}");
    }
    let counters = stream.state.counters();
    assert_eq!(counters.target_units, 8);
    let timed: u64 = counters.phase_ns.iter().chain(&counters.step_ns).sum();
    assert!(
        timed <= wall,
        "phases and steps are exclusive: {timed} of {wall}"
    );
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

/// The most batches of placed pairs the controller has out before ready pairs
/// wait (`lightmap_streaming::MAX_PLACED_BATCHES_OUT`).
const BATCHES_OUT: usize = 4;

// AC 11 (P22): with builds held back, the payload bytes the stream holds are
// those of the pairs placed, and it stages none. Built, the pairs' bytes are
// gone and staging is a buffer a batch, past which only a reset's clears
// may stage (a drain's at most one warmed buffer's worth). With the batches out at their cap,
// neither figure grows from N pairs to 4N. Landed, every buffer is free for
// the next batch: 21 batches create only the cap's worth.
#[test]
fn the_stream_holds_the_bytes_of_the_pairs_out_and_returns_them() {
    // The size class a batch of one such pair stages into (`StagingPool`).
    const BATCH_STAGING: u64 = 1 << 20;
    const MOST_STAGING: u64 = BATCH_STAGING * BATCHES_OUT as u64;
    const ROUNDS: [u32; 3] = [1, BATCHES_OUT as u32, 4 * BATCHES_OUT as u32];
    const BLOCKS: u32 = ROUNDS[0] + ROUNDS[1] + ROUNDS[2];
    let Some(mut stream) = Stream::new(
        "the_stream_holds_the_bytes_of_the_pairs_out_and_returns_them",
        &[(256, 256); BLOCKS as usize],
        1,
    ) else {
        return;
    };
    let thread = hold_thread(&mut stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    stream.drain(stream.reset((0..BLOCKS).map(mandatory).collect(), vec![]));
    let pair = payload_bytes(&stream.fixture.payloads[0]) as u64;
    assert!((BATCH_STAGING / 2..BATCH_STAGING).contains(&pair), "{pair}");
    let most_payload = pair * BATCHES_OUT as u64;
    // Every staging buffer allocated, in a batch or free.
    let staging = |stream: &Stream| -> u64 {
        stream
            .ctx
            .device
            .ledger()
            .snapshot()
            .rows
            .iter()
            .filter(|row| row.row.label.as_deref() == Some("Renderer Upload Staging"))
            .map(|row| row.row.bytes)
            .sum()
    };
    let mut first = 0;
    for pairs in ROUNDS {
        let mut waiting = first..first + pairs;
        first += pairs;
        while !waiting.is_empty() {
            let before = staging(&stream);
            let park = thread.park();
            let mut out = 0;
            for block in waiting.by_ref().take(BATCHES_OUT) {
                stream.drain(stream.delta(vec![], vec![], stream.pairs(&[block])));
                out += 1;
            }
            let held = stream.state.stream_payload_bytes();
            assert_eq!(held, pair * out);
            assert!(held <= most_payload, "{pairs} pairs: {held}");
            assert_eq!(staging(&stream), before, "a held build stages nothing");

            drop(park);
            thread.wait_idle();
            assert_eq!(stream.state.stream_payload_bytes(), 0, "built, they drop");
            // Each batch stages its pair and its table entries, a reset's
            // clears among them: the drains' clears add to the bound. This
            // run clears none, its one reset finding an empty table.
            let clear_bytes = stream.state.counters().entries_cleared
                * postretro_render_cpu::lightmap_pool::BLOCK_TABLE_ENTRY_BYTES as u64;
            assert_eq!(clear_bytes, 0);
            let staged = staging(&stream);
            assert!(
                (BATCH_STAGING * out..=MOST_STAGING + clear_bytes).contains(&staged),
                "{pairs} pairs: {staged}"
            );
            while stream.state.stream_out() {
                stream.drain(stream.empty());
            }
            // The landed buffers go back to the lane before the next batches.
            thread.wait_idle();
            stream
                .ctx
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            assert_eq!(staging(&stream), staged, "landing allocates nothing");
        }
    }
    assert_eq!(
        stream.state.staging_buffers_created(),
        BATCHES_OUT as u64,
        "every landed batch's buffer came back for a later one"
    );
    stream.assert_samples_own_texels();
}

// AC 40 (P18): the stream-wait gauge counts the pairs placed whose batch is
// out, and the batches out, from the renderer's own queue; each landing takes
// its batch's pairs off it.
#[test]
fn the_stream_wait_counts_the_pairs_and_batches_out_until_each_lands() {
    let Some((mut stream, thread)) =
        play_stream("the_stream_wait_counts_the_pairs_and_batches_out_until_each_lands")
    else {
        return;
    };
    let wait = |stream: &Stream| {
        let counters = stream.state.counters();
        (counters.stream_wait_pairs, counters.batches_out)
    };
    assert_eq!(wait(&stream), (0, 0));
    let park = thread.park();
    stream.drain(stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0, 1])));
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[2])));
    assert_eq!(wait(&stream), (3, 2), "two drains' pairs out, a batch each");
    drop(park);
    thread.wait_idle();
    assert_eq!(stream.drain(stream.empty()).installed, vec![0, 1]);
    assert_eq!(wait(&stream), (1, 1));
    assert_eq!(stream.drain(stream.empty()).installed, vec![2]);
    assert_eq!(wait(&stream), (0, 0));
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
        bounds: postretro_level_loader::DrainBounds::Lifted,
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

// AC 9 (P35), AC 6 (P7): two new controllers' resets arrive, one behind the
// other, with the batches before them out. Those land first, in order, every
// entry on its own texels after each, and no outcome of the last controller
// names them.
#[test]
fn an_old_controllers_batches_land_before_a_reset_and_report_nothing_to_it() {
    let Some((mut stream, thread)) =
        play_stream("an_old_controllers_batches_land_before_a_reset_and_report_nothing_to_it")
    else {
        return;
    };
    let _ = work_counters::take();
    let mut views = PlannedViews::new(&stream);
    let park = thread.park();
    let batch = stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0, 1]));
    views.drain(&mut stream, batch);
    let batch = stream.delta(vec![], vec![], stream.pairs(&[2]));
    views.drain(&mut stream, batch);
    stream.generation = 2;
    let batch = stream.reset(vec![mandatory(1), mandatory(5)], stream.pairs(&[5]));
    let outcome = views.drain(&mut stream, batch);
    assert_eq!(outcome.placed, vec![5]);
    assert!(outcome.installed.is_empty() && outcome.evicted.is_empty());
    stream.generation = 3;
    let batch = stream.reset(vec![mandatory(2), mandatory(6)], stream.pairs(&[6]));
    let outcome = views.drain(&mut stream, batch);
    assert_eq!(outcome.placed, vec![6]);
    assert_eq!(views.out.len(), 4, "every batch is still out");
    drop(park);
    let mut installed = outcome.installed;
    let mut evicted = outcome.evicted;
    while stream.state.model().reset_spreading() || stream.state.stream_out() {
        thread.wait_idle();
        let batch = stream.empty();
        let outcome = views.drain(&mut stream, batch);
        installed.extend(outcome.installed);
        evicted.extend(outcome.evicted);
    }
    assert_eq!((installed, evicted), (vec![6], vec![]));
    assert_eq!(
        work_counters::take(),
        StreamWork::default(),
        "the old entries cleared on the stream thread"
    );
    stream.assert_samples_own_texels();
}

// AC 12 (P23): a level whose streaming declines drops the batches out: none
// lands, and every entry still addresses its own texels. A level dropped with
// one batch built and one queued releases the queued payload on the stream
// thread, and neither batch lands in the next level on that thread.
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
    let _ = stream.state.drop_batches();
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
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[5])));
    drop(park);
    thread.wait_idle();
    let park = thread.park();
    // Lands block 4: block 5's batch is built and waits, block 6's is queued.
    let outcome = stream.drain(stream.delta(vec![], vec![], stream.pairs(&[6])));
    assert_eq!(outcome.installed, vec![4]);
    let payloads = stream.state.payload_row();
    let held = payloads.reserved();
    assert_eq!(held, payload_bytes(&stream.fixture.payloads[6]) as u64);

    let layers = mask_holds_every_plane(&stream.fixture, 1);
    let mut next = LightmapStreamState::new(
        &stream.ctx.device,
        &stream.ctx.queue,
        &plan(&stream.ctx, &stream.fixture, layers, u32::MAX),
        stream.state.generation_high_water(),
    );
    next.model.plan_in_drain();
    next.model.lift_drain_budget();
    next.attach_stream(&thread, &Default::default());
    next.set_landing_policy(LandingPolicy::Bounded);
    let submits = stream.queue.counts().submits;
    drop(std::mem::replace(&mut stream.state, next));
    assert_eq!(
        payloads.reserved(),
        held,
        "the unload released nothing here"
    );
    drop(park);
    thread.wait_idle();
    assert_eq!(payloads.reserved(), 0);

    let empty = TableView::of(&stream.state);
    stream.generation += 1;
    let mut outcomes = vec![stream.drain(stream.reset(vec![], vec![]))];
    for _ in 0..3 {
        thread.wait_idle();
        outcomes.push(stream.drain(stream.empty()));
    }
    assert!(outcomes.iter().all(|outcome| outcome.installed.is_empty()));
    assert_eq!(stream.state.landed_batches(), 0);
    assert_eq!(stream.queue.counts().submits, submits);
    assert_samples_view(&stream.ctx, &stream.state, &stream.fixture, &empty);

    stream.drain(stream.delta(vec![mandatory(7)], vec![], stream.pairs(&[7])));
    thread.wait_idle();
    assert_eq!(stream.drain(stream.empty()).installed, vec![7]);
    stream.assert_samples_own_texels();
}

// AC 5 (P6): a batch whose build fails is a fatal error of the drain that
// finds it and of every later one, and nothing lands after it: not the batch
// built behind it.
#[test]
fn a_failed_build_is_a_fatal_drain_error_and_nothing_lands_after_it() {
    let Some((mut stream, thread)) =
        play_stream("a_failed_build_is_a_fatal_drain_error_and_nothing_lands_after_it")
    else {
        return;
    };
    stream.drain(stream.reset((0..8).map(mandatory).collect(), stream.pairs(&[0])));
    thread.wait_idle();
    assert_eq!(stream.drain(stream.empty()).installed, vec![0]);
    let landed = TableView::of(&stream.state);
    let batches = stream.state.landed_batches();

    let park = thread.park();
    // Asked for with no pool to write into, the batch fails in its build.
    let pool = stream.state.pools.lightmap.take();
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[1])));
    stream.state.pools.lightmap = pool;
    stream.drain(stream.delta(vec![], vec![], stream.pairs(&[2])));
    drop(park);
    thread.wait_idle();
    for _ in 0..2 {
        let failed = stream.try_drain(stream.empty());
        assert!(
            matches!(
                &failed,
                Err(LightmapResidencyDrainError::Stream(reason))
                    if reason.contains("has no generation")
            ),
            "{failed:?}"
        );
    }
    assert_eq!(stream.state.landed_batches(), batches);
    assert_eq!(stream.state.counters().installs, 1);
    assert_samples_view(&stream.ctx, &stream.state, &stream.fixture, &landed);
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
