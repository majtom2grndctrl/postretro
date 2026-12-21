// AC 26, AC 27 and AC 66 (P52, P43): a from-empty reset spread over drains, held to the one-drain reset it replaced and counted at two sizes.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// Every drain executes on the rect mirror (`reset_spread_fixtures`); the
// small histories also run on the texel mirror.

use std::time::Duration;

use postretro_level_loader::LightmapTarget;

use crate::frame_budget::{BudgetClock, BudgetLimits, ScriptedClock};
use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::compaction_scale_tests::{Rng, SCALE_ALIGN, SCALE_EDGE, hallway_mix, scratch_layers};
use super::gated::fills;
use super::pool_test_fixtures::*;
use super::reset_spread::take_reset_work;
use super::reset_spread_fixtures::*;
use super::*;

// AC 26 (P52) over random histories with mid-level resets, on the texel
// mirror: every drain leaves each entry sampling its own texels and no old
// entry on a rect a new pair took; mid-spread, both models hold the same
// targets; once both have applied everything, the same never-refused blocks
// are resident. A third of the resets find the live pools lent to a request
// and swap the standby in; the request sometimes holds on through the next
// reset, which then runs in place. No reset fills a per-item store.
#[test]
fn a_spread_reset_matches_the_one_drain_reset_over_random_histories() {
    let (mut resets, mut mid_spread, mut swaps) = (0, 0, 0);
    for seed in 1..=48 {
        let mut rng = Rng::new(seed * 104_729);
        let side = if seed % 2 == 0 { 24 } else { 64 };
        let extents: Vec<(u32, u32)> = (0..14)
            .map(|_| (1 + rng.below(side) as u32, 1 + rng.below(side) as u32))
            .collect();
        let layers = 1 + (seed % 3) as u32;
        let model = || test_model(extents.clone(), ALIGN, EDGE, layers, u32::MAX).unwrap();
        let mut pair = ResetPair::new(model, true, 1 + (seed % 2) as usize);
        let filled = fills();
        let blocks = extents.len();
        for step in 0..60 {
            if rng.below(3) == 0 {
                pair.release_retirement();
            }
            if rng.below(2) == 0 {
                pair.let_go();
            }
            if step > 4 && rng.below(7) == 0 {
                if rng.below(3) == 0 {
                    pair.lend();
                }
                let targets = redrawn(&mut rng, &pair.targets);
                let pick = picks(&mut rng, blocks);
                pair.reset(targets, &pick);
                continue;
            }
            let mut set = Vec::new();
            let mut remove = Vec::new();
            for block in 0..blocks as u32 {
                match rng.below(12) {
                    0 if pair.targets[block as usize].is_some() => remove.push(block),
                    1 => set.push(mandatory(block)),
                    2 => set.push(visible(block)),
                    3 => set.push(band(block, rng.below(8) as u32)),
                    _ => {}
                }
            }
            let pick = picks(&mut rng, blocks);
            pair.drain(&set, &remove, &pick);
        }
        pair.settle();
        assert_eq!(fills(), filled, "no reset filled a per-item store");
        resets += pair.resets;
        mid_spread += pair.resets_mid_spread;
        swaps += pair.spread.model.reset_swaps() as usize;
    }
    println!("random histories: {resets} resets, {mid_spread} mid-spread, {swaps} swapped");
    assert!(resets > 100, "{resets} resets");
    assert!(mid_spread > 10, "{mid_spread} resets mid-spread");
    assert!(swaps > 10, "{swaps} resets swapped the standby in");
    assert!(
        resets - swaps > 10,
        "{} resets ran in place",
        resets - swaps
    );
}

