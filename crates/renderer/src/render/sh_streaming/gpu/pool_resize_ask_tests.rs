//! What a planned resize's ask comes to on the GPU: one demand does not fit, one
//! a need outgrew, one already met, and what a pool says of itself meanwhile.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use super::pool_resize_support::{BRICK, Level, brick_layers, tail_resident};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::{ShPoolResize, ShPoolResizeEnd};

/// Demand itself past the new size: the shrink ends, having created nothing,
/// and the pool goes on at its size, the tail open to installs again.
#[test]
fn a_shrink_demand_does_not_fit_changes_nothing_and_lifts_its_cap() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink too small") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    let window = level.window(1);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::DoesNotFit);
    let held = level.f.state.held_storage();
    assert_eq!(held, level.window_of(2 * BRICK, 2), "the demand in its way");
    assert!(level.created().is_empty());
    assert_eq!(level.shape(), brick_layers(6));
    assert_eq!(level.f.state.sampleable, BTreeSet::from([4, 5]));
    assert!(level.f.state.gpu.as_ref().unwrap().move_scratch.is_none());
    for cluster in 0..4 {
        level.want(cluster);
    }
    assert_eq!(level.step().placed, [0, 1, 2, 3]);
    assert_eq!(level.step_now(), None);
    level.assert_one_owner();
    eprintln!("[ShResize] a shrink demand did not fit changed nothing; ran on GPU");
}

/// A resident no demand holds leaves by the controller's own eviction, though
/// the pool holds the whole map: the report that spares it stops at the
/// shrink's first drain. The shrink waits for that room, and takes no optional
/// cluster's.
#[test]
fn a_pool_holding_the_whole_map_stops_saying_so_when_a_shrink_begins() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH whole map shrink") else {
        return;
    };
    let map = SyntheticMap::new([12, 4, 4], [1, 1, 1]).direct_base_only();
    let mut level = Level::new(&device, &raw, map, brick_layers(3), true);
    let sparse = level.sparse_capacity(27);
    level.f.state.gpu.as_mut().unwrap().whole_map = WholeMapCap {
        dense_slots: 3 * BRICK,
        sparse: BTreeMap::from([(27, sparse)]),
    };
    level.settle(&[0, 1, 2], &[0, 1, 2]);
    level.hint(1);
    assert!(level.step().pool_holds_whole_map);
    let window = level.window(2);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    assert!(!level.step().pool_holds_whole_map);
    level.leave(0);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([1, 2]));
    assert!(!level.step().pool_holds_whole_map);
    eprintln!("[ShResize] a whole-map pool gave up its report to shrink; ran on GPU");
}

/// A growth demand asked says once where it left the pools. While its caller
/// keeps that size no shrink goes below it; let go, the same ask does.
#[test]
fn a_shrink_goes_no_lower_than_a_need_took_the_pools_while_its_caller_keeps_that() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH need growth kept") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    let window = level.window(2);
    let shrink = ShPoolResize::Shrink(window);
    level.f.state.ask_pool_resize(shrink.clone()).unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    let small = level.f.state.pool_capacity();
    assert_eq!(level.f.state.take_need_growth(), None);

    level.want(0);
    level.step_until_sampled(0);
    level.step_until("the old pools drop", |level, _| level.step_now().is_none());
    let grown = level.f.state.take_need_growth();
    assert_eq!(grown, level.f.state.pool_capacity());
    assert_ne!(grown, small);
    assert_eq!(level.f.state.take_need_growth(), None, "once");

    level.leave(0);
    level.step();
    level.f.state.shrink_no_lower_than(grown.clone());
    level.f.state.ask_pool_resize(shrink.clone()).unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.f.state.pool_capacity(), grown);

    level.f.state.shrink_no_lower_than(None);
    level.f.state.ask_pool_resize(shrink).unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.f.state.pool_capacity(), small);
    eprintln!("[ShResize] a needed size was kept, then let go; ran on GPU");
}

/// A caller that lets nothing begin still hears that an ask the pools meet
/// already is done: it has no step to weigh. One they do not meet waits.
#[test]
fn an_ask_already_met_ends_while_no_resize_may_begin() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH ask met") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    level.f.state.permit_pool_resize(false);
    let whole = ShPoolResize::Regrow(level.window(6));
    level.f.state.ask_pool_resize(whole).unwrap();
    assert_eq!(level.f.state.pool_step(), None);
    level.step();
    let end = level.f.state.take_pool_resize_end();
    assert_eq!(end, Some(ShPoolResizeEnd::Done));
    assert_eq!(level.f.state.asked_pool_resize(), None);

    let shrink = ShPoolResize::Shrink(level.window(2));
    level.f.state.ask_pool_resize(shrink.clone()).unwrap();
    for _ in 0..4 {
        level.step();
    }
    assert_eq!(level.f.state.take_pool_resize_end(), None);
    assert_eq!(level.f.state.asked_pool_resize(), Some(&shrink));
    assert!(level.f.state.pool_step().is_some(), "a step to weigh");
    assert!(level.created().is_empty());
    eprintln!("[ShResize] a met ask ended unpermitted; ran on GPU");
}
