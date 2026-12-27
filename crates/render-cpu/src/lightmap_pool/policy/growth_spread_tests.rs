// A growth spread across drains on the model: the request drain records no copy, held drains copy live layers a bounded slice a drain once the generation arrives, the swap makes it live, a reset drops it, and a growth after a jam takes the last failed chain's size (AC 41–44, 48–50).
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_format::lightmap_pool::LIGHTMAP_POOL_MARGIN;
use postretro_level_loader::LightmapTarget;

use crate::streaming_gpu_limits::streaming_gpu_limits;
use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::demand_pass::demand_work;

/// Mandatory targets past the capped pool, waiting without room.
const ROOMLESS_TARGETS: usize = 192;
use super::pool_test_fixtures::*;
use super::*;

/// One block fills one 64² layer: `live` mandatory blocks fill the pool's
/// `live` layers, and the rest wait to be targeted. Growth spreads.
pub(super) fn full_pool(live: u32, blocks: u32) -> Harness {
    let mut h = Harness::new(&vec![(EDGE, EDGE); blocks as usize], live);
    h.model.spread_growth();
    let set: Vec<LightmapTarget> = (0..live).map(mandatory).collect();
    let ready: Vec<u32> = (0..live).collect();
    let plan = h.drain(&set, &[], &ready);
    assert_eq!(plan.installed, ready);
    h
}

/// Drain an empty held batch and run its plan on the mirror.
pub(super) fn held_drain(h: &mut Harness) -> &DrainPlan {
    assert!(h.model.level_held(), "a held drain carries nothing");
    h.drain(&[], &[], &[])
}

/// Every resident block's places sit in the live generation's layers, and
/// every held rect too unless a growth is pending.
fn assert_within_live_layers(model: &LightmapPoolModel) {
    for kind in PoolKind::ALL {
        let live = model.live_layers(kind);
        let pool = &model.pools[kind];
        for &item in pool.resident_items() {
            let slot = pool.slot(item).unwrap();
            assert!(slot.layer < live, "{} item {item} at {slot:?}", kind.name());
        }
        if model.growing(kind).is_none() {
            for &item in pool.items() {
                if let Some(slot) = pool.room.slot(item) {
                    assert!(slot.layer < live, "{} room {item} at {slot:?}", kind.name());
                }
            }
        }
    }
}

// AC 41 (P18), AC 43 (P19), AC 50 (P29): the drain that grows creates nothing
// and copies nothing: it asks for the generation, its pair defers held and
// holds the room past the live layers, and the outcome reports the live
// generation. Held drains copy nothing until the generation arrives, then at
// most the bound of layers a drain, in order; the drain of the last slice
// swaps, reports the growth, and retires the old generation. The pair seats
// in its held room in the first drain after.
#[test]
fn a_growth_asks_for_its_generation_then_copies_a_bounded_slice_a_drain_and_swaps() {
    for live in [4, 16] {
        let mut h = full_pool(live, live + 4);
        h.model.set_growth_layers_per_drain(streaming_gpu_limits().growth_layers_per_drain);
        let headroom = h.model.plan().report[POOL].band_headroom_texels;
        let pair = live;
        let plan = h.drain(&[mandatory(pair)], &[], &[pair]);
        let growth = plan.pools[POOL].growth_request.expect("the drain asks for growth");
        assert_eq!(plan.pools[POOL].growth, None, "no growth in the drain");
        assert_eq!(plan.pools[POOL].growth_slice, None, "and no copy");
        assert_eq!(growth.from_layers, live);
        assert!(growth.to_layers > live);
        assert_eq!(plan.deferred, vec![pair], "the pair waits for the swap");
        assert!(plan.uploads.is_empty() && plan.installed.is_empty());
        assert_eq!(reserved(plan), vec![pair], "its seat is held room");
        let report = plan.report[POOL];
        assert_eq!(report.layers, live, "the outcome reports the live generation");
        assert_eq!(report.band_headroom_texels, headroom);
        assert!(!report.grew && !report.retiring);
        assert!(h.model.level_held());
        assert_within_live_layers(&h.model);

        // Nothing copies before the generation arrives.
        for _ in 0..3 {
            let plan = held_drain(&mut h);
            assert_eq!(plan.pools[POOL].growth_slice, None);
            assert_eq!(plan.report[POOL].layers, live);
        }
        h.model.generation_arrived(POOL);
        let mut copied = 0;
        let mut drains = 0;
        loop {
            let plan = held_drain(&mut h);
            drains += 1;
            let slice = plan.pools[POOL].growth_slice.expect("a slice a drain");
            assert_eq!(slice.first, copied, "slices copy in order");
            assert!(slice.count <= streaming_gpu_limits().growth_layers_per_drain, "{slice:?}");
            copied += slice.count;
            assert_eq!(plan.report[POOL].grew, slice.swap);
            if slice.swap {
                assert_eq!(plan.report[POOL].layers, growth.to_layers);
                assert!(plan.report[POOL].retiring, "the old generation retires");
                break;
            }
            assert_eq!(plan.report[POOL].layers, live, "live until the swap");
            assert!(h.model.level_held());
        }
        assert_eq!(copied, live);
        assert_eq!(drains, live.div_ceil(streaming_gpu_limits().growth_layers_per_drain) as usize);
        assert!(!h.model.level_held(), "the swap ends the hold");
        assert_eq!(h.model.pool(POOL).texture_allocations(), 2);

        let plan = h.drain_waiting(&[], &[], &[pair], &[pair]);
        assert_eq!(plan.installed, vec![pair], "the pair seats in its held room");
        assert!(upload_at(&plan.uploads[0]).layer >= live);
    }
}