// AC 26 (P52) at the hallway's scale on the rect mirror: mandatory demand
// that packs, departures a few at a time, and mid-level resets that keep
// most of the demand.
#[test]
fn a_spread_reset_matches_the_one_drain_reset_on_hallway_histories() {
    let (mut resets, mut mid_spread) = (0, 0);
    for seed in 1..=3 {
        let layers = 12;
        let mix = hallway_mix();
        let mut rng = Rng::new(seed);
        let extents: Vec<(u32, u32)> = (0..40 * layers as usize)
            .map(|_| mix[rng.below(mix.len())])
            .collect();
        let model =
            || test_model(extents.clone(), SCALE_ALIGN, SCALE_EDGE, layers, u32::MAX).unwrap();
        let mut pair = ResetPair::new(model, false, 24);
        let filled = fills();
        let mut demand: Vec<u32> = Vec::new();
        for step in 0..120 {
            if step % 40 == 25 || step % 40 == 26 {
                demand.retain(|_| rng.below(5) > 0);
                let mut targets = vec![None; extents.len()];
                for &b in &demand {
                    targets[b as usize] = Some(mandatory(b));
                }
                // A few ready pairs, so the old entries outlast the drain.
                let pick: Vec<bool> = (0..extents.len()).map(|_| rng.below(8) == 0).collect();
                if step % 40 == 25 {
                    pair.lend();
                }
                pair.reset(targets, &pick);
                continue;
            }
            pair.let_go();
            let mut remove = Vec::new();
            for _ in 0..rng.below(5) {
                if !demand.is_empty() {
                    remove.push(demand.swap_remove(rng.below(demand.len())));
                }
            }
            let mut set: Vec<LightmapTarget> = Vec::new();
            for _ in 0..4 + rng.below(30) {
                let block = rng.below(extents.len()) as u32;
                if demand.contains(&block) || remove.contains(&block) {
                    continue;
                }
                demand.push(block);
                if scratch_layers(&extents, &demand) < layers {
                    set.push(mandatory(block));
                } else {
                    demand.pop();
                }
            }
            let pick = picks(&mut rng, extents.len());
            pair.drain(&set, &remove, &pick);
        }
        pair.settle();
        assert_eq!(fills(), filled, "no reset filled a per-item store");
        resets += pair.resets;
        mid_spread += pair.resets_mid_spread;
    }
    println!("hallway histories: {resets} resets, {mid_spread} mid-spread");
    assert_eq!(resets, 18);
    assert!(mid_spread >= 3, "{mid_spread} resets mid-spread");
}

/// The targets a capped pool's model holds, ascending.
fn held_targets(model: &LightmapPoolModel) -> Vec<LightmapTarget> {
    (0..model.block_count())
        .filter_map(|block| {
            model.target(block).map(|t| LightmapTarget {
                block,
                class: t.class,
                lead: t.lead,
            })
        })
        .collect()
}

/// The most work any one drain of a capped-pool history did.
#[derive(Debug, Default)]
struct ResetCost {
    residents: usize,
    /// Drains until no old entry remained, the first reset's included.
    clear_drains: usize,
    resets: usize,
    swaps: u64,
    /// Per-item stores filled after the model was built.
    fills: u64,
    max_units: u64,
    max_targets: u64,
    max_mirrored: u64,
    max_layers: u64,
    /// Rect-take search per upload, at most.
    max_searched_per_upload: u64,
    uploads: usize,
}

impl ResetCost {
    fn take(&mut self, plan: &DrainPlan) {
        let uploads = plan.uploads.len();
        let work = take_reset_work();
        self.max_units = self.max_units.max(work.units);
        self.max_targets = self.max_targets.max(work.targets);
        self.max_mirrored = self.max_mirrored.max(work.mirrored);
        self.max_layers = self.max_layers.max(work.layers);
        self.max_searched_per_upload = self
            .max_searched_per_upload
            .max(work.searched / uploads.max(1) as u64);
        self.uploads += uploads;
    }
}

/// A capped pool's controller resets at the drains `resets` names, each
/// sending its targets from the start, a slice of 256 a drain, and offering
/// up to 32 ready pairs a drain from what it has sent. A plan request holds
/// the live pools over each reset `lent` names and through the next drain.
/// Every drain runs on the rect mirror; the history runs until no old entry
/// remains.
/// The clearing ceiling these histories run at: a count, so each drain's
/// work is the same on any machine. Production clears on its clock.
const CLEARS: usize = 256;

