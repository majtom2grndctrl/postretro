// The drain on its time budget: each step takes a first unit and stops at the next unit boundary past the clock; waiters seat whole, cut pairs go back owned, and a settling drain is lifted (AC 16–20, AC 23, AC 28; P9–P11, P13, P38, P39).
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool, Streaming frame bounds)
//
// The clock here is priced: each unit a step takes costs one nanosecond, so
// a budget of `n` ns is reached after `n` units across the drain's steps.
// A frozen clock never moves, so only the structural ceilings stop a step.

use std::time::Duration;

use super::pool_test_fixtures::*;
use super::spread_tests::crossed_layers;
use super::*;
use crate::frame_budget::{BudgetClock, BudgetLimits, ScriptedClock};

/// Every drain from now on reaches its budget after `units` units.
pub(super) fn priced(model: &mut LightmapPoolModel, units: u64) {
    model.budget_drains(BudgetLimits {
        time: Duration::from_nanos(units),
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
}

/// Every drain from now on reads a clock that never moves.
fn frozen(model: &mut LightmapPoolModel) {
    model.budget_drains(BudgetLimits {
        time: Duration::from_nanos(1),
        clock: BudgetClock::Scripted(ScriptedClock::new(0)),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
}

pub(super) fn request<'a>(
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

fn sorted(blocks: &[u32]) -> Vec<u32> {
    let mut blocks = blocks.to_vec();
    blocks.sort_unstable();
    blocks
}

/// `count` equal blocks, every one with room: a layer apiece.
pub(super) fn roomy(count: usize) -> Harness {
    Harness::new(&vec![(32, 32); count], count as u32)
}

// AC 17 (P10): on a frozen clock nothing but a structural ceiling stops a
// step, and the pair steps have none: a permit cap's batch places whole.
#[test]
fn a_frozen_clock_places_every_pair_of_a_permit_cap_batch() {
    let mut h = roomy(32);
    frozen(&mut h.model);
    let blocks: Vec<u32> = (0..32).collect();
    let set: Vec<LightmapTarget> = blocks.iter().map(|&b| mandatory(b)).collect();
    h.model.plan_drain(request(&set, &blocks, &[], &[]));
    let plan = h.model.plan();
    assert_eq!(sorted(&plan.installed), blocks);
    assert!(plan.cut.is_empty() && plan.band_cut.is_empty());
    let steps = h.model.drain_steps();
    assert_eq!(steps.budget_units[LightmapBudgetStep::NewPairs as usize], 32);
    assert!(!steps.lifted, "a budgeted drain");
    h.execute();
}

// AC 16 (P9): a spent budget leaves the new pairs their first unit; the
// pairs the clock did not reach are cut, owned back, and not deferred.
#[test]
fn a_spent_clock_places_one_new_pair_and_cuts_the_rest() {
    let mut h = roomy(6);
    priced(&mut h.model, 0);
    let blocks: Vec<u32> = (0..6).collect();
    let set: Vec<LightmapTarget> = blocks.iter().map(|&b| mandatory(b)).collect();
    h.model.plan_drain(request(&set, &blocks, &[], &[]));
    let plan = h.model.plan();
    assert_eq!(plan.installed.len(), 1);
    assert_eq!(plan.cut.len(), 5);
    assert!(plan.deferred.is_empty() && plan.refused.is_empty());
    for &block in &plan.cut {
        assert!(plan.owned_back(block), "{block} goes back owned");
        assert!(!h.model.is_resident(block));
    }
    h.execute();
}

// AC 16 and AC 20 (P9, P38): a hold's waiters seat whole on a spent clock,
// never cut, and their time spends the budget the new pairs then have.
#[test]
fn waiters_seat_whole_on_a_spent_clock_and_their_time_spends_the_budget() {
    let set: Vec<LightmapTarget> = (0..8).map(mandatory).collect();
    let ready: Vec<u32> = (0..8).collect();
    let waiters = [5, 6, 7];

    let mut h = roomy(8);
    priced(&mut h.model, 0);
    h.model.plan_drain(request(&set, &ready, &waiters, &[]));
    let plan = h.model.plan();
    for waiter in waiters {
        assert!(plan.installed.contains(&waiter), "waiter {waiter} seated");
        assert!(!plan.cut.contains(&waiter));
    }
    assert_eq!(plan.installed.len(), 4, "the waiters and one new pair");
    let steps = h.model.drain_steps();
    assert_eq!(steps.budget_units[LightmapBudgetStep::Waiters as usize], 3);

    // A budget of five units: the three waiters spend three, so the new
    // pairs place two and the rest are cut.
    let mut h = roomy(8);
    priced(&mut h.model, 5);
    h.model.plan_drain(request(&set, &ready, &waiters, &[]));
    let plan = h.model.plan();
    assert_eq!(plan.installed.len(), 5);
    assert_eq!(plan.cut.len(), 3);

    // The same budget with no waiters places five new pairs.
    let mut h = roomy(8);
    priced(&mut h.model, 5);
    h.model.plan_drain(request(&set, &ready, &[], &[]));
    assert_eq!(h.model.plan().installed.len(), 5);
}

// AC 18 (P11): cut pairs place before new pairs, in the controller's order,
// oldest cut first. While a cut pair the clock did not reach waits, the new
// pairs' step takes no first unit; once every cut pair is placed, it does.
#[test]
fn cut_pairs_place_before_new_pairs_in_request_order() {
    let drain = |cut: &[u32], ready: &[u32]| {
        let mut h = roomy(8);
        let set: Vec<LightmapTarget> = (0..8).map(mandatory).collect();
        h.model.plan_drain(request(&set, &[], &[], &[]));
        h.execute();
        priced(&mut h.model, 2);
        h.model.plan_drain(request(&[], ready, &[], cut));
        let plan = h.model.plan();
        let order: Vec<u32> = plan.uploads.iter().map(|upload| upload.block).collect();
        let cut = plan.cut.clone();
        h.execute();
        (order, cut)
    };
    let (order, cut) = drain(&[6, 2, 4], &[6, 2, 4, 0, 1]);
    assert_eq!(order, vec![6, 2], "the cut pairs first, in order, and no new pair");
    assert_eq!(cut[0], 4, "the third cut pair cut again first");
    assert_eq!(sorted(&cut[1..]), vec![0, 1], "the new pairs wait behind it");

    let (order, cut) = drain(&[6, 2], &[6, 2, 0, 1]);
    assert_eq!(&order[..2], &[6, 2], "the cut pairs first, in order");
    assert_eq!(order.len(), 3, "every cut pair placed: the new pairs' first unit");
    assert!([0, 1].contains(&order[2]));
    assert_eq!(cut.len(), 1);
}

// AC 18 (P11), the owner's ruling that a hitch outranks pop-in: a band pair
// is newly admitted too, so while a cut pair the clock did not reach waits,
// the band step takes no first unit either and the band pair is band cut.
// Once every cut pair has placed, a band pair takes its first unit again,
// even beside a new pair the clock cut this drain.
#[test]
fn a_band_pair_waits_behind_a_cut_pair_the_clock_did_not_reach() {
    let mut h = roomy(8);
    let mut set: Vec<LightmapTarget> = vec![band(0, 1)];
    set.extend((1..8).map(mandatory));
    h.model.plan_drain(request(&set, &[], &[], &[]));
    h.execute();
    priced(&mut h.model, 0);

    h.model.plan_drain(request(&[], &[6, 7, 0], &[], &[6, 7]));
    let plan = h.model.plan();
    assert_eq!(plan.installed, vec![6], "the oldest cut pair alone: {plan:?}");
    assert_eq!(plan.cut, vec![7], "the next cut pair cut again");
    assert_eq!(plan.band_cut, vec![0], "the band pair waits behind it");
    assert!(!plan.owned_back(0), "a band cut is released");
    assert!(plan.refused.is_empty() && plan.deferred.is_empty());
    h.execute();

    h.model.plan_drain(request(&[], &[7, 1, 2, 0], &[], &[7]));
    let plan = h.model.plan();
    assert!(plan.installed.contains(&7), "the last cut pair: {plan:?}");
    assert!(plan.installed.contains(&0), "the band pair's first unit");
    assert_eq!(plan.installed.len(), 3, "and the new pairs' first unit");
    assert_eq!(plan.cut.len(), 1, "the other new pair cut");
    assert!([1, 2].contains(&plan.cut[0]));
    assert!(plan.band_cut.is_empty());
    h.execute();
}

// AC 23 (P39, the model's half): on a spent clock, cut pairs carried back in
// order place one a drain, in that order, with room for all.
#[test]
fn on_a_spent_clock_cut_pairs_place_one_a_drain_in_order() {
    let mut h = roomy(5);
    let set: Vec<LightmapTarget> = (0..5).map(mandatory).collect();
    let all: Vec<u32> = (0..5).collect();
    priced(&mut h.model, 0);
    h.model.plan_drain(request(&set, &all, &[], &[]));
    let first = h.model.plan().installed.clone();
    let mut cut = h.model.plan().cut.clone();
    h.execute();
    assert_eq!(first.len(), 1);
    let mut placed = Vec::new();
    while !cut.is_empty() {
        h.model.plan_drain(request(&[], &cut, &[], &cut));
        let plan = h.model.plan();
        assert_eq!(plan.installed, vec![cut[0]], "the oldest cut pair");
        assert_eq!(plan.cut, cut[1..].to_vec(), "the rest keep their order");
        placed.push(cut[0]);
        cut = plan.cut.clone();
        h.execute();
    }
    assert_eq!(placed.len(), 4);
}

// AC 18 (P11): a band pair the clock does not reach is band cut: released,
// neither refused nor deferred.
#[test]
fn a_band_pair_the_clock_cuts_is_band_cut_not_refused() {
    let mut h = roomy(4);
    priced(&mut h.model, 0);
    let set: Vec<LightmapTarget> = (0..4).map(|b| band(b, b + 1)).collect();
    let ready: Vec<u32> = (0..4).collect();
    h.model.plan_drain(request(&set, &ready, &[], &[]));
    let plan = h.model.plan();
    assert_eq!(plan.installed.len(), 1);
    assert_eq!(plan.band_cut.len(), 3);
    assert!(plan.refused.is_empty() && plan.deferred.is_empty() && plan.cut.is_empty());
    for &block in &plan.band_cut {
        assert!(!plan.owned_back(block), "a band cut is released");
    }
    h.execute();
}

// AC 20 (P38): a waiter in band order places on a spent clock, as one in the
// first try does; the clock cuts only the band pairs that are not waiters.
#[test]
fn a_waiter_in_the_first_try_or_in_band_order_is_never_cut() {
    let mut h = roomy(6);
    priced(&mut h.model, 0);
    let mut set: Vec<LightmapTarget> = (0..3).map(|b| band(b, b + 1)).collect();
    set.extend((3..6).map(mandatory));
    let ready: Vec<u32> = (0..6).collect();
    let waiters = [0, 1, 3, 4];
    h.model.plan_drain(request(&set, &ready, &waiters, &[]));
    let plan = h.model.plan();
    for waiter in waiters {
        assert!(plan.installed.contains(&waiter), "waiter {waiter}");
    }
    assert!(!plan.band_cut.contains(&0) && !plan.band_cut.contains(&1));
    assert!(!plan.cut.contains(&3) && !plan.cut.contains(&4));
    h.execute();
}

// AC 28 (P13): a settling drain is lifted: no deadline and no ceiling.
#[test]
fn a_settling_drain_ignores_the_budget_and_the_ceilings() {
    let mut h = roomy(8);
    priced(&mut h.model, 0);
    let set: Vec<LightmapTarget> = (0..8).map(mandatory).collect();
    let ready: Vec<u32> = (0..8).collect();
    h.model.plan_drain(DrainRequest {
        bounds: DrainBounds::Lifted,
        ..request(&set, &ready, &[], &[])
    });
    let plan = h.model.plan();
    assert_eq!(plan.installed.len(), 8);
    assert!(plan.cut.is_empty());
    assert!(h.model.drain_steps().lifted);
    h.execute();
}

// The design's failure path: a reached pair that finds no room rolls the
// reached pairs back, and every pair the clock did not cut, reached or not,
// takes the failure path as before the budget, so the chain plans room for
// all of them. The clock's cuts stay cut, owned back: a cut pair the clock
// did not reach keeps the new pairs behind it unreached, a new pair that
// needs the repack among them, so nothing fails.
#[test]
fn a_failed_try_chains_every_pair_the_clock_did_not_cut() {
    let try_with = |cut: &[u32]| {
        let mut h = crossed_layers(usize::MAX);
        h.drain(&[mandatory(6), mandatory(7)], &[], &[]);
        h.model.plan_off_thread();
        priced(&mut h.model, 0);
        h.model.plan_drain(request(&[], &[4, 6, 7], &[], cut));
        h
    };
    // The cut pairs' step takes 6, which fits, and the clock cuts 7; the new
    // pairs' step takes no first unit behind it, so 4, which needs the
    // repack, is cut too.
    let mut h = try_with(&[6, 7]);
    let plan = h.model.plan();
    assert_eq!(plan.installed, vec![6], "{plan:?}");
    assert_eq!(plan.cut, vec![7, 4], "oldest cut first, then the new pair");
    assert!(plan.deferred.is_empty());
    assert!(!h.model.level_held());
    assert!(h.model.take_plan_request().is_none(), "nothing failed");
    h.execute();

    // The cut pairs' step takes 4 first, which needs the repack: the try
    // fails before the clock reaches 6 or 7, and all three take the chain.
    let mut h = try_with(&[4, 6, 7]);
    let plan = h.model.plan();
    assert!(plan.cut.is_empty(), "{plan:?}");
    assert_eq!(plan.deferred, vec![4, 6, 7], "the chain's pairs wait for it");
    assert!(plan.installed.is_empty() && plan.uploads.is_empty());
    assert!(h.model.level_held(), "the chain holds the level");
    let chain = h.model.take_plan_request().expect("a chain is asked for");
    assert_eq!(sorted(chain.chain().0), vec![4, 6, 7]);
}

// The order switch: with nothing the room-holding step and the first try
// both reach, the two orders plan alike.
#[test]
fn step_orders_plan_alike_where_room_holding_and_the_pairs_do_not_meet() {
    let plan_with = |order: StepOrder| {
        let mut h = roomy(6);
        h.model.set_step_order(order);
        let set: Vec<LightmapTarget> = (0..6).map(mandatory).collect();
        h.drain(&set, &[], &[0, 1, 2]);
        h.drain(&[], &[], &[3, 4, 5]);
        format!("{:?}", h.model.plan())
    };
    assert_eq!(plan_with(StepOrder::PairsFirst), plan_with(StepOrder::RoomFirst));
    assert_eq!(StepOrder::default(), StepOrder::PairsFirst);
}

// AC 17 (P10): clearing stops at its ceiling on a frozen clock, counted in
// the drain's report.
#[test]
fn clearing_stops_at_its_ceiling_on_a_frozen_clock() {
    let mut h = roomy(6);
    let set: Vec<LightmapTarget> = (0..6).map(mandatory).collect();
    let ready: Vec<u32> = (0..6).collect();
    h.drain(&set, &[], &ready);
    frozen(&mut h.model);
    h.model.set_reset_clears_ceiling(2);
    h.model.plan_drain_from_empty(DrainRequest {
        target_reset: Some(&[]),
        ..DrainRequest::default()
    });
    let steps = h.model.drain_steps();
    assert_eq!(steps.budget_units[LightmapBudgetStep::Clearing as usize], 2);
    assert!(steps.at_ceiling[DrainStep::ResetClearing as usize]);
    assert_eq!(h.model.plan().clears.len(), 2);
    h.execute();
}

// AC 24 (P40), as the owner's slice ruling amends it: a drain applies every
// target unit it carries, whatever its clock reads, before its budget
// opens. The units and their time go in its steps, on the wall clock or a
// harness's fixed price a unit; a drain that applies none reports no time.
#[test]
fn a_drain_applies_every_target_unit_and_times_it_outside_the_budget() {
    let mut h = roomy(8);
    frozen(&mut h.model);
    h.model.price_target_units(Some(70));
    let set: Vec<LightmapTarget> = (0..8).map(mandatory).collect();
    h.model.plan_drain(request(&set, &[], &[], &[]));
    let steps = h.model.drain_steps();
    assert_eq!((steps.target_units, steps.target_apply_ns), (8, 8 * 70));
    for target in &set {
        assert_eq!(h.model.applied_target(target.block), Some(*target));
    }
    h.execute();

    h.model.price_target_units(None);
    let removes: Vec<u32> = (0..3).collect();
    h.model.plan_drain(DrainRequest {
        target_remove: &removes,
        ..DrainRequest::default()
    });
    let steps = h.model.drain_steps();
    assert_eq!(steps.target_units, 3, "removes are units too");
    assert_eq!(
        steps.target_apply_ns, steps.target_apply_wall_ns,
        "unpriced, the wall clock"
    );
    assert!(removes.iter().all(|&block| h.model.applied_target(block).is_none()));
    h.execute();

    h.model.plan_drain(DrainRequest::default());
    let steps = h.model.drain_steps();
    assert_eq!(
        (steps.target_units, steps.target_apply_ns, steps.target_apply_wall_ns),
        (0, 0, 0)
    );
    h.execute();
}
