// The time budget's edges on the model: GPU-sized counts hold on any clock, a cut pair is no jam, a waiter is never cut, and the budgeted passes inside a failed first try (AC 17, 18, 20; P10, P11, P38; Task 10's readings).
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool, Streaming frame bounds)
//
// A frozen clock never moves, so only the counts stop a step; a spent one
// is a priced clock with no time, so each step pass takes its first unit
// alone.

use std::time::Duration;

use crate::streaming_gpu_limits::streaming_gpu_limits;
use super::growth_spread_tests::{full_pool, held_drain};
use super::pool_test_fixtures::*;
use super::spread_tests::{begin_spread, copies, crossed_layers, drain_slices};
use super::*;
use crate::frame_budget::{BudgetClock, BudgetLimits, ScriptedClock};

#[derive(Debug, Clone, Copy)]
enum Clock {
    /// Never advances: only a ceiling stops a step.
    Frozen,
    /// Always spent: every pass takes its first unit alone.
    Spent,
}

const CLOCKS: [Clock; 2] = [Clock::Frozen, Clock::Spent];

/// Every drain from now on runs under `clock`.
fn run_on(model: &mut LightmapPoolModel, clock: Clock) {
    let (time, clock) = match clock {
        Clock::Frozen => (1, BudgetClock::Scripted(ScriptedClock::new(0))),
        Clock::Spent => (0, BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS])),
    };
    model.budget_drains(BudgetLimits {
        time: Duration::from_nanos(time),
        clock,
        ceilings: LightmapBudgetStep::CEILINGS,
    });
}

fn request<'a>(
    set: &'a [LightmapTarget],
    ready: &'a [u32],
    waiters: &'a [u32],
    cut: &'a [u32],
) -> DrainRequest<'a> {
    DrainRequest {
        target_set: set,
        ready,
        waiters,
        cut,
        ..DrainRequest::default()
    }
}

/// The pool that is not under test: a layer per block, so it never runs
/// short on its own.
fn other_pool() -> PoolKind {
    PoolKind::ALL
        .into_iter()
        .find(|&kind| kind != POOL)
        .expect("two pools")
}

// AC 17 (P10): a spread repack records its counted copies a drain, no more
// and no fewer, on a clock that never advances and on one that is always
// spent: the clock bounds bookkeeping, never GPU work.
#[test]
fn repack_copies_a_drain_stay_at_their_bound_on_a_frozen_and_a_spent_clock() {
    let total = {
        let mut h = crossed_layers(usize::MAX);
        copies(h.drain(&[], &[], &[4]))
    };
    let bound = 2;
    assert!(total > bound, "{total} copies leave nothing to spread");
    for clock in CLOCKS {
        let mut h = crossed_layers(bound);
        run_on(&mut h.model, clock);
        let first = begin_spread(&mut h, bound);
        let slices = drain_slices(&mut h, bound);
        assert_eq!(first + slices.iter().sum::<usize>(), total, "{clock:?}");
        assert_eq!(
            1 + slices.len(),
            total.div_ceil(bound),
            "{clock:?}: every slice but the last at the bound"
        );
    }
}

// AC 17 (P10): a growth copies its counted live layers a drain on a frozen
// and on a spent clock, and swaps in the drain of its last slice.
#[test]
fn growth_layers_a_drain_stay_at_their_bound_on_a_frozen_and_a_spent_clock() {
    let live = 4;
    for clock in CLOCKS {
        let mut h = full_pool(live, live + 4);
        h.model.set_growth_layers_per_drain(streaming_gpu_limits().growth_layers_per_drain);
        run_on(&mut h.model, clock);
        let plan = h.drain(&[mandatory(live)], &[], &[live]);
        assert!(
            plan.pools[POOL].growth_request.is_some(),
            "{clock:?}: the drain asks for growth"
        );
        h.model.generation_arrived(POOL);
        let mut drains = 0;
        loop {
            let plan = held_drain(&mut h);
            drains += 1;
            let slice = plan.pools[POOL].growth_slice.expect("a slice a drain");
            assert_eq!(
                slice.count,
                streaming_gpu_limits().growth_layers_per_drain.min(live - slice.first),
                "{clock:?}: {slice:?}"
            );
            if slice.swap {
                break;
            }
        }
        assert_eq!(
            drains,
            live.div_ceil(streaming_gpu_limits().growth_layers_per_drain) as usize,
            "{clock:?}"
        );
    }
}

