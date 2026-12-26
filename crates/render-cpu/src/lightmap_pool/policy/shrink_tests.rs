// A pool's planned shrink and regrow: what each waits for, holds and copies, and what a drop or an abort leaves.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::{Lightmap, Mask};
use postretro_level_loader::LightmapTarget;

use super::unheld_growth_fixtures::*;
use super::*;

const HALF: (u32, u32) = (EDGE, EDGE / 2);
const AB: [bool; 2] = [true, true];
pub(super) const HOLDS: [GrowthHold; 3] = [
    GrowthHold::WhilePlanning,
    GrowthHold::ThroughSwap,
    GrowthHold::OnceBegun,
];

/// `blocks` in pools of `layers`, those of `set` resident and landed.
fn rig(
    blocks: &[((u32, u32), [bool; 2])],
    layers: u32,
    set: &[LightmapTarget],
    hold: GrowthHold,
) -> Rig {
    let mut rig = Rig::new(blocks, PerPool::both(layers), hold);
    let ready: Vec<u32> = set.iter().map(|target| target.block).collect();
    let plan = rig.drain(request(set, &[], &ready), 0);
    assert_eq!(plan.installed.len(), ready.len());
    rig.land(1);
    rig
}

/// Ask for `kind`'s shrink and land its layout: two drains, held between.
/// Returns the landing drain's plan.
pub(super) fn lay_out(rig: &mut Rig, kind: PoolKind, layers: u32) -> DrainPlan {
    rig.model.ask_resize(kind, PoolResize::Shrink(layers));
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.level_held(), "the worker reads the pools");
    assert!(rig.run_chain(), "the drain asked for a layout");
    rig.drain(DrainRequest::default(), 1).clone()
}

/// [`lay_out`] a shrink that fits, its generation arrived.
fn begin(rig: &mut Rig, kind: PoolKind, layers: u32) {
    let plan = lay_out(rig, kind, layers);
    assert_eq!(plan.pools[kind].shrink_request, rig.model.shrinking(kind));
    assert!(rig.model.shrinking(kind).is_some(), "the layout fits");
    rig.model.generation_arrived(kind);
}

/// Empty drains, each landing one drain's jobs, until nothing is open.
pub(super) fn finish(rig: &mut Rig) {
    for _ in 0..64 {
        for kind in PoolKind::ALL {
            if rig.model.growing(kind).is_some() && rig.model.growth_layers_asked(kind) == 0 {
                rig.model.generation_arrived(kind);
            }
        }
        rig.drain(DrainRequest::default(), 1);
        if !rig.model.size_change_open() && !rig.model.level_held() {
            while rig.jobs_out() {
                rig.land(1);
            }
            return;
        }
    }
    panic!("the resize ends");
}

fn slice(plan: &DrainPlan, kind: PoolKind) -> &ShrinkSlice {
    plan.pools[kind].shrink_slice.as_ref().expect("a slice")
}

/// Four half-layer blocks, each alone in a layer of four.
pub(super) fn sparse(hold: GrowthHold) -> Rig {
    // Blocks 4..8 fill the other halves, then leave.
    let mut blocks = vec![(HALF, NONE); 8];
    blocks.extend([(FULL, NONE); 4]);
    let set: Vec<LightmapTarget> = (0..8).map(mandatory).collect();
    let mut rig = Rig::new(&blocks, PerPool::both(4), hold);
    for pair in [[0, 4], [1, 5], [2, 6], [3, 7]] {
        let set = pair.map(|block| set[block as usize]);
        rig.drain(request(&set, &[], &pair), 1);
    }
    rig.drain(request(&[], &[4, 5, 6, 7], &[]), 1);
    rig.land(1);
    let layers: Vec<u32> = (0..4)
        .map(|b| rig.model.placement(b).unwrap().layer)
        .collect();
    assert_eq!(layers, vec![0, 1, 2, 3]);
    rig
}

