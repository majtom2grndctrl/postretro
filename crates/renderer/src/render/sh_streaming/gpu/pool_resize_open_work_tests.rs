//! GPU proofs of what a resize does beside a placement still open: its slices
//! leave the ranges it holds past either size, a slice past one is refused by
//! name, and a move sends none of the words it has written.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use super::pool_resize_support::{BRICK, Level, brick_layers, play_limits, tail_resident};
use super::shared_storage_tests::gpu_compose_words;
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::drain_limits::DrainBudget;
use crate::render::sh_streaming::gpu::growth::write_growth_slice;
use crate::render::sh_streaming::placement::{OpenPlacement, PlaceAdvance, PlacePhase};
use crate::render::sh_streaming::requests::WordRequest;
use crate::render::sh_streaming::{
    INDIRECT_DELTA_ID, PoolRange, ShPoolBound, ShPoolResize, ShPoolResizeEnd,
};

/// Each step takes its first records of a drain and no more.
const ONE_RECORD_NS: u64 = 700_000;

fn ask(level: &mut Level, resize: ShPoolResize) {
    level.f.state.ask_pool_resize(resize).unwrap();
}

/// Frames until the resize's first slice is out.
fn step_until_it_copies(level: &mut Level) {
    level.f.state.growth.slice_log.clear();
    level.step_until("the resize copies", |level, _| {
        level.f.state.growth.is_spreading()
    });
}

/// The resize's last slice is sent: its walk has passed every record.
fn walked(level: &Level) -> bool {
    let slices = &level.f.state.growth.slice_log;
    slices.last().is_some_and(|slice| slice.last)
}

/// `cluster`, wanted, its placement stopped as its room was found.
fn open_at_the_fit(level: &mut Level, cluster: u32) -> OpenPlacement {
    level.want(cluster);
    let prepared = level.prepared(cluster);
    let mut open = OpenPlacement::new(&prepared, true);
    let advanced = level.f.state.advance_placement(&mut open, &prepared);
    assert!(matches!(advanced, Ok(PlaceAdvance::Open)));
    assert_eq!(open.phase, PlacePhase::Fit);
    open
}

/// `cluster`, resident, leaves whole.
fn depart(level: &mut Level, cluster: u32) {
    level.leave(cluster);
    let f = &mut level.f;
    let mut request = WordRequest::default();
    let references = f.sh.depth_tiles.references();
    assert!(f.state.evict(&mut request, references, cluster).unwrap());
    f.state
        .stage_word_changes(&mut request, references)
        .unwrap();
    f.state
        .flush_mover_releases(&mut request, &mut f.sh.mover_channel)
        .unwrap();
    f.state
        .send_words(
            &level.device,
            &level.queue,
            &f.sh.mover_channel,
            f.sh.depth_tiles.references(),
            request,
        )
        .unwrap();
}

/// Six bricks over six layers of 64 slots: 5, 1 and 0 resident from slot 0,
/// 0 of eight slots alone. Cluster 4 stores one slot, and 5's brick.
fn shared_brick(device: &GpuDevice, raw: &wgpu::Queue) -> Level {
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1])
        .with_density_levels(&[1, 0, 0, 0, 2, 0])
        .with_halo_brick(4, 5);
    let mut level = Level::new(device, raw, map, brick_layers(6), true);
    level.settle(&[5, 1, 0], &[5, 1, 0]);
    // A node a slice.
    level.f.state.growth.slice_bound = (1, 1, 4096);
    level
}

/// Cluster 4's placement stopped at its nodes, 5 gone since it found room:
/// its own slot took the hole 5's brick left, and that brick ends past the
/// third layer. Returns where it ends.
fn open_past_three_layers(level: &mut Level) -> u32 {
    let mut open = open_at_the_fit(level, 4);
    depart(level, 5);
    let state = &mut level.f.state;
    open.phase = PlacePhase::NodeRefs;
    assert!(state.place_node_refs(&mut open).unwrap());
    open.phase = PlacePhase::ClosureOrder;
    let nodes = &state.node_slots;
    let ends = open.journal.named_nodes().map(|at| nodes.get(at).unwrap());
    let end = ends.map(PoolRange::end).max().unwrap();
    assert!(end > 3 * BRICK && end <= 6 * BRICK, "ends at {end}");
    state.open_placement = Some(open);
    state.limits = play_limits(ONE_RECORD_NS);
    end
}

