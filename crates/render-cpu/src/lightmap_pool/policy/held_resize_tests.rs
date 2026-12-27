// What holds a level through a pool's size change: a growth sized apart from its beginning, a planned resize, and a change of hold under either.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::Lightmap;
use postretro_level_loader::LightmapTarget;

use super::shrink_fixtures::{HOLDS, finish, lay_out, sparse};
use super::unheld_growth_fixtures::*;
use super::*;

/// The holds that last to the swap.
const TO_THE_SWAP: [GrowthHold; 2] = [GrowthHold::ThroughSwap, GrowthHold::OnceBegun];

/// Drain empty batches, each landing one drain's jobs, until the hold ends:
/// each generation arrives as it is asked for, no drain evicts, uploads or
/// copies anything twice, and `resize` says whose hold it is. Returns the last
/// drain's plan.
fn hold_to_the_swap(rig: &mut Rig, resize: bool) -> DrainPlan {
    for _ in 0..64 {
        assert!(rig.model.level_held());
        assert_eq!(rig.model.held_for_resize(), resize);
        assert!(!rig.model.growth_waits());
        for kind in PoolKind::ALL {
            let shrink = rig.model.shrink_snapshot().progress();
            let arrives = match rig.model.shrinking(kind).and(shrink) {
                Some((arrived, ..)) => !arrived,
                None => {
                    rig.model.growing(kind).is_some() && rig.model.growth_layers_asked(kind) == 0
                }
            };
            if arrives {
                rig.model.generation_arrived(kind);
            }
        }
        let plan = rig.drain(DrainRequest::default(), 1).clone();
        assert!(plan.uploads.is_empty() && plan.evicted.is_empty());
        for kind in PoolKind::ALL {
            assert!(plan.pools[kind].second_writes.is_empty());
        }
        if !rig.model.level_held() {
            return plan;
        }
    }
    panic!("the hold ends");
}

// A sized growth is refused permission to start. The drain its size lands in
// ends the hold, and for as long as it waits nothing holds the level: what fits
// installs, the size is reused, and the wait counts. Permitted, it begins in
// the next drain, which holds the level to its swap and ends the count.
#[test]
fn a_growth_made_to_wait_holds_nothing_and_once_begun_holds_to_its_swap() {
    let mut rig = full_pool_held(8, 4, true, GrowthHold::OnceBegun);
    rig.model.permit_growth(false);
    let plan = size_growth(&mut rig, &[mandatory(4), mandatory(5)], &[4, 5]);
    let growth = plan.pools.lightmap.growth_sized;
    assert!(growth.is_some() && plan.pools.lightmap.growth_request.is_none());
    assert!(rig.model.growth_waits() && !rig.model.level_held());

    let plans = rig.model.plan_counts();
    for drain in 1..=30 {
        let ready: &[u32] = if drain == 1 { &[4, 5] } else { &[5] };
        let plan = rig.drain(request(&[], &[], ready), 1);
        assert_eq!(plan.installed, ready[..ready.len() - 1], "what fits");
        assert!(plan.awaiting_swap.contains(&5));
        assert!(rig.model.growth_waits() && !rig.model.level_held());
        assert_eq!(rig.model.swap_wait().drains, drain);
    }
    assert_eq!(rig.model.plan_counts(), plans, "the size stands");
    assert_eq!(rig.model.pool(Lightmap).texture_allocations(), 1);

    rig.model.permit_growth(true);
    let plan = rig.drain(request(&[], &[], &[5]), 1);
    assert_eq!(plan.pools.lightmap.growth_request, growth);
    assert_eq!(plan.deferred, vec![5]);
    let wait = rig.model.swap_wait();
    assert_eq!((wait.drains, wait.longest), (0, 30), "the hold's from here");
    let plan = hold_to_the_swap(&mut rig, false);
    assert!(plan.report.lightmap.grew);
    assert_eq!(rig.model.plan_counts(), plans);
    assert_eq!(rig.drain(request(&[], &[], &[5]), 1).installed, vec![5]);
    land_all(&mut rig);
    assert_eq!((rig.reached.swaps, rig.reached.second_writes), (1, 0));
}

