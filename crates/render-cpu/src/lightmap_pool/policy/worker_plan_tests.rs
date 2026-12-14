// The chain on the planning worker: the request drain plans nothing, the landed chain equals the frame-thread chain, and the request's lifecycle.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use log::Level;
use postretro_level_loader::LightmapTarget;
use postretro_test_log_capture::LogCapture;

use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::compaction_scale_tests::{Rng, SCALE_ALIGN, SCALE_EDGE, hallway_mix, scratch_layers};
use super::pool_test_fixtures::*;
use super::*;

/// What a drain did, kept past the next drain's plan.
#[derive(Debug, Default, PartialEq)]
struct Summary {
    installed: Vec<u32>,
    deferred: Vec<u32>,
    evicted: Vec<(u32, EvictionReason)>,
    repack: PerPool<Option<RepackKind>>,
    rolled_back: PerPool<bool>,
    copies: PerPool<Vec<PoolCopy>>,
    growth: PerPool<Option<PoolGrowth>>,
}

fn summary(plan: &DrainPlan) -> Summary {
    let per = |f: &dyn Fn(&PoolPlan) -> Option<RepackKind>| PerPool {
        lightmap: f(&plan.pools.lightmap),
        mask: f(&plan.pools.mask),
    };
    Summary {
        installed: plan.installed.clone(),
        deferred: plan.deferred.clone(),
        evicted: plan.evicted.iter().map(|e| (e.block, e.reason)).collect(),
        repack: per(&|p| p.repack),
        rolled_back: PerPool {
            lightmap: plan.pools.lightmap.compaction_rolled_back,
            mask: plan.pools.mask.compaction_rolled_back,
        },
        copies: PerPool {
            lightmap: plan.pools.lightmap.copies.clone(),
            mask: plan.pools.mask.copies.clone(),
        },
        growth: PerPool {
            lightmap: plan.pools.lightmap.growth,
            mask: plan.pools.mask.growth,
        },
    }
}

/// Every block's lightmap and plane placements.
fn layout(model: &LightmapPoolModel) -> Vec<Option<BlockAddresses>> {
    (0..model.block_count()).map(|b| model.addresses(b)).collect()
}

fn request<'a>(
    set: &'a [LightmapTarget],
    remove: &'a [u32],
    ready: &'a [u32],
    waiters: &'a [u32],
) -> DrainRequest<'a> {
    DrainRequest {
        target_reset: None,
        target_set: set,
        target_remove: remove,
        ready,
        waiters,
    }
}

/// The drains between a request and its landing in model tests and the
/// walk harness: the plan lands this many drains after the one that asked.
const LANDING_DRAINS: usize = 2;

/// Drive `model`'s request through its fixed landing: run the chain, hold
/// `LANDING_DRAINS - 1` empty drains, offer it, and land it. Returns the
/// landing drain's summary.
fn land_fixed(model: &mut LightmapPoolModel) -> Summary {
    let chain = model
        .take_plan_request()
        .expect("the drain asked for a chain")
        .run()
        .expect("nothing dropped the request");
    for _ in 1..LANDING_DRAINS {
        let held = model.plan_drain(DrainRequest::default());
        assert_eq!(summary(held), Summary::default(), "a held drain plans nothing");
        assert!(model.level_held());
    }
    model.offer_plan(chain).expect("the request is the one out");
    summary(model.plan_drain(DrainRequest::default()))
}

/// A frame-thread model and a worker model driven by the same history. Each
/// drain whose chain the reference runs inline, the worker model asks for;
/// it lands a fixed two drains later, and its pairs seat as waiters in the
/// drain after. After that, both models hold every block in the same place.
struct Lockstep {
    reference: LightmapPoolModel,
    worker: LightmapPoolModel,
    chains: usize,
}

impl Lockstep {
    fn new(mut reference: LightmapPoolModel, mut worker: LightmapPoolModel) -> Self {
        // The reference is today's chain, every copy in its own drain.
        reference.set_repack_copies_per_drain(usize::MAX);
        worker.set_repack_copies_per_drain(usize::MAX);
        worker.plan_off_thread();
        Self {
            reference,
            worker,
            chains: 0,
        }
    }

    fn release_retirement(&mut self, kind: PoolKind) {
        self.reference.release_retirement(kind);
        self.worker.release_retirement(kind);
    }