// AC 44 (P33): live layers that fit one slice copy and swap in the drain the
// generation arrives; the pair seats in the first drain after.
#[test]
fn a_growth_whose_live_layers_fit_one_slice_swaps_in_its_arrival_drain() {
    let mut h = full_pool(2, 6);
    let plan = h.drain(&[mandatory(2)], &[], &[2]);
    assert!(plan.pools[POOL].growth_request.is_some());
    h.model.generation_arrived(POOL);
    let plan = held_drain(&mut h);
    let slice = plan.pools[POOL].growth_slice.unwrap();
    assert_eq!((slice.first, slice.count, slice.swap), (0, 2, true));
    assert!(plan.report[POOL].grew);
    let plan = h.drain_waiting(&[], &[], &[2], &[2]);
    assert_eq!(plan.installed, vec![2]);
}

// AC 39 for growth (P12): a slice drain that fails undoes whole and the next
// drain copies the same slice; a failed swap drain leaves the growth pending.
#[test]
fn a_failed_slice_drain_copies_the_same_slice_again() {
    let mut h = full_pool(4, 8);
    h.drain(&[mandatory(4)], &[], &[4]);
    h.model.generation_arrived(POOL);
    let first = h.model.plan_drain(DrainRequest::default()).pools[POOL].growth_slice;
    h.model.abort_drain();
    assert_eq!(h.model.growth_layers_copied(POOL), Some(0));
    assert_eq!(held_drain(&mut h).pools[POOL].growth_slice, first);
    let swap = h.model.plan_drain(DrainRequest::default()).pools[POOL].growth_slice;
    assert!(swap.unwrap().swap);
    h.model.abort_drain();
    assert!(h.model.growing(POOL).is_some() && !h.model.retiring(POOL));
    assert_eq!(held_drain(&mut h).pools[POOL].growth_slice, swap);
    assert!(h.model.retiring(POOL));
}

// AC 48 (P26): a from-empty reset before the swap, whether the generation is
// asked for, arrived, or mid-copy, drops it: the pool's layers return to the
// live generation's, and no place, held rect or entry addresses a layer past
// them. An aborted reset drain leaves the growth pending.
#[test]
fn a_reset_during_a_growth_drops_the_generation_and_its_layers() {
    for stage in 0..3 {
        let mut h = full_pool(4, 8);
        h.drain(&[mandatory(4)], &[], &[4]);
        if stage > 0 {
            h.model.generation_arrived(POOL);
        }
        if stage > 1 {
            assert!(!held_drain(&mut h).pools[POOL].growth_slice.unwrap().swap);
        }
        let targets = [mandatory(5), mandatory(6)];
        let reset = DrainRequest {
            target_reset: Some(&targets),
            ready: &[5, 6],
            ..DrainRequest::default()
        };
        h.model.plan_drain_from_empty(reset);
        h.model.abort_drain();
        assert!(h.model.growing(POOL).is_some(), "an aborted reset drops nothing");
        assert_eq!(h.model.pool(POOL).layers(), h.model.growing(POOL).unwrap().to_layers);

        let plan = h.model.plan_drain_from_empty(reset);
        assert!(plan.pools[POOL].growth_dropped, "stage {stage}: the generation drops");
        assert_eq!(plan.installed, vec![5, 6]);
        h.execute();
        assert!(h.model.growing(POOL).is_none() && !h.model.level_held());
        assert_eq!(h.model.pool(POOL).layers(), 4, "the live generation's layers");
        assert_eq!(h.model.plan().report[POOL].layers, 4);
        assert_within_live_layers(&h.model);
        for block in 0..h.model.block_count() {
            if let BlockTableEntry::Resident { addresses, .. } = h.model.table_entry(block) {
                let layer = match POOL {
                    PoolKind::Lightmap => addresses.lightmap.layer,
                    PoolKind::Mask => match addresses.masks {
                        MaskAddresses::Planes(planes) => {
                            planes[plane_of(block)].map_or(0, |place| place.layer)
                        }
                        MaskAddresses::NoPool => 0,
                    },
                };
                assert!(layer < 4, "stage {stage}: block {block}'s entry at layer {layer}");
            }
        }
        // Old entries clear over the next drains, as any reset's do.
        while h.model.reset_spreading() {
            h.drain(&[], &[], &[]);
        }
    }
}

