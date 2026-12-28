// A failed first try's budgeted pool checks, over blocks with and without mask planes.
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

/// The pools a chain is asked to repack when a first try fails on a spent
/// clock. Blocks 0 and 1 fill the one lightmap layer; 2, the taller, and 3
/// find no room there. The one mask layer has room for every plane.
fn short_after_a_spent_try(planes: Vec<[bool; 2]>) -> PerPool<bool> {
    let extents = vec![(64, 32), (64, 32), (64, 32), (16, 16)];
    let demand = PoolDemand::new(ALIGN, extents, Some(planes));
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
    // the failure path, and each pool's check runs over both, 2 first.
    model.plan_drain(DrainRequest {
        ready: &[2, 3],
        ..DrainRequest::default()
    });
    assert_eq!(
        model.plan().deferred,
        vec![2, 3],
        "the pairs wait for the chain"
    );
    model
        .take_plan_request()
        .expect("a chain is asked for")
        .chain()
        .1
}

// A spent clock stops a pool check after its first unit, and a stopped
// check reads its pool as short. A block with no half in the pool takes no
// unit and never makes it short: a pool no block of the list has a half in
// seats the list at once, and in a mixed list the check's first unit goes
// to the first block with a half there, so a mask half that fits leaves the
// mask pool unshort and the chain is not asked to repack it.
#[test]
fn a_pool_check_on_a_spent_clock_skips_blocks_without_a_half_there() {
    let short = short_after_a_spent_try(vec![[false, false]; 4]);
    assert!(short.lightmap, "the lightmap pool is short: {short:?}");
    assert!(!short.mask, "no pair has a mask half: {short:?}");

    // Only block 3, which the check walks second, has a mask plane.
    let mut planes = vec![[false, false]; 4];
    planes[3] = [true, false];
    let short = short_after_a_spent_try(planes);
    assert!(short.lightmap, "the lightmap pool is short: {short:?}");
    assert!(
        !short.mask,
        "block 2 has no mask half to stop on: {short:?}"
    );
}