// The permit is for the size it was given on. Demand past that drops the size,
// and the larger one waits to be permitted itself; begun, it leaves no permit
// for the next either. A permit with nothing sized permits nothing.
#[test]
fn a_permit_for_a_sized_growth_covers_no_later_one() {
    let mut rig = full_pool_held(24, 4, false, GrowthHold::OnceBegun);
    rig.model.permit_sized_growths();
    let begun = |plan: &DrainPlan| plan.pools.lightmap.growth_request;
    let plan = size_growth(&mut rig, &[mandatory(4)], &[4]);
    let small = plan.pools.lightmap.growth_sized.expect("sized");
    assert_eq!(begun(&plan), None, "nothing was sized to permit");

    rig.model.permit_sized_growths();
    let wider: Vec<_> = (4..10).map(mandatory).collect();
    let plan = size_growth(&mut rig, &wider, &[4]);
    let large = plan.pools.lightmap.growth_sized.expect("sized anew");
    assert!(large.to_layers > small.to_layers);
    assert_eq!(begun(&plan), None);
    assert!(rig.model.growth_waits(), "it was permitted for the smaller");

    rig.model.permit_sized_growths();
    let plan = rig.drain(request(&[], &[], &[4]), 1).clone();
    assert_eq!(begun(&plan), Some(large));
    hold_to_the_swap(&mut rig, false);
    rig.model.release_retirement(Lightmap);
    let widest: Vec<_> = (4..18).map(mandatory).collect();
    let rest: Vec<u32> = (4..18)
        .filter(|&block| !rig.model.is_resident(block))
        .collect();
    let plan = size_growth(&mut rig, &widest, &rest);
    assert!(plan.pools.lightmap.growth_sized.is_some());
    assert!(begun(&plan).is_none() && rig.model.growth_waits());
}

// Permitted throughout, a growth asks for its generation in the drain its size
// lands in, and one hold covers the plan and the copy, as a level alone's does.
#[test]
fn a_growth_never_made_to_wait_has_one_hold() {
    let mut rig = full_pool_held(8, 4, false, GrowthHold::OnceBegun);
    let plan = size_growth(&mut rig, &[mandatory(4)], &[4]);
    assert_eq!(
        plan.pools.lightmap.growth_request,
        plan.pools.lightmap.growth_sized
    );
    hold_to_the_swap(&mut rig, false);
    assert_eq!(rig.model.swap_wait(), SwapWait::default());
    assert_eq!(rig.drain(request(&[], &[], &[4]), 1).installed, vec![4]);
    land_all(&mut rig);
}

// One plan repacks the mask pool and sizes the lightmap pool's growth.
// Every slice of the repack lands before the growth's generation is asked for.
// Permitted, the level holds through both without a break; made to wait, the
// growth holds nothing once the repack is down. The pair installs, whole, once
// both have landed.
#[test]
fn a_repacks_slices_land_before_the_other_pools_generation_is_asked_for() {
    for permitted in [true, false] {
        let mut rig = one_pool_repacks_and_the_other_grows(GrowthHold::OnceBegun);
        rig.model.permit_growth(permitted);
        rig.drain(request(&[mandatory(2)], &[0], &[2]), 1);
        assert!(rig.run_chain());
        let plan = rig.drain(DrainRequest::default(), 1);
        assert!(plan.pools.mask.repack.is_some());
        let growth = plan.pools.lightmap.growth_sized;
        assert!(growth.is_some() && plan.pools.lightmap.growth_request.is_none());
        // The slices stay out a while: the growth waits for the last to land.
        for _ in 0..8 {
            let plan = rig.drain(DrainRequest::default(), 0);
            assert_eq!(plan.pools.lightmap.growth_request, None);
            assert!(rig.model.level_held() && !rig.model.held_for_resize());
            assert!(!rig.model.growth_waits(), "the repack holds it");
        }
        while rig.model.growing(Lightmap).is_none() && rig.model.level_held() {
            assert!(rig.jobs_out(), "a slice is still out");
            rig.drain(DrainRequest::default(), 1);
        }
        assert!(rig.reached.repack_copies > 1, "the repack took slices");
        assert_eq!(rig.model.level_held(), permitted);
        assert_eq!(rig.model.growth_waits(), !permitted);
        if !permitted {
            for _ in 0..3 {
                let plan = rig.drain(request(&[], &[], &[2]), 1);
                assert_eq!(plan.awaiting_swap, vec![2]);
                assert!(plan.pools.mask.copies.is_empty() && !rig.model.level_held());
            }
            rig.model.permit_growth(true);
            rig.drain(request(&[], &[], &[2]), 1);
        }
        assert_eq!(rig.model.plan().pools.lightmap.growth_request, growth);
        assert!(rig.model.plane_placement(2, 0).is_none(), "it lands whole");
        hold_to_the_swap(&mut rig, false);
        assert_eq!(rig.drain(request(&[], &[], &[2]), 0).installed, vec![2]);
        land_all(&mut rig);
    }
}