// The level is held while the layout is planned and no longer: blocks copy a
// repack's count a drain, and an install and an eviction go on beside them.
// No entry of a copied block changes until the swap, when all do. Held through
// its swap instead, the same shrink carries nothing until then.
#[test]
fn a_shrink_copies_beside_installs_and_changes_every_address_at_its_swap() {
    for hold in HOLDS {
        let unheld = hold == GrowthHold::WhilePlanning;
        let mut rig = sparse(hold);
        rig.model.set_repack_copies_per_drain(1);
        begin(&mut rig, Lightmap, 2);
        assert_eq!(rig.model.level_held(), !unheld);
        let before: Vec<_> = (0..4).map(|b| rig.model.table_entry(b)).collect();
        for copied in 1..=4 {
            let plan = rig.drain(DrainRequest::default(), 1);
            let slice = slice(plan, Lightmap);
            assert_eq!((slice.copies.len(), slice.swap), (1, copied == 4));
            assert!(plan.table_writes.is_empty() && plan.evicted.is_empty());
            assert_eq!(rig.model.level_held(), !unheld);
            let now: Vec<_> = (0..4).map(|b| rig.model.table_entry(b)).collect();
            assert_eq!(now, before, "the live table stands");
            assert_eq!(rig.model.live_layers(Lightmap), 4);
        }
        rig.land(1);
        assert_eq!(rig.model.live_layers(Lightmap), 2);
        assert_eq!(rig.model.pool(Lightmap).texture_allocations(), 2);
        assert!(rig.model.retiring(Lightmap) && !rig.model.retiring(Mask));
        assert_eq!(rig.model.asked_resize(Lightmap), None, "and is done with");
        let plan = rig.drain(DrainRequest::default(), 1);
        assert!(plan.pools.lightmap.generation_shrunk && !plan.report.lightmap.grew);
        assert_eq!(plan.report.lightmap.layers, 2);
        assert!(!rig.model.level_held() && rig.model.shrinking(Lightmap).is_none());
    }
}

// A pair installs mid-shrink once it has room in both generations, whether its
// batch lands before the swap or after, and an eviction leaves both.
#[test]
fn a_pair_and_an_eviction_mid_shrink_reach_both_generations() {
    for lands in [1, 0] {
        let mut rig = sparse(GrowthHold::WhilePlanning);
        rig.model.set_repack_copies_per_drain(4);
        begin(&mut rig, Lightmap, 2);
        // The last slice goes out with the first pair: block 0 gives up its
        // seat to neither it nor the queue.
        let plan = rig.drain(request(&[mandatory(4)], &[0], &[4]), lands);
        assert_eq!(plan.installed, vec![4]);
        assert_eq!(plan.pools.lightmap.second_writes.len(), 1);
        let entries: Vec<u32> = plan.next_table_writes.iter().map(|w| w.index).collect();
        assert_eq!(entries, vec![1, 5], "block 0's is blanked, 4's written");
        let slice = slice(plan, Lightmap);
        assert_eq!((slice.copies.len(), slice.swap), (3, true));
        // And one after it is asked for, block 1's seats going to block 5.
        let plan = rig.drain(request(&[mandatory(5)], &[1], &[5]), 0);
        assert_eq!(plan.installed, vec![5]);
        assert_eq!(plan.pools.lightmap.second_writes.len(), 1);
        assert!(plan.pools.lightmap.shrink_slice.is_none());
        while rig.jobs_out() {
            rig.land(1);
        }
        assert_eq!(rig.reached.shrink_swaps, 1);
        assert_eq!(rig.reached.shrink_second_writes_past_swap, 1);
        assert!(rig.model.is_resident(5) && !rig.model.is_resident(1));
    }
}

// A block evicted before its slice, its seats in both generations then taken
// by another pair: no slice copies it, and the later pair's texels stand.
#[test]
fn a_slice_passes_over_a_block_whose_seats_were_reused() {
    for slices_first in [true, false] {
        let mut rig = sparse(GrowthHold::WhilePlanning);
        rig.slices_first = slices_first;
        rig.model.set_repack_copies_per_drain(1);
        begin(&mut rig, Lightmap, 2);
        // The one whose seats a new pair looks at first, in both generations.
        let victim = 0;
        let seat = rig.model.pools.lightmap.slot(victim);
        let next = rig.model.resize.next_of(Lightmap).unwrap().slot(victim);
        rig.drain(request(&[mandatory(4)], &[victim], &[4]), 0);
        let at = |slot: Option<Slot>| slot.map(placement_of);
        assert_eq!(at(rig.model.pools.lightmap.slot(4)), at(seat));
        let taken = rig.model.resize.next_of(Lightmap).unwrap().slot(4);
        assert_eq!(at(taken), at(next), "it took the victim's seat in both");
        finish(&mut rig);
        assert_eq!(rig.reached.shrink_copies, 3);
        assert_eq!((rig.reached.passed_over, rig.reached.shrink_swaps), (1, 1));
        assert_eq!(rig.reached.reused_sources, 1);
        assert_eq!(rig.reached.reused_destinations, 1);
    }
}

