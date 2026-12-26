//! GPU proofs of a planned resize's data: a shrink moves what demand holds
//! below the pool's new size and copies it across whole, a regrow copies it
//! back, and every frame meanwhile samples each probe's own tile, composed as
//! a pool that never changed size composes it.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use postretro_test_log_capture::LogCapture;

use super::pool_resize_support::{BRICK, Level, brick_layers, play_limits, split_layers};
use super::shared_storage_tests::{gpu_sampled_words, read_words};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::{
    PROBE_INDIRECTION_SLOT_SHIFT, PoolRange, ShPoolResize, ShPoolResizeEnd, ShPoolStepKind,
    ShPoolStepStage,
};
use crate::render::stream_thread::StreamThread;
use crate::render::uploads::SliceBound;
use crate::render::uploads::stream_landing::LandingPolicy;

/// Six one-brick clusters, every sparse family baked, over a layer each; the
/// last two resident, at the pool's far end.
fn tail_resident(device: &GpuDevice, raw: &wgpu::Queue) -> Level {
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]).with_entries_per_row(3);
    let mut level = Level::new(device, raw, map, brick_layers(6), true);
    level.settle(&[0, 1, 2, 3, 4, 5], &[4, 5]);
    level
}

fn node_ends(level: &Level) -> Vec<u32> {
    let slots = &level.f.state.node_slots;
    slots.iter().map(|(_, range)| range.end()).collect()
}

#[test]
fn a_shrink_and_a_regrow_keep_every_resident_record_whole_at_every_drain() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH pool shrink") else {
        return;
    };
    let capture = LogCapture::start();
    let mut level = tail_resident(&device, &raw);
    let whole = level.sparse_capacity(27);
    // A record a slice, so every phase takes many drains.
    level.f.state.growth.slice_bound = (1, 1, 4096);
    assert!(node_ends(&level).iter().all(|&end| end > 2 * BRICK));

    let window = level.window(2);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    let mut moving = 0;
    let end = loop {
        let outcome = level.step();
        assert!(!outcome.pool_held, "a planned resize holds no install");
        assert!(outcome.evicted.is_empty(), "nothing demanded leaves");
        moving += usize::from(level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Clearing));
        if let Some(end) = level.f.state.take_pool_resize_end() {
            break end;
        }
        if level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Retiring) {
            break level.step_to_end();
        }
    };
    assert_eq!(end, ShPoolResizeEnd::Done);
    assert!(moving > 4, "the moves spread over drains: {moving}");
    assert_eq!(level.shape(), brick_layers(2));
    let small = level.sparse_capacity(27);
    assert!(small.0 < whole.0 && small.1 < whole.1);
    let counters = &level.f.state.growth.counters;
    assert_eq!(counters.nodes_moved, 2);
    assert!(counters.rows_moved >= 3, "a row of every family moved");
    level.assert_one_owner();

    // Back to the whole map, by the size its caller names.
    let whole_map = level.window(6);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Regrow(whole_map))
        .unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(6));
    assert_eq!(level.sparse_capacity(27), whole);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([4, 5]));
    level.assert_one_owner();
    // The regrown room takes the rest of the map.
    for cluster in 0..4 {
        level.want(cluster);
    }
    for cluster in 0..4 {
        level.step_until_sampled(cluster);
    }
    assert_eq!(level.shape(), brick_layers(6));
    capture.assert_not_logged(log::Level::Warn, "mandatory demand outgrew");
    eprintln!("[ShResize] shrunk and regrown with every record whole; ran on GPU");
}

/// Merged nodes of eight tiles over layers of three rows of four: the moved
/// run leaves its row and layer in pieces, some onto the layer they came
/// from, and each of the node's 512 probes names it all along.
#[test]
fn a_merged_node_moved_live_is_sampled_at_its_own_slots_at_every_drain() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH merged node move") else {
        return;
    };
    let map = SyntheticMap::new([24, 8, 8], [2, 2, 2])
        .direct_base_only()
        .with_empty_rows(27, &(0..24).collect::<Vec<_>>())
        .with_density_levels(&[1, 1, 1])
        .with_node_scales(&[1, 1, 1]);
    let mut level = Level::new(&device, &raw, map, split_layers(2), false);
    level.settle(&[0, 1, 2], &[1]);
    let range = |level: &Level| {
        let ranges: Vec<PoolRange> = level.f.state.node_slots.iter().map(|(_, at)| at).collect();
        assert_eq!(ranges.len(), 1);
        ranges[0]
    };
    assert_eq!(range(&level), PoolRange { start: 8, len: 8 });

    let window = level.window_of(9, 8);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), split_layers(1));
    assert_eq!(range(&level), PoolRange { start: 0, len: 8 });
    level.assert_one_owner();
    eprintln!("[ShResize] a merged node moved across layers; ran on GPU");
}

