// GPU proofs of the repack chain on the planning worker: the request goes out after its submit, lands once, and no production drain waits for it.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use super::*;
use crate::lighting::lightmap::stream::PlanLanding;

/// The fragmented pool, planning on its worker, and the drain that asks for
/// block 2's chain: block 0 leaves and 2 waits, held.
fn request_drain(stream: &mut Stream) {
    fragmented_single_layer(stream);
    stream.state.model.plan_off_thread();
    let outcome = stream.drain(stream.delta(vec![mandatory(2)], vec![0], vec![stream.prepared(2)]));
    assert!(
        !outcome.pool.lightmap.repacked,
        "the request drain repacks nothing"
    );
    assert!(outcome.installed.is_empty());
    let deferred: Vec<u32> = outcome.deferred.iter().map(|p| p.block).collect();
    assert_eq!(deferred, vec![2]);
    assert!(outcome.held, "the request drain holds the level");
    assert_eq!(outcome.evicted, vec![0]);
    stream.assert_samples_own_texels();
}

fn waiters_drain(stream: &mut Stream) -> LightmapDrainOutcome {
    let mut batch = stream.delta(vec![], vec![], vec![stream.prepared(2)]);
    batch.waiters = vec![2];
    stream.drain(batch)
}

// AC 19 (P6), AC 34 (P16): at a fixed landing of two drains the chain lands
// in the second drain after its request, once; every entry samples its own
// texels after each drain, and the pair seats in the room the chain held.
#[test]
fn a_chain_lands_once_in_its_landing_drain() {
    let Some(mut stream) = Stream::new("a_chain_lands_once_in_its_landing_drain", &FRAGMENTED, 1)
    else {
        return;
    };
    stream.state.set_plan_landing(PlanLanding::AfterDrains(2));
    request_drain(&mut stream);
    assert!(stream.state.settle_plan(), "the worker returned the chain");
    let first = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(
        first.held && !first.pool.lightmap.repacked,
        "held back to its count"
    );
    let landing = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(
        landing.pool.lightmap.repacked,
        "the landing drain applies it"
    );
    assert!(!landing.held, "one slice holds every copy");
    stream.assert_samples_own_texels();
    let seated = waiters_drain(&mut stream);
    assert_eq!(seated.installed, vec![2]);
    assert!(!seated.pool.lightmap.repacked, "it applied once");
    stream.assert_samples_own_texels();
    let counters = stream.state.counters();
    assert_eq!(
        (
            counters.plans_requested,
            counters.plans_landed,
            counters.last_plan_drains
        ),
        (1, 1, 2)
    );
    assert_eq!(counters.plan_overruns, 0);
    assert_eq!(counters.repacks.lightmap, 1);
}

// AC 16 (P24): the request goes out only from a drain that submitted. An
// injected failure before the submit sends none and keeps none of the
// pairs; the controller's retry asks once.
#[test]
fn a_failed_request_drain_sends_no_request() {
    let Some(mut stream) = Stream::new("a_failed_request_drain_sends_no_request", &FRAGMENTED, 1)
    else {
        return;
    };
    fragmented_single_layer(&mut stream);
    stream.state.model.plan_off_thread();
    stream.state.fail_next_execute = true;
    let failed =
        stream.try_drain(stream.delta(vec![mandatory(2)], vec![0], vec![stream.prepared(2)]));
    assert!(matches!(
        failed,
        Err(LightmapResidencyDrainError::GpuCapacity { .. })
    ));
    assert!(!stream.state.plan_out());
    assert_eq!(stream.state.counters().plans_requested, 0, "none went out");
    stream.assert_samples_own_texels();

    let targets = vec![mandatory(1), mandatory(2), band(3, 3)];
    let outcome = stream.drain(stream.reset(targets, vec![stream.prepared(2)]));
    assert!(outcome.held);
    assert_eq!(
        stream.state.counters().plans_requested,
        1,
        "the retry asks once"
    );
    assert!(stream.state.settle_plan());
    let landing = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(landing.pool.lightmap.repacked);
    stream.assert_samples_own_texels();
}

