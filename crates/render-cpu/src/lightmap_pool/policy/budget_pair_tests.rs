// A failed first try's pool checks on the drain's time budget, over both pools with blocks of their own planes: a pool that holds no half of the try's pairs never reads as short (Task 10's readings).
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool, Streaming frame bounds)

use std::time::Duration;

use postretro_level_loader::{LightmapBlockClass, LightmapTarget};

use super::*;
use crate::frame_budget::{BudgetClock, BudgetLimits};

const EDGE: u32 = 64;
const ALIGN: u32 = 4;

fn mandatory(block: u32) -> LightmapTarget {
    LightmapTarget {
        block,
        class: LightmapBlockClass::Mandatory,
        lead: 0,
    }
}

// A spent clock stops a pool check after its first pair, and a stopped check
// reads its pool as short. A pool no pair of the list has a half in seats
// the list at once: the clock never makes it short, so the chain is not
// asked to repack it.
#[test]
fn a_pool_check_on_a_spent_clock_leaves_a_pool_without_halves_unshort() {
    // No block has a mask plane. Blocks 0 and 1 fill the one lightmap
    // layer; 2 and 3 find no room there.
    let extents = vec![(64, 32), (64, 32), (64, 32), (16, 16)];
    let demand = PoolDemand::new(ALIGN, extents, Some(vec![[false, false]; 4]));
    let mut model = LightmapPoolModel::new(demand, EDGE, PerPool::both(1)).expect("a model");
    let set: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
    model.plan_drain(DrainRequest {
        target_set: &set,
        ready: &[0, 1],
        ..DrainRequest::default()
    });
    assert_eq!(model.plan().installed, vec![0, 1]);

    model.plan_off_thread();
    model.budget_drains(BudgetLimits {
        time: Duration::ZERO,
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
    // The try reaches pair 2 alone, which finds no room: both pairs take
    // the failure path, and each pool's check runs over both.
    model.plan_drain(DrainRequest {
        ready: &[2, 3],
        ..DrainRequest::default()
    });
    assert_eq!(
        model.plan().deferred,
        vec![2, 3],
        "the pairs wait for the chain"
    );
    let short = model
        .take_plan_request()
        .expect("a chain is asked for")
        .short;
    assert!(short.lightmap, "the lightmap pool is short: {short:?}");
    assert!(!short.mask, "no pair has a mask half: {short:?}");
}