// A planned resize holds from its first drain, a shrink's the one that asks for
// its layout, to its swap. One the caller refuses, or behind a generation that
// still retires, holds nothing. A regrow reports no growth: no demand outgrew
// the pool.
#[test]
fn a_planned_resize_holds_from_its_first_drain_and_waiting_holds_nothing() {
    for hold in TO_THE_SWAP {
        let mut rig = sparse(hold);
        let waits = |rig: &mut Rig| {
            for _ in 0..3 {
                rig.drain(DrainRequest::default(), 1);
                assert!(!rig.model.level_held() && !rig.model.held_for_resize());
                assert!(!rig.model.size_change_open() && !rig.model.plan_out());
            }
        };
        rig.model.permit_resize(false);
        rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
        waits(&mut rig);
        rig.model.permit_resize(true);
        rig.drain(DrainRequest::default(), 1);
        assert!(rig.model.level_held() && rig.model.held_for_resize());
        assert!(rig.run_chain(), "for its layout");
        let plan = hold_to_the_swap(&mut rig, true);
        assert!(plan.pools.lightmap.generation_shrunk);
        assert_eq!(rig.model.live_layers(Lightmap), 2);

        rig.model.ask_resize(Lightmap, PoolResize::Regrow(4));
        waits(&mut rig);
        rig.model.release_retirement(Lightmap);
        let plan = rig.drain(DrainRequest::default(), 1);
        assert!(plan.pools.lightmap.growth_request.is_some());
        let plan = hold_to_the_swap(&mut rig, true);
        let pool = &plan.pools.lightmap;
        assert!(pool.generation_live && pool.regrew);
        assert!(!plan.report.lightmap.grew && plan.report.lightmap.layers == 4);
        // Its ask is done where the generation went live, as a shrink's is,
        // with the old one still retiring.
        assert_eq!(rig.model.asked_resize(Lightmap), None);
        waits(&mut rig);
        assert_eq!(rig.reached.shrink_second_writes, 0);
    }
}

// A layout that does not fit ends its hold in the drain it lands in, and
// nothing plans or holds after it.
#[test]
fn a_misfit_ends_its_hold_in_the_drain_it_lands() {
    for hold in TO_THE_SWAP {
        let mut rig = sparse(hold);
        rig.drain(request(&[mandatory(4)], &[], &[4]), 1);
        let plan = lay_out(&mut rig, Lightmap, 2);
        assert!(plan.pools.lightmap.shrink_misfit && plan.evicted.is_empty());
        let plans = rig.model.plan_counts();
        for _ in 0..4 {
            assert!(!rig.model.level_held() && !rig.model.held_for_resize());
            rig.drain(DrainRequest::default(), 1);
        }
        assert_eq!(rig.model.plan_counts(), plans);
    }
}

// The hold changes while a growth is open: it finishes as it began, and the
// next takes the new one. So does a growth sized and waiting when its level is
// alone again, once permitted.
#[test]
fn a_growth_open_when_its_levels_hold_changes_finishes_as_it_began() {
    let later: Vec<LightmapTarget> = (6..12).map(mandatory).collect();
    // Alone, then beside another, with the plan out and with the copy begun.
    for begun in [false, true] {
        let mut rig = full_pool_held(12, 4, false, GrowthHold::ThroughSwap);
        rig.drain(request(&[mandatory(4)], &[], &[4]), 1);
        if begun {
            assert!(rig.run_chain());
            rig.drain(DrainRequest::default(), 1);
            assert!(rig.model.growing(Lightmap).is_some());
        }
        rig.model.hold_growth(GrowthHold::OnceBegun);
        rig.model.permit_growth(false);
        assert_eq!(rig.model.growth_hold(), GrowthHold::ThroughSwap);
        rig.run_chain();
        let plan = hold_to_the_swap(&mut rig, false);
        assert!(plan.report.lightmap.grew, "the refusal came too late");
        rig.model.release_retirement(Lightmap);
        rig.drain(request(&[], &[], &[4]), 1);
        assert_eq!(rig.model.growth_hold(), GrowthHold::OnceBegun);
        size_growth(&mut rig, &later, &[6, 7, 8, 9, 10, 11]);
        assert!(rig.model.growth_waits(), "the next one asks");
    }

    // Beside another, then alone.
    let mut rig = full_pool_held(8, 4, false, GrowthHold::OnceBegun);
    rig.model.permit_growth(false);
    size_growth(&mut rig, &[mandatory(4)], &[4]);
    rig.model.hold_growth(GrowthHold::ThroughSwap);
    rig.drain(request(&[], &[], &[4]), 1);
    assert!(rig.model.growth_waits());
    assert_eq!(rig.model.growth_hold(), GrowthHold::OnceBegun);
    rig.model.permit_growth(true);
    rig.drain(request(&[], &[], &[4]), 1);
    hold_to_the_swap(&mut rig, false);
    rig.drain(request(&[], &[], &[4]), 1);
    assert_eq!(rig.model.growth_hold(), GrowthHold::ThroughSwap);
    land_all(&mut rig);
}