/// The walk has gone past every record while `cluster`'s placement holds one
/// ending at `end`.
fn walk_beside(level: &mut Level, cluster: u32, end: u32) {
    while !walked(level) {
        level.step();
        assert_eq!(level.f.state.open_placement_cluster(), Some(cluster));
        assert_eq!(level.f.state.dense_slots.capacity, end);
    }
}

#[test]
fn a_shrink_leaves_the_slots_an_open_placement_holds_past_its_size() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink beside slots") else {
        return;
    };
    let mut level = shared_brick(&device, &raw);
    let window = level.window_of(3 * BRICK * 100 / 125, 6);
    ask(&mut level, ShPoolResize::Shrink(window));
    step_until_it_copies(&mut level);
    let end = open_past_three_layers(&mut level);
    let restarts = level.f.state.placement_churn.restarts;
    walk_beside(&mut level, 4, end);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(3));

    // Refused at its finish, it is offered again and needs a larger pool.
    level.step_until_sampled(4);
    assert_eq!(level.f.state.placement_churn.restarts, restarts + 1);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([0, 1, 4]));
    level.assert_one_owner();
    eprintln!("[ShResize] a shrink left an open placement's slots; ran on GPU");
}

/// Its finish comes after the swap, in the larger pool, which its own request
/// then fills.
#[test]
fn a_growth_leaves_the_slots_an_open_placement_holds_past_the_live_pool() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth beside slots") else {
        return;
    };
    let mut level = shared_brick(&device, &raw);
    let window = level.window_of(3 * BRICK * 100 / 125, 6);
    ask(&mut level, ShPoolResize::Shrink(window));
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    let whole = level.f.state.whole_bound();
    ask(&mut level, ShPoolResize::Regrow(whole));
    step_until_it_copies(&mut level);
    assert_eq!(level.shape(), brick_layers(3), "live until the swap");
    let end = open_past_three_layers(&mut level);
    walk_beside(&mut level, 4, end);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    level.step_until_sampled(4);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([0, 1, 4]));
    level.assert_one_owner();
    eprintln!("[ShResize] a growth left an open placement's slots; ran on GPU");
}

/// Cluster 0's placement stopped at its first sparse row, which ends past
/// `room`: other rows held every range below it, and have gone.
fn open_past_row_room(level: &mut Level, room: (u32, u32)) {
    let mut open = open_at_the_fit(level, 0);
    let prepared = level.prepared(0);
    let state = &mut level.f.state;
    open.phase = PlacePhase::NodeRefs;
    assert!(state.place_node_refs(&mut open).unwrap());
    open.phase = PlacePhase::ClosureOrder;
    assert!(state.place_closure_order(&mut open, &prepared).unwrap());
    open.phase = PlacePhase::Writes;
    assert!(state.place_writes(&mut open, &prepared).unwrap());
    open.phase = PlacePhase::SparseRows;

    let (mut entries, mut tiles) = (Vec::new(), Vec::new());
    let pool = state.sparse_pools.get_mut(&INDIRECT_DELTA_ID).unwrap();
    for (units, room, held) in [
        (&mut pool.entries, room.0, &mut entries),
        (&mut pool.tiles, room.1, &mut tiles),
    ] {
        while let Some((range, _)) = units.allocate_below(1, room).unwrap() {
            held.push(range);
        }
    }
    state.limits = play_limits(ONE_RECORD_NS);
    state.budget = DrainBudget::play(&state.limits);
    assert!(!state.place_sparse_rows(&mut open).unwrap());
    state.budget = DrainBudget::unlimited();
    let pool = state.sparse_pools.get_mut(&INDIRECT_DELTA_ID).unwrap();
    for (units, held) in [(&mut pool.entries, entries), (&mut pool.tiles, tiles)] {
        for range in held {
            units.release(range).unwrap();
        }
    }
    assert!(!row_ends_within(level, room));
    level.f.state.open_placement = Some(open);
}