// A pair installed before the generation arrives has no generation to write:
// the queue takes it, and a slice copies it. One given up the same way and
// back again is copied once.
#[test]
fn an_install_before_the_generation_arrives_is_copied_by_a_slice() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    lay_out(&mut rig, Lightmap, 2);
    let plan = rig.drain(request(&[mandatory(4)], &[0], &[4]), 1);
    assert_eq!(plan.installed, vec![4]);
    assert!(plan.pools.lightmap.second_writes.is_empty() && plan.next_table_writes.is_empty());
    rig.drain(request(&[mandatory(0)], &[1], &[0]), 1);
    assert_eq!(rig.reached.queued_installs, 2);
    rig.model.generation_arrived(Lightmap);
    let plan = rig.drain(DrainRequest::default(), 1);
    let slice = slice(plan, Lightmap);
    let entries: Vec<u32> = slice.entries.iter().map(|write| write.index - 1).collect();
    assert_eq!(slice.copies.len(), 4);
    for block in [0, 2, 3, 4] {
        let times = entries.iter().filter(|&&entry| entry == block).count();
        assert_eq!(times, 1, "block {block} in {entries:?}");
    }
    finish(&mut rig);
}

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

/// The mask pool holds blocks 0 and 1 around a gap that block 2 fits only once
/// repacked. The lightmap pool holds them and blocks 3 to 5, half layers.
fn mask_pool_due_a_repack() -> Rig {
    let blocks = [
        ((64, 24), A),
        ((64, 16), A),
        ((64, 40), A),
        (HALF, NONE),
        (HALF, NONE),
        (HALF, NONE),
    ];
    let layers = PerPool {
        lightmap: 4,
        mask: 1,
    };
    let mut rig = Rig::new(&blocks, layers, GrowthHold::WhilePlanning);
    rig.model.set_repack_copies_per_drain(1);
    let set = [0, 1, 3, 4, 5].map(mandatory);
    rig.drain(request(&set, &[], &[0, 1, 3, 4, 5]), 0);
    rig.land(1);
    rig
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

// Band blocks keep what is left, nearest lead first, each whole: one whose two
// planes do not both fit takes neither, and leaves both pools in the drain
// that lands the layout.
#[test]
fn a_shrink_keeps_the_nearest_band_blocks_whole() {
    let blocks = [(HALF, AB), (HALF, A), (HALF, AB), (HALF, A), (HALF, NONE)];
    let set = [
        mandatory(0),
        mandatory(1),
        band(2, 1),
        band(3, 2),
        band(4, 9),
    ];
    let mut rig = rig(&blocks, 4, &set, GrowthHold::WhilePlanning);
    // Two layers hold four planes: 0's two, 1's one, and one more.
    let plan = lay_out(&mut rig, Mask, 2);
    assert_eq!(
        plan.evicted,
        vec![PlannedEviction {
            block: 2,
            reason: EvictionReason::Pressure
        }]
    );
    assert!(rig.model.is_resident(3) && rig.model.is_resident(4));
    rig.model.generation_arrived(Mask);
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Mask), 2);
}

// While the mask pool shrinks, the second table names its new addresses and the
// lightmap pool's as they stand, a block with no plane included. Both planes of
// a block copy in one slice, and a slice counts both.
#[test]
fn a_slice_carries_whole_blocks_and_entries_naming_both_pools() {
    let blocks = [(HALF, AB), (HALF, NONE), (HALF, AB), (HALF, A)];
    let set: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
    let mut rig = rig(&blocks, 4, &set, GrowthHold::WhilePlanning);
    rig.model.set_repack_copies_per_drain(3);
    begin(&mut rig, Mask, 3);
    assert_eq!(rig.model.shrink_snapshot().queue(), [0, 1, 2, 3]);
    let first = slice(rig.drain(DrainRequest::default(), 1), Mask).clone();
    let blocks_of = |slice: &ShrinkSlice| -> Vec<u32> {
        slice.entries.iter().map(|write| write.index - 1).collect()
    };
    // Block 0's two planes, then block 1's entry alone: 2's two do not fit.
    assert_eq!((first.copies.len(), blocks_of(&first)), (2, vec![0, 1]));
    let last = slice(rig.drain(DrainRequest::default(), 1), Mask).clone();
    assert_eq!((last.copies.len(), blocks_of(&last)), (3, vec![2, 3]));
    assert!(last.swap);
    let next = rig.model.resize.next_of(Mask).unwrap();
    for write in first.entries.iter().chain(&last.entries) {
        let block = write.index - 1;
        let BlockTableEntry::Resident { addresses, .. } = write.entry else {
            panic!("a copied block's entry is resident");
        };
        assert_eq!(Some(addresses.lightmap), rig.model.placement(block));
        let planes = [0, 1].map(|p| next.slot(mask_item(block, p)).map(placement_of));
        assert_eq!(addresses.masks, MaskAddresses::Planes(planes));
    }
    finish(&mut rig);
}

