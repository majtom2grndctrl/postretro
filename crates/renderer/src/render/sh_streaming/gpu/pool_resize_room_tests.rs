//! GPU proofs of the room a planned shrink makes: what it evicts and what it
//! spares, and how installs, departures and open placements go on around it.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use super::pool_resize_support::{
    BRICK, Frames, Level, brick_layers, node_ends, play_limits, tail_resident,
};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::{ShPoolResize, ShPoolResizeEnd, ShPoolStepKind, ShPoolStepStage};

/// A cluster that fits the new size places while the shrink copies, its
/// writes landing in both pools. After the swap the small pool is what a
/// placement is sized against: one more asks a growth.
#[test]
fn installs_go_on_through_a_shrink_and_size_against_the_small_pool_after_it() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH install across a shrink") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    level.f.state.growth.slice_bound = (1, 1, 4096);
    let window = level.window(3);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    level.step_until("the shrink copies", |level, _| {
        level.f.state.growth.is_spreading()
    });
    level.want(0);
    let outcome = level.step();
    assert_eq!(outcome.placed, [0], "no hold keeps it out");
    assert!(level.f.state.growth.is_spreading(), "before the swap");
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(3));
    assert_eq!(level.f.state.sampleable, BTreeSet::from([0, 4, 5]));

    // Six layers held it; three do not.
    level.want(1);
    let outcome = level.step();
    assert!(outcome.placed.is_empty());
    assert!(outcome.pool_held, "it asks today's growth");
    level.step_until_sampled(1);
    assert!(level.shape().layers >= 4);
    level.assert_one_owner();
    eprintln!("[ShResize] installs went on across a shrink; ran on GPU");
}

/// Until the swap, room past the new size is no room: an optional cluster is
/// refused though the live pool has five free layers.
#[test]
fn nothing_new_places_past_a_shrinks_size_from_the_drain_it_begins() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH capped placement") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    let window = level.window(2);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    level.step();
    assert!(level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Clearing));
    level.step_until("both residents moved", |level, _| {
        node_ends(level).iter().all(|&end| end <= 2 * BRICK)
    });
    assert_eq!(level.shape(), brick_layers(6), "before any swap");
    level.hint(0);
    let outcome = level.step();
    assert_eq!(outcome.pool_refused, [0]);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);

    // The control: with no shrink open the same cluster places.
    let mut level = tail_resident(&device, &raw);
    level.hint(0);
    assert_eq!(level.step().placed, [0]);
    eprintln!("[ShResize] placement stayed below the new size; ran on GPU");
}

/// Optional residents go only once the moves find no room, in the
/// controller's order, and no more of them than the rest needs.
#[test]
fn a_shrink_evicts_optional_residents_only_when_its_moves_find_no_room() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink victims") else {
        return;
    };
    for (layers, evicted) in [(4, vec![]), (3, vec![0]), (2, vec![0, 1])] {
        let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]).direct_base_only();
        let mut level = Level::new(&device, &raw, map, brick_layers(6), true);
        level.settle(&[0, 1, 2, 3, 4, 5], &[0, 1, 4, 5]);
        level.hint(0);
        level.hint(1);
        let window = level.window(layers);
        level
            .f
            .state
            .ask_pool_resize(ShPoolResize::Shrink(window))
            .unwrap();
        let mut gone: Vec<u32> = Vec::new();
        level.step_until("the shrink ended", |level, outcome| {
            gone.extend(&outcome.evicted);
            let done = level.f.state.take_pool_resize_end() == Some(ShPoolResizeEnd::Done);
            assert_eq!(outcome.pool_resized, done, "told as it ends");
            done
        });
        assert!(!level.step().pool_resized, "told once");
        assert_eq!(gone, evicted, "to {layers} layers");
        assert_eq!(level.shape(), brick_layers(layers));
        assert!(
            level
                .f
                .state
                .sampleable
                .is_superset(&BTreeSet::from([4, 5]))
        );
        level.assert_one_owner();
    }
    eprintln!("[ShResize] victims went only for want of room; ran on GPU");
}

/// A record over the new end moves later in the same pass than one that found
/// no room, and leaves the room that one needs: no optional cluster goes.
#[test]
fn a_move_that_frees_room_spares_the_optional_clusters() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH straddling move") else {
        return;
    };
    // 64 slots, then nodes of eight and of one.
    let levels = [0, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    let map = SyntheticMap::new([52, 4, 4], [1, 1, 1])
        .direct_base_only()
        .with_empty_rows(27, &(0..13).collect::<Vec<_>>())
        .with_density_levels(&levels);
    let shape = AtlasShape {
        tiles_per_row: 37,
        tiles_per_layer: 74,
        layers: 2,
        slots: 148,
    };
    let mut level = Level::new(&device, &raw, map, shape, false);
    // What stays: one slot at 8, eight at 67 across the end, 64 past it. Free
    // below: eight slots, and 58 beside the seven the eight at 67 hold.
    level.settle(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 0], &[2, 12, 0]);
    let nodes = &level.f.state.node_slots;
    let mut ranges: Vec<_> = nodes
        .iter()
        .map(|(_, range)| (range.start, range.len))
        .collect();
    ranges.sort_unstable();
    assert_eq!(ranges, [(8, 1), (67, 8), (75, 64)]);
    level.hint(2);
    let window = level.window_of(59, 13);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape().layers, 1);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([0, 2, 12]));
    eprintln!("[ShResize] a move's room was used before a victim's; ran on GPU");
}