    fn drain(&mut self, set: &[LightmapTarget], remove: &[u32], ready: &[u32]) {
        let reference = summary(self.reference.plan_drain(request(set, remove, ready, &[])));
        let asked = summary(self.worker.plan_drain(request(set, remove, ready, &[])));
        if !self.worker.plan_out() {
            assert_eq!(asked, reference, "a drain with no chain plans as the reference");
            assert_eq!(layout(&self.worker), layout(&self.reference));
            return;
        }
        self.chains += 1;
        assert!(self.worker.level_held(), "the request drain holds the level");
        for kind in PoolKind::ALL {
            assert_eq!(asked.repack[kind], None, "the request drain repacks nothing");
            assert_eq!(asked.growth[kind], None, "the request drain grows nothing");
        }
        let landed = land_fixed(&mut self.worker);
        assert!(!self.worker.level_held(), "an unbounded chain lands whole");
        assert_eq!(landed.repack, reference.repack, "repack kinds");
        assert_eq!(landed.rolled_back, reference.rolled_back, "failed compactions");
        assert_eq!(landed.copies, reference.copies, "copies, in order");
        assert_eq!(landed.growth, reference.growth, "growth sizes");
        let mut evicted = asked.evicted.clone();
        evicted.extend(&landed.evicted);
        evicted.sort_unstable_by_key(|&(block, _)| block);
        assert_eq!(evicted, reference.evicted, "band drops and frees");

        // The pairs ride the first batch after the hold, every one a waiter.
        let waiters = asked.deferred.clone();
        let seated = summary(
            self.worker
                .plan_drain(request(&[], &[], &waiters, &waiters)),
        );
        assert!(!self.worker.plan_out(), "the waiters need no second chain");
        let mut installed = asked.installed.clone();
        installed.extend(&seated.installed);
        installed.sort_unstable();
        assert_eq!(installed, reference.installed, "every pair the chain seated");
        assert_eq!(seated.deferred, reference.deferred, "every pair the chain deferred");
        assert_eq!(layout(&self.worker), layout(&self.reference), "homes");
    }
}

/// A random history over `blocks` of the pool under test's extents:
/// departures, mandatory, visible and band arrivals, ready pairs and
/// retirements, as the proptest pools draw them.
fn random_history(
    seed: u64,
    extents: &[(u32, u32)],
    layers: u32,
    steps: usize,
) -> (usize, Vec<Option<BlockAddresses>>) {
    let model = || test_model(extents.to_vec(), ALIGN, EDGE, layers, u32::MAX).unwrap();
    let mut pair = Lockstep::new(model(), model());
    let mut rng = Rng::new(seed);
    let blocks = extents.len() as u32;
    let mut targeted = vec![false; extents.len()];
    for _ in 0..steps {
        if rng.below(3) == 0 {
            pair.release_retirement(POOL);
        }
        let mut set = Vec::new();
        let mut remove = Vec::new();
        for block in 0..blocks {
            match rng.below(10) {
                0 if targeted[block as usize] => remove.push(block),
                1 => set.push(mandatory(block)),
                2 => set.push(visible(block)),
                3 => set.push(band(block, rng.below(8) as u32)),
                _ => continue,
            }
            targeted[block as usize] = rng.below(10) > 0 || !remove.contains(&block);
        }
        for block in &remove {
            targeted[*block as usize] = false;
        }
        for target in &set {
            targeted[target.block as usize] = true;
        }
        let ready: Vec<u32> = (0..blocks)
            .filter(|&b| targeted[b as usize] && !pair.reference.is_resident(b) && rng.below(2) == 0)
            .collect();
        pair.drain(&set, &remove, &ready);
    }
    (pair.chains, layout(&pair.worker))
}

// AC 5: the worker's landed chain equals today's frame-thread chain (repack
// kind, copies, homes, band drops, failure and growth size) over random
// histories of small and large blocks in small pools.
#[test]
fn the_landed_chain_equals_the_frame_thread_chain_over_random_histories() {
    let mut chains = 0;
    for seed in 1..=96 {
        let mut rng = Rng::new(seed * 7919);
        let side = if seed % 2 == 0 { 24 } else { 64 };
        let extents: Vec<(u32, u32)> = (0..14)
            .map(|_| (1 + rng.below(side) as u32, 1 + rng.below(side) as u32))
            .collect();
        let layers = 1 + (seed % 3) as u32;
        chains += random_history(seed, &extents, layers, 40).0;
    }
    assert!(chains > 100, "the histories ran {chains} chains");
}