// A drain that runs beside another level's copies what that one left, none
// perhaps, and never part of a block.
#[test]
fn a_slice_keeps_to_what_the_running_levels_drain_left() {
    use postretro_level_loader::DrainBounds;
    let blocks = [(HALF, AB), (HALF, AB)];
    let set = [mandatory(0), mandatory(1)];
    let mut rig = rig(&blocks, 3, &set, GrowthHold::WhilePlanning);
    begin(&mut rig, Mask, 2);
    let left = |repack_copies| DrainRequest {
        bounds: DrainBounds::Left(LightmapLeft {
            time: std::time::Duration::from_millis(1),
            lands: true,
            repack_copies,
            growth_layers: PerPool::both(0),
        }),
        ..DrainRequest::default()
    };
    for copies in [0, 1] {
        let plan = rig.drain(left(copies), 1);
        assert!(plan.pools.mask.shrink_slice.is_none(), "{copies} left");
    }
    let plan = rig.drain(left(2), 1);
    assert_eq!(slice(plan, Mask).copies.len(), 2);
    let plan = rig.drain(left(3), 1);
    assert_eq!(slice(plan, Mask).copies.len(), 2);
    finish(&mut rig);
}

// The level's full bound outlives the shrink. A regrow to it opens no hold of
// its own, and nothing waits on it; under a hold through the swap it holds the
// level to there. Its layers are the pool's once it swaps, not before.
#[test]
fn a_regrow_returns_a_shrunk_pool_to_the_levels_full_bound() {
    for hold in HOLDS {
        let unheld = hold == GrowthHold::WhilePlanning;
        let mut rig = sparse(hold);
        rig.model.set_growth_layers_per_drain(1);
        begin(&mut rig, Lightmap, 2);
        finish(&mut rig);
        assert_eq!(rig.model.first_layers(Lightmap), 4);
        rig.model.release_retirement(Lightmap);
        let plans = rig.model.plan_counts();
        rig.model.ask_resize(Lightmap, PoolResize::Regrow(4));
        let plan = rig.drain(DrainRequest::default(), 1);
        let growth = PoolGrowth {
            from_layers: 2,
            to_layers: 4,
        };
        assert_eq!(plan.pools.lightmap.growth_request, Some(growth));
        assert_eq!(rig.model.pool(Lightmap).layers(), 2);
        assert_eq!(rig.model.level_held(), !unheld);
        assert!(!rig.model.withdraw_resize(Lightmap), "it finishes");
        rig.model.generation_arrived(Lightmap);
        rig.drain(DrainRequest::default(), 1);
        finish(&mut rig);
        assert_eq!(rig.model.plan_counts(), plans, "a regrow is no plan");
        assert_eq!(rig.model.pool(Lightmap).layers(), 4);
        rig.model.release_retirement(Lightmap);
        rig.drain(DrainRequest::default(), 1);
        assert_eq!(rig.model.asked_resize(Lightmap), None);
        assert!(!rig.model.size_change_open());
        let plan = rig.drain(request(&[mandatory(8)], &[], &[8]), 1);
        assert_eq!(plan.installed, vec![8], "the regrown layers take pairs");
    }
}

// The eye leaves while its shrink copies: the regrow asked for then waits for
// the swap and for the old generation to go, so no two steps overlap.
#[test]
fn a_regrow_asked_for_mid_shrink_follows_it() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    begin(&mut rig, Lightmap, 2);
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(4));
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 2);
    let plan = rig.drain(DrainRequest::default(), 1);
    assert_eq!(plan.pools.lightmap.growth_request, None, "one is retiring");
    rig.model.release_retirement(Lightmap);
    let plan = rig.drain(DrainRequest::default(), 1);
    assert!(plan.pools.lightmap.growth_request.is_some());
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 4);
}

