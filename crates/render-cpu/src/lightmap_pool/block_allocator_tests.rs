// Shelf allocator tests, moved with the allocator from the level compiler's
// residency dry run.

use std::sync::atomic::AtomicBool;

use super::{BlockPool, RestoreConflict, ShelfLayer, Slot, StaleFree};
use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;

#[test]
fn freeing_a_block_makes_its_space_reusable() {
    let mut pool = BlockPool::new(LIGHTMAP_POOL_LAYER_EDGE, Some(1));
    let whole = pool
        .allocate(2048, 2048)
        .expect("empty layer holds a full block");
    assert!(pool.allocate(4, 4).is_none(), "the one layer is full");
    pool.free(whole).unwrap();
    assert_eq!(pool.extent(), 0);
    assert!(pool.allocate(2048, 2048).is_some());

    // Two half-height shelves merge back into one full-height shelf.
    let mut layer = ShelfLayer::new(2048, 2048);
    let top = layer.allocate(2048, 1024, 0).unwrap();
    let bottom = layer.allocate(2048, 1024, 1).unwrap();
    assert!(layer.allocate(4, 4, 2).is_none());
    layer.free(top.0, top.1, 2048, 1024, 0).unwrap();
    layer.free(bottom.0, bottom.1, 2048, 1024, 1).unwrap();
    assert!(layer.is_empty());
    assert_eq!(layer.allocate(2048, 2048, 3), Some((0, 0)));

    // Freed spans merge within a shelf whichever order they free in.
    let mut layer = ShelfLayer::new(2048, 2048);
    let spans: Vec<_> = (0..3)
        .map(|owner| layer.allocate(680, 2048, owner).unwrap())
        .collect();
    assert!(layer.allocate(700, 4, 3).is_none());
    for i in [1, 0, 2] {
        layer
            .free(spans[i].0, spans[i].1, 680, 2048, i as u64)
            .unwrap();
    }
    assert_eq!(layer.allocate(2048, 2048, 4), Some((0, 0)));
}

#[test]
fn stale_double_and_mis_sized_frees_are_refused_without_freeing_the_new_owner() {
    let mut pool = BlockPool::new(LIGHTMAP_POOL_LAYER_EDGE, Some(1));
    let first = pool.allocate(1024, 1024).unwrap();
    pool.free(first).unwrap();
    assert_eq!(pool.free(first), Err(StaleFree), "double free");

    // The new owner reuses the old origin; the stale slot must not free it.
    let second = pool.allocate(1024, 1024).unwrap();
    assert_eq!(
        (second.layer, second.x, second.y),
        (first.layer, first.x, first.y)
    );
    assert_eq!(pool.free(first), Err(StaleFree), "stale free");
    let mis_sized = Slot {
        width: 512,
        ..second
    };
    assert_eq!(pool.free(mis_sized), Err(StaleFree), "wrong width");
    assert_eq!(pool.extent(), 1, "the new owner's block is still resident");
    pool.free(second).unwrap();
    assert_eq!(pool.extent(), 0);

    // An owner id outlives `clear`, so a pre-clear slot cannot free a new one.
    let before = pool.allocate(64, 64).unwrap();
    pool.clear();
    let after = pool.allocate(64, 64).unwrap();
    assert_eq!(pool.free(before), Err(StaleFree));
    pool.free(after).unwrap();
}

#[test]
fn zero_size_allocations_are_refused() {
    let mut pool = BlockPool::new(LIGHTMAP_POOL_LAYER_EDGE, None);
    assert!(pool.allocate(0, 16).is_none());
    assert!(pool.allocate(16, 0).is_none());
    assert_eq!(pool.extent(), 0, "no layer opened for a refused request");
    let mut layer = ShelfLayer::new(64, 64);
    assert!(layer.allocate(0, 0, 0).is_none());
    assert!(layer.is_empty());
}

#[test]
fn restore_undoes_frees_newest_first_even_after_their_shelves_merged() {
    let mut pool = BlockPool::new(64, Some(1));
    // `tall` opens a 24-high shelf and `short` shares it; `below` opens the
    // next shelf.
    let tall = pool.allocate(16, 24).unwrap();
    let short = pool.allocate(16, 16).unwrap();
    let below = pool.allocate(64, 8).unwrap();
    assert_eq!((short.y, below.y), (0, 24));
    for slot in [tall, short, below] {
        pool.free(slot).unwrap();
    }
    assert_eq!(pool.extent(), 0, "every shelf merged back");

    // Newest first. Restoring `short` rebuilds its shelf only 16 high, so
    // `tall` must borrow the empty rows beneath it.
    for slot in [below, short, tall] {
        pool.restore(slot).unwrap();
    }
    assert_eq!(pool.restore(tall), Err(RestoreConflict), "already occupied");
    assert!(
        pool.allocate(64, 40).is_none(),
        "the restored rows are taken"
    );
    // The restored slots keep their owners, so their frees are accepted.
    for slot in [tall, short, below] {
        pool.free(slot).unwrap();
    }
    let whole = pool.allocate(64, 64).unwrap();
    assert_eq!((whole.layer, whole.x, whole.y), (0, 0, 0));
}