// AC 20 (P32): with the worker parked, production drains return held and
// wait on nothing; the chain lands in the first drain after its result is
// in. Under a fixed landing count, a result past the count lands when it is
// in and counts as an overrun.
#[test]
fn no_production_drain_waits_on_a_parked_worker() {
    let Some(mut stream) = Stream::new(
        "no_production_drain_waits_on_a_parked_worker",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let release = stream.state.planner.park();
    request_drain(&mut stream);
    for _ in 0..4 {
        let held = stream.drain(stream.delta(vec![], vec![], vec![]));
        assert!(
            held.held && !held.pool.lightmap.repacked,
            "the worker is parked"
        );
    }
    drop(release);
    assert!(stream.state.settle_plan());
    let landing = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(
        landing.pool.lightmap.repacked,
        "the first drain after the result lands it"
    );
    assert_eq!(
        stream.state.counters().plan_overruns,
        0,
        "production has no count"
    );
    stream.assert_samples_own_texels();
    assert_eq!(waiters_drain(&mut stream).installed, vec![2]);

    let Some(mut stream) = Stream::new(
        "no_production_drain_waits_on_a_parked_worker",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    stream.state.set_plan_landing(PlanLanding::AfterDrains(2));
    let release = stream.state.planner.park();
    request_drain(&mut stream);
    for _ in 0..2 {
        let held = stream.drain(stream.delta(vec![], vec![], vec![]));
        assert!(held.held && !held.pool.lightmap.repacked);
    }
    drop(release);
    assert!(stream.state.settle_plan());
    let landing = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(landing.pool.lightmap.repacked);
    let counters = stream.state.counters();
    assert_eq!((counters.plan_overruns, counters.last_plan_drains), (1, 3));
    stream.assert_samples_own_texels();
}

// AC 18 (P25), AC 10 (P37): a new generation's reset with the chain out
// waits on nothing and drops it; its result, arriving after, never applies,
// and the reset's own pair lands.
#[test]
fn a_reset_drops_the_chain_out_and_its_result_never_applies() {
    let Some(mut stream) = Stream::new(
        "a_reset_drops_the_chain_out_and_its_result_never_applies",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let release = stream.state.planner.park();
    request_drain(&mut stream);
    stream.generation += 1;
    let outcome = stream.drain(stream.reset(vec![mandatory(1)], vec![stream.prepared(1)]));
    assert_eq!(outcome.installed, vec![1]);
    assert!(!outcome.held && !stream.state.plan_out());
    assert_eq!(stream.state.counters().plans_dropped, 1);
    stream.assert_samples_own_texels();
    // AC 66: the parked request still reads the pools the reset left, so
    // the reset swapped the standby in; a second reset back to back finds
    // the live pair free and runs in place.
    assert_eq!(stream.state.model().reset_swaps(), 1);
    stream.generation += 1;
    let outcome =
        stream.drain(stream.reset(vec![mandatory(1), mandatory(3)], vec![stream.prepared(3)]));
    assert_eq!(outcome.installed, vec![3]);
    assert_eq!(stream.state.model().reset_swaps(), 1, "in place");
    stream.assert_samples_own_texels();
    drop(release);
    assert!(!stream.state.settle_plan(), "nothing is out to wait for");
    let after = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(
        !after.pool.lightmap.repacked,
        "the dropped chain never lands"
    );
    assert_eq!(stream.state.counters().plans_landed, 0);
    stream.assert_samples_own_texels();
}

// AC 31 (P26): the level ending with a chain out drops it whole. Dropping
// the level's stream waits on nothing (its worker is parked here, so a
// wait would never return), raises the request's cancel flag, and the next
// level's stream plans and lands its own chain untouched.
#[test]
fn a_level_ending_with_a_chain_out_drops_it_and_the_next_level_plans_alike() {
    let name = "a_level_ending_with_a_chain_out_drops_it_and_the_next_level_plans_alike";
    let Some(mut stream) = Stream::new(name, &FRAGMENTED, 1) else {
        return;
    };
    let release = stream.state.planner.park();
    request_drain(&mut stream);
    let cancel = stream
        .state
        .planner
        .out_cancel()
        .expect("the request is out");
    assert!(!cancel.is_cancelled());
    drop(stream);
    assert!(cancel.is_cancelled(), "the level's end dropped the chain");
    drop(release);

    let Some(mut next) = Stream::new(name, &FRAGMENTED, 1) else {
        return;
    };
    next.state.set_plan_landing(PlanLanding::AfterDrains(2));
    request_drain(&mut next);
    assert!(next.state.settle_plan());
    next.drain(next.delta(vec![], vec![], vec![]));
    let landing = next.drain(next.delta(vec![], vec![], vec![]));
    assert!(landing.pool.lightmap.repacked);
    next.assert_samples_own_texels();
    assert_eq!(waiters_drain(&mut next).installed, vec![2]);
    let counters = next.state.counters();
    assert_eq!((counters.plans_requested, counters.plans_landed), (1, 1));
}

// AC 29 (P21): a growth's old generation retires; a repack request goes out
// while it does, and its work completes during the hold. The drain that sees
// it done releases it, the meter drops its bytes in that drain, and the
// retiring state clears with no write to anything the worker reads (a write
// to lent state panics). The first growth decision after the hold reads it
// cleared: a pair past every repack grows the pool instead of waiting.
#[test]
fn a_retirement_completing_during_a_hold_leaves_the_meter_and_the_next_growth_reads_it() {
    const EXTENTS: [(u32, u32); 7] = [
        (WIDE, 768),
        (WIDE, 512),
        (WIDE, 1280),
        (WIDE, 1280),
        (WIDE, 768),
        (WIDE, 1280),
        (WIDE, 1280),
    ];
    let Some(mut stream) = Stream::new(
        "a_retirement_completing_during_a_hold_leaves_the_meter_and_the_next_growth_reads_it",
        &EXTENTS,
        1,
    ) else {
        return;
    };
    let ready = vec![stream.prepared(0), stream.prepared(1)];
    stream.drain(stream.reset(vec![mandatory(0), mandatory(1)], ready));
    // The swap: blocks 2 and 3 grow the pool, and the first generation
    // retires. The test holds its completion until the hold below.
    let ready = vec![stream.prepared(2), stream.prepared(3)];
    stream.drain(stream.delta(vec![mandatory(2), mandatory(3)], vec![], ready));
    let grown = stream
        .drain_out_hold()
        .pop()
        .expect("the growth held the level");
    assert!(grown.pool.lightmap.grew);
    let done = stream
        .state
        .retiring_pool_mut(PoolKind::Lightmap)
        .expect("the first generation retires")
        .hold_completion();
    assert_eq!(stream.drain(stream.waiters(&[2, 3])).installed, vec![2, 3]);
    let layers = stream.state.model().pool(PoolKind::Lightmap).layers();
    assert!(stream.state.counters().retiring_pool_bytes.lightmap > 0);

    // The repack request: block 0 leaves and 5 fits only once block 1 moves
    // down. The worker takes the retiring state as the request read it.
    stream.state.model.plan_off_thread();
    stream.state.set_plan_landing(PlanLanding::AfterDrains(2));
    let asked = stream.drain(stream.delta(vec![mandatory(5)], vec![0], vec![stream.prepared(5)]));
    assert!(asked.held && stream.state.plan_out());
    assert!(stream.state.model().retiring(PoolKind::Lightmap));

    // Its work completes; the next drain, still held, releases it.
    stream.assert_samples_own_texels();
    done.store(true, Ordering::Release);
    let released = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(released.held && stream.state.plan_out(), "the hold goes on");
    assert!(!released.pool.lightmap.retiring);
    assert!(!stream.state.model().retiring(PoolKind::Lightmap));
    assert_eq!(
        stream.state.counters().retiring_pool_bytes.lightmap,
        0,
        "the bytes left the meter in that drain"
    );

    assert!(stream.state.settle_plan());
    let landing = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(landing.pool.lightmap.repacked && !landing.pool.lightmap.grew);
    assert!(!landing.held && !landing.pool.lightmap.retiring);
    let mut batch = stream.delta(vec![], vec![], vec![stream.prepared(5)]);
    batch.waiters = vec![5];
    assert_eq!(stream.drain(batch).installed, vec![5]);
    stream.assert_samples_own_texels();

    // The first growth decision after the hold: block 6 fits no repack.
    let asked = stream.drain(stream.delta(vec![mandatory(6)], vec![], vec![stream.prepared(6)]));
    assert!(
        asked.held,
        "it asks for a chain, not a wait behind retirement"
    );
    let grows = stream.drain_out_hold().pop().expect("held to the swap");
    assert!(grows.pool.lightmap.grew, "the chain read the pool released");
    assert!(stream.state.model().pool(PoolKind::Lightmap).layers() > layers);
    let mut batch = stream.delta(vec![], vec![], vec![stream.prepared(6)]);
    batch.waiters = vec![6];
    assert_eq!(stream.drain(batch).installed, vec![6]);
    stream.assert_samples_own_texels();
}

// A planning worker that dies holds the level no longer: the drain after
// its death drops the chain out, logs the death once, and the level plans
// its chains in the drain from then on, where the pair seats. Ordered by a
// park the worker panics out of.
#[test]
fn a_dead_planning_worker_drops_its_chain_and_the_level_plans_in_the_drain() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let Some(mut stream) = Stream::new(
        "a_dead_planning_worker_drops_its_chain_and_the_level_plans_in_the_drain",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let capture = LogCapture::start();
    let (parked, release) = stream.state.planner.park_later(true);
    parked.recv().expect("the worker parks");
    request_drain(&mut stream);
    drop(release);
    assert!(stream.state.planner.wait_for_end(), "the worker panicked");

    let after = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(!after.held && !stream.state.plan_out(), "the hold ends");
    assert!(
        !stream.state.model().plans_off_thread(),
        "chains plan in the drain"
    );
    assert_eq!(stream.state.counters().plans_dropped, 1);
    stream.assert_samples_own_texels();

    let seated = waiters_drain(&mut stream);
    assert!(seated.pool.lightmap.repacked && !seated.held);
    assert_eq!(seated.installed, vec![2]);
    stream.assert_samples_own_texels();
    stream.drain(stream.delta(vec![], vec![], vec![]));
    capture.assert_logged_once(Level::Error, "planning worker is gone");
    assert_eq!(stream.state.counters().plans_landed, 0);
}