fn row_ends_within(level: &Level, room: (u32, u32)) -> bool {
    let pool = &level.f.state.sparse_pools[&INDIRECT_DELTA_ID];
    let (row, entries, tiles) = pool.live_rows_from(0).next().unwrap();
    assert_eq!(row, 0);
    entries.end() <= room.0 && tiles.end() <= room.1
}

/// The row is refused at the placement's finish; offered again, the cluster
/// places in the room below.
fn resize_beside_a_row(level: &mut Level, resize: ShPoolResize, room: (u32, u32)) {
    ask(level, resize);
    step_until_it_copies(level);
    open_past_row_room(level, room);
    let restarts = level.f.state.placement_churn.restarts;
    assert!(!walked(level), "the rows are still to walk");
    while !walked(level) {
        assert!(!row_ends_within(level, room));
        assert_eq!(level.f.state.placement_churn.restarts, restarts);
        level.step();
    }
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    level.step_until_sampled(0);
    assert_eq!(level.f.state.placement_churn.restarts, restarts + 1);
    assert_eq!(level.f.state.sampleable, BTreeSet::from([0, 4, 5]));
    level.assert_one_owner();
}

#[test]
fn a_shrink_leaves_the_sparse_row_an_open_placement_holds_past_its_size() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink beside a row") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    let mut small = tail_resident(&device, &raw);
    let window = small.window(3);
    ask(&mut small, ShPoolResize::Shrink(window.clone()));
    assert_eq!(small.step_to_end(), ShPoolResizeEnd::Done);
    let room = small.sparse_capacity(INDIRECT_DELTA_ID);
    assert!(room < level.sparse_capacity(INDIRECT_DELTA_ID));
    resize_beside_a_row(&mut level, ShPoolResize::Shrink(window), room);
    assert_eq!(level.sparse_capacity(INDIRECT_DELTA_ID), room);
    eprintln!("[ShResize] a shrink left an open placement's row; ran on GPU");
}

#[test]
fn a_growth_leaves_the_sparse_row_an_open_placement_holds_past_the_live_pool() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth beside a row") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    let window = level.window(3);
    ask(&mut level, ShPoolResize::Shrink(window));
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    let room = level.sparse_capacity(INDIRECT_DELTA_ID);
    let whole = level.f.state.whole_bound();
    resize_beside_a_row(&mut level, ShPoolResize::Regrow(whole), room);
    assert!(level.sparse_capacity(INDIRECT_DELTA_ID) > room);
    eprintln!("[ShResize] a growth left an open placement's row; ran on GPU");
}

/// Either way the pool goes, a slice copies up to the smaller size and is
/// refused by name one past it, before a copy is staged.
#[test]
fn a_slice_past_either_generation_is_refused_by_name() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH slice room") else {
        return;
    };
    let mut level = tail_resident(&device, &raw);
    let small: ShPoolBound = level.window(3);
    let whole = level.f.state.whole_bound();
    let mut room = None;
    for resize in [ShPoolResize::Shrink(small), ShPoolResize::Regrow(whole)] {
        ask(&mut level, resize);
        step_until_it_copies(&mut level);
        let targets = level.f.state.gpu.as_ref().unwrap().growth_slice_targets();
        let write = |dense: Vec<PoolRange>, rows: Vec<SliceRow>| {
            let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
            write_growth_slice(&mut uploads, &GrowthSliceRequest { dense, rows }, &targets)
        };
        let refused = |written: Result<(), ShResidencyDrainError>, names: &str| match written {
            Err(ShResidencyDrainError::GpuCapacity { reason }) => {
                assert!(reason.contains(names), "{reason}");
            }
            other => panic!("{names}: {other:?}"),
        };
        let last = |end: u32| PoolRange {
            start: end - 1,
            len: 1,
        };
        assert_eq!(write(vec![last(3 * BRICK)], Vec::new()), Ok(()));
        refused(write(vec![last(3 * BRICK + 1)], Vec::new()), "slots past");

        assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
        let (entries, tiles) =
            *room.get_or_insert_with(|| level.sparse_capacity(INDIRECT_DELTA_ID));
        let row = |entries, tiles| SliceRow {
            section_id: INDIRECT_DELTA_ID,
            row: 0,
            entries: last(entries),
            // Copies go in whole words.
            tiles: PoolRange {
                start: tiles - 2,
                len: 2,
            },
        };
        assert_eq!(write(Vec::new(), vec![row(entries, tiles)]), Ok(()));
        for past in [row(entries + 1, tiles), row(entries, tiles + 2)] {
            refused(write(Vec::new(), vec![past]), "row past");
        }
    }
    eprintln!("[ShResize] a slice past a generation was refused; ran on GPU");
}