/// Landing a copy at a time, a merged node's 512 probes still turn to its new
/// slots in one drain: no frame samples it half at one range, half at another.
/// Every brick it covers composes again there.
#[test]
fn a_merged_nodes_words_land_together_however_small_a_slice_is() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH merged node words") else {
        return;
    };
    let map = SyntheticMap::new([24, 8, 8], [2, 2, 2])
        .direct_base_only()
        .with_empty_rows(27, &(0..24).collect::<Vec<_>>())
        .with_density_levels(&[1, 1, 1])
        .with_node_scales(&[1, 1, 1]);
    let mut level = Level::new(&device, &raw, map, split_layers(2), false);
    level.f.state.set_landing_bound(SliceBound {
        bytes: 256,
        copies: 1,
    });
    let thread = StreamThread::spawn(device.clone()).expect("spawn the stream thread");
    level.f.state.attach_stream(&thread, &Default::default());
    level.settle(&[0, 1, 2], &[1]);
    level.f.state.set_landing_policy(LandingPolicy::Bounded);
    let window = level.window_of(9, 8);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    // Which range each drain's frame samples the node at, and what the drain
    // landed.
    let mut at = Vec::new();
    let mut landed = Vec::new();
    let mut marked = Vec::new();
    while !level.f.state.growth.is_creating() {
        thread.wait_idle();
        let before = level.f.state.meter.landed_slices();
        level.drain();
        let state = &level.f.state;
        let rows = (0..24).filter(|row| state.indirect_dirty_rows.contains(row));
        marked.push(rows.collect::<Vec<u32>>());
        level.compose();
        level.check();
        let after = level.f.state.meter.landed_slices();
        landed.push((
            after.slices - before.slices,
            after.copies - before.copies,
            after.bytes - before.bytes,
        ));
        let words = gpu_sampled_words(&level.f, &device, &level.queue);
        let ranges: BTreeSet<u32> = words
            .into_iter()
            .filter(|&word| word != 0)
            .map(|word| (word >> PROBE_INDIRECTION_SLOT_SHIFT) / 8)
            .collect();
        assert_eq!(ranges.len(), 1, "sampled at {ranges:?}");
        at.extend(ranges);
        assert!(at.len() < 200, "the node never moved");
    }
    let turned = at.iter().position(|&range| range == 0).expect("it moved");
    assert!(at[turned..].iter().all(|&range| range == 0));
    assert!(
        landed[..turned].iter().any(|&(slices, ..)| slices > 0),
        "its copies landed in an earlier drain: {landed:?}"
    );
    // Every brick under it composes again from that drain, and no other.
    assert_eq!(marked[turned], [2, 3, 8, 9, 14, 15, 20, 21]);
    let (slices, copies, bytes) = landed[turned];
    assert_eq!(slices, 1, "{landed:?}");
    assert!(copies > 1 && bytes > 256, "past the bound: {landed:?}");
    eprintln!("[ShResize] a merged node's words landed together, {landed:?}; ran on GPU");
}

/// A row longer than the buffer its copy bounces through, its light indices
/// marked: the moved row's lights, tiles and entry offsets are the old ones,
/// and its pair names them.
#[test]
fn a_moved_row_keeps_every_entry_in_order() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH row move") else {
        return;
    };
    const ENTRIES: u32 = 700;
    let map = SyntheticMap::new([12, 4, 4], [1, 1, 1])
        .direct_base_only()
        .with_entries_per_row(ENTRIES);
    let mut level = Level::new(&device, &raw, map, brick_layers(3), true);
    level.settle(&[0, 1, 2], &[2]);
    let row = |level: &Level| {
        let pool = &level.f.state.sparse_pools[&27];
        let (row, entries, tiles) = pool.live_rows_from(0).next().unwrap();
        assert_eq!(row, 2);
        (entries, tiles)
    };
    let before = row(&level);
    assert!(u64::from(before.1.len) * 2 > 64 * 1024);
    // Nothing composes from here: no shader reads the marks as lights.
    let marks: Vec<u32> = (0..ENTRIES).map(|at| 0x5A00_0000 + at).collect();
    let lights = |level: &Level| {
        let pools = level.f.state.gpu.as_ref().unwrap();
        pools.live_sparse_family(27).unwrap().lights
    };
    raw.write_buffer(
        &lights(&level),
        u64::from(before.0.start) * 4,
        &u32_bytes(&marks),
    );

    let window = level.window(1);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    for _ in 0..64 {
        level.drain();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        level.check();
        if level.shape().layers == 1 {
            break;
        }
    }
    assert_eq!(level.shape().layers, 1, "the shrink swapped");
    let after = row(&level);
    assert!(after.0.end() <= level.sparse_capacity(27).0 && after.0 != before.0);
    let held = read_words(
        &device,
        &level.queue,
        &lights(&level),
        after.0.end() as usize,
    );
    assert_eq!(held[after.0.start as usize..], marks);
    eprintln!("[ShResize] a long row moved entry for entry; ran on GPU");
}

