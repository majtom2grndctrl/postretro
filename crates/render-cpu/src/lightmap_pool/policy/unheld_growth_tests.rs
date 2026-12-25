// A growth that copies with the level unheld: what waits for it, what installs beside it, and that it never meets a repack.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::{Lightmap, Mask};
use postretro_level_loader::LightmapTarget;

use super::unheld_growth_fixtures::*;
use super::*;

const FULL: (u32, u32) = (EDGE, EDGE);

fn request<'a>(set: &'a [LightmapTarget], remove: &'a [u32], ready: &'a [u32]) -> DrainRequest<'a> {
    DrainRequest {
        target_set: set,
        target_remove: remove,
        ready,
        ..DrainRequest::default()
    }
}

/// `layers` whole-layer blocks fill the lightmap pool, the last as band when
/// `band_last`; the rest of `blocks` wait to be targeted, with no planes. A
/// slice copies one layer.
fn full_pool(blocks: usize, layers: u32, band_last: bool) -> Rig {
    let mut rig = Rig::new(
        &vec![(FULL, NONE); blocks],
        PerPool::both(layers),
        GrowthHold::WhilePlanning,
    );
    rig.model.set_growth_layers_per_drain(1);
    let set: Vec<LightmapTarget> = (0..layers)
        .map(|block| match band_last && block == layers - 1 {
            true => band(block, 9),
            false => mandatory(block),
        })
        .collect();
    let ready: Vec<u32> = (0..layers).collect();
    assert_eq!(rig.drain(request(&set, &[], &ready), 0).installed, ready);
    rig.land(1);
    rig
}

/// Ask for `block`'s growth and land its size: the hold's drains, and no
/// more. Returns the landing drain's plan.
fn size_growth(rig: &mut Rig, set: &[LightmapTarget], ready: &[u32]) -> DrainPlan {
    rig.drain(request(set, &[], ready), 1);
    assert!(
        rig.model.level_held(),
        "the worker holds the pools it reads"
    );
    assert!(rig.run_chain(), "the drain asked for a plan");
    rig.drain(DrainRequest::default(), 1).clone()
}

/// The plan's second writes in the lightmap pool.
fn second_writes(plan: &DrainPlan) -> &[GenerationCopy] {
    &plan.pools.lightmap.second_writes
}

/// Land every job out, planning nothing.
fn land_all(rig: &mut Rig) {
    while rig.jobs_out() {
        rig.land(1);
    }
}

// The hold covers the plan alone. Permitted, the growth asks for its
// generation in the drain its size lands, and that drain ends the hold. An
// install and an eviction go on while it copies, no slice passes the bound,
// and the waiting pair installs once the swap lands.
#[test]
fn a_growth_holds_only_while_it_is_sized_and_installs_go_on_beside_its_copy() {
    let mut rig = full_pool(8, 4, true);
    let plan = size_growth(&mut rig, &[mandatory(4), mandatory(5)], &[4, 5]);
    let growth = plan
        .pools
        .lightmap
        .growth_sized
        .expect("the size came back");
    assert_eq!(plan.pools.lightmap.growth_request, Some(growth));
    assert!(!rig.model.level_held(), "the size ends the hold");
    assert_eq!(rig.model.live_layers(Lightmap), 4);

    // Block 4 took the band block's rect; 5 finds none in the live layers.
    let plan = rig.drain(request(&[], &[], &[4, 5]), 1);
    assert_eq!(plan.installed, vec![4]);
    assert_eq!((&plan.deferred, &plan.awaiting_swap), (&vec![5], &vec![5]));
    assert_eq!(plan.evicted.len(), 0, "the plan's landing evicted it");

    rig.model.generation_arrived(Lightmap);
    for layer in 0..4 {
        let plan = rig.drain(request(&[], &[], &[5]), 1);
        let slice = plan.pools.lightmap.growth_slice.expect("a slice a drain");
        assert_eq!(
            (slice.first, slice.count, slice.swap),
            (layer, 1, layer == 3)
        );
        assert_eq!(plan.awaiting_swap, vec![5]);
        assert!(!rig.model.level_held());
    }
    assert_eq!(
        rig.model.swap_wait().drains,
        5,
        "counted apart from any hold"
    );
    let plan = rig.drain(request(&[], &[], &[5]), 1);
    assert!(plan.report.lightmap.grew);
    assert_eq!(plan.installed, vec![5]);
    assert!(rig.model.placement(5).unwrap().layer >= 4);
    let wait = rig.model.swap_wait();
    assert_eq!((wait.drains, wait.longest), (0, 5));
    land_all(&mut rig);
}