/// The same three bricks, all settled: a moved node's sixteen lines of probes
/// go in one copy, as an install's do.
#[test]
fn a_move_beside_nothing_open_joins_its_words() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH move joins words") else {
        return;
    };
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]);
    let mut level = Level::new(&device, &raw, map, brick_layers(6), true);
    level.settle(&[3, 4, 5, 0, 1, 2], &[0, 1, 2]);
    let window = level.window_of(3 * BRICK * 100 / 125, 6);
    ask(&mut level, ShPoolResize::Shrink(window));
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    let growth = &level.f.state.growth;
    assert_eq!(growth.counters.nodes_moved, 3);
    let copies = &growth.move_word_copies;
    assert!(copies.iter().all(|&copies| copies == 1), "{copies:?}");
    level.assert_one_owner();
    eprintln!("[ShResize] a move joined its words; ran on GPU");
}

/// Bricks 0 and 2 move down while 1, between them on every line of probes, is
/// written in the mirror alone.
#[test]
fn a_move_sends_no_word_of_the_open_placement_between_its_runs() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH move beside words") else {
        return;
    };
    // Cluster 1's twelve rows keep its placement open while the move lands.
    let map = [3, 4, 5]
        .into_iter()
        .fold(SyntheticMap::new([24, 4, 4], [1, 1, 1]), |map, row| {
            map.with_sparse_row_home(row, 1)
        });
    let mut level = Level::new(&device, &raw, map, brick_layers(6), true);
    level.settle(&[3, 4, 5, 1, 0, 2], &[0, 2]);
    let mut open = open_at_the_fit(&mut level, 1);
    let prepared = level.prepared(1);
    let state = &mut level.f.state;
    open.phase = PlacePhase::NodeRefs;
    assert!(state.place_node_refs(&mut open).unwrap());
    open.phase = PlacePhase::ClosureOrder;
    assert!(state.place_closure_order(&mut open, &prepared).unwrap());
    open.phase = PlacePhase::Writes;
    assert!(state.place_writes(&mut open, &prepared).unwrap());
    open.phase = PlacePhase::SparseRows;
    state.open_placement = Some(open);
    state.limits = play_limits(ONE_RECORD_NS);

    let words = |level: &Level, cluster: u32| -> Vec<(u32, u32)> {
        let gpu = gpu_compose_words(&level.f, &level.device, &level.queue);
        let probes = level.f.map.cluster_probes(cluster).into_iter();
        probes
            .map(|at| (gpu[at as usize], level.f.state.compose_words[at as usize]))
            .collect()
    };
    let before = words(&level, 1);
    assert!(before.iter().all(|&(gpu, mirror)| gpu == 0 && mirror != 0));
    let window = level.window_of(3 * BRICK * 100 / 125, 6);
    ask(&mut level, ShPoolResize::Shrink(window));
    level.step_until("both moves landed", |level, _| {
        assert_eq!(level.f.state.open_placement_cluster(), Some(1));
        assert_eq!(words(level, 1), before);
        let on_gpu = |cluster| words(level, cluster).iter().all(|&(gpu, at)| gpu == at);
        level.f.state.growth.counters.nodes_moved == 2 && on_gpu(0) && on_gpu(2)
    });

    level.leave(1);
    level.step_until("the placement is undone", |level, _| {
        level.f.state.open_placement.is_none() && level.f.state.open_undos.is_empty()
    });
    assert!(words(&level, 1).iter().all(|&word| word == (0, 0)));
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    level.want(1);
    level.step_until_sampled(1);
    level.assert_one_owner();
    eprintln!("[ShResize] a move sent no unsent word; ran on GPU");
}