/// Fewer terms than [`LightTermMask::ALL`]: every row composes again.
fn dimmed() -> LightTermMask {
    let mut mask = LightTermMask::ALL;
    mask.set_enabled(LightTermMask::INDIRECT_STATIC, false);
    mask.set_enabled(LightTermMask::BAKED_DIRECT_STATIC, false);
    mask
}

/// A slice lands its first record's copy, then the lights change, then the
/// words that name the copy land. The frame they land in, and each after it,
/// samples what a pool that never moved a record composes.
#[test]
fn lights_changing_between_a_moves_copy_and_its_words_leave_no_stale_tile() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH compose across a move") else {
        return;
    };
    let mut still = tail_resident(&device, &raw);
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]).with_entries_per_row(3);
    let mut level = Level::new(&device, &raw, map, brick_layers(6), true);
    // A few copies a slice: one move lands over many drains.
    level.f.state.set_landing_bound(SliceBound {
        bytes: 1 << 20,
        copies: 4,
    });
    let thread = StreamThread::spawn(device.clone()).expect("spawn the stream thread");
    level.f.state.attach_stream(&thread, &Default::default());
    level.settle(&[0, 1, 2, 3, 4, 5], &[4, 5]);
    level.f.state.set_landing_policy(LandingPolicy::Bounded);

    let window = level.window(2);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
    let mut split = 0;
    let mut changed = 0;
    let mut frames = 0;
    // To the pool being clear: nothing here waits on the upload thread.
    while !level.f.state.growth.is_creating() {
        thread.wait_idle();
        let words_named = level.f.state.compose_words.clone();
        level.drain();
        still.drain();
        let out = level.f.state.stream_out() > 0;
        let moved = level.f.state.growth.counters.nodes_moved > 0;
        // One change while a move is part landed, a new one for each drain
        // that asked for none.
        if out && moved && words_named == level.f.state.compose_words {
            split += 1;
            if split % 3 == 1 {
                changed += 1;
                let next = if level.mask == LightTermMask::ALL {
                    dimmed()
                } else {
                    LightTermMask::ALL
                };
                (level.mask, still.mask) = (next, next);
            }
        }
        level.compose();
        still.compose();
        level.check();
        level.assert_composes_as(&still, frames);
        frames += 1;
        assert!(frames < 600, "the pool never cleared");
    }
    assert!(changed > 1, "the lights changed under a part-landed move");
    eprintln!("[ShResize] {changed} light changes met a part-landed move; ran on GPU");
}

/// The same from the ask to the drop, the lights changing every third frame:
/// the new generation's copies, its second compose and the swap included.
#[test]
fn a_whole_resize_composes_as_a_pool_that_never_changed_size() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH compose across a resize") else {
        return;
    };
    let mut still = tail_resident(&device, &raw);
    let mut level = tail_resident(&device, &raw);
    level.f.state.growth.slice_bound = (1, 1, 4096);
    let mut frame = 0;
    for resize in [
        ShPoolResize::Shrink(level.window(2)),
        ShPoolResize::Regrow(level.window(5)),
    ] {
        level.f.state.ask_pool_resize(resize).unwrap();
        level.step_until("the resize ended", |level, _| {
            frame += 1;
            if frame % 3 == 0 {
                level.mask = if level.mask == LightTermMask::ALL {
                    dimmed()
                } else {
                    LightTermMask::ALL
                };
            }
            still.drain();
            // The frame `level` just drew went out under the last mask.
            still.compose();
            still.mask = level.mask;
            level.assert_composes_as(&still, frame);
            level.f.state.take_pool_resize_end() == Some(ShPoolResizeEnd::Done)
        });
    }
    assert_eq!(level.shape(), brick_layers(5));
    eprintln!("[ShResize] {frame} frames composed alike across a resize; ran on GPU");
}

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
            level.f.state.take_pool_resize_end() == Some(ShPoolResizeEnd::Done)
        });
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