// AC 5 at the hallway's scale: departures a few at a time, arrivals up to
// what still packs, band blocks in the gaps.
#[test]
fn the_landed_chain_equals_the_frame_thread_chain_on_hallway_histories() {
    let mut chains = 0;
    for seed in 1..=2 {
        let layers = 12;
        let mix = hallway_mix();
        let mut rng = Rng::new(seed);
        let extents: Vec<(u32, u32)> = (0..40 * layers as usize)
            .map(|_| mix[rng.below(mix.len())])
            .collect();
        let model =
            || test_model(extents.clone(), SCALE_ALIGN, SCALE_EDGE, layers, u32::MAX).unwrap();
        let mut pair = Lockstep::new(model(), model());
        let mut demand: Vec<u32> = Vec::new();
        for _ in 0..120 {
            let mut remove = Vec::new();
            for _ in 0..rng.below(5) {
                if !demand.is_empty() {
                    remove.push(demand.swap_remove(rng.below(demand.len())));
                }
            }
            let mut set: Vec<LightmapTarget> = Vec::new();
            let mut ready = Vec::new();
            for _ in 0..4 + rng.below(30) {
                let block = rng.below(extents.len()) as u32;
                if demand.contains(&block)
                    || remove.contains(&block)
                    || set.iter().any(|t| t.block == block)
                {
                    continue;
                }
                demand.push(block);
                if scratch_layers(&extents, &demand) < layers {
                    set.push(mandatory(block));
                    if !pair.reference.is_resident(block) {
                        ready.push(block);
                    }
                } else {
                    demand.pop();
                }
            }
            ready.sort_unstable();
            pair.drain(&set, &remove, &ready);
        }
        chains += pair.chains;
    }
    assert!(chains > 0, "the hallway histories ran no chain");
}

// AC 5 on the capped synthetic pool at both sizes: hundreds of blocks a layer
// and a compaction.
#[test]
fn the_landed_chain_equals_the_frame_thread_chain_on_the_capped_pool() {
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let reference = CappedPool::build(size);
        let worker = CappedPool::build(size);
        let mut pair = Lockstep::new(reference.model, worker.model);
        pair.drain(&reference.set, &reference.remove, &reference.ready);
        assert_eq!(pair.chains, 1, "{size:?}: the compacting drain asks for one chain");
    }
}

/// One 64-row layer: blocks 0 (36 rows) and 1 (24 rows) resident, then 0
/// leaves. Block 2 (40 rows) fits only once 1 moves to the top: a downward
/// repack.
fn fragmented() -> LightmapPoolModel {
    let extents = [(64, 36), (64, 24), (64, 40)];
    let mut model = test_model(extents.to_vec(), ALIGN, EDGE, 1, 1).unwrap();
    model.plan_off_thread();
    model.plan_drain(request(&[mandatory(0), mandatory(1)], &[], &[0, 1], &[]));
    model.plan_drain(request(&[mandatory(2)], &[0], &[], &[]));
    assert!(!model.level_held());
    model
}

// AC 4 (P1): the request drain runs no downward pass, packing, copy order or
// pool copy on the frame thread, and leaves both pools as it found them.
#[test]
fn a_request_drain_plans_nothing_on_the_frame_thread() {
    let mut model = fragmented();
    let before = model.snapshot();
    let downward = super::repack::DOWNWARD_WORK.with(std::cell::Cell::get);
    let order = super::copy_order::WORK.with(std::cell::Cell::get);
    let worker = super::worker_chain::worker_work();
    let plan = model.plan_drain(request(&[], &[], &[2], &[]));
    assert_eq!(plan.deferred, vec![2]);
    assert!(plan.installed.is_empty() && plan.uploads.is_empty());
    assert!(model.level_held() && model.plan_out());
    assert_eq!(super::repack::DOWNWARD_WORK.with(std::cell::Cell::get), downward);
    assert_eq!(super::copy_order::WORK.with(std::cell::Cell::get), order);
    assert_eq!(super::worker_chain::worker_work(), worker, "no pool copied");
    assert_eq!(model.snapshot(), before, "targets and pools as they were");

    // The chain runs off the request, and only there.
    let landed = land_fixed(&mut model);
    assert_eq!(landed.repack[POOL], Some(RepackKind::Downward));
    assert_eq!(super::worker_chain::worker_work()[0], worker[0] + 2, "one copy a pool");
}

