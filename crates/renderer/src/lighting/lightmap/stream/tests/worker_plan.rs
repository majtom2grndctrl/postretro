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
        Err(LightmapResidencyDrainError::Upload(_))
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

// Hold ceiling (24): a hold whose plan has not landed 24 drains after its
// request is counted and warned once, and goes on; nothing cuts it short.
#[test]
fn a_hold_past_its_ceiling_is_reported_once_and_runs_on() {
    use crate::lighting::lightmap::stream::planning::HOLD_CEILING_DRAINS;
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let Some(mut stream) = Stream::new(
        "a_hold_past_its_ceiling_is_reported_once_and_runs_on",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let capture = LogCapture::start();
    let release = stream.state.planner.park();
    request_drain(&mut stream);
    for _ in 1..HOLD_CEILING_DRAINS {
        assert!(stream.drain(stream.delta(vec![], vec![], vec![])).held);
    }
    assert_eq!(stream.state.counters().long_holds, 0, "at the ceiling");
    for _ in 0..3 {
        assert!(stream.drain(stream.delta(vec![], vec![], vec![])).held);
    }
    assert_eq!(stream.state.counters().long_holds, 1, "counted once");
    capture.assert_logged_once(Level::Warn, "hold ran past its ceiling");
    drop(release);
    assert!(stream.state.settle_plan());
    let landing = stream.drain(stream.delta(vec![], vec![], vec![]));
    assert!(
        landing.pool.lightmap.repacked,
        "the hold ran on to its landing"
    );
    stream.assert_samples_own_texels();
}
