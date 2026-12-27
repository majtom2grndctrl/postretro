// What a pool's planned shrink or regrow waits for, what waits for it, and what a layout that does not fit leaves.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::Lightmap;

use super::shrink_fixtures::*;
use super::unheld_growth_fixtures::*;
use super::*;

// A need no smaller generation has room for arises mid-shrink: the pair is a
// counted miss that opens no hold, the shrink finishes, and the growth takes
// its turn once the old generation is gone.
#[test]
fn a_growth_needed_mid_shrink_waits_for_its_swap_then_takes_its_turn() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    rig.model.set_repack_copies_per_drain(1);
    begin(&mut rig, Lightmap, 2);
    let plans = rig.model.plan_counts();
    let set = [mandatory(8)];
    for drain in 1..=4 {
        let plan = rig.drain(request(&set, &[], &[8]), 1);
        assert_eq!(plan.awaiting_swap, vec![8]);
        assert!(plan.pools.lightmap.shrink_slice.is_some());
        assert!(!rig.model.level_held() && rig.model.growing(Lightmap).is_none());
        assert_eq!(rig.model.swap_wait().drains, drain);
    }
    assert_eq!(rig.model.plan_counts(), plans, "and asks for no plan");
    rig.land(1);
    assert_eq!(rig.model.live_layers(Lightmap), 2);
    rig.model.release_retirement(Lightmap);
    rig.drain(request(&[], &[], &[8]), 1);
    rig.drain_hold();
    let growth = rig.model.growing(Lightmap).expect("the growth's turn");
    assert_eq!(growth.from_layers, 2);
    finish(&mut rig);
    assert_eq!(rig.drain(request(&[], &[], &[8]), 1).installed, vec![8]);
    assert!(
        rig.model.live_layers(Lightmap) > 2,
        "no ask left to undo it"
    );
}

// The mandatory residents do not fit the layers asked for. The pool stays as it
// was and installs what fits, and no plan or hold follows, whatever leaves the
// band, until demanded texels fall below what they were. Then one plan does,
// and the shrink begins.
#[test]
fn a_layout_that_does_not_fit_waits_for_demand_to_fall() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    rig.drain(request(&[mandatory(4), band(5, 3)], &[], &[4, 5]), 1);
    assert!(rig.model.shrink_may_fit(Lightmap), "none has failed");
    let plan = lay_out(&mut rig, Lightmap, 2);
    assert!(plan.pools.lightmap.shrink_misfit && plan.pools.lightmap.shrink_request.is_none());
    assert!(plan.evicted.is_empty() && !rig.model.level_held());
    assert!(rig.model.shrink_may_fit(PoolKind::Mask), "the other pool's");
    assert_eq!(rig.model.live_layers(Lightmap), 4);
    let plans = rig.model.plan_counts();
    let still = |rig: &mut Rig, request: DrainRequest<'_>| {
        rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
        let plan = rig.drain(request, 1).clone();
        assert_eq!(rig.model.plan_counts(), plans);
        assert!(!rig.model.level_held());
        assert!(!rig.model.shrink_may_fit(Lightmap));
        plan
    };
    // A band block leaves, demand is unchanged for many drains, then rises.
    still(&mut rig, request(&[], &[5], &[]));
    for _ in 0..20 {
        still(&mut rig, DrainRequest::default());
    }
    let plan = still(&mut rig, request(&[mandatory(5)], &[], &[5]));
    assert_eq!(plan.installed, vec![5], "what fits installs");
    // A block leaves demand: it is what it was at the failure, no less.
    still(&mut rig, request(&[], &[5], &[]));

    rig.drain(request(&[], &[4], &[]), 1);
    assert!(rig.model.shrink_may_fit(Lightmap));
    assert!(rig.model.level_held(), "demand fell: one more plan");
    assert!(rig.run_chain());
    rig.drain(DrainRequest::default(), 1);
    let after = rig.model.plan_counts();
    assert_eq!(after.requested, plans.requested + 1);
    assert!(rig.model.shrinking(Lightmap).is_some());
    rig.model.generation_arrived(Lightmap);
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 2);
}

// More layers than the ones that did not fit is another question.
#[test]
fn a_misfit_holds_back_only_as_few_layers() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    lay_out(&mut rig, Lightmap, 1);
    let plans = rig.model.plan_counts();
    rig.drain(DrainRequest::default(), 1);
    assert_eq!(rig.model.plan_counts(), plans);
    assert!(!rig.model.level_held());
    begin(&mut rig, Lightmap, 2);
    finish(&mut rig);
}

