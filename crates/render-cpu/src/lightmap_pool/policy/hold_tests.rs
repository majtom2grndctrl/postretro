// The level hold's contract on the model: the first drain after a hold, its
// waiters, and the request drain that seats them before its chain.
//
// A waiter is a pair a held drain handed back. The model takes the batch's
// waiters as given: it never asks how long a pair waited.

use postretro_level_loader::LightmapBlockClass;

use crate::streaming_gpu_limits::streaming_gpu_limits;
use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::pool_test_fixtures::*;
use super::spread_tests::{begin_spread, copies, crossed_layers, drain_slices};
use super::*;

/// Every pair `plan` reported, sorted: installed, refused and deferred.
fn reported(plan: &DrainPlan) -> Vec<u32> {
    let mut all: Vec<u32> = plan.installed.clone();
    all.extend(plan.refused.iter().map(|refusal| refusal.block));
    all.extend(&plan.deferred);
    all.sort_unstable();
    all
}

/// One 64-row layer, with no growth, filled by mandatory block 1 (24 rows)
/// and band block 3 (40); waiter 2 (32 rows) targeted with no room to hold,
/// and block 0 (36 rows, so it holds room ahead of 2) untargeted.
fn one_full_layer() -> Harness {
    let extents = [(64, 36), (64, 24), (64, 32), (64, 40)];
    let mut h = Harness::with_layer_limit(&extents, 1, 1);
    h.drain(&[mandatory(1), band(3, 1)], &[], &[1, 3]);
    h.drain(&[mandatory(2)], &[], &[]);
    assert!(reserved(h.model.plan()).is_empty(), "no room for 2 to hold");
    h
}

// AC 14 (P44, P51): the first drain after a hold applies its delta's
// frees first, then seats the waiters, before room is held for the targets
// the delta changed: a waiter's half with no reserved room takes the room the
// delta freed ahead of a newly targeted block.
#[test]
fn a_waiter_seats_in_the_room_the_delta_frees_before_changed_targets_hold_room() {
    let mut h = one_full_layer();
    let plan = h.drain_waiting(&[mandatory(0)], &[3], &[2], &[2]);
    assert_eq!(plan.installed, vec![2]);
    assert_eq!(h.evicted(), vec![(3, EvictionReason::Untargeted)]);
    assert!(reserved(h.model.plan()).is_empty(), "no room is left for 0");
    let plan = h.model.plan();
    assert!(plan.deferred.is_empty());
    for kind in PoolKind::ALL {
        assert!(plan.pools[kind].repack.is_none() && plan.pools[kind].growth.is_none());
    }

    // As an ordinary pair under today's order, the same drain holds the
    // freed room for the taller new target first: the pair finds none, and
    // lands only by a repack.
    let mut h = one_full_layer();
    h.model.set_step_order(StepOrder::RoomFirst);
    let plan = h.drain(&[mandatory(0)], &[3], &[2]);
    assert!(
        plan.pools[POOL].repack.is_some(),
        "the new target held the room first: {plan:?}"
    );

    // Under the owner's order the pair places before room is held: it takes
    // the freed room, and the new target is left without.
    let mut h = one_full_layer();
    let plan = h.drain(&[mandatory(0)], &[3], &[2]);
    assert_eq!(plan.installed, vec![2]);
    assert!(plan.pools[POOL].repack.is_none(), "{plan:?}");
    assert!(reserved(h.model.plan()).is_empty(), "no room is left for 0");
}

// AC 14 (P53): a band waiter takes its place in band order, and a drain with
// waiters reports every pair it carried exactly once.
#[test]
fn a_band_waiter_places_in_band_order_and_every_pair_is_reported_once() {
    let mut h = Harness::new(&[(32, 32); 6], 2);
    h.drain(&[mandatory(0), band(4, 9), band(5, 1)], &[], &[0]);
    let plan = h.drain_waiting(&[], &[], &[0, 4, 5], &[0, 4]);
    assert_eq!(reported(plan), vec![0, 4, 5]);
    assert_eq!(plan.installed, vec![0, 4, 5]);
    let order: Vec<u32> = plan.uploads.iter().map(|upload| upload.block).collect();
    let band_order: Vec<u32> = order.into_iter().filter(|&block| block >= 4).collect();
    assert_eq!(band_order, vec![5, 4], "nearest lead first, waiter or not");
}

// AC 13 (P23): a waiter that does not seat alone gets the repack chain
// before growth: a hold's deferral is never read as a jam.
#[test]
fn an_unseated_waiter_gets_the_repack_chain_before_growth() {
    let mut h = crossed_layers(usize::MAX);
    let layers = h.model.pool(POOL).layers();
    let plan = h.drain_waiting(&[], &[], &[4], &[4]);
    assert!(
        plan.pools[POOL].repack.is_some(),
        "the waiter's chain repacks"
    );
    assert!(plan.pools[POOL].growth.is_none());
    assert_eq!(plan.installed, vec![4]);
    assert_eq!(h.model.pool(POOL).layers(), layers);
}