// A generation the caller gave up, its jobs failing past their retries: an
// aborted drop drain leaves it pending and the pool ungated. The next held
// drain drops it as a reset does, returns the pair's held room, ends the
// hold, gates the pool, and holds its layer limit at the live layers, so the
// pair's next tries grow nothing. A resident mandatory block leaving lifts
// the gate, and the next drain the limit.
#[test]
fn a_given_up_growth_drops_in_the_next_held_drain_and_gates_the_pool() {
    let mut h = full_pool(4, 8);
    h.drain(&[mandatory(4)], &[], &[4]);
    let growth = h.model.growing(POOL).expect("the drain asks for a generation");
    h.model.abandon_generation(POOL);
    h.model.plan_drain(DrainRequest::default());
    h.model.abort_drain();
    assert_eq!(h.model.growing(POOL), Some(growth), "an aborted drop drops nothing");
    assert_eq!(h.model.pool(POOL).layers(), growth.to_layers);
    assert!(!h.model.gated_at_device_limit(POOL) && !h.model.growth_abandoned(POOL));

    let plan = held_drain(&mut h);
    assert!(plan.pools[POOL].growth_dropped);
    assert!(returned(plan).contains(&4), "the pair's held room goes back");
    assert!(h.model.growing(POOL).is_none() && !h.model.level_held());
    assert_eq!(h.model.pool(POOL).layers(), 4, "the live generation's layers");
    assert!(h.model.gated_at_device_limit(POOL) && h.model.growth_abandoned(POOL));
    assert_within_live_layers(&h.model);

    for _ in 0..2 {
        let plan = h.drain(&[], &[], &[4]);
        assert_eq!(plan.deferred, vec![4]);
        assert!(plan.pools[POOL].growth_request.is_none(), "it grows nothing");
        assert!(!h.model.level_held());
    }
    let plan = h.drain(&[], &[0], &[4]);
    assert_eq!(plan.installed, vec![4]);
    assert!(!h.model.gated_at_device_limit(POOL), "a resident mandatory block left");
    h.drain(&[], &[], &[]);
    assert!(!h.model.growth_abandoned(POOL));
    assert_within_live_layers(&h.model);
}

// AC 42 (P30): a pair the chain deferred behind a retiring generation is a
// jam. Once the retirement clears, with demand unchanged, its drain grows on
// the frame thread with no demand packed, at the size the chain returned,
// which is the pack's own size; the pair seats once the swap ends the hold.
#[test]
fn a_growth_after_a_jam_takes_the_last_failed_chains_size() {
    let mut h = full_pool(4, 8);
    h.model.plan_off_thread();
    h.model.retiring[POOL] = true;
    let plan = h.drain(&[mandatory(4)], &[], &[4]);
    assert_eq!(plan.deferred, vec![4]);
    let chain = h.model.take_plan_request().unwrap().run().unwrap();
    h.model.offer_plan(chain).unwrap();
    let landed = held_drain(&mut h);
    assert_eq!(landed.pools[POOL].growth_request, None, "behind the retirement");
    assert!(!h.model.level_held());
    let chain_size = h.model.plan_state.chain_size[POOL].expect("the chain sized its jam");
    let packed = LIGHTMAP_POOL_MARGIN
        .of(h.model.targeted_demand_layers(POOL))
        .min(h.model.pools[POOL].all_resident_layers);
    assert_eq!(chain_size, packed, "demand unchanged since the chain");
    h.model.release_retirement(POOL);

    // The hold's pair rides the first batch after it as a waiter.
    let before = demand_work();
    let plan = h.drain_waiting(&[], &[], &[4], &[4]);
    assert_eq!(demand_work()[0], before[0], "no demand packed on the frame thread");
    let growth = plan.pools[POOL].growth_request.expect("the jam grows the pool");
    assert_eq!(growth.to_layers, chain_size);
    assert_eq!(plan.deferred, vec![4]);
    assert!(!h.model.plan_out(), "a jam asks no chain");
    h.model.generation_arrived(POOL);
    while h.model.level_held() {
        held_drain(&mut h);
    }
    assert_eq!(h.drain_waiting(&[], &[], &[4], &[4]).installed, vec![4]);
}