// P67: the size comes back and the start is not permitted. That drain creates
// nothing and ends the hold, the level goes on installing what fits, and the
// growth starts in the first drain it may, at the size it had.
#[test]
fn a_growth_refused_once_sized_asks_for_no_generation_and_ends_its_hold() {
    let mut rig = full_pool(8, 4, true);
    rig.model.permit_growth(false);
    let plan = size_growth(&mut rig, &[mandatory(4), mandatory(5)], &[4, 5]);
    let growth = plan
        .pools
        .lightmap
        .growth_sized
        .expect("the size came back");
    assert_eq!(
        plan.pools.lightmap.growth_request, None,
        "nothing is created"
    );
    assert!(!rig.model.level_held(), "the hold ends in that drain");
    assert_eq!(rig.model.sized_growths().lightmap, Some(growth));
    assert_eq!(
        rig.model.pool(Lightmap).layers(),
        4,
        "no seat past the live layers"
    );
    assert_eq!(rig.model.pool(Lightmap).texture_allocations(), 1);

    let plan = rig.drain(request(&[], &[], &[4, 5]), 1);
    assert_eq!(plan.installed, vec![4], "what fits installs");
    assert_eq!(plan.awaiting_swap, vec![5], "the rest are counted misses");
    assert!(plan.pools.lightmap.growth_request.is_none());

    rig.model.permit_growth(true);
    let plan = rig.drain(request(&[], &[], &[5]), 1);
    assert_eq!(plan.pools.lightmap.growth_request, Some(growth));
    assert_eq!(plan.awaiting_swap, vec![5], "a miss until the swap");
    assert_eq!(rig.model.sized_growths().lightmap, None);
    assert_eq!(rig.model.pool(Lightmap).texture_allocations(), 2);
}

// P74: a sized growth waits many drains, its pair asking again in each. The
// ask reuses the size: no plan, no hold and no second report of a size, and a
// band pair installs on a drain between. A changed demand sizes it anew.
#[test]
fn a_waiting_growth_reuses_its_size_until_demand_changes() {
    // Block 6 is small, and block 0 leaves a corner of its layer free.
    let mut blocks = vec![(FULL, NONE); 6];
    blocks[0] = ((EDGE, EDGE - 16), NONE);
    blocks.push(((16, 16), NONE));
    let mut rig = Rig::new(&blocks, PerPool::both(2), GrowthHold::WhilePlanning);
    rig.model.permit_growth(false);
    rig.drain(request(&[mandatory(0), mandatory(1)], &[], &[0, 1]), 0);
    let plan = size_growth(&mut rig, &[mandatory(2)], &[2]);
    let growth = plan
        .pools
        .lightmap
        .growth_sized
        .expect("the size came back");
    let plans = rig.model.plan_counts();
    for drain in 1..=30 {
        let small: &[LightmapTarget] = if drain == 9 { &[band(6, 2)] } else { &[] };
        let ready: &[u32] = if drain == 9 { &[2, 6] } else { &[2] };
        let plan = rig.drain(request(small, &[], ready), 1);
        assert_eq!(plan.awaiting_swap, vec![2]);
        assert_eq!(plan.pools.lightmap.growth_sized, None, "sized once an ask");
        assert_eq!(
            plan.installed.contains(&6),
            drain == 9,
            "work that fits lands"
        );
        assert!(!rig.model.level_held(), "drain {drain} opens no hold");
        assert_eq!(rig.model.swap_wait().drains, drain);
    }
    assert_eq!(rig.model.plan_counts(), plans, "no further plan");
    assert_eq!(rig.model.sized_growths().lightmap, Some(growth));

    // An aborted drain that changed the demand drops nothing.
    let changed = [mandatory(3)];
    rig.plan(request(&changed, &[], &[2]), 1);
    assert!(rig.model.level_held() && rig.model.sized_growths().lightmap.is_none());
    rig.model.abort_drain();
    assert_eq!(rig.model.sized_growths().lightmap, Some(growth));
    assert_eq!(rig.model.swap_wait().drains, 30);

    let plan = size_growth(&mut rig, &changed, &[2]);
    let again = plan.pools.lightmap.growth_sized.expect("sized anew");
    assert!(
        again.to_layers > growth.to_layers,
        "{again:?} past {growth:?}"
    );
}