fn capped_history(size: CappedSize, resets: &[usize], lent: &[usize]) -> ResetCost {
    let CappedPool { mut model, .. } = CappedPool::build(size);
    model.set_reset_clears_ceiling(CLEARS);
    let mut side = Side::new(model, false);
    let targets = held_targets(&side.model);
    let mut cost = ResetCost {
        residents: side.model.resident_blocks().len(),
        ..ResetCost::default()
    };
    // The build's last drain reaches the mirror here, before the count.
    side.drain(None, &[], &[], &[]);
    let filled = fills();
    let mut sent = 0;
    let mut held = None;
    take_reset_work();
    for drain in 0usize.. {
        assert!(drain < 200, "the history settled");
        if held.is_some() && !lent.contains(&drain.saturating_sub(1)) {
            held = None;
        }
        let reset = resets.contains(&drain);
        if reset {
            sent = 0;
            cost.resets += 1;
            if lent.contains(&drain) && held.is_none() && !side.model.standby_lent() {
                held = Some((side.model.pools.lend(), side.model.targets.lend()));
            }
        }
        let slice = &targets[sent..(sent + 256).min(targets.len())];
        sent += slice.len();
        let ready: Vec<u32> = targets[..sent]
            .iter()
            .map(|t| t.block)
            .filter(|&b| !side.model.is_resident(b))
            .take(32)
            .collect();
        let plan = match reset {
            true => side.drain(Some(slice), &[], &[], &ready),
            false => side.drain(None, slice, &[], &ready),
        };
        assert!(
            plan.evicted
                .iter()
                .all(|e| e.reason != EvictionReason::Untargeted)
        );
        let plan = side.model.plan();
        cost.take(plan);
        if side.model.reset_spreading() {
            cost.clear_drains = drain + 2;
        } else if drain > *resets.last().unwrap() && sent == targets.len() {
            break;
        }
    }
    cost.swaps = side.model.reset_swaps();
    cost.fills = fills() - filled;
    cost
}

// AC 26 and AC 27 (P52, P43) counted: on the capped pool at about 900
// residents and twice that, no drain of a reset clears more than
// its clearing ceiling, applies more than a slice of reset targets, or
// searches more per upload at twice the residents than at once. The drains
// the reset takes grow with the residents; the work in each does not.
#[test]
fn a_reset_spreads_bounded_work_flat_across_sizes() {
    let base = capped_history(CappedSize::Base, &[0], &[]);
    let doubled = capped_history(CappedSize::Doubled, &[0], &[]);
    println!("reset at N: {base:?}");
    println!("reset at 2N: {doubled:?}");
    for cost in [&base, &doubled] {
        assert!(cost.max_units <= CLEARS as u64, "{cost:?}");
        assert!(cost.max_targets <= 256, "{cost:?}");
        assert!(cost.clear_drains >= cost.residents.div_ceil(CLEARS) - 1);
        assert!(cost.uploads > 0, "pairs installed during the spread");
        assert_eq!(cost.fills, 0, "{cost:?}");
    }
    assert!(
        doubled.residents >= 2 * base.residents * 9 / 10,
        "{doubled:?}"
    );
    assert!(doubled.clear_drains > base.clear_drains);
    assert_flat(&base, &doubled);
}

/// Each drain's work at 2N within a small margin of its work at N.
fn assert_flat(base: &ResetCost, doubled: &ResetCost) {
    let flat = |name: &str, at_n: u64, at_2n: u64| {
        assert!(
            at_2n <= at_n * 3 / 2 + 4,
            "{name} a drain: {at_n} at N, {at_2n} at 2N"
        );
    };
    flat(
        "rect-take search per upload",
        base.max_searched_per_upload,
        doubled.max_searched_per_upload,
    );
    flat("entries cleared", base.max_units, doubled.max_units);
    flat("targets applied", base.max_targets, doubled.max_targets);
    flat(
        "table writes mirrored",
        base.max_mirrored,
        doubled.max_mirrored,
    );
}