// A pair needs the mask pool repacked while the lightmap pool's shrink copies:
// it waits, a counted miss, and opens no hold. The repack plans once the swap
// has landed.
#[test]
fn a_repack_waits_unheld_for_the_other_pools_shrink() {
    let mut rig = mask_pool_due_a_repack();
    begin(&mut rig, Lightmap, 3);
    let plans = rig.model.plan_counts();
    let mut slices = 0;
    while rig.model.shrinking(Lightmap).is_some() {
        rig.drain(request(&[mandatory(2)], &[0], &[2]), 1);
        if !rig.model.level_held() {
            assert_eq!(plan_awaiting(&rig), vec![2]);
            assert_eq!(rig.model.plan_counts(), plans);
        }
        slices += 1;
        assert!(slices < 16, "the shrink ends");
    }
    assert!(slices > 3 && rig.model.level_held(), "now the repack plans");
    rig.drain_hold();
    assert!(rig.reached.repack_copies > 0);
    assert_eq!(rig.drain(request(&[], &[], &[2]), 1).installed, vec![2]);
}

fn plan_awaiting(rig: &Rig) -> Vec<u32> {
    rig.model.plan().awaiting_swap.clone()
}

// The other way round: a shrink asked for while a repack's slices are out
// opens no hold and plans nothing until the last has landed.
#[test]
fn a_shrink_waits_for_the_other_pools_repack() {
    let mut rig = mask_pool_due_a_repack();
    rig.drain(request(&[mandatory(2)], &[0], &[2]), 1);
    assert!(rig.run_chain());
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.pools.mask.repack.is_some());
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(3));
    let plans = rig.model.plan_counts();
    while rig.model.level_held() {
        rig.drain(DrainRequest::default(), 1);
        assert_eq!(rig.model.plan_counts(), plans);
        assert!(rig.model.shrinking(Lightmap).is_none() && !rig.model.plan_out());
    }
    let plan = rig.drain(request(&[], &[], &[2]), 1);
    assert_eq!(plan.installed, vec![2]);
    assert!(rig.model.plan_out(), "the shrink's turn");
}

// A shrink waits its turn: behind a growth a pair needs, sized or copying, a
// generation still retiring, and a caller that refuses it.
#[test]
fn a_shrink_begins_only_with_nothing_ahead_of_it() {
    let mut blocks = vec![(FULL, NONE); 4];
    blocks.push((FULL, NONE));
    let set = [mandatory(0), band(1, 1)];
    let mut rig = rig(&blocks, 2, &set, GrowthHold::WhilePlanning);
    rig.model.permit_growth(false);
    rig.drain(request(&[mandatory(1), mandatory(2)], &[], &[2]), 1);
    assert!(rig.run_chain());
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.sized_growths().lightmap.is_some());
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(1));
    let plans = rig.model.plan_counts();
    let waits = |rig: &mut Rig| {
        rig.drain(request(&[], &[], &[2]), 1);
        assert_eq!(rig.model.plan_counts(), plans, "it asks for no layout");
        assert!(rig.model.shrinking(Lightmap).is_none() && !rig.model.plan_out());
    };
    waits(&mut rig);
    rig.model.permit_growth(true);
    waits(&mut rig);
    rig.model.generation_arrived(Lightmap);
    while !rig.model.retiring(Lightmap) {
        waits(&mut rig);
    }
    waits(&mut rig);
    rig.drain(request(&[], &[0, 1], &[]), 1);
    assert!(!rig.model.plan_out(), "behind the retiring generation");
    rig.model.release_retirement(Lightmap);
    rig.model.permit_resize(false);
    waits(&mut rig);
    rig.model.permit_resize(true);
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.plan_out(), "nothing is ahead of it");
    assert!(rig.run_chain());
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.shrinking(Lightmap).is_some());
}

// An ask is taken back while it waits and while the worker lays it out, and
// nothing of it begins. So is one refused, or replaced, by its landing. Once
// begun it is not.
#[test]
fn a_shrink_is_withdrawn_until_it_begins() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    rig.model.permit_resize(false);
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.withdraw_resize(Lightmap));
    rig.model.permit_resize(true);
    rig.drain(DrainRequest::default(), 1);
    assert!(!rig.model.plan_out() && rig.model.asked_resize(Lightmap).is_none());

    let undo: [fn(&mut LightmapPoolModel); 3] = [
        |model| assert!(model.withdraw_resize(Lightmap)),
        |model| model.permit_resize(false),
        |model| model.ask_resize(Lightmap, PoolResize::Shrink(3)),
    ];
    for undo in undo {
        rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
        rig.drain(DrainRequest::default(), 1);
        undo(&mut rig.model);
        assert!(rig.run_chain());
        let plan = rig.drain(DrainRequest::default(), 1);
        assert_eq!(plan.pools.lightmap.shrink_request, None);
        assert!(!plan.pools.lightmap.shrink_misfit && plan.evicted.is_empty());
        assert!(!rig.model.level_held() && rig.model.shrinking(Lightmap).is_none());
        assert!(rig.model.withdraw_resize(Lightmap));
        rig.model.permit_resize(true);
    }

    begin(&mut rig, Lightmap, 2);
    assert!(!rig.model.withdraw_resize(Lightmap), "it finishes");
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 2);
    assert!(rig.model.withdraw_resize(Lightmap), "nothing is asked");
}