/// [`full_pool`] with its growth begun, its generation created, block 0's
/// layer free, and block 4 waiting for the swap.
fn growing_over_a_free_rect() -> Rig {
    let mut rig = full_pool(8, 4, false);
    size_growth(&mut rig, &[mandatory(4)], &[4]);
    rig.model.generation_arrived(Lightmap);
    rig
}

// P103: a pair placed before its layer's slice is asked for is carried over
// by that slice, whether its batch lands before the ask or is still out at
// it. One placed after carries its own second write, even one that lands past
// the swap. The rig checks every block's texels at each landing.
#[test]
fn a_batch_out_across_the_copy_ends_in_the_new_pool() {
    for lands_first in [true, false] {
        for slices_first in [true, false] {
            let mut rig = growing_over_a_free_rect();
            rig.slices_first = slices_first;
            // The first slice copies layer 0. Block 5 takes layer 1, whose
            // slice is the next, from block 1.
            let plan = rig.drain(request(&[mandatory(5)], &[1], &[5]), 1);
            assert_eq!(plan.installed, vec![5]);
            assert_eq!(rig.model.placement(5).unwrap().layer, 1);
            assert!(
                second_writes(rig.model.plan()).is_empty(),
                "its slice is to come"
            );
            let drains = if lands_first { 8 } else { 0 };
            let plan = rig.drain(request(&[], &[], &[]), drains);
            assert_eq!(plan.pools.lightmap.growth_slice.unwrap().first, 1);
            rig.drain(request(&[], &[], &[]), 0);
            assert!(
                rig.drain(request(&[], &[], &[]), 0)
                    .pools
                    .lightmap
                    .growth_slice
                    .unwrap()
                    .swap
            );
            // Every slice is asked for: block 6 lands behind them all.
            let plan = rig.drain(request(&[mandatory(6)], &[2], &[6]), 0);
            assert_eq!(plan.installed, vec![6]);
            let writes = second_writes(plan);
            assert_eq!(writes.len(), 1);
            assert_eq!((writes[0].src, writes[0].dst.layer), (writes[0].dst, 2));
            land_all(&mut rig);
            assert_eq!(rig.reached.swaps, 1);
            assert_eq!(rig.reached.second_writes_past_swap, 1);
        }
    }
}

// A failed install lands nothing in either generation: its second write goes
// with its upload, and the drain's other pair keeps its own.
#[test]
fn a_failed_install_makes_no_second_write() {
    let mut rig = growing_over_a_free_rect();
    for _ in 0..3 {
        rig.drain(request(&[], &[], &[]), 1);
    }
    let set = [mandatory(5), mandatory(6)];
    let plan = rig.plan(request(&set, &[1, 2], &[5, 6]), 1);
    assert_eq!((plan.installed.len(), second_writes(plan).len()), (2, 2));
    rig.model.fail_install(5).unwrap();
    let kept = placement_of(rig.model.pools.lightmap.slot(6).unwrap());
    let plan = rig.send();
    assert_eq!(plan.failed, vec![5]);
    assert_eq!(
        second_writes(plan)
            .iter()
            .map(|w| w.src)
            .collect::<Vec<_>>(),
        vec![kept]
    );
    land_all(&mut rig);
}

