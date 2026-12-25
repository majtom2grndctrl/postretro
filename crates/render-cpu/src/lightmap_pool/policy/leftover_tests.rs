// A drain on what the running level's drain left: no unit on a spent clock, and no copy past the counts left.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::time::Duration;

use super::budget_tests::{priced, request, roomy};
use super::growth_spread_tests::full_pool;
use super::pool_test_fixtures::*;
use super::spread_tests::{copies, crossed_layers};
use super::*;
use crate::streaming_gpu_limits::streaming_gpu_limits;

fn left(units: u64) -> LightmapLeft {
    let limits = streaming_gpu_limits();
    LightmapLeft {
        time: Duration::from_nanos(units),
        lands: true,
        repack_copies: limits.repack_copies_per_drain,
        growth_layers: PerPool::both(limits.growth_layers_per_drain),
    }
}

fn drain_left<'a>(h: &'a mut Harness, request: DrainRequest<'_>, left: LightmapLeft) -> &'a DrainPlan {
    h.model.plan_drain(DrainRequest {
        bounds: DrainBounds::Left(left),
        ..request
    });
    h.gpu.execute(h.model.plan());
    h.model.plan()
}

// Every pair a play drain's first units would place is cut instead, band and
// visible alike, and none is refused or deferred. The targets still apply.
#[test]
fn a_leftover_drain_takes_no_unit_on_a_spent_clock() {
    let mut h = roomy(6);
    priced(&mut h.model, 10);
    let set = [mandatory(0), mandatory(1), visible(2), band(3, 1)];
    let plan = drain_left(&mut h, request(&set, &[0, 1, 2, 3], &[], &[]), left(0));
    assert!(plan.installed.is_empty() && plan.uploads.is_empty());
    assert_eq!(plan.cut.len() + plan.band_cut.len(), 4);
    assert!(plan.deferred.is_empty() && plan.refused.is_empty());
    let steps = h.model.drain_steps();
    assert_eq!(steps.budget_units, [0; LIGHTMAP_BUDGET_STEPS]);
    assert_eq!(steps.target_units, 4);

    // The same pairs, cut, place two for two units left, and all of them on
    // a play drain, whose limits the leftover never raises.
    let plan = drain_left(&mut h, request(&[], &[0, 1, 2, 3], &[], &[0, 1, 2]), left(2));
    assert_eq!(plan.installed.len(), 2);
    let rest: Vec<u32> = (0..4).filter(|&b| !h.model.is_resident(b)).collect();
    priced(&mut h.model, 1);
    let plan = drain_left(&mut h, request(&[], &rest, &[], &[]), left(100));
    assert_eq!(plan.installed.len(), 1, "never more than the drain's own budget");
}

// A repack beside a running level that recorded every copy of the frame
// records none, holding the level at its first slice; it goes on by what each
// later frame leaves, and every entry samples its own texels throughout.
#[test]
fn a_leftover_repack_records_no_more_copies_than_were_left() {
    let mut h = crossed_layers(usize::MAX);
    let none = LightmapLeft {
        repack_copies: 0,
        ..left(100)
    };
    let plan = drain_left(&mut h, request(&[], &[4], &[], &[]), none);
    assert!(plan.pools[POOL].repack.is_some());
    assert_eq!((copies(plan), plan.deferred.as_slice()), (0, &[4][..]));
    assert!(h.model.repack_spreading());
    let two = LightmapLeft {
        repack_copies: 2,
        ..left(100)
    };
    let mut recorded = 0;
    while h.model.repack_spreading() {
        let slice = copies(drain_left(&mut h, request(&[], &[], &[], &[]), two));
        assert!(slice > 0 && slice <= 2, "{slice} copies");
        recorded += slice;
        assert_eq!(copies(drain_left(&mut h, request(&[], &[], &[], &[]), none)), 0);
        h.gpu.assert_matches_mid_repack(&h.model);
    }
    assert!(recorded >= 3);
    h.gpu.assert_matches(&h.model);
}

// A growth copies the layers left, none on a frame whose running level
// copied its own, and still swaps once its last is in.
#[test]
fn a_leftover_growth_copies_no_more_layers_than_were_left() {
    let mut h = full_pool(4, 6);
    h.drain(&[mandatory(4)], &[], &[4]);
    h.model.generation_arrived(POOL);
    let layers = |count| LightmapLeft {
        growth_layers: PerPool::both(count),
        ..left(100)
    };
    let empty = request(&[], &[], &[], &[]);
    let plan = drain_left(&mut h, empty, layers(0));
    assert_eq!(plan.pools[POOL].growth_slice, None);
    let slices: Vec<(u32, u32, bool)> = std::iter::from_fn(|| {
        let slice = h.model.level_held().then(|| {
            drain_left(&mut h, empty, layers(1)).pools[POOL].growth_slice
        })??;
        Some((slice.first, slice.count, slice.swap))
    })
    .collect();
    assert_eq!(slices, [(0, 1, false), (1, 1, false), (2, 1, false), (3, 1, true)]);
}
