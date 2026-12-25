// Room per changed target, its retries on the drain's time budget: the whole-pool walk it replaced as the reference (AC 6, AC 49's free half, AC 26, P12, P36, P40).
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_loader::LightmapTarget;

use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::compaction_scale_tests::{Rng, SCALE_ALIGN, SCALE_EDGE, hallway_mix, scratch_layers};
use super::demand_pass::demand_work;
use crate::frame_budget::{BudgetClock, BudgetLimits};
use super::pool_test_fixtures::*;
use super::*;

/// Each pool's roomless set is exactly its wanted items with neither a place
/// nor room.
pub(super) fn assert_roomless_exact(model: &LightmapPoolModel) {
    for kind in PoolKind::ALL {
        let pool = &model.pools[kind];
        let scan: Vec<u32> = pool
            .items()
            .iter()
            .copied()
            .filter(|&item| {
                model.is_never_refused(kind.block_of(item))
                    && pool.slot(item).is_none()
                    && pool.room.slot(item).is_none()
            })
            .collect();
        assert_eq!(
            pool.roomless.members(),
            scan,
            "the {} pool's roomless set",
            kind.name()
        );
    }
}

fn held_room(model: &LightmapPoolModel) -> Vec<Option<Slot>> {
    PoolKind::ALL
        .iter()
        .flat_map(|&kind| {
            let pool = &model.pools[kind];
            pool.items().iter().map(|&item| pool.room.slot(item))
        })
        .collect()
}

fn request<'a>(set: &'a [LightmapTarget], remove: &'a [u32], ready: &'a [u32]) -> DrainRequest<'a> {
    DrainRequest {
        target_reset: None,
        target_set: set,
        target_remove: remove,
        ready,
        waiters: &[],
        cut: &[],
        bounds: DrainBounds::Play,
    }
}

/// The bounded pass and the whole walk driven by one history. Each drain's
/// whole plan, every placement and every held rect must match, and the
/// bounded model's roomless set must be exact.
struct RoomPair {
    bounded: LightmapPoolModel,
    walk: LightmapPoolModel,
    drains: usize,
}

impl RoomPair {
    fn new(mut bounded: LightmapPoolModel, mut walk: LightmapPoolModel) -> Self {
        walk.whole_room_walk = true;
        // Every repack in its drain: no level hold to keep targets out.
        walk.set_repack_copies_per_drain(usize::MAX);
        bounded.set_repack_copies_per_drain(usize::MAX);
        Self {
            bounded,
            walk,
            drains: 0,
        }
    }

    fn drain(&mut self, set: &[LightmapTarget], remove: &[u32], ready: &[u32]) {
        let walk = format!("{:?}", self.walk.plan_drain(request(set, remove, ready)));
        let bounded = format!("{:?}", self.bounded.plan_drain(request(set, remove, ready)));
        assert_eq!(bounded, walk, "drain {}: the plans", self.drains);
        self.check();
    }

    fn abort(&mut self) {
        self.walk.abort_drain();
        self.bounded.abort_drain();
        self.check();
    }

    fn release_retirement(&mut self, kind: PoolKind) {
        self.walk.release_retirement(kind);
        self.bounded.release_retirement(kind);
    }

    fn check(&mut self) {
        let layout = |model: &LightmapPoolModel| -> Vec<_> {
            (0..model.block_count())
                .map(|b| model.addresses(b))
                .collect()
        };
        assert_eq!(
            layout(&self.bounded),
            layout(&self.walk),
            "drain {}: placements",
            self.drains
        );
        assert_eq!(
            held_room(&self.bounded),
            held_room(&self.walk),
            "drain {}: room",
            self.drains
        );
        assert_roomless_exact(&self.bounded);
        self.drains += 1;
    }
}