// AC 66 (P43): resets back to back, at both sizes. A new controller resets
// at each of four drains in a row, then every other drain, each resending its
// targets from the start, while the earlier resets' old entries remain; a
// plan request holds the live pools over the first reset, which swaps the
// standby in, and on through the second, which runs in place. No reset fills
// a per-item store, and each drain's work stays flat from N to 2N.
#[test]
fn back_to_back_resets_do_bounded_work_flat_across_sizes() {
    let resets = [0, 1, 2, 3, 5, 7, 9, 11, 13];
    let base = capped_history(CappedSize::Base, &resets, &[1]);
    let doubled = capped_history(CappedSize::Doubled, &resets, &[1]);
    println!("back-to-back resets at N: {base:?}");
    println!("back-to-back resets at 2N: {doubled:?}");
    for cost in [&base, &doubled] {
        assert_eq!(cost.resets, resets.len());
        assert_eq!(cost.swaps, 1, "the lent reset swapped: {cost:?}");
        assert_eq!(cost.fills, 0, "no reset filled a per-item store: {cost:?}");
        assert!(cost.max_units <= CLEARS as u64, "{cost:?}");
        assert!(cost.max_targets <= 256, "{cost:?}");
    }
    assert_flat(&base, &doubled);
}
/// Six blocks resident in two layers of the texel mirror, then a reset that
/// clears a block's entry a drain.
fn six_resident() -> (Side, [(u32, u32); 6]) {
    let extents = [(32, 32), (32, 32), (16, 64), (16, 64), (64, 16), (8, 8)];
    let mut model = test_model(extents.to_vec(), ALIGN, EDGE, 2, u32::MAX).unwrap();
    model.set_reset_clears_ceiling(1);
    let mut side = Side::new(model, true);
    let set: Vec<LightmapTarget> = (0..6).map(mandatory).collect();
    side.drain(None, &set, &[], &[0, 1, 2, 3, 4, 5]);
    assert_eq!(side.model.resident_blocks().len(), 6);
    (side, extents)
}

// AC 26 (P52): the reset drain's pairs take any rect, nothing is reported
// evicted, and an old entry turns non-resident a drain at a time, or at once
// where a new pair's upload takes its rect. Pairs keep installing while it
// spreads, and no hold begins.
#[test]
fn a_reset_clears_old_entries_a_slice_a_drain_while_pairs_install() {
    let (mut side, _) = six_resident();
    let plan = side.drain(Some(&[mandatory(5), mandatory(4)]), &[], &[], &[5]);
    assert!(plan.evicted.is_empty());
    assert_eq!(plan.installed, vec![5]);
    assert!(side.model.reset_spreading() && !side.model.level_held());
    // The new pair took the first rect of an empty pool: every old entry
    // there turned non-resident with it, and one more cleared on budget.
    let left = side.model.reset_entries_left();
    assert!(left < 6, "{left} old entries left");

    let mut drains = 1;
    while side.model.reset_spreading() {
        let before = side.model.reset_entries_left();
        let plan = side.drain(None, &[], &[], &[4]);
        assert!(plan.evicted.is_empty());
        // Old entries left: the count stopped the clear. It may stop at an
        // entry the drain's own writes clear, too.
        assert!(
            !side.model.reset_spreading()
                || side.model.drain_steps().at_ceiling[DrainStep::ResetClearing as usize],
            "the count stopped the clear while old entries are left"
        );
        assert!(
            side.model.reset_entries_left() < before,
            "each drain clears"
        );
        drains += 1;
        assert!(drains < 10);
    }
    assert!(side.model.is_resident(4) && side.model.is_resident(5));
    for block in 0..4 {
        assert!(matches!(
            side.model.table_entry(block),
            BlockTableEntry::Missing { .. }
        ));
    }
}