// AC 8 (P2), AC 9 (P3): the hold runs from the request drain to the drain of its last
// slice, and its waiter seats in the first drain after it.
#[test]
fn the_hold_runs_from_the_request_drain_to_the_last_slice() {
    let bound = 1;
    let mut h = crossed_layers(bound);
    assert!(!h.model.level_held());
    begin_spread(&mut h, bound);
    assert!(h.model.level_held(), "the request drain begins the hold");
    let slices = drain_slices(&mut h, bound);
    assert!(!slices.is_empty());
    assert!(!h.model.level_held(), "the last slice ends it");
    assert_eq!(h.drain_waiting(&[], &[], &[4], &[4]).installed, vec![4]);
}

/// The capped pool one drain before its compaction, at `bound`, and the
/// mandatory pairs of that drain, sorted: the waiters a hold would hand back.
fn capped_with_waiters(bound: usize) -> (CappedPool, Vec<u32>) {
    let mut pool = CappedPool::build(CappedSize::Base);
    pool.model.set_repack_copies_per_drain(bound);
    let mut waiters: Vec<u32> = pool
        .set
        .iter()
        .filter(|t| t.class != LightmapBlockClass::Band && pool.ready.contains(&t.block))
        .map(|t| t.block)
        .collect();
    waiters.sort_unstable();
    assert!(waiters.len() > 1, "{} mandatory pairs", waiters.len());
    (pool, waiters)
}

// AC 25 (P42): the drain after a hold seats only its waiters ahead of the
// first try. Should the first try then fail, its chain plans in the next
// drain, over the waiters as residents, on the input it would take had the
// waiters seated in a drain of their own: the same copies, the same pairs
// landed. No repack moves a block whose texels a drain has yet to upload.
#[test]
fn a_chain_after_seated_waiters_plans_next_drain_on_the_input_it_would_after_them() {
    let (mut one, waiters) = capped_with_waiters(usize::MAX);
    let plan = one.model.plan_drain(DrainRequest {
        target_reset: None,
        target_set: &one.set,
        target_remove: &one.remove,
        ready: &one.ready,
        waiters: &waiters,
        cut: &[],
        bounds: DrainBounds::Play,
    });
    assert!(PoolKind::ALL.iter().all(|&kind| plan.pools[kind].repack.is_none()));
    assert_eq!(copies(plan), 0);
    let landed = plan.installed.clone();
    let deferred = plan.deferred.clone();
    let mut seated = one.model.scratch.seated_waiters.clone();
    seated.sort_unstable();
    assert!(!seated.is_empty(), "no waiter seated alone");
    assert!(!deferred.is_empty(), "the first try did not fail");
    assert!(!one.model.level_held());
    let plan = one.model.plan_drain(DrainRequest {
        ready: &deferred,
        ..DrainRequest::default()
    });
    assert!(matches!(plan.pools[POOL].repack, Some(RepackKind::Compaction(_))));
    assert_eq!(plan.installed, deferred, "the chain ran: no jam");
    let expected = (plan.pools[POOL].copies.clone(), landed);

    // The same targets, with only the waiters that seat and the band pairs:
    // the first try has nothing to place. Then the rest, alone.
    let (mut two, _) = capped_with_waiters(usize::MAX);
    let first_ready: Vec<u32> = two
        .ready
        .iter()
        .copied()
        .filter(|block| !deferred.contains(block))
        .collect();
    let first = two.model.plan_drain(DrainRequest {
        target_reset: None,
        target_set: &two.set,
        target_remove: &two.remove,
        ready: &first_ready,
        waiters: &seated,
        cut: &[],
        bounds: DrainBounds::Play,
    });
    assert!(first.deferred.is_empty());
    let first_landed = first.installed.clone();
    let second = two.model.plan_drain(DrainRequest {
        ready: &deferred,
        ..DrainRequest::default()
    });
    assert_eq!(
        (second.pools[POOL].copies.clone(), first_landed),
        expected
    );
}

// The chain a drain with seated waiters leaves to the next one may spread:
// that drain runs it, past the bound, and holds the level.
#[test]
fn a_spreading_chain_after_seated_waiters_waits_one_drain_unheld() {
    let (mut pool, waiters) = capped_with_waiters(streaming_gpu_limits().repack_copies_per_drain);
    let plan = pool.model.plan_drain(DrainRequest {
        target_reset: None,
        target_set: &pool.set,
        target_remove: &pool.remove,
        ready: &pool.ready,
        waiters: &waiters,
        cut: &[],
        bounds: DrainBounds::Play,
    });
    assert!(
        plan.installed.iter().any(|block| waiters.contains(block)),
        "no waiter seated"
    );
    assert!(!plan.deferred.is_empty());
    assert_eq!(copies(plan), 0);
    let deferred = plan.deferred.clone();
    assert!(!pool.model.level_held() && !pool.model.repack_spreading());

    // The pairs come back as ordinary deferrals, and their chain runs.
    let plan = pool.model.plan_drain(DrainRequest {
        ready: &deferred,
        ..DrainRequest::default()
    });
    assert!(plan.pools[POOL].repack.is_some(), "the chain ran: no jam");
    assert!(plan.pools[POOL].growth.is_none());
    assert!(pool.model.level_held(), "its copies pass the bound");
}