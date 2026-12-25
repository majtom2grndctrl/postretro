// The indexed copy-order planner against the reference it replaced, and the work both do.
//
// Equivalence runs every compaction of a family in `Checked` mode: the indexed
// planner plans, the reference plans the same input, and any difference in
// copies, homes, hops, stats or budget left, or in finding no order, panics.
// The counted rows read the planners' work counters on the capped synthetic
// pool, at about 900 blocks and twice that; wall times print and are never
// asserted.

use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::compaction_proptests::extents_of;
use super::compaction_scale_tests::{SCALE_ALIGN, SCALE_EDGE, hallway_tour_model};
use super::copy_order::WORK;
use super::copy_order::checked::{Compared, Planner, with_planner};
use super::parked_test_fixtures::{
    Driven, drive_hallway_history, drive_packing_history, hallway_blocks, run_proptest_histories,
};
use super::pool_test_fixtures::*;
use super::repack::DOWNWARD_WORK;
use super::*;

/// Rect-overlap tests plus free-space probes a compaction may spend per block
/// it lands, across both build orders. The indexed planner measured 10.0 a
/// block at about 900 blocks and 18.1 at twice that, where the first build
/// order fails partway and the second lands every block again; the reference
/// 13,400 and 112,400.
const WORK_PER_BLOCK_LANDED: u64 = 32;

/// One model driven by a history, counting the drains that compacted.
struct Counted {
    model: LightmapPoolModel,
    compactions: u64,
}

impl Driven for Counted {
    fn model(&self) -> &LightmapPoolModel {
        &self.model
    }

    fn drain(&mut self, request: DrainRequest<'_>) {
        let plan = self.model.plan_drain(request);
        let pool = &plan.pools[POOL];
        let compacted = matches!(pool.repack, Some(RepackKind::Compaction(_)));
        self.compactions += u64::from(compacted || pool.compaction_rolled_back);
    }
}

fn add(total: &mut Compared, more: Compared) {
    total.found += more.found;
    total.none_found += more.none_found;
    total.orders_failed += more.orders_failed;
}

fn print_compared(family: &str, compactions: u64, compared: Compared) {
    println!(
        "{family}: {compactions} compactions, {} copy orders compared ({} found, {} none found), \
         {} build orders failed within them",
        compared.found + compared.none_found,
        compared.found,
        compared.none_found,
        compared.orders_failed,
    );
}

#[test]
fn indexed_copy_order_matches_the_reference_on_the_hallway_scale_histories() {
    let mut compared = Compared::default();
    let mut compactions = 0;
    let runs = (1..=6)
        .map(|seed| (seed, 27, 200, 0))
        .chain((1..=3).map(|seed| (seed, 12, 100, 1)));
    for (seed, layers, steps, spare) in runs {
        let (extents, rng) = hallway_blocks(seed, layers);
        let model = test_model(extents.clone(), SCALE_ALIGN, SCALE_EDGE, layers, u32::MAX).unwrap();
        let mut run = Counted {
            model,
            compactions: 0,
        };
        let ((), more) = with_planner(Planner::Checked, || {
            drive_hallway_history(&extents, rng, layers, steps, spare, &mut run);
        });
        add(&mut compared, more);
        compactions += run.compactions;
    }
    let (mut tour, arrivals) = hallway_tour_model();
    let set: Vec<LightmapTarget> = arrivals.iter().map(|&block| mandatory(block)).collect();
    let (compacted, more) = with_planner(Planner::Checked, || {
        let plan = tour.plan_drain(DrainRequest {
            target_reset: None,
            target_set: &set,
            target_remove: &[],
            ready: &arrivals,
            waiters: &[],
            cut: &[],
            bounds: DrainBounds::Play,
        });
        matches!(plan.pools[POOL].repack, Some(RepackKind::Compaction(_)))
    });
    assert!(compacted, "the tour compacts");
    add(&mut compared, more);
    compactions += 1;
    print_compared("hallway scale histories and tour", compactions, compared);
    // A generator that stops reaching compaction proves nothing.
    assert!(compactions >= 100, "only {compactions} compactions");
    assert!(compared.found >= compactions, "a compaction planned no order");
}