// Random histories over small pools: arrivals whose pairs often wait, so
// targets go without room, departures that free it, retirements, aborts.
#[test]
fn room_per_changed_target_equals_the_whole_walk_over_random_histories() {
    let mut drains = 0;
    for seed in 1..=96u64 {
        let mut rng = Rng::new(seed * 104_729);
        let side = if seed % 2 == 0 { 24 } else { 64 };
        let extents: Vec<(u32, u32)> = (0..16)
            .map(|_| (1 + rng.below(side) as u32, 1 + rng.below(side) as u32))
            .collect();
        let layers = 1 + (seed % 3) as u32;
        let model = || test_model(extents.clone(), ALIGN, EDGE, layers, u32::MAX).unwrap();
        let mut pair = RoomPair::new(model(), model());
        let mut targeted = vec![false; extents.len()];
        for _ in 0..48 {
            if rng.below(3) == 0 {
                pair.release_retirement(POOL);
            }
            let mut set = Vec::new();
            let mut remove = Vec::new();
            for block in 0..extents.len() as u32 {
                match rng.below(12) {
                    0 | 1 if targeted[block as usize] => remove.push(block),
                    2 => set.push(mandatory(block)),
                    3 => set.push(visible(block)),
                    4 => set.push(band(block, rng.below(8) as u32)),
                    _ => continue,
                }
            }
            for &block in &remove {
                targeted[block as usize] = false;
            }
            for target in &set {
                targeted[target.block as usize] = true;
            }
            let ready: Vec<u32> = (0..extents.len() as u32)
                .filter(|&b| targeted[b as usize] && !pair.walk.is_resident(b) && rng.below(4) == 0)
                .collect();
            pair.drain(&set, &remove, &ready);
            if rng.below(10) == 0 {
                pair.abort();
                // The aborted drain's changes are the controller's again.
                for target in &set {
                    targeted[target.block as usize] = pair.walk.target(target.block).is_some();
                }
                for &block in &remove {
                    targeted[block as usize] = pair.walk.target(block).is_some();
                }
            }
        }
        drains += pair.drains;
    }
    assert!(drains > 4000, "{drains} drains");
}

// The hallway's scale: departures a few at a time, arrivals past what packs
// with their pairs late, band blocks in the gaps.
#[test]
fn room_per_changed_target_equals_the_whole_walk_on_hallway_histories() {
    for seed in 1..=2 {
        let layers = 12;
        let mix = hallway_mix();
        let mut rng = Rng::new(seed);
        let extents: Vec<(u32, u32)> = (0..40 * layers as usize)
            .map(|_| mix[rng.below(mix.len())])
            .collect();
        let model =
            || test_model(extents.clone(), SCALE_ALIGN, SCALE_EDGE, layers, u32::MAX).unwrap();
        let mut pair = RoomPair::new(model(), model());
        let mut demand: Vec<u32> = Vec::new();
        let mut waiting: Vec<u32> = Vec::new();
        for _ in 0..160 {
            let mut remove = Vec::new();
            for _ in 0..rng.below(5) {
                if !demand.is_empty() {
                    remove.push(demand.swap_remove(rng.below(demand.len())));
                }
            }
            waiting.retain(|block| !remove.contains(block));
            let mut set: Vec<LightmapTarget> = Vec::new();
            for _ in 0..4 + rng.below(30) {
                let block = rng.below(extents.len()) as u32;
                if demand.contains(&block)
                    || remove.contains(&block)
                    || set.iter().any(|t| t.block == block)
                {
                    continue;
                }
                demand.push(block);
                // Now and then past what packs: those wait without room.
                if scratch_layers(&extents, &demand) < layers + u32::from(rng.below(4) == 0) {
                    set.push(mandatory(block));
                    waiting.push(block);
                } else {
                    demand.pop();
                }
            }
            let mut ready: Vec<u32> = Vec::new();
            waiting.retain(|&block| {
                let now = rng.below(3) == 0;
                if now && !pair.walk.is_resident(block) {
                    ready.push(block);
                }
                !now
            });
            ready.sort_unstable();
            pair.drain(&set, &remove, &ready);
            if pair.walk.retiring(POOL) {
                pair.release_retirement(POOL);
            }
        }
    }
}