/// The capped pool just compacted, [`ROOMLESS_TARGETS`] mandatory
/// targets past it, and the tallest of them without room jammed: deferred
/// last drain behind a generation that has since retired, the chain having
/// sized its growth one layer up.
fn jammed(size: CappedSize) -> (LightmapPoolModel, u32) {
    let mut capped = CappedPool::build(size);
    capped.plan_compaction();
    let mut model = capped.model;
    model.plan_off_thread();
    model.spread_growth();
    let roomless: Vec<u32> = (0..model.block_count())
        .filter(|&block| model.target(block).is_none())
        .take(ROOMLESS_TARGETS)
        .collect();
    let set: Vec<LightmapTarget> = roomless.iter().map(|&block| mandatory(block)).collect();
    model.plan_drain(DrainRequest {
        target_set: &set,
        ..DrainRequest::default()
    });
    let pair = *roomless
        .iter()
        .filter(|&&block| model.pools[POOL].room.slot(item(block)).is_none())
        .max_by_key(|&&block| model.pools[POOL].alloc_extent(item(block)).1)
        .expect("targets past the pool find no room");
    model.deferred_stamp[pair as usize] = model.drain;
    model.plan_state.chain_size[POOL] = Some(model.pools[POOL].layers + 1);
    (model, pair)
}

// AC 49's growth half (P40): a jam's growth drain packs no demand and walks
// no whole pool for room: it walks the targets still without room, which
// the room-holding step tries on the drain's time budget. The growth's slice drains walk nothing. Counted on the capped pool
// at N near 900 and twice that.
#[test]
fn a_growths_drains_walk_no_whole_pool_at_both_sizes() {
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let (mut model, pair) = jammed(size);
        let items: usize = PoolKind::ALL
            .iter()
            .map(|&kind| model.pools[kind].items().len())
            .sum();
        let before = demand_work();
        let plan = model.plan_drain(DrainRequest {
            ready: &[pair],
            ..DrainRequest::default()
        });
        let [packs, walked] = [demand_work()[0] - before[0], demand_work()[1] - before[1]];
        let growth = plan.pools[POOL].growth_request.expect("the jam grows the pool");
        assert_eq!(plan.deferred, vec![pair], "{size:?}: the pair waits for the swap");
        eprintln!(
            "AC 42/49 {size:?}: {items} pool items; the jam's growth drain packed {packs} \
             demands and walked {walked} items; grew {} -> {} layers",
            growth.from_layers, growth.to_layers
        );
        assert_eq!(packs, 0, "{size:?}: no demand packed on the frame thread");
        assert!(
            walked <= (3 * ROOMLESS_TARGETS) as u64 && walked < items as u64,
            "{size:?}: {walked} items walked"
        );

        // The growth's held drains, to its swap, walk nothing.
        model.generation_arrived(POOL);
        let before = demand_work();
        while model.level_held() {
            model.plan_drain(DrainRequest::default());
        }
        assert_eq!(demand_work(), before, "{size:?}: slice drains walk no item");
        assert!(model.plan().report[POOL].grew);
        let plan = model.plan_drain(DrainRequest {
            ready: &[pair],
            waiters: &[pair],
            ..DrainRequest::default()
        });
        assert_eq!(plan.installed, vec![pair], "{size:?}");
    }
}

// AC 41 (P18): a chain that fails lands its growth as a request: the landing
// drain records no copy of a live layer and packs no demand.
#[test]
fn a_landed_growth_is_a_request_and_packs_nothing_on_the_frame_thread() {
    let mut h = full_pool(4, 8);
    h.model.plan_off_thread();
    let plan = h.drain(&[mandatory(4)], &[], &[4]);
    assert!(plan.pools[POOL].growth_request.is_none(), "the chain is asked first");
    let chain = h.model.take_plan_request().unwrap().run().unwrap();
    h.model.offer_plan(chain).unwrap();
    let before = demand_work();
    let plan = held_drain(&mut h);
    assert_eq!(demand_work(), before, "the landing walks and packs nothing");
    let growth = plan.pools[POOL].growth_request.expect("the chain's growth is asked for");
    assert!(plan.pools[POOL].growth.is_none() && plan.pools[POOL].growth_slice.is_none());
    assert_eq!(plan.report[POOL].layers, growth.from_layers);
    assert!(!h.model.retiring(POOL) && h.model.level_held());
    h.model.generation_arrived(POOL);
    while h.model.level_held() {
        held_drain(&mut h);
    }
    let plan = h.drain_waiting(&[], &[], &[4], &[4]);
    assert_eq!(plan.installed, vec![4]);
}