// An aborted reset restores the residency, targets and entries it started
// from; an aborted slice drain restores the entries it cleared.
#[test]
fn an_aborted_reset_or_slice_drain_restores_what_it_cleared() {
    let (mut side, _) = six_resident();
    let before = (side.model.snapshot(), side.model.resident_blocks().to_vec());
    side.model
        .plan_batch_from_empty(&spread_tests::new_generation(vec![mandatory(5)], &[5]));
    side.model.abort_drain();
    assert_eq!(side.model.snapshot().placement_difference(&before.0), None);
    assert_eq!(side.model.resident_blocks(), before.1);
    assert!(!side.model.reset_spreading());
    assert_eq!(
        side.model.target(0).map(|t| t.class),
        Some(LightmapBlockClass::Mandatory)
    );
    side.check();

    side.drain(Some(&[mandatory(5)]), &[], &[], &[]);
    let left = side.model.reset_entries_left();
    assert_eq!(left, 5, "one cleared on budget");
    side.model.plan_drain(DrainRequest::default());
    assert_eq!(side.model.reset_entries_left(), left - 1);
    side.model.abort_drain();
    assert_eq!(side.model.reset_entries_left(), left);
    side.check();
    while side.model.reset_spreading() {
        side.drain(None, &[], &[], &[5]);
    }
    assert!(side.model.is_resident(5));
}

// AC 26 (P52): a second reset mid-spread folds the first's uncleared entries
// into its own, oldest first: every resident entry is old again, the first
// reset's at the front. It runs in place, as the first did, and fills no
// per-item store.
#[test]
fn a_second_reset_mid_spread_folds_the_first_reset_s_entries_in() {
    let (mut side, _) = six_resident();
    let filled = fills();
    side.drain(
        Some(&[mandatory(0), mandatory(1), mandatory(2)]),
        &[],
        &[],
        &[],
    );
    side.drain(None, &[], &[], &[2]);
    assert!(side.model.reset_spreading());
    let first_left: Vec<u32> = (0..6).filter(|&b| side.model.entry_is_old(b)).collect();
    assert!(!first_left.is_empty());
    assert!(
        side.model.is_resident(2),
        "the first reset's pair installed"
    );

    let plan = side.drain(Some(&[mandatory(3), mandatory(1)]), &[], &[], &[]);
    assert!(plan.evicted.is_empty());
    assert_eq!(side.model.target(0), None);
    assert_eq!(side.model.target(2), None);
    assert!(
        side.model.entry_is_old(2),
        "the first reset's pair is old now"
    );
    // One entry clears a drain, the first reset's before the second's.
    let mut order: Vec<u32> = Vec::new();
    let mut drains = 0;
    while side.model.reset_spreading() {
        let old: Vec<u32> = (0..6).filter(|&b| side.model.entry_is_old(b)).collect();
        side.drain(None, &[], &[], &[]);
        order.extend(old.iter().filter(|&&b| !side.model.entry_is_old(b)));
        drains += 1;
        assert!(drains < 20);
    }
    let first: Vec<usize> = first_left
        .iter()
        .filter_map(|b| order.iter().position(|o| o == b))
        .collect();
    let second = order
        .iter()
        .position(|&b| b == 2)
        .expect("block 2's entry cleared");
    assert!(
        first.iter().all(|&at| at < second),
        "oldest first: {order:?}"
    );
    let plan = side.drain(None, &[], &[], &[1, 3]);
    assert_eq!(plan.installed, vec![1, 3]);
    assert!(matches!(
        side.model.table_entry(2),
        BlockTableEntry::Missing { .. }
    ));
    assert_eq!(side.model.reset_swaps(), 0);
    assert_eq!(fills(), filled, "no reset filled a per-item store");
}