/// A capped pool just compacted, then `extra` mandatory targets past it whose
/// pairs have not come: every one waits without room.
fn capped_with_roomless(
    size: CappedSize,
    extra: usize,
    walk: bool,
) -> (LightmapPoolModel, Vec<u32>) {
    let mut capped = CappedPool::build(size);
    capped.model.whole_room_walk = walk;
    capped.plan_compaction();
    let mut model = capped.model;
    let roomless: Vec<u32> = (0..model.block_count())
        .filter(|&block| model.target(block).is_none())
        .take(extra)
        .collect();
    let set: Vec<LightmapTarget> = roomless.iter().map(|&block| mandatory(block)).collect();
    model.plan_drain(request(&set, &[], &[]));
    (model, roomless)
}

/// Resident mandatory blocks, `count` of them, for a departure.
fn departures(model: &LightmapPoolModel, count: usize) -> Vec<u32> {
    let mut leaving: Vec<u32> = model
        .resident_blocks()
        .iter()
        .copied()
        .filter(|&block| model.is_never_refused(block))
        .take(count)
        .collect();
    leaving.sort_unstable();
    leaving
}

/// Demand packs and pool items walked by one drain.
fn work_of(model: &mut LightmapPoolModel, set: &[LightmapTarget], remove: &[u32]) -> [u64; 2] {
    let before = demand_work();
    model.plan_drain(request(set, remove, &[]));
    let after = demand_work();
    [after[0] - before[0], after[1] - before[1]]
}

// AC 6 (P36): a drain whose targets change packs no demand and walks no whole
// pool on the frame thread, with both pools' compactions spent, at N and 2N.
// The whole walk and the per-drain reopen it replaced walk every item of both
// pools and pack each pool's whole demand.
#[test]
fn a_changed_drain_packs_no_demand_and_walks_no_whole_pool_at_both_sizes() {
    const CHANGES: usize = 8;
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let run = |bounded: bool| {
            let (mut model, _) = capped_with_roomless(size, 0, !bounded);
            if bounded {
                model.plan_off_thread();
            }
            for kind in PoolKind::ALL {
                model.pools[kind].room.compaction_spent = true;
            }
            let arrivals: Vec<LightmapTarget> = (0..model.block_count())
                .filter(|&block| model.target(block).is_none())
                .take(CHANGES)
                .map(mandatory)
                .collect();
            let items: usize = PoolKind::ALL
                .iter()
                .map(|&k| model.pools[k].items().len())
                .sum();
            let due: usize = PoolKind::ALL
                .iter()
                .map(|&k| model.pools[k].roomless.retries_due())
                .sum();
            (work_of(&mut model, &arrivals, &[]), items, due)
        };
        let ([packs, walked], items, due) = run(true);
        let ([whole_packs, whole_walked], _, _) = run(false);
        eprintln!(
            "AC 6 {size:?}: {items} pool items; bounded {packs} packs, {walked} items walked; \
             whole walk {whole_packs} packs, {whole_walked} items walked"
        );
        assert_eq!(packs, 0, "{size:?}: no demand packed on the frame thread");
        // Each changed block's items, at most three, and the retries due.
        assert!(
            walked <= (3 * CHANGES + due) as u64 && walked < items as u64,
            "{size:?}: {walked} items walked"
        );
        assert_eq!(
            whole_packs, 2,
            "{size:?}: the reference packs both pools' demand"
        );
        assert!(
            whole_walked >= 2 * items as u64,
            "{size:?}: the reference walks every item twice"
        );
    }
}