// P104: a block waits for its slice, is evicted, and another pair installs in
// its rect. The later pair's texels stand in the new pool whether its rect's
// slice was asked for before or after it, and in the drain that placed it.
#[test]
fn a_rect_reused_mid_copy_keeps_its_later_pairs_texels() {
    for victim in 0..4 {
        for reuse_at in 0..4 {
            for slices_first in [true, false] {
                let mut rig = growing_over_a_free_rect();
                rig.slices_first = slices_first;
                for drain in 0..4 {
                    let plan = if drain == reuse_at {
                        rig.drain(request(&[mandatory(5)], &[victim], &[5]), 0)
                    } else {
                        rig.drain(request(&[], &[], &[]), 0)
                    };
                    let asked = plan.pools.lightmap.growth_slice.unwrap().first;
                    assert_eq!(asked, drain, "a slice a drain, whatever installs");
                    if drain == reuse_at {
                        let copied = victim <= drain;
                        assert_eq!(second_writes(plan).len(), usize::from(copied));
                    }
                }
                land_all(&mut rig);
                assert_eq!(rig.reached.swaps, 1);
                assert_eq!(rig.model.placement(5).unwrap().layer, victim);
            }
        }
    }
}

/// Block 2 fits the mask pool only once a downward pass repacks it, and the
/// lightmap pool, which block 3 fills with the rest, not at all.
fn one_pool_repacks_and_the_other_grows() -> Rig {
    let blocks = [
        ((64, 24), A),
        ((64, 16), A),
        ((64, 40), A),
        ((64, 24), NONE),
        ((4, 4), A),
    ];
    let mut rig = Rig::new(&blocks, PerPool::both(1), GrowthHold::WhilePlanning);
    rig.model.set_repack_copies_per_drain(1);
    let set = [mandatory(0), mandatory(1), mandatory(3)];
    rig.drain(request(&set, &[], &[0, 1, 3]), 0);
    rig
}

// P106, and P108 with the repack first: one plan repacks the mask pool and
// sizes the lightmap pool's growth. The repack's slices land under its hold.
// The growth, permitted throughout, asks for its generation in the drain that
// ends the hold and copies unheld; the pair installs once both have landed.
#[test]
fn a_plan_that_repacks_one_pool_and_grows_the_other_lands_both_in_turn() {
    let mut rig = one_pool_repacks_and_the_other_grows();
    rig.drain(request(&[mandatory(2)], &[0], &[2]), 1);
    assert!(rig.run_chain());
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.pools.mask.repack.is_some() && plan.pools.mask.growth_sized.is_none());
    let growth = plan
        .pools
        .lightmap
        .growth_sized
        .expect("the lightmap pool grows");
    assert_eq!(
        plan.pools.lightmap.growth_request, None,
        "behind the repack"
    );

    // The slices stay out a while: the growth waits for the last to land.
    for _ in 0..8 {
        let plan = rig.drain(DrainRequest::default(), 0);
        assert_eq!(plan.pools.lightmap.growth_request, None);
        assert!(rig.model.level_held());
    }
    while rig.model.level_held() {
        assert!(rig.model.growing(Lightmap).is_none());
        rig.drain(DrainRequest::default(), 1);
    }
    assert!(rig.reached.repack_copies > 1, "the repack took slices");
    let plan = rig.model.plan();
    assert_eq!(plan.pools.lightmap.growth_request, Some(growth));
    assert!(plan.pools.mask.copies.is_empty());

    rig.model.generation_arrived(Lightmap);
    let plan = rig.drain(request(&[], &[], &[2]), 1);
    assert!(plan.pools.lightmap.growth_slice.unwrap().swap);
    assert_eq!(plan.awaiting_swap, vec![2]);
    assert!(
        rig.model.plane_placement(2, 0).is_none(),
        "a pair lands whole"
    );
    assert!(!rig.model.level_held());
    land_all(&mut rig);
    assert_eq!(rig.drain(request(&[], &[], &[2]), 0).installed, vec![2]);
    land_all(&mut rig);
}