// AC 16 (P24): the request goes out only from a drain that submitted. A
// failed request drain withdraws it and keeps none of its pairs; the next
// drain asks once.
#[test]
fn a_failed_request_drain_sends_no_request_and_the_next_drain_asks_once() {
    let mut model = fragmented();
    model.plan_drain(request(&[], &[], &[2], &[]));
    model.abort_drain();
    assert!(!model.plan_out() && !model.level_held());
    assert!(model.take_plan_request().is_none(), "a failed drain sends none");
    model.plan_drain(request(&[], &[], &[2], &[]));
    assert!(model.take_plan_request().is_some());
    assert!(model.take_plan_request().is_none(), "one request a drain");
    assert_eq!(model.plan_counts().requested, 1);
}

// AC 17 (P5): one chain a level. While it is out the level holds, so no
// drain reaches a first try, and nothing asks for a second.
#[test]
fn one_chain_a_level_while_it_is_out() {
    let mut model = fragmented();
    model.plan_drain(request(&[], &[], &[2], &[]));
    let request_out = model.take_plan_request().unwrap();
    for _ in 0..3 {
        model.plan_drain(DrainRequest::default());
        assert!(model.take_plan_request().is_none());
        assert!(model.level_held());
    }
    let chain = request_out.run().unwrap();
    model.offer_plan(chain).unwrap();
    model.plan_drain(DrainRequest::default());
    assert_eq!(model.plan_counts().requested, 1);
    assert_eq!(model.plan_counts().landed, 1);
}

// AC 18 (P25): a reset drops request A and request B goes out; A's result,
// arriving first, comes back to be dropped and never applies; B applies on
// its own.
#[test]
fn a_dropped_requests_result_never_applies() {
    let mut model = fragmented();
    model.plan_drain(request(&[], &[], &[2], &[]));
    let first = model.take_plan_request().unwrap();
    let cancel = first.cancel_flag();
    let targets = [mandatory(1), mandatory(2)];
    model.plan_drain_from_empty(DrainRequest {
        target_reset: Some(&targets),
        ready: &[1],
        ..DrainRequest::default()
    });
    assert!(cancel.is_cancelled(), "the reset dropped request A");
    assert_eq!(model.plan_counts().dropped, 1);
    model.plan_drain(request(&[], &[], &[2], &[]));
    let second = model.take_plan_request();
    // A ran anyway, past its last check: its result is stale.
    let stale = first.run();
    assert!(stale.is_none(), "a dropped request stops at its first check");
    if let Some(second) = second {
        let chain = second.run().unwrap();
        model.offer_plan(chain).unwrap();
        model.plan_drain(DrainRequest::default());
        assert_eq!(model.plan_counts().landed, 1);
    }
    assert!(!model.take_retired_plan_state().is_empty(), "the old pools go to the caller's drop");
}

// AC 18 (P25): a result whose request was dropped after it finished comes
// back from `offer_plan` instead of applying.
#[test]
fn an_offered_result_of_a_dropped_request_is_handed_back() {
    let mut model = fragmented();
    model.plan_drain(request(&[], &[], &[2], &[]));
    let chain = model.take_plan_request().unwrap().run().unwrap();
    let targets = [mandatory(1)];
    model.plan_drain_from_empty(DrainRequest {
        target_reset: Some(&targets),
        ..DrainRequest::default()
    });
    assert!(model.offer_plan(chain).is_err());
    assert!(!model.level_held());
}

// AC 19 (P6, P49): the chain applies once, in its landing drain; a failed
// landing drain keeps it, and the next drain lands it again.
#[test]
fn a_chain_applies_once_and_a_failed_landing_keeps_it() {
    let mut model = fragmented();
    model.plan_drain(request(&[], &[], &[2], &[]));
    let chain = model.take_plan_request().unwrap().run().unwrap();
    let before = model.snapshot();
    model.offer_plan(chain).unwrap();
    let landed = summary(model.plan_drain(DrainRequest::default()));
    assert_eq!(landed.repack[POOL], Some(RepackKind::Downward));
    model.abort_drain();
    assert_eq!(model.snapshot(), before, "the abort undid the landing");
    assert!(model.level_held(), "the hold stays out");
    let again = summary(model.plan_drain(DrainRequest::default()));
    assert_eq!(again, landed, "the kept chain lands as before");
    let after = summary(model.plan_drain(request(&[], &[], &[2], &[2])));
    assert_eq!(after.installed, vec![2]);
    assert_eq!(after.repack[POOL], None, "it applied once");
    assert_eq!(model.plan_counts().landed, 1);
}