// A target that found no room before the shrink, nor beside it, takes the
// layer its swap leaves whole, with no pair of its own ready and nothing else
// freed.
#[test]
fn a_target_without_room_tries_again_after_the_swap() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    rig.drain(request(&[mandatory(8)], &[], &[]), 1);
    let held = |rig: &Rig| rig.model.pools.lightmap.room.slot(8).is_some();
    lay_out(&mut rig, Lightmap, 3);
    let next = rig.model.resize.next_of(Lightmap).unwrap();
    let stamp = next.roomless.tried_stamp(8);
    assert!(stamp.is_some(), "the worker sorted it with the rest");
    rig.model.generation_arrived(Lightmap);
    rig.drain(DrainRequest::default(), 1);
    assert!(!held(&rig) && rig.model.shrinking(Lightmap).is_some());
    rig.land(1);
    assert!(!held(&rig) && rig.model.live_layers(Lightmap) == 3);
    let plan = rig.drain(DrainRequest::default(), 1);
    assert_eq!(plan.pools.lightmap.room_reserved, vec![8]);
    assert!(held(&rig));
}

// A frame-thread repack of one pool goes out in the drain that would begin the
// other's regrow. The regrow waits for its copies to land.
#[test]
fn a_regrow_begins_after_a_repack_of_its_own_drain() {
    let mut rig = mask_pool_due_a_repack();
    rig.model.set_repack_copies_per_drain(256);
    rig.model.lose_plan_worker();
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(5));
    let plan = rig.drain(request(&[mandatory(2)], &[0], &[2]), 0);
    assert!(!plan.pools.mask.copies.is_empty());
    assert_eq!(plan.pools.lightmap.growth_request, None);
    while rig.model.growing(Lightmap).is_none() {
        rig.drain(DrainRequest::default(), 1);
    }
    finish(&mut rig);
}

// A hold's waiter seats, and a pair finds no room but by a repack, which waits a
// drain for the waiter's texels. A regrow asked for meanwhile goes behind it:
// ahead, the pair would miss until the regrow swaps.
#[test]
fn a_regrow_begins_after_the_repack_a_seated_waiter_put_off() {
    let mut rig = mask_pool_due_a_repack();
    rig.model.set_repack_copies_per_drain(256);
    rig.model.lose_plan_worker();
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(5));
    let plan = rig.drain(
        DrainRequest {
            waiters: &[6],
            ..request(&[mandatory(2), mandatory(6)], &[0], &[2, 6])
        },
        1,
    );
    assert_eq!((&plan.installed, &plan.deferred), (&vec![6], &vec![2]));
    assert_eq!(plan.pools.mask.repack, None, "put off");
    assert_eq!(plan.pools.lightmap.growth_request, None);
    let plan = rig.drain(request(&[], &[], &[2]), 1);
    assert_eq!(plan.installed, vec![2]);
    assert!(plan.pools.mask.repack.is_some());
    while rig.model.growing(Lightmap).is_none() {
        rig.drain(DrainRequest::default(), 1);
    }
    finish(&mut rig);
}

// A new generation's reset clears its last old entry in the very drain whose
// pairs found no room, and they wait for the next to grow the pool. A regrow
// asked for goes behind that growth.
#[test]
fn a_regrow_begins_after_the_growth_a_reset_put_off() {
    let mut rig = full_pool_held(4, 2, false, GrowthHold::OnceBegun);
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(5));
    let targets = [mandatory(1), mandatory(2), mandatory(3)];
    let reset = DrainRequest {
        target_reset: Some(&targets),
        ready: &[1, 2, 3],
        ..DrainRequest::default()
    };
    let plan = rig.plan_reset(reset, 0);
    assert_eq!(plan.deferred, vec![1, 2, 3]);
    assert_eq!(plan.pools.lightmap.growth_request, None);
    rig.send_reset();
    assert!(!rig.model.reset_spreading(), "it cleared them all");
    let plan = size_growth(&mut rig, &[], &[1, 2, 3]);
    assert!(plan.pools.lightmap.growth_sized.is_some());
    assert!(rig.model.growing(Lightmap).is_some() && !rig.model.regrows(Lightmap));
    finish(&mut rig);
}