/// Every phase of a shrink, each a rig about to plan the drain that ends it,
/// with the request that drain takes.
fn phases(hold: GrowthHold) -> Vec<(&'static str, Rig)> {
    let asked = || {
        let mut rig = sparse(hold);
        rig.model.set_repack_copies_per_drain(2);
        rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
        rig
    };
    let mut phases = vec![("asked", asked())];
    let mut rig = asked();
    rig.drain(DrainRequest::default(), 1);
    phases.push(("laid out", rig));
    let mut rig = asked();
    rig.drain(DrainRequest::default(), 1);
    rig.run_chain();
    phases.push(("offered", rig));
    let begun = || {
        let mut rig = asked();
        rig.drain(DrainRequest::default(), 1);
        rig.run_chain();
        rig.drain(DrainRequest::default(), 1);
        rig
    };
    phases.push(("begun", begun()));
    let mut rig = begun();
    rig.model.generation_arrived(Lightmap);
    phases.push(("arrived", rig));
    for drains in 1..3 {
        let mut rig = begun();
        rig.model.generation_arrived(Lightmap);
        for _ in 0..drains {
            rig.drain(DrainRequest::default(), 0);
        }
        phases.push((if drains == 1 { "copying" } else { "swap out" }, rig));
    }
    phases
}

// A drain aborted in any phase leaves both generations, the queue and the ask
// as it found them, and the shrink ends as it would have.
#[test]
fn an_aborted_drain_in_any_phase_leaves_the_shrink_as_it_was() {
    for hold in HOLDS {
        for (phase, mut rig) in phases(hold) {
            let set = [mandatory(4), mandatory(8)];
            let work = request(&set, &[0], &[4, 8]);
            let drain = match rig.model.level_held() {
                true => DrainRequest::default(),
                false => work,
            };
            for _ in 0..2 {
                rig.plan(drain, 0);
                rig.abort();
            }
            assert_eq!(
                rig.model.asked_resize(Lightmap),
                Some(PoolResize::Shrink(2)),
                "{phase}"
            );
            rig.run_chain();
            rig.drain(DrainRequest::default(), 1);
            rig.run_chain();
            rig.drain(DrainRequest::default(), 1);
            let awaited = rig.model.shrink_snapshot().progress();
            if awaited.is_some_and(|(arrived, ..)| !arrived) {
                rig.model.generation_arrived(Lightmap);
            }
            finish(&mut rig);
            assert_eq!(rig.model.live_layers(Lightmap), 2, "{phase} {hold:?}");
        }
    }
}

// A new generation of the level drops the shrink in any phase, what it had out
// landing unheard, and leaves the live pool at its own layers. The ask stands,
// for the new residency to begin.
#[test]
fn a_reset_in_any_phase_drops_the_shrink_and_keeps_its_ask() {
    for hold in HOLDS {
        for (phase, mut rig) in phases(hold) {
            let open = rig.model.shrinking(Lightmap).is_some();
            let targets = [mandatory(5)];
            let reset = DrainRequest {
                target_reset: Some(&targets),
                ready: &[5],
                ..DrainRequest::default()
            };
            rig.plan_reset(reset, 0);
            rig.abort();
            let plan = rig.plan_reset(reset, 0);
            assert_eq!(plan.pools.lightmap.shrink_dropped, open, "{phase}");
            assert_eq!(plan.installed, vec![5]);
            rig.send_reset();
            assert!(!rig.model.size_change_open() && !rig.model.level_held());
            assert_eq!(rig.model.live_layers(Lightmap), 4);
            while rig.jobs_out() {
                rig.land(1);
            }
            assert_eq!(rig.reached.shrink_swaps, 0, "{phase}");
            let ask = Some(PoolResize::Shrink(2));
            assert_eq!(rig.model.asked_resize(Lightmap), ask);
            // Entries of the old residency clear first.
            for _ in 0..3 {
                rig.drain(DrainRequest::default(), 1);
            }
            assert!(rig.run_chain(), "{phase}: it is laid out anew");
            rig.drain(DrainRequest::default(), 1);
            rig.model.generation_arrived(Lightmap);
            finish(&mut rig);
            assert_eq!(rig.model.live_layers(Lightmap), 2);
        }
    }
}

