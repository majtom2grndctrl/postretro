//! GPU proofs that a planned resize a session began, however far it had come,
//! is undone with the session: the pools go back to what the level's load
//! made, and no part of the resize reaches the next session.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows), §7.8

use super::limit_tests::hold_dense_retirement;
use super::pool_resize_support::{Level, brick_layers};
use super::shared_storage_tests::{gpu_compose_words, gpu_sampled_words, read_words};
use super::window_price_tests::STREAMED_SH;
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip, live_label_bytes};
use crate::render::sh_streaming::{ShPoolResize, ShPoolResizeEnd, ShPoolStepKind, ShPoolStepStage};
use crate::render::uploads::stream_landing::LandingPolicy;

const LAYERS: u32 = 6;
const SCRATCH: [&str; 2] = [
    "Streamed SH Move Scratch Tiles",
    "Streamed SH Move Scratch Rows",
];

/// Six one-brick clusters with every sparse family, a layer each, none placed.
fn loaded(device: &GpuDevice, raw: &wgpu::Queue) -> Level {
    let map = SyntheticMap::new([4 * LAYERS, 4, 4], [1, 1, 1]);
    Level::new(device, raw, map, brick_layers(LAYERS), true)
}

/// What the pools and their tables hold on the ledger, once the lane dropped
/// what it was handed.
fn held(level: &mut Level) -> u64 {
    while level.f.state.growth.lane.has_out() || level.f.state.growth.lane.is_dropping() {
        let _ = level.f.state.growth.lane.settle();
    }
    live_label_bytes(&level.device, None, &STREAMED_SH)
        + live_label_bytes(&level.device, None, &SCRATCH)
}

/// The level's last session ends and a new one wants clusters 1 and 3, over
/// a clear of whatever the pools held. Where it put them, as the GPU says.
fn next_session(level: &mut Level) -> Vec<Vec<u32>> {
    level.mandatory.clear();
    level.optional.clear();
    level.ready.clear();
    let batch = ShDrainBatch {
        generation: level.f.state.generation + 1,
        content_tag: level.f.state.content_tag,
        target_reset: Some(vec![0]),
        ..ShDrainBatch::default()
    };
    level
        .f
        .state
        .drain(
            &level.device,
            &level.queue,
            &mut level.f.sh,
            &level.f.weights,
            batch,
        )
        .expect("the reset drains");
    // Until its clear lands, words of the old session stand: none is drawn.
    for drains in 0.. {
        if !level.drain().clearing {
            break;
        }
        assert!(drains < 64, "the clear ends");
    }
    for cluster in [1, 3] {
        level.want(cluster);
        level.step_until_sampled(cluster);
    }
    for _ in 0..16 {
        level.step();
    }
    level.assert_one_owner();
    let pools = level.f.state.gpu.as_ref().unwrap();
    let mut words = vec![
        gpu_compose_words(&level.f, &level.device, &level.queue),
        gpu_sampled_words(&level.f, &level.device, &level.queue),
    ];
    for section in [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION] {
        let pairs = &pools.live_sparse_family(section).unwrap().row_pairs;
        let count = (pairs.size() / 4) as usize;
        words.push(read_words(&level.device, &level.queue, pairs, count));
    }
    words
}

/// Clusters 4 and 5 resident at the pools' far end and a shrink to two layers
/// asked for, `drive` taking it as far as it should come: then undone.
fn restored_after(test: &str, drive: impl Fn(&mut Level)) {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    let mut level = loaded(&device, &raw);
    let first = held(&mut level);
    let sparse = [27, 41, 45].map(|section| level.sparse_capacity(section));
    level.settle(&[0, 1, 2, 3, 4, 5], &[4, 5]);
    level.f.state.growth.slice_bound = (1, 1, 4096);
    let small = level.window(2);
    let shrink = ShPoolResize::Shrink(small.clone());
    level.f.state.ask_pool_resize(shrink).unwrap();
    drive(&mut level);
    let created = level.created().len();
    let resized = level.shape() != brick_layers(LAYERS);
    if level
        .step_now()
        .is_some_and(|step| step.stage == ShPoolStepStage::Retiring)
    {
        // Its work is never done, as far as the pools can tell.
        hold_dense_retirement(&mut level.f);
    }
    let state = &mut level.f.state;
    state.permit_pool_resize(false);
    state.permit_pool_growth(false);
    state.expect_pool_growth_within(Some(small)).unwrap();

    state
        .restore_first_generation(&device, &level.f.sh, &level.f.weights)
        .expect("the pools go back");
    assert_eq!(level.shape(), brick_layers(LAYERS));
    assert_eq!(
        [27, 41, 45].map(|section| level.sparse_capacity(section)),
        sparse
    );
    let state = &mut level.f.state;
    assert_eq!(state.pool_step(), None, "nothing is open or retiring");
    assert_eq!(state.asked_pool_resize(), None);
    assert_eq!(state.take_pool_resize_end(), None);
    assert!(state.growth.cap().is_none(), "no size is kept off");
    let pools = state.gpu.as_ref().unwrap();
    assert!(pools.spread.is_none());
    assert_eq!(pools.retiring_capacity_bytes(), 0);
    // Pools at their first size keep the session they hold for the next
    // one's clear; those built over are empty.
    assert_eq!(state.installed.is_empty(), resized);
    assert_eq!(held(&mut level), first, "a row is left");

    let mut fresh = loaded(&device, &raw);
    fresh
        .f
        .state
        .set_landing_policy(LandingPolicy::FixedCount(2));
    assert!(
        next_session(&mut level) == next_session(&mut fresh),
        "the next session placed as over the level's load"
    );
    assert_eq!(level.shape(), brick_layers(LAYERS));
    assert_eq!(level.created().len(), created, "nothing resized again");

    // The refusals went too: a shrink asked now runs.
    let shrink = ShPoolResize::Shrink(level.window(3));
    level.f.state.ask_pool_resize(shrink).unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(3));
    level.assert_one_owner();
    eprintln!("[ShResize] {test}; ran on GPU");
}

// Records moved, words repointed, no generation made: the pool never left its
// first size, yet its cap and its scratch stood.
#[test]
fn a_restore_undoes_a_shrink_cleared_part_way() {
    restored_after("a_restore_undoes_a_shrink_cleared_part_way", |level| {
        level.step_until("a record moved", |level, _| {
            let counters = &level.f.state.growth.counters;
            counters.nodes_moved + counters.rows_moved > 0
                && level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Clearing)
        });
    });
}

#[test]
fn a_restore_undoes_a_shrink_that_copies() {
    restored_after("a_restore_undoes_a_shrink_that_copies", |level| {
        level.step_until("it copies", |level, _| level.f.state.growth.is_spreading());
    });
}

#[test]
fn a_restore_undoes_a_shrink_that_swapped() {
    restored_after("a_restore_undoes_a_shrink_that_swapped", |level| {
        level.step_until("it swapped", |level, _| {
            level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Retiring)
        });
    });
}

// The pools stand at their first size, with the small ones still to drop.
#[test]
fn a_restore_drops_what_a_regrow_to_the_first_size_retired() {
    let test = "a_restore_drops_what_a_regrow_to_the_first_size_retired";
    restored_after(test, |level| {
        assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
        let regrow = ShPoolResize::Regrow(level.window(LAYERS));
        level.f.state.ask_pool_resize(regrow).unwrap();
        level.step_until("it swapped back", |level, _| {
            level.stands_in(ShPoolStepKind::Regrow, ShPoolStepStage::Retiring)
        });
        assert_eq!(level.shape(), brick_layers(LAYERS));
    });
}