// So does a shrink, its layout out on the worker when the hold changes: held to
// its swap though the level would now install beside the copy, and the other way
// round.
#[test]
fn a_shrink_open_when_its_levels_hold_changes_finishes_as_it_began() {
    let mut rig = sparse(GrowthHold::OnceBegun);
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
    rig.drain(DrainRequest::default(), 1);
    rig.model.hold_growth(GrowthHold::WhilePlanning);
    assert!(rig.run_chain());
    hold_to_the_swap(&mut rig, true);
    rig.model.release_retirement(Lightmap);
    rig.drain(DrainRequest::default(), 1);
    assert_eq!(rig.model.growth_hold(), GrowthHold::WhilePlanning);

    rig.model.ask_resize(Lightmap, PoolResize::Regrow(4));
    rig.drain(DrainRequest::default(), 1);
    rig.model.hold_growth(GrowthHold::OnceBegun);
    assert!(rig.model.growing(Lightmap).is_some() && !rig.model.level_held());
    finish(&mut rig);
    rig.drain(DrainRequest::default(), 1);
    assert_eq!(rig.model.growth_hold(), GrowthHold::OnceBegun);
}

/// Twelve whole-layer blocks, 0 and 1 mandatory and the rest band, each a
/// metre farther than the last, in a pool that is asked to keep three; four
/// leave a drain. The layout is offered.
fn nine_blocks_left_out(hold: GrowthHold) -> Rig {
    let mut rig = Rig::new(&[(FULL, NONE); 12], PerPool::both(12), hold);
    rig.model.set_shrink_evictions_per_drain(4);
    let set: Vec<LightmapTarget> = (0..12)
        .map(|block| match block {
            0 | 1 => mandatory(block),
            _ => band(block, block),
        })
        .collect();
    let ready: Vec<u32> = (0..12).collect();
    assert_eq!(rig.drain(request(&set, &[], &ready), 0).installed, ready);
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(3));
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.plan_out() && rig.run_chain());
    rig
}

fn evicted(plan: &DrainPlan) -> Vec<u32> {
    let mut blocks: Vec<u32> = plan
        .evicted
        .iter()
        .map(|eviction| {
            assert_eq!(eviction.reason, EvictionReason::Pressure);
            eviction.block
        })
        .collect();
    blocks.sort_unstable();
    blocks
}

// The blocks a layout leaves out go a fixed number a drain, the farthest first,
// under the hold. The layout applies, and its generation is asked for, only in
// the drain that evicts the last of them. An aborted drain evicts nothing.
#[test]
fn a_layouts_evictions_spread_over_the_drains_ahead_of_its_first_copy() {
    for hold in HOLDS {
        let mut rig = nine_blocks_left_out(hold);
        for blocks in [vec![8, 9, 10, 11], vec![4, 5, 6, 7], vec![3]] {
            let last = blocks == [3];
            for aborts in [true, false] {
                rig.plan(DrainRequest::default(), 1);
                let plan = rig.model.plan();
                assert_eq!(evicted(plan), blocks);
                assert_eq!(plan.pools.lightmap.shrink_request.is_some(), last);
                let unheld = last && hold == GrowthHold::WhilePlanning;
                assert_eq!(rig.model.held_for_resize(), !unheld);
                match aborts {
                    true => rig.abort(),
                    false => {
                        rig.send();
                    }
                }
            }
            assert_eq!(rig.model.live_layers(Lightmap), 12, "it is unapplied");
        }
        rig.model.generation_arrived(Lightmap);
        finish(&mut rig);
        assert_eq!(rig.model.live_layers(Lightmap), 3);
        let resident: Vec<u32> = (0..12).filter(|&b| rig.model.is_resident(b)).collect();
        assert_eq!(resident, vec![0, 1, 2], "the nearest band block stays");
    }
}