// The caller could not build the generation. The next drain drops the shrink,
// held or not, with the live pool as it was, installs in it since included. The
// ask waits as after a misfit: for demand to fall.
#[test]
fn a_shrink_whose_generation_is_given_up_waits_for_demand_to_fall() {
    for hold in HOLDS {
        let mut rig = sparse(hold);
        lay_out(&mut rig, Lightmap, 2);
        if hold == GrowthHold::WhilePlanning {
            rig.drain(request(&[mandatory(4)], &[], &[4]), 1);
        }
        rig.model.abandon_generation(Lightmap);
        rig.plan(DrainRequest::default(), 1);
        assert!(rig.model.shrinking(Lightmap).is_none());
        rig.abort();
        assert!(rig.model.shrinking(Lightmap).is_some());
        let plan = rig.drain(DrainRequest::default(), 0);
        assert!(plan.pools.lightmap.shrink_dropped && plan.evicted.is_empty());
        for _ in 0..4 {
            rig.drain(DrainRequest::default(), 1);
            assert!(!rig.model.level_held() && !rig.model.size_change_open());
        }
        assert_eq!(rig.model.live_layers(Lightmap), 4);
        rig.drain(request(&[], &[0], &[]), 1);
        assert!(rig.model.plan_out(), "demand fell");
    }
}

// No worker is left to lay a shrink out, and the frame thread packs none. One
// already begun finishes, and a regrow needs no layout.
#[test]
fn a_model_that_lost_its_worker_begins_no_shrink() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    begin(&mut rig, Lightmap, 3);
    rig.model.lose_plan_worker();
    finish(&mut rig);
    assert_eq!(rig.model.live_layers(Lightmap), 3);
    rig.model.release_retirement(Lightmap);
    rig.model.ask_resize(Lightmap, PoolResize::Shrink(2));
    for _ in 0..3 {
        rig.drain(DrainRequest::default(), 1);
        assert!(!rig.model.level_held() && !rig.model.size_change_open());
    }
    rig.model.ask_resize(Lightmap, PoolResize::Regrow(4));
    rig.drain(DrainRequest::default(), 1);
    assert!(rig.model.growing(Lightmap).is_some());
}

// A caller that runs each plan in its own drain swaps in the drain of the last
// slice. An install that fails there leaves both generations, and a drain that
// aborts there swaps nothing.
#[test]
fn a_swap_in_its_own_drain_undoes_and_fails_an_install_whole() {
    let demand = PoolDemand::new(ALIGN, vec![HALF; 6], None);
    let layers = PerPool {
        lightmap: 4,
        mask: 0,
    };
    let mut model = LightmapPoolModel::new(demand, EDGE, layers).unwrap();
    model.plan_off_thread();
    model.spread_growth();
    model.hold_growth(GrowthHold::WhilePlanning);
    let set: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
    model.plan_drain(request(&set, &[], &[0, 1, 2]));
    model.ask_resize(Lightmap, PoolResize::Shrink(3));
    model.plan_drain(DrainRequest::default());
    let chain = model.take_plan_request().unwrap().run().unwrap();
    model.offer_plan(chain).unwrap();
    model.plan_drain(DrainRequest::default());
    model.generation_arrived(Lightmap);

    let before = model.snapshot();
    let more = [mandatory(4)];
    let last = request(&more, &[0], &[3, 4]);
    let plan = model.plan_drain(last);
    assert!(plan.pools.lightmap.generation_shrunk && !plan.pools.lightmap.shrink_dropped);
    assert_eq!(model.live_layers(Lightmap), 3);
    model.abort_drain();
    assert_eq!(model.snapshot().placement_difference(&before), None);
    assert_eq!(model.live_layers(Lightmap), 4);
    assert!(model.shrinking(Lightmap).is_some());

    assert_eq!(model.plan_drain(last).installed, vec![3, 4]);
    model.fail_install(3).unwrap();
    let plan = model.plan();
    assert!(plan.pools.lightmap.generation_shrunk);
    assert_eq!(plan.pools.lightmap.second_writes.len(), 1);
    let resident: Vec<u32> = (0..6).filter(|&b| model.is_resident(b)).collect();
    assert_eq!(resident, vec![1, 2, 4]);
    let entry = |model: &LightmapPoolModel, block| model.table_entry(block);
    for block in 0..6 {
        assert_eq!(entry(&model, block), model.live_entry(block));
    }
    assert_eq!(model.pool(Lightmap).occupied_layers(), 2);
    model.abort_drain();
    assert_eq!(model.snapshot().placement_difference(&before), None);

    model.plan_drain(last);
    model.fail_install(3).unwrap();
    model.release_retirement(Lightmap);
    model.plan_drain(DrainRequest::default());
    for block in 0..6 {
        assert_eq!(entry(&model, block), model.live_entry(block), "{block}");
    }
}

