// A growth sized apart from its beginning: what stands while it waits, what drops it, and that it never meets a repack.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::{Lightmap, Mask};
use postretro_level_loader::LightmapTarget;

use super::sized_growth_fixtures::*;
use super::*;

fn full_pool(blocks: usize, layers: u32, band_last: bool) -> Rig {
    full_pool_held(blocks, layers, band_last, GrowthHold::OnceBegun)
}

// The size comes back and the start is not permitted. That drain creates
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

// A sized growth waits many drains, its pair asking again in each. The
// ask reuses the size: no plan, no hold and no second report of a size, and a
// band pair installs on a drain between. A changed demand sizes it anew.
#[test]
fn a_waiting_growth_reuses_its_size_until_demand_changes() {
    // Block 6 is small, and block 0 leaves a corner of its layer free.
    let mut blocks = vec![(FULL, NONE); 6];
    blocks[0] = ((EDGE, EDGE - 16), NONE);
    blocks.push(((16, 16), NONE));
    let mut rig = Rig::new(&blocks, PerPool::both(2), GrowthHold::OnceBegun);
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

// The lightmap pool's growth is sized and made to wait, and a pair needs the
// mask pool repacked. It waits too, a counted miss, and opens no hold; the
// repack is planned once the growth, permitted, has swapped.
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
    let mut rig = Rig::new(&blocks, layers, GrowthHold::OnceBegun);
    rig.model.permit_growth(false);
    let set = [mandatory(0), mandatory(1), mandatory(3), mandatory(4)];
    rig.drain(request(&set, &[], &[0, 1, 3, 4]), 0);
    size_growth(&mut rig, &[mandatory(5)], &[5]);
    assert!(rig.model.growth_waits());

    let plans = rig.model.plan_counts();
    for _ in 0..3 {
        let plan = rig.drain(request(&[mandatory(2)], &[0], &[2, 5]), 1);
        assert_eq!(plan.awaiting_swap, vec![2, 5]);
        assert!(!rig.model.level_held(), "the waiting repack opens no hold");
    }
    rig.model.permit_growth(true);
    rig.drain(request(&[], &[], &[2, 5]), 1);
    rig.model.generation_arrived(Lightmap);
    rig.drain_hold();
    assert_eq!(rig.reached.swaps, 1);
    assert_eq!(rig.model.plan_counts(), plans, "and asks for no plan");

    rig.drain(request(&[], &[], &[2, 5]), 1);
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

// A generation given up drops in the next drain, which ends its hold; the pool
// keeps its live layers, and its pairs go on missing without another.
#[test]
fn a_generation_given_up_ends_its_hold_and_opens_no_other() {
    let mut rig = full_pool(8, 4, false);
    size_growth(&mut rig, &[mandatory(4)], &[4]);
    rig.model.abandon_generation(Lightmap);
    rig.plan(DrainRequest::default(), 1);
    rig.abort();
    assert!(
        rig.model.growing(Lightmap).is_some() && rig.model.level_held(),
        "an aborted drain drops nothing"
    );
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.pools.lightmap.growth_dropped);
    for _ in 0..3 {
        assert!(rig.model.growing(Lightmap).is_none() && !rig.model.level_held());
        assert!(rig.model.growth_abandoned(Lightmap));
        assert_eq!(rig.model.pool(Lightmap).layers(), 4);
        let plan = rig.drain(request(&[], &[], &[4]), 1);
        assert_eq!(plan.deferred, vec![4]);
        assert!(plan.awaiting_swap.is_empty(), "no swap is coming");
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
    rig.drain(DrainRequest::default(), 1);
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
    rig.drain(DrainRequest::default(), 1);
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
        let mut rig = Rig::new(&blocks, PerPool::both(4), GrowthHold::OnceBegun);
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
    let mut rig = Rig::new(&blocks, PerPool::both(2), GrowthHold::OnceBegun);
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
