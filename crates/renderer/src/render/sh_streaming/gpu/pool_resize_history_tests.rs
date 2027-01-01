//! Random histories of shrink, regrow, needed growth, install and eviction
//! over maps whose clusters share nodes, words and rows. After every drain no
//! slot has two owners and no word points past the live pool, and every frame
//! samples each probe's own tile.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use std::collections::BTreeSet;

use super::pool_resize_support::{Frames, Level, brick_layers, play_limits, split_layers};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::stored_nodes::equivalence_tests::Rng;
use crate::render::sh_streaming::{ShPoolResize, ShPoolStepStage};

/// How often a history did each thing that only counts if it happened.
#[derive(Debug, Default)]
struct Seen {
    moved: u64,
    created: usize,
    grown: u64,
    evicted: usize,
    resized: usize,
    /// Drains a placement was open across while a shrink cleared.
    held_open: usize,
}

fn wander(level: &mut Level, rng: &mut Rng, clusters: u32, layers: u32, drains: u32) -> Seen {
    let mut seen = Seen::default();
    let per_layer = level.shape().tiles_per_layer;
    for drain in 0..drains {
        if rng.chance(40) {
            let cluster = rng.below(clusters);
            match rng.below(5) {
                0 | 1 => level.want(cluster),
                2 => level.hint(cluster),
                _ => level.leave(cluster),
            }
        }
        if rng.chance(6) {
            let bound = |size: u32, rows| level.window_of(size * per_layer * 100 / 125, rows);
            let resize = if rng.chance(60) {
                // About what is held: often it fits only once records move.
                let held = level.f.state.held_storage().dense_slots;
                let size = held.div_ceil(per_layer).max(1) + rng.below(2);
                let rows = level.f.state.installed.len() as u32 + rng.below(3);
                ShPoolResize::Shrink(bound(size, rows))
            } else {
                ShPoolResize::Regrow(bound(1 + rng.below(layers), 1 + rng.below(clusters)))
            };
            level.f.state.ask_pool_resize(resize).unwrap();
        }
        if rng.chance(3) {
            level.f.state.withdraw_pool_resize();
        }
        // Refusals are short, so a history never stands still.
        level.f.state.permit_pool_resize(!rng.chance(10));
        level.f.state.permit_pool_growth(!rng.chance(10));

        let state = &level.f.state;
        seen.held_open +=
            usize::from(state.open_placement.is_some() && state.growth.cap().is_some());
        let outcome = level.step();
        level.assert_one_owner();
        seen.evicted += outcome.evicted.len();
        seen.resized += usize::from(level.f.state.take_pool_resize_end().is_some());
        if drain % 16 == 0
            && level
                .step_now()
                .is_some_and(|step| step.stage == ShPoolStepStage::Retiring)
        {
            // The old pool drops on its own thread: let some drops be prompt.
            device_idle(level);
        }
    }
    let counters = &level.f.state.growth.counters;
    seen.moved = counters.nodes_moved + counters.rows_moved;
    seen.grown = counters.swapped;
    seen.created = level.created().len();
    seen
}

/// The first part held, a row or two composing a frame, then published with
/// whatever that left over, and played on. Every frame's reading holds a
/// sampled probe to its own composed tile throughout.
fn wander_held_then_drawn(level: &mut Level, rng: &mut Rng, clusters: u32, layers: u32) -> Seen {
    level.frames = Frames::Held(2);
    let held = wander(level, rng, clusters, layers, 100);
    level.frames = Frames::Compose;
    let drawn = wander(level, rng, clusters, layers, 260);
    Seen {
        evicted: held.evicted + drawn.evicted,
        resized: held.resized + drawn.resized,
        held_open: held.held_open + drawn.held_open,
        // Counted since the level was made.
        ..drawn
    }
}

fn device_idle(level: &Level) {
    level
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
}

/// Everything asked for, permitted, with a mandatory cluster as play always
/// has: the history ends with every wanted cluster sampled.
fn come_to_rest(level: &mut Level) {
    level.want(0);
    level.f.state.permit_pool_resize(true);
    level.f.state.permit_pool_growth(true);
    let wanted: BTreeSet<u32> = level.mandatory.clone();
    level.step_until("the history came to rest", |level, _| {
        level.step_now().is_none() && level.f.state.sampleable.is_superset(&wanted)
    });
    level.assert_one_owner();
}

#[test]
fn random_histories_of_resizes_and_installs_keep_one_owner_a_slot() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize histories") else {
        return;
    };
    let mut total = Seen::default();
    // Priced clock reads stop a drain part way through a placement.
    for (seed, read_ns) in [(0x5EA1_u64, 0), (0xD00D, 20_000), (0xB1A5, 60_000)] {
        let mut rng = Rng(seed);
        // One-brick clusters, two of them naming a neighbour's brick too, and
        // a row whose home is not its brick's.
        let map = SyntheticMap::new([32, 4, 4], [1, 1, 1])
            .direct_base_only()
            .with_entries_per_row(2)
            .with_halo_brick(1, 0)
            .with_halo_brick(5, 4)
            .with_sparse_row_home(6, 7);
        let mut level = Level::new(&device, &raw, map, brick_layers(8), true);
        level.settle(&[0, 1, 2, 3, 4, 5, 6, 7], &[2, 6, 7]);
        level.f.state.growth.slice_bound = (1 + rng.below(128), 1 << 10, 64);
        level.f.state.limits = play_limits(read_ns);
        let shared = wander_held_then_drawn(&mut level, &mut rng, 8, 8);
        come_to_rest(&mut level);

        // Merged nodes of eight tiles beside single ones, over split layers.
        let map = SyntheticMap::new([48, 8, 8], [2, 2, 2])
            .direct_base_only()
            .with_empty_rows(27, &(0..48).collect::<Vec<_>>())
            .with_density_levels(&[1, 2, 1, 2, 1, 1])
            .with_node_scales(&[1, 1, 1, 0, 1, 0]);
        let mut level = Level::new(&device, &raw, map, split_layers(9), false);
        level.settle(&[0, 1, 2, 3, 4, 5], &[1, 4, 5]);
        level.f.state.growth.slice_bound = (1 + rng.below(16), 1 << 10, 64);
        level.f.state.limits = play_limits(read_ns);
        let merged = wander_held_then_drawn(&mut level, &mut rng, 6, 9);
        come_to_rest(&mut level);
        for seen in [shared, merged] {
            total.moved += seen.moved;
            total.created += seen.created;
            total.grown += seen.grown;
            total.evicted += seen.evicted;
            total.resized += seen.resized;
            total.held_open += seen.held_open;
        }
    }
    assert!(
        total.moved > 20
            && total.created > 10
            && total.grown > 2
            && total.evicted > 20
            && total.resized > 10
            && total.held_open > 5,
        "a history that did too little proves nothing: {total:?}"
    );
    eprintln!("[ShResize] histories kept one owner a slot: {total:?}; ran on GPU");
}