// Blocks with no plane have no copy in a mask pool's shrink, only an entry,
// and each entry counts: a drain writes no more of them than its copies.
#[test]
fn entries_without_copies_count_against_a_slice() {
    let mut blocks = vec![((16, 16), NONE); 6];
    blocks.push((HALF, A));
    let set: Vec<LightmapTarget> = (0..7).map(mandatory).collect();
    let mut rig = rig(&blocks, 3, &set, GrowthHold::WhilePlanning);
    rig.model.set_repack_copies_per_drain(2);
    begin(&mut rig, Mask, 1);
    for entries in [2, 2, 2, 1] {
        let plan = rig.drain(DrainRequest::default(), 1);
        assert_eq!(slice(plan, Mask).entries.len(), entries);
    }
    finish(&mut rig);
}

// The live pool has room for nothing whole, the packed one a layer. A pair of
// that size waits, drain after drain, and takes nothing in either: the packed
// layer is still there for a pair both have room for.
#[test]
fn a_pair_that_fits_one_generation_takes_nothing_from_it() {
    let mut rig = sparse(GrowthHold::WhilePlanning);
    rig.model.set_repack_copies_per_drain(1);
    begin(&mut rig, Lightmap, 3);
    for _ in 0..2 {
        let plan = rig.drain(request(&[mandatory(8)], &[], &[8]), 1);
        assert_eq!(plan.awaiting_swap, vec![8]);
    }
    let plan = rig.drain(request(&[mandatory(4), mandatory(5)], &[8], &[4, 5]), 1);
    assert_eq!(plan.installed, vec![4, 5]);
    finish(&mut rig);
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

// Room held for a pair to come goes with the shrink where it fits, and the pair
// lands in it after the swap. Where it does not, the target waits without.
#[test]
fn a_shrink_keeps_the_room_that_fits() {
    let blocks = [(HALF, NONE); 4];
    let mut rig = Rig::new(&blocks, PerPool::both(4), GrowthHold::WhilePlanning);
    let set: Vec<LightmapTarget> = (0..3).map(mandatory).collect();
    rig.drain(request(&set, &[], &[0]), 1);
    let held = |rig: &Rig| -> Vec<u32> {
        let room = &rig.model.pools.lightmap.room;
        (0..4).filter(|&b| room.slot(b).is_some()).collect()
    };
    assert_eq!(held(&rig), vec![1, 2]);
    let plan = lay_out(&mut rig, Lightmap, 1);
    assert_eq!(plan.pools.lightmap.room_returned, vec![2]);
    assert_eq!(held(&rig), vec![1]);
    rig.model.generation_arrived(Lightmap);
    finish(&mut rig);
    let plan = rig.drain(request(&[], &[], &[1]), 1);
    assert_eq!(plan.installed, vec![1]);
}

// The worker checks the cancel flag through every pass of a layout: tripped at
// any check, it returns nothing.
#[test]
fn a_dropped_layout_stops_at_the_workers_next_check() {
    use super::worker_chain::cancel_interval;
    let blocks = [(HALF, AB), (HALF, A), (HALF, AB), (HALF, A), (HALF, NONE)];
    let set = [mandatory(0), mandatory(1), band(2, 1), band(3, 2)];
    let asked = || {
        let mut rig = rig(&blocks, 4, &set, GrowthHold::WhilePlanning);
        rig.model.ask_resize(Mask, PoolResize::Shrink(2));
        rig.drain(request(&[mandatory(4)], &[], &[]), 1);
        rig.model.take_plan_request().unwrap()
    };
    let checks = || super::worker_chain::worker_work()[1];
    cancel_interval::start(None);
    let before = checks();
    assert!(asked().run().is_some());
    let whole = checks() - before;
    assert!(whole > 20, "{whole} checks");
    for trip in 1..=whole {
        let request = asked();
        cancel_interval::start(Some(trip));
        assert!(request.run().is_none(), "tripped at check {trip}");
        assert!(cancel_interval::step_checks_after_trip() <= 1);
    }
    cancel_interval::start(None);
}