// AC 18 (P11): a pair the clock cut was never tried, so it carries no jam's
// stamp: placed again and finding no room, it gets the repack chain, never
// growth. Reached and deferred for the chain, it is a waiter's pair, not a
// cut one.
#[test]
fn a_cut_pair_is_no_jam_and_gets_the_chain_before_growth() {
    // The cut pairs' step takes 6, which fits, and the clock cuts 4; the
    // next drain reaches 4, which finds no room.
    let mut h = crossed_layers(usize::MAX);
    h.model.plan_off_thread();
    run_on(&mut h.model, Clock::Spent);
    h.model
        .plan_drain(request(&[mandatory(6)], &[6, 4], &[], &[6, 4]));
    assert_eq!(h.model.plan().cut, vec![4], "the clock cut 4");
    h.execute();
    assert_eq!(h.model.deferred_stamp[4], u64::MAX, "a cut is no deferral");
    h.model.plan_drain(request(&[], &[4], &[], &[4]));
    let plan = h.model.plan();
    assert_eq!(plan.deferred, vec![4], "it waits for the chain");
    assert!(plan.cut.is_empty(), "reached, it is no longer cut");
    for kind in PoolKind::ALL {
        assert!(
            plan.pools[kind].growth_request.is_none() && plan.pools[kind].growth.is_none(),
            "{}: no growth before the chain",
            kind.name()
        );
    }
    assert!(h.model.level_held(), "the chain holds the level");
    let chain = h.model.take_plan_request().expect("a chain is asked for");
    assert_eq!(chain.chain().0, vec![4]);
}

// AC 20 (P38): a waiter that finds no room alone joins the first try on a
// spent clock and, the try failing, waits for the chain as today: it is
// never cut, and the new pair behind it is not either, since the try
// stopped before the clock reached it.
#[test]
fn a_waiter_without_room_joins_the_try_and_the_chain_and_is_never_cut() {
    let mut h = crossed_layers(usize::MAX);
    h.model.plan_off_thread();
    run_on(&mut h.model, Clock::Spent);
    h.model
        .plan_drain(request(&[mandatory(6)], &[4, 6], &[4], &[]));
    let plan = h.model.plan();
    assert!(plan.cut.is_empty() && plan.band_cut.is_empty(), "{plan:?}");
    assert!(plan.deferred.contains(&4), "the waiter waits for the chain");
    let chain = h.model.take_plan_request().expect("a chain is asked for");
    assert!(chain.chain().0.contains(&4));
    assert_eq!(
        h.model.drain_steps().budget_units[LightmapBudgetStep::Waiters as usize],
        2,
        "the waiter spent the budget alone and again in the try"
    );
}

// Task 10's readings: the failure path's pool checks are budgeted passes.
// One the clock stops reads its pool as short, so the chain repacks that
// pool too rather than leaving it to grow: with the clock lifted, the pool
// not under test, which has room for every pair, is not asked. Every pair
// here has a half in both pools; a pool that holds none is never short
// (`budget_pair_tests`).
#[test]
fn a_pool_check_the_clock_stops_reads_its_pool_as_short() {
    let chain_short = |spent: bool| {
        let mut h = crossed_layers(usize::MAX);
        h.model.plan_off_thread();
        if spent {
            run_on(&mut h.model, Clock::Spent);
        }
        // Waiter 4 seats nowhere alone and fails the try first, so new pair
        // 6 stays in the try's list: the checks run over both pairs.
        h.model
            .plan_drain(request(&[mandatory(6)], &[4, 6], &[4], &[]));
        assert_eq!(h.model.plan().deferred.len(), 2, "spent {spent}");
        h.model
            .take_plan_request()
            .expect("a chain is asked for")
            .chain()
            .1
    };
    let other = other_pool();
    let lifted = chain_short(false);
    assert!(lifted[POOL] && !lifted[other], "{lifted:?}");
    let spent = chain_short(true);
    assert!(spent[POOL] && spent[other], "{spent:?}");
}

// Task 10's readings (Q8): a jam's growth pass is a budgeted pass. The pairs
// it did not reach are cut, owned back, and keep the jam's stamp, so the
// next drain reads them as the same jam rather than asking a chain that
// fails as this one did.
#[test]
fn a_jams_growth_pass_stamps_the_pairs_it_did_not_reach() {
    let live = 4;
    let mut h = full_pool(live, live + 4);
    let pairs = [live, live + 1, live + 2];
    let set: Vec<LightmapTarget> = pairs.iter().map(|&block| mandatory(block)).collect();
    h.drain(&set, &[], &[]);
    // The pairs failed last drain, and nothing has made room since: a jam.
    for block in pairs {
        h.model.deferred_stamp[block as usize] = h.model.drain;
    }
    run_on(&mut h.model, Clock::Spent);
    h.model.plan_drain(request(&[], &pairs, &[], &[]));
    let drain = h.model.drain;
    let plan = h.model.plan();
    assert!(
        plan.pools[POOL].growth_request.is_some(),
        "the jam grows: {plan:?}"
    );
    assert_eq!(plan.cut, vec![live + 1, live + 2], "the pass reached one");
    for block in [live + 1, live + 2] {
        assert_eq!(h.model.deferred_stamp[block as usize], drain, "{block}");
        assert!(plan.owned_back(block), "{block} goes back owned");
    }
    assert!(plan.deferred.contains(&live), "the reached pair holds its room");
}