// AC 10 (P37): a from-empty reset with the request out waits on nothing:
// the worker's pools stay lent, emptied ones take their place, and the
// worker stops at its first check after the flag.
#[test]
fn a_reset_with_a_request_out_waits_on_nothing_and_the_worker_stops() {
    let mut model = fragmented();
    model.plan_drain(request(&[], &[], &[2], &[]));
    let out = model.take_plan_request().unwrap();
    let targets = [mandatory(2)];
    let plan = model.plan_drain_from_empty(DrainRequest {
        target_reset: Some(&targets),
        ready: &[2],
        ..DrainRequest::default()
    });
    assert_eq!(plan.installed, vec![2], "the reset's pair takes any rect");
    assert!(plan.evicted.is_empty(), "the new controller saw nothing resident");
    let checks = super::worker_chain::worker_work()[1];
    assert!(out.run().is_none());
    assert_eq!(
        super::worker_chain::worker_work()[1],
        checks,
        "it stopped before its scratch copy"
    );
    model.plan_drain(DrainRequest::default());
    assert!(!model.take_retired_plan_state().is_empty());
}

// AC 22 (P7): a pool the planner cannot order spends its compaction demand,
// warns once, and the landed chain grows it.
#[test]
fn a_chain_with_no_layout_spends_the_demand_warns_once_and_grows() {
    let mut h = super::compaction_tests::a_pool_the_planner_cannot_order(u32::MAX);
    h.model.plan_off_thread();
    let capture = LogCapture::start();
    let asked = summary(h.model.plan_drain(request(&[mandatory(8)], &[], &[8], &[])));
    assert_eq!(asked.deferred, vec![8]);
    let landed = land_fixed(&mut h.model);
    assert!(landed.rolled_back[POOL], "no order through the spare");
    assert_eq!(landed.repack[POOL], None);
    assert!(landed.growth[POOL].is_some(), "the demand took growth: {landed:?}");
    assert!(h.model.retiring(POOL));
    capture.assert_logged_once(Level::Warn, "found no copy order through the spare");
    let seated = summary(h.model.plan_drain(request(&[], &[], &[8], &[8])));
    assert_eq!(seated.installed, vec![8], "the pair seats in the room the growth held");
}

// AC 29 (P21): a retirement completing while the chain is out clears on the
// frame thread with no write the worker reads: the request carried the
// value it read, the pools stay lent untouched, and the landing leaves the
// cleared state for the next growth decision.
#[test]
fn a_retirement_during_the_hold_clears_with_no_write_the_worker_reads() {
    let mut model = fragmented();
    model.retiring[POOL] = true;
    model.plan_drain(request(&[], &[], &[2], &[]));
    let out = model.take_plan_request().unwrap();
    // A write to lent state would panic here.
    model.release_retirement(POOL);
    assert!(!model.retiring(POOL));
    model.plan_drain(DrainRequest::default());
    model.offer_plan(out.run().unwrap()).unwrap();
    let landed = summary(model.plan_drain(DrainRequest::default()));
    assert_eq!(landed.repack[POOL], Some(RepackKind::Downward));
    assert!(!model.retiring(POOL), "the landing keeps the cleared state");
    assert!(!model.plan().report[POOL].retiring);
}

/// One 64-row layer at the device limit: mandatory 0 (40 rows) and band 2
/// (8 rows) resident. Mandatory 1 (40 rows) fits beside 0 in no layout,
/// and the pool cannot grow.
fn at_the_device_limit() -> LightmapPoolModel {
    let extents = [(64, 40), (64, 40), (64, 8), (64, 8)];
    let mut model = test_model(extents.to_vec(), ALIGN, EDGE, 1, 1).unwrap();
    model.plan_off_thread();
    model.plan_drain(request(&[mandatory(0), band(2, 1)], &[], &[0, 2], &[]));
    model
}