// Taken back or refused part-way, no more leave, the hold ends, and nothing of
// the layout applies. The blocks gone already come back as any band pair does.
#[test]
fn a_shrink_withdrawn_part_way_through_its_evictions_keeps_the_rest() {
    let undo: [fn(&mut LightmapPoolModel); 2] = [
        |model| assert!(model.withdraw_resize(Lightmap)),
        |model| model.permit_resize(false),
    ];
    for undo in undo {
        let mut rig = nine_blocks_left_out(GrowthHold::OnceBegun);
        rig.drain(DrainRequest::default(), 1);
        undo(&mut rig.model);
        let plan = rig.drain(DrainRequest::default(), 1);
        assert!(plan.evicted.is_empty() && plan.pools.lightmap.shrink_request.is_none());
        assert!(!rig.model.level_held() && !rig.model.size_change_open());
        assert_eq!(rig.model.live_layers(Lightmap), 12);
        assert!((0..8).all(|block| rig.model.is_resident(block)));
        let plan = rig.drain(request(&[], &[], &[9, 11]), 1);
        assert_eq!(plan.installed, vec![9, 11]);
        land_all(&mut rig);
    }
}

// A new generation of the level part-way through lets the layout go. The ask
// stands, and is laid out anew for what is resident then.
#[test]
fn a_reset_part_way_through_a_layouts_evictions_lets_it_go() {
    let mut rig = nine_blocks_left_out(GrowthHold::OnceBegun);
    rig.drain(DrainRequest::default(), 1);
    let targets = [mandatory(5)];
    let reset = DrainRequest {
        target_reset: Some(&targets),
        ready: &[5],
        ..DrainRequest::default()
    };
    rig.plan_reset(reset, 1);
    rig.abort();
    assert_eq!(rig.plan_reset(reset, 0).installed, vec![5]);
    rig.send_reset();
    assert!(!rig.model.level_held() && !rig.model.size_change_open());
    let ask = Some(PoolResize::Shrink(3));
    assert_eq!(rig.model.asked_resize(Lightmap), ask);
    // Entries of the old residency clear first.
    for _ in 0..3 {
        rig.drain(DrainRequest::default(), 1);
    }
    assert!(rig.run_chain(), "it is laid out anew");
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.evicted.is_empty() && plan.pools.lightmap.shrink_request.is_some());
    rig.model.generation_arrived(Lightmap);
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 3);
}

// Untold, a drain evicts as many as the budget was sized for, and the drain
// that takes the last of a round number lands the layout too.
#[test]
fn a_drain_evicts_no_more_blocks_than_its_budget_was_sized_for() {
    const BLOCKS: u32 = 2 * SHRINK_EVICTIONS_PER_DRAIN as u32;
    let mut blocks = vec![((4, 4), NONE); BLOCKS as usize];
    blocks.push((FULL, NONE));
    let mut rig = Rig::new(&blocks, PerPool::both(2), GrowthHold::OnceBegun);
    let mut set: Vec<LightmapTarget> = (0..BLOCKS).map(|block| band(block, 1)).collect();
    set.push(mandatory(BLOCKS));
    let ready: Vec<u32> = (0..=BLOCKS).collect();
    let plan = rig.drain(request(&set, &[], &ready), 0);
    assert_eq!(plan.installed.len(), ready.len());
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(1));
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.run_chain());
    for begins in [false, true] {
        let plan = rig.drain(DrainRequest::default(), 1);
        assert_eq!(plan.evicted.len(), SHRINK_EVICTIONS_PER_DRAIN);
        assert_eq!(plan.pools.lightmap.shrink_request.is_some(), begins);
    }
    rig.model.generation_arrived(Lightmap);
    finish(&mut rig);
    assert_eq!(rig.model.resident_blocks(), [BLOCKS]);
}