/// The controller names victims against a mandatory set alone: without one a
/// shrink short of room waits, and goes on once something is mandatory.
#[test]
fn a_shrink_short_of_room_waits_while_nothing_is_mandatory() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink with no demand") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    level.hint(4);
    level.hint(5);
    let window = level.window(1);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    level.step_until("the shrink is short of room", |_, outcome| {
        outcome.victims_wanted
    });
    for _ in 0..8 {
        assert!(level.step().evicted.is_empty());
        assert_eq!(level.f.state.take_pool_resize_end(), None);
    }
    level.want(5);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([5]));
    eprintln!("[ShResize] a shrink waited for a mandatory set; ran on GPU");
}

/// Departures the clock spreads over drains go first, the one that frees
/// nothing included: meanwhile the shrink neither moves a record nor ends.
#[test]
fn a_shrink_waits_for_every_departure_before_it_moves_or_ends() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink behind departures") else {
        return;
    };
    // Cluster 1 stores all that cluster 0 does.
    let map = SyntheticMap::new([32, 4, 4], [1, 1, 1]).with_halo_brick(1, 0);
    let mut level = Level::new(&device, &raw, map, brick_layers(8), true);
    let all: Vec<u32> = (0..8).collect();
    level.settle(&all, &all);
    let window = level.window(3);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    level.step_until("the shrink is short of room", |_, outcome| {
        outcome.victims_wanted
    });
    level.f.state.limits = play_limits(400_000);
    let leaving = 0..5;
    for cluster in leaving.clone() {
        level.leave(cluster);
    }
    let mut waited = 0;
    level.step_until("every departure left", |level, _| {
        let left = leaving
            .clone()
            .any(|id| level.f.state.installed.contains_key(&id));
        if left {
            waited += 1;
            assert_eq!(level.f.state.growth.counters.nodes_moved, 0);
        }
        assert_eq!(level.f.state.take_pool_resize_end(), None);
        !left
    });
    assert!(waited > 2, "they left over drains: {waited}");
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([5, 6, 7]));
    eprintln!("[ShResize] a shrink stood behind {waited} drains of departures; ran on GPU");
}

/// A placement the clock spreads over drains names a node past the new end:
/// the node keeps its place until the placement is sent, and moves after. The
/// pass that left it was not short of room, so the optional cluster stays.
#[test]
fn a_record_an_open_placement_names_moves_only_once_it_is_sent() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH move beside a placement") else {
        return;
    };
    // Cluster 1 stores cluster 0's brick beside its own.
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]).with_halo_brick(1, 0);
    let mut level = Level::new(&device, &raw, map, brick_layers(6), true);
    level.settle(&[5, 2, 3, 4, 0], &[5, 0]);
    level.hint(5);
    let (node, range) = level.f.state.node_slots.iter().next().unwrap();
    assert_eq!(range.start, 4 * BRICK);
    level.f.state.limits = play_limits(150_000);
    let names_it = |level: &Level| {
        let open = level.f.state.open_placement.as_ref();
        open.is_some_and(|open| open.journal.named_nodes().any(|at| at == node))
    };
    level.want(1);
    level.step_until("the placement names it", |level, _| names_it(level));
    let window = level.window_of(3 * BRICK * 100 / 125, 6);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    let mut named = 0;
    level.step_until("the shared node moved", |level, _| {
        let start = level.f.state.node_slots.get(node).unwrap().start;
        if names_it(level) && level.f.state.growth.cap().is_some() {
            named += 1;
            assert_eq!(start, 4 * BRICK, "it stands while named");
        }
        start != 4 * BRICK
    });
    assert!(named > 1, "the shrink ran beside the placement: {named}");
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    level.step_until_sampled(1);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([0, 1, 5]));
    level.assert_one_owner();
    eprintln!("[ShResize] a named node waited {named} drains to move; ran on GPU");
}

