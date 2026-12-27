// A pool's planned shrink and regrow once begun: what each slice copies, whole blocks and both tables, and what the swap changes.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_level_format::lightmap_pool::PoolKind::{Lightmap, Mask};
use postretro_level_loader::LightmapTarget;

use super::shrink_fixtures::*;
use super::sized_growth_fixtures::*;
use super::*;

// The level is held from the layout to the swap, and blocks copy a repack's
// count a drain. No entry of a copied block changes until the swap, when all
// do.
#[test]
fn a_shrink_changes_every_address_at_its_swap() {
    for hold in HOLDS {
        let mut rig = sparse(hold);
        rig.model.set_repack_copies_per_drain(1);
        begin(&mut rig, Lightmap, 2);
        assert!(rig.model.level_held());
        let before: Vec<_> = (0..4).map(|b| rig.model.table_entry(b)).collect();
        for copied in 1..=4 {
            let plan = rig.drain(DrainRequest::default(), 1);
            let slice = slice(plan, Lightmap);
            assert_eq!((slice.copies.len(), slice.swap), (1, copied == 4));
            assert!(plan.table_writes.is_empty() && plan.evicted.is_empty());
            assert!(rig.model.level_held());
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
    let mut rig = rig(&blocks, 4, &set, GrowthHold::OnceBegun);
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
    assert_eq!(rig.reached.passed_over, 1, "2 left ahead of its slice");
}

// While the mask pool shrinks, the second table names its new addresses and the
// lightmap pool's as they stand, a block with no plane included. Both planes of
// a block copy in one slice, and a slice counts both.
#[test]
fn a_slice_carries_whole_blocks_and_entries_naming_both_pools() {
    let blocks = [(HALF, AB), (HALF, NONE), (HALF, AB), (HALF, A)];
    let set: Vec<LightmapTarget> = (0..4).map(mandatory).collect();
    let mut rig = rig(&blocks, 4, &set, GrowthHold::OnceBegun);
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
    let mut rig = rig(&blocks, 3, &set, GrowthHold::OnceBegun);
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

// The level's full bound outlives the shrink. A regrow to it holds the level to
// its swap, and asks for no plan. Its layers are the pool's once it swaps, not
// before.
#[test]
fn a_regrow_returns_a_shrunk_pool_to_the_levels_full_bound() {
    for hold in HOLDS {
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
        assert!(rig.model.level_held());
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
    let mut rig = sparse(GrowthHold::OnceBegun);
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

// Blocks with no plane have no copy in a mask pool's shrink, only an entry,
// and each entry counts: a drain writes no more of them than its copies.
#[test]
fn entries_without_copies_count_against_a_slice() {
    let mut blocks = vec![((16, 16), NONE); 6];
    blocks.push((HALF, A));
    let set: Vec<LightmapTarget> = (0..7).map(mandatory).collect();
    let mut rig = rig(&blocks, 3, &set, GrowthHold::OnceBegun);
    rig.model.set_repack_copies_per_drain(2);
    begin(&mut rig, Mask, 1);
    for entries in [2, 2, 2, 1] {
        let plan = rig.drain(DrainRequest::default(), 1);
        assert_eq!(slice(plan, Mask).entries.len(), entries);
    }
    finish(&mut rig);
}

// Room held for a pair to come goes with the shrink where it fits, and the pair
// lands in it after the swap. Where it does not, the target waits without.
#[test]
fn a_shrink_keeps_the_room_that_fits() {
    let blocks = [(HALF, NONE); 4];
    let mut rig = Rig::new(&blocks, PerPool::both(4), GrowthHold::OnceBegun);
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
