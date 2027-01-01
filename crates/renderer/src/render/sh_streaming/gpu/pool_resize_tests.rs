//! GPU proofs of a planned resize's data: a shrink moves what demand holds
//! below the pool's new size and copies it across whole, a regrow copies it
//! back, and every frame meanwhile samples each probe's own tile, composed as
//! a pool that never changed size composes it.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use postretro_test_log_capture::LogCapture;

use super::pool_resize_support::{
    BRICK, Frames, Level, brick_layers, node_ends, split_layers, tail_resident, tail_resident_on,
};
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

/// A held level whose pools change size under a compose of a row a frame:
/// published at any point of it, its first drawn frame samples what a pool
/// that never changed size composes.
#[test]
fn a_level_published_part_way_through_a_resize_draws_as_one_that_never_resized() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH held compose across a resize")
    else {
        return;
    };
    let gpu = FixtureGpu::new(&device);
    let mut still = tail_resident_on(&gpu, &raw);
    let mut spreads = 0;
    for held_frames in [1, 3, 6, 10, 16, 40] {
        let mut level = tail_resident_on(&gpu, &raw);
        level.f.state.growth.slice_bound = (1, 1, 4096);
        level.frames = Frames::Held(3);
        let window = level.window(2);
        level
            .f
            .state
            .ask_pool_resize(ShPoolResize::Shrink(window))
            .unwrap();
        for _ in 0..held_frames {
            level.step();
        }
        let between = level.f.state.gpu.as_ref().unwrap();
        spreads += usize::from(between.retiring_capacity_bytes() > 0);
        level.frames = Frames::Compose;
        for frame in 0..8 {
            (level.mask, still.mask) = if frame < 4 {
                (LightTermMask::ALL, LightTermMask::ALL)
            } else {
                (dimmed(), dimmed())
            };
            level.step();
            still.step();
            level.assert_composes_as(&still, frame);
        }
    }
    eprintln!("[ShResize] published over {spreads} open generations; ran on GPU");
}