/// A placement holding the last room below the new size is undone after the
/// pass that found none: its room comes back uncounted, so the shrink looks
/// again before it ends for want of room.
#[test]
fn a_shrink_short_beside_a_placement_looks_again_once_it_is_undone() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink beside an undo") else {
        return;
    };
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]);
    let mut level = Level::new(&device, &raw, map, brick_layers(6), true);
    level.settle(&[0, 1, 2, 3], &[0, 1, 3]);
    level.f.state.limits = play_limits(250_000);
    level.want(4);
    level.step_until("the placement took the free brick", |level, _| {
        let state = &level.f.state;
        state.open_placement.is_some() && state.dense_slots.free_ranges().next().is_none()
    });
    let window = level.window_of(3 * BRICK * 100 / 125, 6);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    level.step_until("the pass is short", |_, outcome| outcome.victims_wanted);
    assert!(level.f.state.open_placement.is_some());
    level.leave(4);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([0, 1, 3]));
    level.assert_one_owner();
    eprintln!("[ShResize] a shrink looked again after an undo; ran on GPU");
}

/// A demanded cluster leaves in the drain that finds no victim to evict: the
/// shrink takes the room it left, and does not end for want of it.
#[test]
fn a_shrink_short_of_room_takes_what_a_departure_just_freed() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink after departure") else {
        return;
    };
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]);
    let mut level = Level::new(&device, &raw, map, brick_layers(6), true);
    level.settle(&[0, 1, 2, 3, 4, 5], &[3, 4, 5]);
    let window = level.window(2);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    level.step_until("the shrink is short of room", |_, outcome| {
        outcome.victims_wanted
    });
    level.leave(3);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(2));
    assert_eq!(level.f.state.sampleable, BTreeSet::from([4, 5]));
    eprintln!("[ShResize] a departure's room was taken; ran on GPU");
}

/// A shrink to two layers with 4 and 5 demanded and optional cluster 0 placed
/// just before it, so the shrink is short of room while 0's install lands and
/// its compose is still to come.
fn shrink_beside_an_arrival(device: &GpuDevice, raw: &wgpu::Queue) -> Level {
    let mut level = tail_resident(device, raw);
    level.hint(0);
    assert_eq!(level.step().placed, [0]);
    let window = level.window(2);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    level
}

fn landed_unsampled(level: &Level, cluster: u32) -> bool {
    let state = &level.f.state;
    let landed = state.installed.get(&cluster).is_some_and(|at| at.landed);
    landed && !state.sampleable.contains(&cluster)
}

/// The controller names only what is sampled, so the last optional cluster in
/// the way is no victim until its compose and its promotion are done.
#[test]
fn a_shrink_short_of_room_waits_for_a_landed_cluster_to_turn_sampleable() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink beside an arrival") else {
        return;
    };
    let mut level = shrink_beside_an_arrival(&device, &raw);
    let (mut waited, mut gone, mut end) = (0, Vec::<u32>::new(), None);
    level.step_until("the shrink ended", |level, outcome| {
        waited += u32::from(outcome.victims_wanted && landed_unsampled(level, 0));
        gone.extend(&outcome.evicted);
        end = level.f.state.take_pool_resize_end();
        end.is_some()
    });
    assert_eq!(end, Some(ShPoolResizeEnd::Done));
    assert!(waited > 0, "it was short while the cluster was on its way");
    assert_eq!(gone, [0]);
    assert_eq!(level.shape(), brick_layers(2));
    assert_eq!(level.f.state.sampleable, BTreeSet::from([4, 5]));
    level.assert_one_owner();
    eprintln!("[ShResize] a shrink waited {waited} drains for its victim; ran on GPU");
}

/// A level no frame draws, or whose every compose is refused, promotes no
/// cluster: the shrink ends rather than wait for one, and once frames compose
/// again the next ask fits.
#[test]
fn a_shrink_ends_when_no_compose_will_make_the_landed_cluster_sampleable() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink with no compose") else {
        return;
    };
    for frames in [Frames::None, Frames::Refused] {
        let mut level = shrink_beside_an_arrival(&device, &raw);
        level.frames = frames;
        let mut end = None;
        level.step_until("the shrink ended", |level, outcome| {
            end = level.f.state.take_pool_resize_end();
            assert!(!outcome.pool_resized, "the pools kept their size");
            end.is_some()
        });
        assert_eq!(end, Some(ShPoolResizeEnd::DoesNotFit));
        assert!(!level.step().pool_resized);
        assert!(landed_unsampled(&level, 0), "it never turned sampleable");
        assert_eq!(level.shape(), brick_layers(6));

        level.frames = Frames::Compose;
        level.step_until_sampled(0);
        let window = level.window(2);
        level
            .f
            .state
            .ask_pool_resize(ShPoolResize::Shrink(window))
            .unwrap();
        assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
        assert_eq!(level.f.state.sampleable, BTreeSet::from([4, 5]));
    }
    eprintln!("[ShResize] a shrink ended with no compose to come; ran on GPU");
}