// P108 with the size change first: a pair needs the mask pool repacked while
// the lightmap pool copies. It waits, a counted miss, and opens no hold; the
// repack is planned once the swap has landed.
#[test]
fn a_repack_waits_unheld_for_the_other_pools_swap() {
    // The mask pool holds blocks 0 and 1 around a gap that block 2 fits only
    // once repacked; block 3 has no plane and needs the lightmap pool grown.
    let blocks = [
        ((64, 24), A),
        ((64, 16), A),
        ((64, 40), A),
        (FULL, NONE),
        (FULL, NONE),
        (FULL, NONE),
    ];
    let layers = PerPool {
        lightmap: 3,
        mask: 1,
    };
    let mut rig = Rig::new(&blocks, layers, GrowthHold::WhilePlanning);
    rig.model.set_growth_layers_per_drain(1);
    let set = [mandatory(0), mandatory(1), mandatory(3), mandatory(4)];
    rig.drain(request(&set, &[], &[0, 1, 3, 4]), 0);
    size_growth(&mut rig, &[mandatory(5)], &[5]);
    assert!(rig.model.growing(Lightmap).is_some());
    rig.model.generation_arrived(Lightmap);

    let plans = rig.model.plan_counts();
    for _ in 0..3 {
        let plan = rig.drain(request(&[mandatory(2)], &[0], &[2, 5]), 1);
        assert_eq!(plan.awaiting_swap, vec![2, 5]);
        assert!(plan.pools.lightmap.growth_slice.is_some());
        assert!(!rig.model.level_held(), "the waiting repack opens no hold");
    }
    assert_eq!(rig.model.plan_counts(), plans, "and asks for no plan");

    let plan = rig.drain(request(&[], &[], &[2, 5]), 1);
    assert!(plan.report.lightmap.grew, "the swap landed");
    assert!(rig.model.level_held(), "now the repack plans");
    rig.drain_hold();
    assert!(rig.reached.repack_copies > 0);
    let plan = rig.drain(request(&[], &[], &[2, 5]), 1);
    assert_eq!(plan.installed, vec![2, 5]);
    assert!(
        rig.model.growing(Mask).is_none(),
        "a repack was all it took"
    );
    land_all(&mut rig);
}

// A generation given up mid-wait drops in an unheld drain; the pool keeps its
// live layers, and its pairs go on missing without a hold.
#[test]
fn a_generation_given_up_drops_without_a_hold() {
    let mut rig = full_pool(8, 4, false);
    size_growth(&mut rig, &[mandatory(4)], &[4]);
    rig.model.abandon_generation(Lightmap);
    rig.plan(request(&[], &[], &[4]), 1);
    rig.model.abort_drain();
    assert!(
        rig.model.growing(Lightmap).is_some(),
        "an aborted drain drops nothing"
    );
    assert_eq!(rig.model.pool(Lightmap).layers(), 4);
    for _ in 0..3 {
        let plan = rig.drain(request(&[], &[], &[4]), 1);
        assert_eq!(plan.deferred, vec![4]);
        assert!(plan.awaiting_swap.is_empty(), "no swap is coming");
        assert!(rig.model.growing(Lightmap).is_none() && !rig.model.level_held());
        assert!(rig.model.growth_abandoned(Lightmap));
    }
}

// The demand falls in the drain a pair asks again: the pool may grow past the
// layers it stopped at in that drain, so the plan it asks for grows it. An
// aborted drain leaves it stopped.
#[test]
fn a_pool_that_stopped_growing_plans_past_its_limit_once_demand_falls() {
    let mut rig = full_pool(8, 4, false);
    size_growth(&mut rig, &[mandatory(4), mandatory(5)], &[4]);
    rig.model.abandon_generation(Lightmap);
    rig.drain(request(&[], &[], &[4]), 1);
    rig.plan(request(&[], &[5], &[4]), 1);
    assert!(!rig.model.growth_abandoned(Lightmap));
    rig.abort();
    assert!(rig.model.growth_abandoned(Lightmap));
    rig.drain(request(&[], &[5], &[4]), 1);
    assert!(rig.model.level_held() && rig.run_chain());
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.pools.lightmap.growth_request.is_some());

    // With no worker the drain plans the growth itself.
    let mut rig = full_pool(8, 4, false);
    size_growth(&mut rig, &[mandatory(4), mandatory(5)], &[4]);
    rig.model.lose_plan_worker();
    rig.model.abandon_generation(Lightmap);
    rig.drain(request(&[], &[], &[4]), 1);
    assert!(rig.model.growth_abandoned(Lightmap));
    let plan = rig.drain(request(&[], &[5], &[4]), 1);
    assert!(plan.pools.lightmap.growth_request.is_some());
}

