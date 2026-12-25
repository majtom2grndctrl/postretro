// AC 10's cancel interval on a downward chain at scale: the worker's downward pass and repack copy scheduling on the capped pool.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use super::capped_pool_fixtures::{CappedDrain, CappedPool, CappedSize};
use super::worker_plan_tests::CANCEL_INTERVAL_UNITS;
use super::*;

/// The capped pool's chain request for the history's first downward repack.
fn downward_chain_out(size: CappedSize) -> PlanRequest {
    let mut capped = CappedPool::build_to(size, CappedDrain::Downward);
    capped.model.plan_off_thread();
    capped.model.plan_drain(DrainRequest {
        target_reset: None,
        target_set: &capped.set,
        target_remove: &capped.remove,
        ready: &capped.ready,
        waiters: &[],
        cut: &[],
        bounds: DrainBounds::Play,
    });
    capped
        .model
        .take_plan_request()
        .expect("the downward drain asks for a chain")
}

// AC 10 (P37): a capped pool's compacting chain never schedules repack
// copies; a downward one does, on the worker, checking per touched block,
// per index its move sort places and per copy it emits. Its downward pass
// frees and places every resident through the shelf allocator, which checks
// before each layer, shelf and span it examines: one allocation scans every
// layer's shelves, and the doubled pool packs twice the blocks into the same
// four layers, so an allocation unchecked inside would be the longest
// stretch and grow with the pool. On the capped pool at N near 900 and twice
// that, stopped before the history's first downward repack, the most work
// between two checks stays within k and does not grow from N to 2N, and the
// flag raised at four checks spread through the chain stops it with no work
// after.
#[test]
fn a_dropped_downward_chain_stops_within_its_counted_cancel_interval() {
    use super::worker_chain::{cancel_interval, worker_work};
    let mut most_at = Vec::new();
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let out = downward_chain_out(size);
        let before = worker_work()[1];
        cancel_interval::start(None);
        let chain = out.run().expect("nothing dropped the request");
        let checks = worker_work()[1] - before;
        let most = cancel_interval::most();
        let plan = &chain.plans[POOL];
        assert_eq!(plan.repack, Some(RepackKind::Downward), "{size:?}: the chain repacks downward");
        assert!(!plan.copies.is_empty(), "{size:?}: the chain schedules copies");
        most_at.push(most);
        eprintln!(
            "AC 10 {size:?} downward: {} copies, {checks} cancel checks, \
             at most {most} work units between two",
            plan.copies.len()
        );
        assert!(checks > 100, "{size:?}: a check an item, at least");
        assert!(most <= CANCEL_INTERVAL_UNITS, "{size:?}: {most} units between checks");

        let mut after_most = 0;
        for trip in [1, checks / 3, 2 * checks / 3, checks - 1] {
            let out = downward_chain_out(size);
            cancel_interval::start(Some(trip));
            assert!(out.run().is_none(), "{size:?}: the flag at check {trip} drops the chain");
            let after = cancel_interval::after_trip();
            after_most = after_most.max(after);
            assert_eq!(after, 0, "{size:?}: {after} units after the flag at check {trip}");
        }
        eprintln!("AC 10 {size:?} downward: at most {after_most} work units after the flag");
    }
    assert!(
        most_at[1] <= most_at[0],
        "the interval grew from N to 2N: {most_at:?}"
    );
}