// P8, P20: where slices land later, the drain that plans a growth's last copy
// leaves the live generation, its layers and the hold as they are. The drain
// after its landing plans as the hold's last, reports the growth, and ends it.
#[test]
fn a_generation_goes_live_and_ends_the_hold_at_its_last_copys_landing() {
    let mut h = full_pool(2, 6);
    h.model.land_slices_later();
    h.model.plan_drain(DrainRequest {
        target_set: &[mandatory(2)],
        ready: &[2],
        ..DrainRequest::default()
    });
    h.model.generation_arrived(POOL);
    let plan = h.model.plan_drain(DrainRequest::default());
    assert!(plan.pools[POOL].growth_slice.unwrap().swap);
    assert!(!plan.report[POOL].grew && !plan.report[POOL].retiring);
    assert_eq!(plan.report[POOL].layers, 2);
    h.model.slices_requested();
    for _ in 0..2 {
        let plan = h.model.plan_drain(DrainRequest::default());
        assert_eq!(
            plan.pools[POOL].growth_slice, None,
            "each layer copies once"
        );
        assert!(h.model.level_held());
    }
    h.model.generation_landed(POOL);
    h.model.slices_landed();
    h.model.hold_through_next_drain();
    assert!(!h.model.level_held());
    let plan = h.model.plan_drain(DrainRequest::default());
    assert!(plan.report[POOL].grew && plan.report[POOL].retiring);
    assert!(plan.report[POOL].layers > 2);
    let plan = h.model.plan_drain(DrainRequest {
        ready: &[2],
        waiters: &[2],
        ..DrainRequest::default()
    });
    assert_eq!(plan.installed, vec![2]);
    assert!(!plan.report[POOL].grew, "a growth reports once");
}

// P20: a generation that landed ahead of a refused drain stays live, and the
// first drain that is not refused reports the growth, once.
#[test]
fn a_growth_landed_ahead_of_refused_drains_is_reported_by_the_next() {
    let mut h = full_pool(2, 6);
    h.model.land_slices_later();
    h.model.plan_drain(DrainRequest {
        target_set: &[mandatory(2)],
        ready: &[2],
        ..DrainRequest::default()
    });
    h.model.generation_arrived(POOL);
    h.model.plan_drain(DrainRequest::default());
    h.model.slices_requested();
    h.model.generation_landed(POOL);
    h.model.slices_landed();
    h.model.hold_through_next_drain();
    for _ in 0..2 {
        assert!(h.model.plan_drain(DrainRequest::default()).report[POOL].grew);
        h.model.abort_drain();
        let report = h.model.plan().report[POOL];
        assert!(!report.grew, "a refused drain reports no growth");
        assert!(report.retiring && report.layers > 2, "the landing stands");
    }
    let plan = h.model.plan_drain(DrainRequest::default());
    assert!(plan.report[POOL].grew, "the next drain reports it");
    let plan = h.model.plan_drain(DrainRequest::default());
    assert!(!plan.report[POOL].grew, "a growth reports once");
}

// P24, P7: a from-empty reset with a growth's every copy asked for and none
// landed drops the generation and ends the hold at once.
#[test]
fn a_reset_drops_a_generation_whose_copies_have_not_landed() {
    let mut h = full_pool(2, 6);
    h.model.land_slices_later();
    h.model.plan_drain(DrainRequest {
        target_set: &[mandatory(2)],
        ready: &[2],
        ..DrainRequest::default()
    });
    h.model.generation_arrived(POOL);
    h.model.plan_drain(DrainRequest::default());
    h.model.slices_requested();
    let plan = h.model.plan_drain_from_empty(DrainRequest {
        target_reset: Some(&[mandatory(5)]),
        ready: &[5],
        ..DrainRequest::default()
    });
    assert!(plan.pools[POOL].growth_dropped);
    assert_eq!(plan.installed, vec![5]);
    assert_eq!(plan.report[POOL].layers, 2);
    assert!(!h.model.level_held());
}