// A refused growth waits while demand moves: its size stands from a layer
// under the demand it was made for to the margin over it, with no plan and no
// hold in between. One layer less, or a texel past the margin, sizes it anew.
#[test]
fn a_size_stands_until_demand_leaves_what_it_covers() {
    // Four full layers and four waiting: sized at eight for ten.
    let sized = || {
        let mut blocks = vec![(FULL, NONE); 16];
        blocks.extend([((16, 16), NONE); 2]);
        let mut rig = Rig::new(&blocks, PerPool::both(4), GrowthHold::WhilePlanning);
        rig.model.permit_growth(false);
        let set: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
        rig.drain(request(&set, &[], &[0, 1, 2, 3]), 1);
        let set: Vec<LightmapTarget> = (4..8).map(mandatory).collect();
        let plan = size_growth(&mut rig, &set, &[4]);
        assert!(plan.pools.lightmap.growth_sized.is_some());
        rig
    };
    let step = |rig: &mut Rig, set: &[LightmapTarget], remove: &[u32]| {
        rig.drain(request(set, remove, &[4]), 1);
        !rig.model.level_held()
    };
    let mut rig = sized();
    assert!(step(&mut rig, &[mandatory(8)], &[]));
    assert!(step(&mut rig, &[mandatory(9)], &[]), "the margin's edge");
    assert!(step(&mut rig, &[], &[8]) && step(&mut rig, &[], &[9]));
    assert!(step(&mut rig, &[mandatory(8), mandatory(9)], &[]));
    assert!(!step(&mut rig, &[mandatory(16)], &[]), "past it");

    let mut rig = sized();
    assert!(step(&mut rig, &[mandatory(16)], &[7]), "under a layer less");
    assert!(!step(&mut rig, &[], &[16]), "a whole layer less");
}

// A pair that was short leaves demand, less than a layer of it. Nothing needs
// the growth now, so its size drops, and a resize asked for takes its turn.
#[test]
fn a_size_no_target_needs_drops() {
    let blocks = [(FULL, NONE), (FULL, NONE), ((EDGE, 16), NONE)];
    let mut rig = Rig::new(&blocks, PerPool::both(2), GrowthHold::WhilePlanning);
    rig.model.permit_growth(false);
    rig.drain(request(&[mandatory(0), mandatory(1)], &[], &[0, 1]), 1);
    size_growth(&mut rig, &[mandatory(2)], &[2]);
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.size_change_open(), "its pair still wants room");
    rig.drain(request(&[], &[2], &[]), 1);
    assert!(!rig.model.size_change_open());
}

// A reset drops a growth sized or begun, and nothing of it reaches the new
// residency.
#[test]
fn a_reset_drops_a_sized_growth_and_a_begun_one() {
    for begun in [false, true] {
        let mut rig = full_pool(8, 4, false);
        rig.model.permit_growth(begun);
        size_growth(&mut rig, &[mandatory(4)], &[4]);
        assert_eq!(rig.model.growing(Lightmap).is_some(), begun);
        let targets = [mandatory(6)];
        let reset = DrainRequest {
            target_reset: Some(&targets),
            ready: &[6],
            ..DrainRequest::default()
        };
        rig.model.plan_drain_from_empty(reset);
        rig.model.abort_drain();
        assert!(
            rig.model.size_change_open(),
            "an aborted reset drops nothing"
        );
        let plan = rig.model.plan_drain_from_empty(reset);
        assert_eq!(plan.pools.lightmap.growth_dropped, begun);
        assert_eq!(plan.installed, vec![6]);
        assert!(!rig.model.size_change_open() && !rig.model.level_held());
        assert_eq!(rig.model.pool(Lightmap).layers(), 4);
        assert_eq!(rig.model.swap_wait().drains, 0);
    }
}