#[test]
fn indexed_copy_order_matches_the_reference_on_the_packing_histories() {
    let compared = std::cell::Cell::new(Compared::default());
    let compactions = std::cell::Cell::new(0);
    run_proptest_histories(2048, |history| {
        let extents = extents_of(history);
        let Some(model) = test_model(extents.clone(), ALIGN, EDGE, history.layers, u32::MAX) else {
            return;
        };
        let layers = model.pool(POOL).layers();
        let mut run = Counted {
            model,
            compactions: 0,
        };
        let ((), more) = with_planner(Planner::Checked, || {
            drive_packing_history(history, &extents, layers, &mut run);
        });
        let mut total = compared.get();
        add(&mut total, more);
        compared.set(total);
        compactions.set(compactions.get() + run.compactions);
    });
    let (mut compared, mut compactions) = (compared.get(), compactions.get());
    // Routine histories rarely reach a compaction with no order: the hunt
    // that found this pool ran far past them. It stands for the failing ones.
    let (rolled_back, more) = with_planner(Planner::Checked, || {
        let mut h = super::compaction_tests::a_pool_the_planner_cannot_order(u32::MAX);
        h.plan(&[mandatory(8)], &[], &[8]);
        h.model.plan().pools[POOL].compaction_rolled_back
    });
    assert!(rolled_back, "the no-order pool rolls back");
    add(&mut compared, more);
    compactions += 1;
    print_compared("packing histories and the no-order pool", compactions, compared);
    assert!(compactions >= 256, "only {compactions} compactions");
    assert!(compared.found >= 256, "only {} orders found", compared.found);
    assert!(compared.none_found > 0, "no compaction found no order");
    // A plan with no order fails both build orders; any more failed before
    // the other order found one.
    let failed_then_found = compared.orders_failed - 2 * compared.none_found;
    assert!(failed_then_found > 0, "no build order failed in a found plan");
}

/// AC 1 and 2 on the capped synthetic pool, and on its bimodal mix, where a
/// few large blocks set the mean area and the median block's side sizes the
/// grid's cells. The compacting drain plans in `Checked` mode, so the indexed
/// plan must equal the reference's, and each planner's work is counted apart.
/// N is the blocks the compaction lands: the copy order's input, every block
/// of the target.
#[test]
fn capped_synthetic_pool_plans_as_the_reference_with_work_bounded_per_block_landed() {
    for size in [CappedSize::Base, CappedSize::Doubled, CappedSize::Bimodal] {
        let mut pool = CappedPool::build(size);
        WORK.with(|work| work.set([0; 4]));
        let ((), compared) = with_planner(Planner::Checked, || {
            pool.plan_compaction();
        });
        let indexed = WORK.with(|work| work.get());
        let reference = compared.reference_work;
        assert!(
            matches!(pool.model.plan().pools[POOL].repack, Some(RepackKind::Compaction(_))),
            "{size:?}: the drain compacts"
        );
        assert_eq!((compared.found, compared.none_found), (1, 0), "{size:?}");
        let landed = pool.model.scratch.compaction.moves.len() as u64;
        let copies = pool.model.plan().pools[POOL].copies.len();
        let counted = |work: [u64; 4]| work[0] + work[1];
        println!(
            "capped {size:?}: {landed} blocks landed, {copies} copies, {} build orders failed. \
             indexed: {} overlap tests, \
             {} probes, {} index work, {} rows tried, {:.1} ms. reference: {} overlap tests, {} \
             probes, {} row-scan reads, {} rows tried, {:.1} ms",
            compared.orders_failed,
            indexed[0],
            indexed[1],
            indexed[2],
            indexed[3],
            compared.indexed_micros as f64 / 1000.0,
            reference[0],
            reference[1],
            reference[2],
            reference[3],
            compared.reference_micros as f64 / 1000.0,
        );
        assert!(
            counted(indexed) <= WORK_PER_BLOCK_LANDED * landed,
            "{size:?}: {} overlap tests and probes for {landed} blocks",
            counted(indexed)
        );
        if size != CappedSize::Bimodal {
            assert!(
                counted(reference) > WORK_PER_BLOCK_LANDED * landed,
                "{size:?}: the reference stays within the bound"
            );
        }
        assert_eq!(indexed[1], reference[1], "{size:?}: the same probes");
    }
}

/// A regression guard on the shelf allocator's work in the capped pool's
/// downward passes: the compacting drain's whole-demand pass, and both passes
/// of the same drain with compaction off. The ceilings are per pass, about a
/// tenth over the first counted run (67,070 shelves and spans examined at
/// about 900 blocks, 444,940 at twice that, every pass alike).
#[test]
fn capped_synthetic_pool_downward_pass_allocator_work_stays_under_its_ceilings() {
    for (size, ceiling) in [(CappedSize::Base, 74_000), (CappedSize::Doubled, 490_000)] {
        for (downward_only, expected_passes) in [(false, 1), (true, 2)] {
            let mut pool = CappedPool::build(size);
            pool.model.downward_only = downward_only;
            DOWNWARD_WORK.with(|work| work.set([0; 2]));
            pool.plan_compaction();
            let [passes, examined] = DOWNWARD_WORK.with(|work| work.get());
            println!(
                "capped {size:?}, compaction off {downward_only}: {passes} downward passes, \
                 {examined} shelves and spans examined"
            );
            assert_eq!(passes, expected_passes, "{size:?}, compaction off {downward_only}");
            assert!(
                examined <= ceiling * passes,
                "{size:?}, compaction off {downward_only}: {examined} examined over {passes} passes"
            );
        }
    }
}