// AC 49's free half (P40), AC 16 (P9): a departure that frees room walks no
// whole pool: it takes the targets without room a free may seat, and tries
// them on the drain's time budget. On a spent clock each pool's pass tries
// one; unbudgeted, it reserves what the whole walk does. No count stops it.
#[test]
fn a_freeing_drain_tries_its_retries_on_the_budget_and_walks_no_whole_pool_at_both_sizes() {
    const WAITING: usize = 192;
    const LEAVING: usize = 6;
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let run = |walk: bool, spent: bool| {
            let (mut model, roomless) = capped_with_roomless(size, WAITING, walk);
            if spent {
                model.budget_drains(BudgetLimits {
                    time: std::time::Duration::ZERO,
                    clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
                    ceilings: LightmapBudgetStep::CEILINGS,
                });
            }
            let unseated = roomless
                .iter()
                .filter(|&&b| model.pools[POOL].room.slot(item(b)).is_none())
                .count();
            let leaving = departures(&model, LEAVING);
            let work = work_of(&mut model, &[], &leaving);
            let steps = model.drain_steps();
            assert!(
                !steps.at_ceiling[DrainStep::RoomHolding as usize],
                "{size:?}: no count stops room holding"
            );
            let tried = steps.budget_units[LightmapBudgetStep::RoomHolding as usize];
            let reserved = reserved(model.plan()).len();
            (work, unseated, reserved, tried)
        };
        let ([packs, walked], unseated, reserved, _) = run(false, false);
        let ([_, whole_walked], _, whole_reserved, _) = run(true, false);
        let (_, _, spent_reserved, spent_tried) = run(false, true);
        eprintln!(
            "AC 49 {size:?}: {unseated} targets without room; freeing drain walked {walked} \
             items and reserved {reserved}; the whole walk walked {whole_walked} and reserved \
             {whole_reserved}; on a spent clock it tried {spent_tried}"
        );
        assert!(unseated > 2, "{size:?}: more wait than a spent clock tries");
        assert_eq!(packs, 0);
        assert!(walked < whole_walked, "{size:?}: {walked} items walked");
        assert_eq!(reserved, whole_reserved, "{size:?}: unbudgeted, as the whole walk");
        assert!(spent_tried <= 2 && spent_reserved <= 2, "{size:?}: one a pool pass");
    }
}