// AC 24 (P41, P46, P48): a chain that fails at the device limit gates its
// pool. While gated, a drain whose pair needs that pool asks no chain, even
// as targets change every drain; the pair defers unheld. A band departure
// lifts nothing; a resident mandatory block leaving the demand lifts it.
#[test]
fn a_pool_gated_at_the_device_limit_asks_no_chain_until_a_mandatory_block_leaves() {
    let mut model = at_the_device_limit();
    let asked = summary(model.plan_drain(request(&[mandatory(1)], &[], &[1], &[])));
    assert_eq!(asked.deferred, vec![1]);
    assert!(model.level_held());
    land_fixed(&mut model);
    assert!(model.plan().pools[POOL].device_limited, "the chain failed at the limit");
    assert!(model.gated_at_device_limit(POOL));
    assert!(!model.level_held());

    // P48: the hold's own chain failed at the limit; its waiter defers with
    // no new chain.
    model.plan_drain(request(&[], &[], &[1], &[1]));
    assert_eq!(model.plan().deferred, vec![1]);
    // P41: the camera moves; targets change each drain.
    for (set, remove) in [
        (vec![mandatory(3)], vec![]),
        (vec![], vec![3]),
        (vec![band(3, 2)], vec![2]),
    ] {
        model.plan_drain(request(&set, &remove, &[1], &[]));
        assert!(!model.plan_out(), "a gated pool asks no chain");
        assert_eq!(model.plan().deferred, vec![1], "the pair defers");
        assert!(!model.level_held(), "unheld: the controller offers it again");
        assert!(model.gated_at_device_limit(POOL), "only band left: the gate stands");
    }
    assert_eq!(model.plan_counts().requested, 1);

    model.plan_drain(request(&[], &[0], &[], &[]));
    assert!(!model.gated_at_device_limit(POOL), "a resident mandatory block left");
    let plan = model.plan_drain(request(&[], &[], &[1], &[]));
    assert_eq!(plan.installed, vec![1]);
}
// AC 10 (P37): the worker checks its cancel flag through the chain: per item
// of a downward pass, per pair placed, and around each compaction phase.
// The most planner work between two checks is counted on the capped pool at
// both sizes, and a flag raised at any check stops the chain there: the
// checks after it only unwind, each returning at once.
#[test]
fn a_dropped_chain_stops_within_its_counted_cancel_interval() {
    use super::worker_chain::cancel_interval;
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let mut capped = CappedPool::build(size);
        capped.model.plan_off_thread();
        let (set, remove, ready) = (capped.set.clone(), capped.remove.clone(), capped.ready.clone());
        capped.model.plan_drain(request(&set, &remove, &ready, &[]));
        let out = capped.model.take_plan_request().unwrap();
        let before = super::worker_chain::worker_work()[1];
        cancel_interval::start(None);
        assert!(out.run().is_some());
        let checks = super::worker_chain::worker_work()[1] - before;
        let most = cancel_interval::most();
        println!("{size:?}: {checks} cancel checks, at most {most} work units between two");
        assert!(checks > 100, "{size:?}: a check an item, at least");
        let ceiling = match size {
            CappedSize::Base => CANCEL_INTERVAL_UNITS,
            CappedSize::Doubled => CANCEL_INTERVAL_UNITS_2N,
        };
        assert!(most <= ceiling, "{size:?}: {most} units between checks");
    }

    for trip in [1, 50, 300] {
        let mut capped = CappedPool::build(CappedSize::Base);
        capped.model.plan_off_thread();
        let (set, remove, ready) = (capped.set.clone(), capped.remove.clone(), capped.ready.clone());
        capped.model.plan_drain(request(&set, &remove, &ready, &[]));
        let out = capped.model.take_plan_request().unwrap();
        let before = super::worker_chain::worker_work()[1];
        cancel_interval::start(Some(trip));
        assert!(out.run().is_none(), "the flag at check {trip} drops the chain");
        let checks = super::worker_chain::worker_work()[1] - before;
        assert!(
            checks <= trip + 6,
            "flagged at check {trip}, it stopped by check {checks}"
        );
    }
}

/// The most planner work units between two cancel checks on the capped
/// pool: measured 503,637 (Base) and 2,195,594 (Doubled), with a fifth of
/// headroom. The longest stretch is one whole-demand copy-order search,
/// which checks nothing inside; it grows a little faster than the pool.
const CANCEL_INTERVAL_UNITS: u64 = 605_000;
const CANCEL_INTERVAL_UNITS_2N: u64 = 2_635_000;
// AC 34 (P16, P50): every chain lands a fixed two drains after its request,
// so two runs of one history agree exactly, chain for chain and block for
// block.
#[test]
fn repeated_runs_of_a_history_land_alike() {
    let mut rng = Rng::new(17);
    let extents: Vec<(u32, u32)> = (0..14)
        .map(|_| (1 + rng.below(40) as u32, 1 + rng.below(40) as u32))
        .collect();
    let first = random_history(5, &extents, 2, 60);
    assert!(first.0 > 0, "the history ran a chain");
    assert_eq!(random_history(5, &extents, 2, 60), first);
}