// AC 66 (P43): a reset whose live pools a request holds swaps the standby
// in; while the request holds the old pair, now the standby, the model asks
// for no chain, so the next reset finds the live pair free and runs in place.
// Once the request lets go, the chain goes out.
#[test]
fn a_lent_reset_swaps_the_standby_in_and_no_chain_goes_out_until_it_returns() {
    let (mut side, _) = six_resident();
    let filled = fills();
    let held = (side.model.pools.lend(), side.model.targets.lend());
    side.drain(Some(&[mandatory(0), mandatory(5)]), &[], &[], &[5]);
    assert_eq!(side.model.reset_swaps(), 1);
    assert!(side.model.standby_lent());
    side.model.request_chain(
        &[0],
        PerPool {
            lightmap: true,
            mask: false,
        },
    );
    assert!(
        side.model.take_plan_request().is_none(),
        "the standby is lent"
    );
    side.model.drop_plan();
    side.drain(Some(&[mandatory(1)]), &[], &[], &[1]);
    assert_eq!(side.model.reset_swaps(), 1, "the second reset ran in place");
    while side.model.reset_spreading() {
        side.drain(None, &[], &[], &[]);
    }
    side.model.request_chain(
        &[0],
        PerPool {
            lightmap: true,
            mask: false,
        },
    );
    assert!(side.model.take_plan_request().is_none(), "still lent");
    drop(held);
    assert!(
        side.model.take_plan_request().is_some(),
        "the chain goes out"
    );
    assert_eq!(fills(), filled, "no reset filled a per-item store");
}
// AC 26: while old entries remain, pairs that need a repack or a growth
// defer unheld: no chain is asked, no repack runs, and nothing reads them
// as a jam, so the first drain after the spread asks for the chain.
#[test]
fn no_chain_is_asked_while_a_reset_spreads() {
    // Four blocks fill the one layer; six need a growth.
    let extents = [(32, 32); 6];
    let mut model = test_model(extents.to_vec(), ALIGN, EDGE, 1, u32::MAX).unwrap();
    model.set_reset_clears_ceiling(1);
    let mut side = Side::new(model, true);
    let four: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
    side.drain(None, &four, &[], &[0, 1, 2, 3]);
    side.model.plan_off_thread();

    let six: Vec<LightmapTarget> = (0..6).map(mandatory).collect();
    side.drain(Some(&six), &[], &[], &[]);
    let mut drains = 0;
    while side.model.reset_spreading() {
        // The six seat as one or not at all: they need a growth.
        let plan = side.drain(None, &[], &[], &[0, 1, 2, 3, 4, 5]);
        assert!(plan.installed.is_empty());
        assert_eq!(plan.deferred, vec![0, 1, 2, 3, 4, 5]);
        assert!(plan.pools[POOL].growth.is_none() && spread_tests::copies(plan) == 0);
        assert!(
            side.model.take_plan_request().is_none(),
            "no chain while old entries remain"
        );
        assert!(!side.model.level_held(), "they defer unheld");
        drains += 1;
    }
    assert_eq!(
        drains, 3,
        "one old entry a drain, the reset's drain cleared the first"
    );

    side.drain(None, &[], &[], &[0, 1, 2, 3, 4, 5]);
    assert!(
        side.model.take_plan_request().is_some(),
        "the first drain after the spread asks for the chain: no jam"
    );
}