// Shelf A (64 high) held V1 and V2; both freed, then P took its top 40 rows,
// leaving an empty 24-row shelf below. Restoring V1 needs those 24 rows, but
// P holds its span: the restore is refused before it borrows anything.
#[test]
fn a_refused_restore_leaves_the_layer_untouched() {
    let mut layer = ShelfLayer::new(128, 64);
    let v1 = layer.allocate(64, 64, 1).unwrap();
    let v2 = layer.allocate(64, 64, 2).unwrap();
    assert_eq!((v1, v2), ((0, 0), (64, 0)));
    layer.free(v1.0, v1.1, 64, 64, 1).unwrap();
    layer.free(v2.0, v2.1, 64, 64, 2).unwrap();
    assert_eq!(layer.allocate(128, 40, 3), Some((0, 0)));

    let before = layer.clone();
    assert_eq!(layer.restore(0, 0, 64, 64, 1), Err(RestoreConflict));
    assert_eq!(layer, before, "the empty rows below stay unborrowed");
    assert_eq!(
        layer.allocate(128, 24, 4),
        Some((0, 40)),
        "the 24 free rows still take a block"
    );
}

// A compaction builds its finished allocator in an emptied pool instead of
// freeing the live one and replaying onto it: the two must be one state, owner
// ids included, or the next allocation sequence diverges.
#[test]
fn emptied_pool_equals_the_pool_with_every_allocation_freed() {
    let mut pool = BlockPool::new(64, Some(4));
    let extents = [
        (32, 24),
        (16, 16),
        (64, 8),
        (8, 40),
        (40, 40),
        (24, 64),
        (4, 4),
    ];
    let mut slots: Vec<Slot> = extents
        .iter()
        .map(|&(w, h)| pool.allocate(w, h).unwrap())
        .collect();
    pool.free(slots.remove(2)).unwrap();
    slots.push(pool.allocate(16, 8).unwrap());
    assert!(pool.extent() > 1, "the blocks span layers");
    let emptied = pool.emptied();
    for slot in [5, 0, 3, 6, 1, 2, 4].map(|at| slots[at]) {
        pool.free(slot).unwrap();
    }
    assert_eq!(pool, emptied);
    assert_eq!(
        pool.allocate(8, 8),
        emptied.clone().allocate(8, 8),
        "same next owner"
    );
}

#[test]
fn allocate_at_rebuilds_a_packed_layer_on_another_layer_and_refuses_taken_rects() {
    let mut packed = BlockPool::new(64, None);
    let order = [(32, 32), (32, 16), (16, 16)];
    let slots: Vec<Slot> = order
        .iter()
        .map(|&(w, h)| packed.allocate(w, h).unwrap())
        .collect();

    let mut pool = BlockPool::new(64, None);
    for slot in &slots {
        let placed = pool
            .allocate_at(2, slot.x, slot.y, slot.width, slot.height)
            .unwrap();
        assert_eq!((placed.layer, placed.x, placed.y), (2, slot.x, slot.y));
    }
    assert_eq!(pool.extent(), 3);
    let same_rect = pool.allocate_at(2, slots[0].x, slots[0].y, 4, 4);
    assert_eq!(
        same_rect,
        Err(RestoreConflict),
        "an occupied rect is refused"
    );
}

// A raised cancel flag stops each walk at its first check as the call's
// normal refusal, with the pool exactly as it was: no slot placed, freed or
// restored, no layer opened, no owner id spent.
#[test]
fn a_stopped_allocator_call_refuses_and_changes_nothing() {
    let stop = AtomicBool::new(true);
    let mut pool = BlockPool::new(LIGHTMAP_POOL_LAYER_EDGE, None);
    let kept = pool
        .allocate(512, 512)
        .expect("an empty pool places a block");
    let freed = pool.allocate(256, 256).expect("the first layer has room");
    pool.free(freed).expect("a live slot frees");
    let before = pool.clone();

    assert_eq!(pool.allocate_within(64, 64, None, Some(&stop)), None);
    assert_eq!(pool, before, "a stopped allocate places nothing");
    assert_eq!(pool.free_checked(kept, Some(&stop)), Err(StaleFree));
    assert_eq!(pool, before, "a stopped free frees nothing");
    assert_eq!(
        pool.restore_checked(freed, Some(&stop)),
        Err(RestoreConflict)
    );
    assert_eq!(pool, before, "a stopped restore restores nothing");
    assert!(!pool.can_restore_checked(freed, Some(&stop)));
    let unopened = Slot { layer: 3, ..freed };
    assert_eq!(
        pool.restore_checked(unopened, Some(&stop)),
        Err(RestoreConflict)
    );
    assert_eq!(
        pool, before,
        "a stopped restore past the open layers opens none"
    );
    assert_eq!(
        pool.allocate_at_checked(3, 0, 0, 64, 64, Some(&stop)),
        Err(RestoreConflict)
    );
    assert_eq!(pool, before, "a stopped claim spends no owner id");

    // The same calls with no flag behave as before the checks existed.
    let placed = pool
        .allocate_within(64, 64, None, None)
        .expect("room remains");
    assert_eq!(
        placed.owner,
        before.clone().allocate(64, 64).expect("room remains").owner
    );
    pool.free_checked(kept, None).expect("a live slot frees");
    pool.restore_checked(kept, None)
        .expect("its rect is free again");
}