// AC 26 (P12): targets the budget left untried go first in a later drain,
// ahead of retries due before them, and are not lost.
#[test]
fn an_untried_target_the_budget_left_goes_before_due_retries() {
    let (mut model, roomless) = capped_with_roomless(CappedSize::Base, 192, false);
    let tried = |model: &LightmapPoolModel| {
        roomless
            .iter()
            .filter(|&&b| {
                model.pools[POOL]
                    .roomless
                    .queue_of(item(b))
                    .is_some_and(|(tried, _)| tried)
            })
            .count()
    };
    let waiting = tried(&model);
    assert!(waiting > 0, "targets wait without room, tried");
    // A teleport: blocks leave, which frees room and makes every tried
    // target due, and new targets arrive, on a clock that allows one try a
    // pool pass.
    model.budget_drains(BudgetLimits {
        time: std::time::Duration::ZERO,
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
    let fresh: Vec<u32> = (0..model.block_count())
        .filter(|&block| model.target(block).is_none() && !roomless.contains(&block))
        .take(5)
        .collect();
    let set: Vec<LightmapTarget> = fresh.iter().map(|&block| mandatory(block)).collect();
    let leaving = departures(&model, 6);
    model.plan_drain(request(&set, &leaving, &[]));
    let untried = |model: &LightmapPoolModel| -> Vec<u32> {
        fresh
            .iter()
            .copied()
            .filter(|&b| {
                model.pools[POOL]
                    .roomless
                    .queue_of(item(b))
                    .is_some_and(|(tried, _)| !tried)
            })
            .collect()
    };
    let left = untried(&model);
    assert_eq!(left.len(), fresh.len() - 1, "one tried, the rest left untried");
    let due = model.pools[POOL].roomless.retries_due();
    assert!(due > 0, "the departures made retries due");
    // Each later drain, its targets unchanged, tries one more of them before
    // any due retry.
    for drain in 0..left.len() {
        model.plan_drain(request(&[], &[], &[]));
        assert_eq!(untried(&model).len(), left.len() - drain - 1);
        assert_eq!(model.pools[POOL].roomless.retries_due(), due);
    }
    assert_roomless_exact(&model);
}

// AC 26 (P12): a target the budget left untried is tried in the next drain
// ahead of every newer arrival, taller ones included: each drain's arrivals
// queue behind what an earlier drain left untried, and no drain sorts them
// together.
#[test]
fn a_target_left_untried_is_tried_before_taller_arrivals() {
    let (mut model, _) = capped_with_roomless(CappedSize::Base, 0, false);
    model.budget_drains(BudgetLimits {
        time: std::time::Duration::ZERO,
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
    let height =
        |model: &LightmapPoolModel, block: u32| model.pools[POOL].alloc_extent(item(block)).1;
    let mut free: Vec<u32> = (0..model.block_count())
        .filter(|&block| model.target(block).is_none())
        .collect();
    free.sort_by_key(|&block| height(&model, block));
    let short = free[..3].to_vec();
    let tall = free[free.len() - 3..].to_vec();
    assert!(
        height(&model, short[2]) < height(&model, tall[0]),
        "the later arrivals are taller"
    );
    let untried = |model: &LightmapPoolModel, blocks: &[u32]| -> Vec<u32> {
        blocks
            .iter()
            .copied()
            .filter(|&b| {
                model.pools[POOL]
                    .roomless
                    .queue_of(item(b))
                    .is_some_and(|(tried, _)| !tried)
            })
            .collect()
    };
    let set: Vec<LightmapTarget> = short.iter().map(|&block| mandatory(block)).collect();
    model.plan_drain(request(&set, &[], &[]));
    let left = untried(&model, &short);
    assert_eq!(left.len(), 2, "one tried, two left untried");

    let set: Vec<LightmapTarget> = tall.iter().map(|&block| mandatory(block)).collect();
    model.plan_drain(request(&set, &[], &[]));
    assert_eq!(untried(&model, &left).len(), 1, "one left untried went first");
    assert_eq!(untried(&model, &tall), tall, "the taller arrivals wait behind");

    model.plan_drain(request(&[], &[], &[]));
    assert!(untried(&model, &left).is_empty(), "then the other");
    assert_eq!(untried(&model, &tall), tall);
    assert_roomless_exact(&model);
}

// A seat undone puts a tried item back in the tried queue with its stamp,
// not among the untried, whom every changed drain tries whatever their
// number. Block 1 found no room; its pair then seats by evicting band block
// 2, and the drain fails.
#[test]
fn an_undone_seat_returns_a_tried_item_to_the_tried_queue_with_its_stamp() {
    let mut h = Harness::new(&[(EDGE, 32), (EDGE, 32), (EDGE, 32)], 1);
    h.drain(&[mandatory(0), band(2, 3)], &[], &[0, 2]);
    h.drain(&[mandatory(1)], &[], &[]);
    let tried = h.model.pools[POOL].roomless.queue_of(item(1));
    assert!(
        matches!(tried, Some((true, _))),
        "block 1 found no room: {tried:?}"
    );

    let plan = h.model.plan_drain(request(&[], &[], &[1]));
    assert_eq!(plan.installed, vec![1], "the pair seats in band block 2's place");
    assert_eq!(plan.evicted.len(), 1);
    h.model.abort_drain();
    assert_eq!(
        h.model.pools[POOL].roomless.queue_of(item(1)),
        tried,
        "back where it waited, stamped as it was"
    );
    assert!(h.model.is_resident(2), "the victim is back");
    assert_roomless_exact(&h.model);
}

// The same for room held: the bounded pass reads a tried candidate's stamp
// before the room it finds is held, so the hold's undo returns it there too.
// Block 1 found no room; band block 2 leaves, its free makes block 1 due,
// the changed drain holds 2's place as block 1's room, and the drain fails.
#[test]
fn an_undone_room_hold_returns_a_tried_item_to_the_tried_queue_with_its_stamp() {
    let mut h = Harness::new(&[(EDGE, 32), (EDGE, 32), (EDGE, 32)], 1);
    h.drain(&[mandatory(0), band(2, 3)], &[], &[0, 2]);
    h.drain(&[mandatory(1)], &[], &[]);
    let tried = h.model.pools[POOL].roomless.queue_of(item(1));
    assert!(
        matches!(tried, Some((true, _))),
        "block 1 found no room: {tried:?}"
    );

    let plan = h.model.plan_drain(request(&[], &[2], &[]));
    assert_eq!(reserved(plan), vec![1], "block 1 holds the room block 2 left");
    h.model.abort_drain();
    assert_eq!(
        h.model.pools[POOL].roomless.queue_of(item(1)),
        tried,
        "back where it waited, stamped as it was"
    );
    assert!(h.model.is_resident(2), "block 2 is back");
    assert_roomless_exact(&h.model);
}