// The owner's ruling, clearing first while a reset spreads: the clock still
// stops clearing, but the drain's pairs no longer spend it first and hold the
// spread to one entry a drain. On a clock that allows eight units a drain,
// every spread drain clears eight old entries, or what is left, before its
// pairs, which then take their first unit alone, so the spread ends within
// a drain for each eight old entries. Outside a spread the pairs take the
// clock, as before.
#[test]
fn clearing_goes_first_while_a_reset_spreads_and_the_pairs_take_the_clock_after() {
    const OLD: u32 = 24;
    const UNITS: u64 = 8;
    let extents = [(16, 16); OLD as usize];
    let model = test_model(extents.to_vec(), ALIGN, EDGE, 2, u32::MAX).unwrap();
    let mut side = Side::new(model, true);
    let set: Vec<LightmapTarget> = (0..OLD).map(mandatory).collect();
    let all: Vec<u32> = (0..OLD).collect();
    side.drain(None, &set, &[], &all);
    assert_eq!(side.model.resident_blocks().len(), OLD as usize);
    side.model.budget_drains(BudgetLimits {
        time: Duration::from_nanos(UNITS),
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
    let clearing = LightmapBudgetStep::Clearing as usize;
    let new_pairs = LightmapBudgetStep::NewPairs as usize;
    // More ready pairs than the clock allows, every drain.
    let unplaced = |side: &Side, count: usize| -> Vec<u32> {
        (0..OLD)
            .filter(|&block| !side.model.is_resident(block))
            .take(count)
            .collect()
    };

    // A new controller holds nothing resident: its first pairs are ready.
    let pairs: Vec<u32> = (0..4).collect();
    side.drain(Some(&set), &[], &[], &pairs);
    let mut left = u64::from(OLD);
    let mut drains = 1;
    loop {
        let units = side.model.drain_steps().budget_units;
        assert_eq!(
            units[clearing],
            UNITS.min(left),
            "drain {drains}: clearing took the clock first"
        );
        if left >= UNITS {
            assert_eq!(units[new_pairs], 1, "drain {drains}: the pairs' first unit alone");
        }
        if !side.model.reset_spreading() {
            break;
        }
        left = side.model.reset_entries_left() as u64;
        let pairs = unplaced(&side, 4);
        side.drain(None, &[], &[], &pairs);
        drains += 1;
        assert!(
            drains <= OLD.div_ceil(UNITS as u32),
            "a drain for each eight old entries at most: {drains}"
        );
    }

    let pairs = unplaced(&side, UNITS as usize + 2);
    assert_eq!(pairs.len(), UNITS as usize + 2);
    let installed = side.drain(None, &[], &[], &pairs).installed.len();
    assert_eq!(installed, UNITS as usize, "outside a spread the pairs take the clock");
    assert_eq!(side.model.drain_steps().budget_units[clearing], 0);
}

// The same ruling on a clock already spent when each drain starts: clearing
// still goes first, and as a cheap step it reads the clock once every
// `CHEAP_UNITS_PER_CLOCK_READ` units, so it clears at least one entry and at
// most one read's worth a drain, with no floor beyond that. The spread ends
// within a drain for each old entry, and the pairs install once it has.
#[test]
fn on_a_clock_spent_at_the_drain_start_a_spread_clears_at_most_a_clock_reads_worth_a_drain() {
    let (mut side, _) = six_resident();
    side.model.budget_drains(BudgetLimits {
        time: Duration::ZERO,
        clock: BudgetClock::Scripted(ScriptedClock::new(0)),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
    let clearing = LightmapBudgetStep::Clearing as usize;
    let unplaced = |side: &Side| -> Vec<u32> {
        (0..6)
            .filter(|&block| !side.model.is_resident(block))
            .take(2)
            .collect()
    };
    let set: Vec<LightmapTarget> = (0..6).map(mandatory).collect();
    side.drain(Some(&set), &[], &[], &[5, 4]);
    let mut drains = 1;
    loop {
        let cleared = side.model.drain_steps().budget_units[clearing];
        assert!(
            (1..=crate::frame_budget::CHEAP_UNITS_PER_CLOCK_READ).contains(&cleared),
            "drain {drains}: at least the first unit, at most a clock read's worth: {cleared}"
        );
        if !side.model.reset_spreading() {
            break;
        }
        let pairs = unplaced(&side);
        side.drain(None, &[], &[], &pairs);
        drains += 1;
        assert!(drains <= 6, "a drain for each old entry at most: {drains}");
    }
    let before = side.model.resident_blocks().len();
    let pairs = unplaced(&side);
    side.drain(None, &[], &[], &pairs);
    assert!(
        side.model.resident_blocks().len() > before,
        "once the spread ends, a pair installs on the same spent clock"
    );
}
