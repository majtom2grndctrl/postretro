// GPU proofs of the SH pool rows over real drains: the full physical slot price,
// rows summing to active capacity, physical mandatory bytes, and window peaks.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use crate::render::GpuDevice;
use postretro_memory::{
    Amount, HighWaterRead, HighWaterSince, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
};

use super::limit_tests::{finish_retirement, hold_dense_retirement, replace_pools};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};

/// One L0 brick: 64 dense slots.
const BRICK: u32 = 64;

fn pool_of(layers: u32) -> AtlasShape {
    AtlasShape {
        tiles_per_row: 8,
        tiles_per_layer: BRICK,
        layers,
        slots: BRICK * layers,
    }
}

/// A row of one-brick clusters, each with an id-27 row of one entry.
fn bricks_with_rows(count: u32) -> SyntheticMap {
    SyntheticMap::new([4 * count, 4, 4], [1, 1, 1]).direct_base_only()
}

/// Id-27 rows the fixture's sparse pool holds beside its sentinel: more than
/// any map here names, so only the dense pool runs short.
const SPARSE_ROWS: u32 = 8;

fn fixture(device: &GpuDevice, raw: &wgpu::Queue, map: SyntheticMap, layers: u32) -> UploadOrderSh {
    let mut f = UploadOrderSh::with_map(device, raw, 128, map);
    let stride = postretro_level_format::delta_sh_volumes::delta_probe_f16_stride(4) as u32;
    let capacities =
        std::collections::BTreeMap::from([(27, (1 + SPARSE_ROWS, 2 + SPARSE_ROWS * stride))]);
    replace_pools(
        &mut f,
        device,
        raw,
        &device.limits(),
        pool_of(layers),
        &capacities,
    );
    f
}

fn settle(f: &mut UploadOrderSh, device: &GpuDevice, queue: &UploadQueue, clusters: &[u32]) {
    let outcome = f
        .drain_batch(device, queue, ShDrainBatch::default(), clusters)
        .unwrap();
    assert_eq!(outcome.accepted, clusters);
}

fn pools(f: &UploadOrderSh, mandatory: Option<&[u32]>, read: HighWaterRead) -> Vec<Pool> {
    f.state.pool_rows(mandatory, read)
}

fn pool(pools: &[Pool], id: PoolId) -> &Pool {
    pools
        .iter()
        .find(|pool| pool.pool == id)
        .unwrap_or_else(|| panic!("{id:?} in {pools:?}"))
}

fn row(pool: &Pool, part: PoolPart) -> &PoolRow {
    pool.rows.iter().find(|row| row.part == part).unwrap()
}

fn bytes(amount: &Amount) -> u64 {
    match amount {
        Amount::Bytes(bytes) => u64::try_from(*bytes).unwrap(),
        amount => panic!("expected bytes, got {amount:?}"),
    }
}

fn unit_bytes(row: &PoolRow) -> u64 {
    match &row.room {
        PoolRoom::Runs(runs) => runs.unit_bytes,
        room => panic!("expected free runs, got {room:?}"),
    }
}

/// Every row: live ≤ high-water ≤ capacity, every byte live or free, and
/// the reserved sentinel inside live.
fn assert_rows_ordered(pools: &[Pool]) {
    for pool in pools {
        for row in &pool.rows {
            let free = match &row.room {
                PoolRoom::Runs(runs) => runs.total_bytes,
                PoolRoom::Unlisted { free_bytes } => *free_bytes,
                room => panic!("SH rows are runs or unlisted room: {room:?}"),
            };
            assert!(row.live_bytes <= row.high_water_bytes, "{row:?}");
            assert!(row.high_water_bytes <= row.capacity_bytes, "{row:?}");
            assert!(row.reserved_bytes <= row.live_bytes, "{row:?}");
            assert_eq!(row.live_bytes + free, row.capacity_bytes, "{row:?}");
        }
        assert!(pool.footprint_high_water_bytes >= pool.capacity_bytes() + pool.retiring_bytes);
    }
}

// A dense slot costs its whole physical set: every dense texture's 8×8 tile,
// composed outputs included, not the source tiles logical occupancy counts.
#[test]
fn sh_dense_live_bytes_price_full_physical_slot() {
    let test = "sh_dense_live_bytes_price_full_physical_slot";
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    let mut f = fixture(&device, &raw, bricks_with_rows(4), 4);
    let queue = UploadQueue::new(&device, raw, true);
    settle(&mut f, &device, &queue, &[0, 2]);

    let pools = pools(&f, None, HighWaterRead::Peek);
    let dense = row(pool(&pools, PoolId::ShDense), PoolPart::Slots);
    let gpu = f.state.gpu.as_ref().unwrap();
    let price = unit_bytes(dense);
    assert_eq!(price * u64::from(gpu.shape.slots), dense.capacity_bytes);
    assert_eq!(dense.capacity_bytes, gpu.dense_active_bytes());
    // Per slot, every texture's tile: base and total at the least.
    let base = texture_bytes(gpu.base_format, pool_of(1).extent()) / u64::from(BRICK);
    let total =
        texture_bytes(wgpu::TextureFormat::Rgba16Float, pool_of(1).extent()) / u64::from(BRICK);
    assert!(price >= base + total, "{price} < {base} + {total}");
    assert!(
        price > gpu.logical_bytes_per_dense_slot().unwrap(),
        "the physical slot holds more than the source tiles"
    );
    let live_slots = f.state.snapshot().dense_live_slots;
    assert_eq!(live_slots, 2 * BRICK);
    assert_eq!(dense.live_bytes, u64::from(live_slots) * price);
    assert_eq!(dense.reserved_bytes, 0);
    assert_rows_ordered(&pools);
    eprintln!("[MemoryProof] dense live priced at the full physical slot; ran on GPU");
}

// The dense pool, every sparse family's entries and tiles, and the mover probe
// channel's pooled tables (section id 57) sum exactly to the snapshot's active
// capacity, growth included, the retiring generation apart.
#[test]
fn sh_pool_rows_sum_to_active_capacity() {
    let test = "sh_pool_rows_sum_to_active_capacity";
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let sh_capacity = |f: &UploadOrderSh, pools: &[Pool]| {
        let summed: u64 = pools.iter().map(Pool::capacity_bytes).sum();
        assert_eq!(summed, f.state.snapshot().active_capacity_bytes);
    };

    // Ids 27, 41 and 45, each with entries and tiles.
    let mut f = UploadOrderSh::with_direct_compose(&device, &raw);
    f.drain_many(&device, &queue, &[0, 1]).unwrap();
    let all = pools(&f, None, HighWaterRead::Peek);
    let sections: Vec<PoolId> = all.iter().map(|pool| pool.pool).collect();
    assert_eq!(
        sections,
        [
            PoolId::ShDense,
            PoolId::ShSparse { section: 27 },
            PoolId::ShSparse { section: 41 },
            PoolId::ShSparse { section: 45 },
        ]
    );
    sh_capacity(&f, &all);
    for sparse in &all[1..] {
        let entries = row(sparse, PoolPart::Entries);
        let tiles = row(sparse, PoolPart::Tiles);
        assert_eq!(entries.reserved_bytes, 8, "entry pair zero");
        assert_eq!(tiles.reserved_bytes, 4, "the dummy f16 word");
        assert_eq!(
            unit_bytes(entries),
            8,
            "physical entry, not the source record"
        );
        assert_eq!(unit_bytes(tiles), 2);
    }
    assert_rows_ordered(&all);

    // Id 57's pooled tables: the channel reports its allocation and its
    // resident cells (`observe_mover_pool`), and they make a pool of their own.
    f.state.mover_pool_bytes = (4096, 1536);
    f.state.observe_pool_high_water();
    let with_tables = pools(&f, None, HighWaterRead::Peek);
    sh_capacity(&f, &with_tables);
    let tables = row(pool(&with_tables, PoolId::ShMoverTables), PoolPart::Tables);
    assert_eq!(
        (
            tables.capacity_bytes,
            tables.live_bytes,
            tables.high_water_bytes
        ),
        (4096, 1536, 1536)
    );
    assert_eq!(tables.room, PoolRoom::Unlisted { free_bytes: 2560 });
    assert!(matches!(tables.mandatory, Amount::Unavailable { .. }));
    assert_rows_ordered(&with_tables);

    // Growth: the active generation's rows still sum; the old one retires
    // apart from them.
    let mut f = fixture(&device, &raw, bricks_with_rows(5), 2);
    settle(&mut f, &device, &queue, &[0, 1]);
    let before = pools(&f, None, HighWaterRead::Peek);
    sh_capacity(&f, &before);
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                mandatory: vec![0, 1, 2, 3, 4],
                ..ShDrainBatch::default()
            },
            &[2, 3],
        )
        .unwrap();
    assert_eq!(outcome.accepted, [2, 3]);
    assert!(f.growth_events() >= 1);
    let grown = pools(&f, None, HighWaterRead::Peek);
    sh_capacity(&f, &grown);
    let dense = pool(&grown, PoolId::ShDense);
    assert!(dense.capacity_bytes() > pool(&before, PoolId::ShDense).capacity_bytes());
    assert_eq!(
        dense.retiring_bytes,
        f.state.gpu.as_ref().unwrap().dense_retiring_bytes()
    );
    assert!(dense.retiring_bytes > 0, "the old generation retires apart");
    assert_rows_ordered(&grown);
    eprintln!("[MemoryProof] SH pool rows sum to active capacity, growth included; ran on GPU");
}

// Mandatory is the physical bytes of the mandatory set's unique storage,
// resident or not: with only that set resident it equals live, less each
// sentinel.
#[test]
fn sh_mandatory_bytes_are_physical() {
    let test = "sh_mandatory_bytes_are_physical";
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    // Cluster 1 also names brick 0 and its row: the union counts them once.
    let map = bricks_with_rows(4).with_halo_brick(1, 0);
    let mut f = fixture(&device, &raw, map, 4);
    let queue = UploadQueue::new(&device, raw, true);
    settle(&mut f, &device, &queue, &[0, 1]);

    let set = [0, 1];
    let resident = pools(&f, Some(&set), HighWaterRead::Peek);
    for pool in &resident {
        for row in &pool.rows {
            assert_eq!(
                bytes(&row.mandatory),
                row.live_bytes - row.reserved_bytes,
                "{:?} {:?}",
                pool.pool,
                row.part
            );
        }
    }
    let dense = row(pool(&resident, PoolId::ShDense), PoolPart::Slots);
    assert_eq!(
        bytes(&dense.mandatory),
        2 * u64::from(BRICK) * unit_bytes(dense)
    );
    let entries = row(
        pool(&resident, PoolId::ShSparse { section: 27 }),
        PoolPart::Entries,
    );
    assert_eq!(
        bytes(&entries.mandatory),
        2 * 8,
        "two rows of one 8 B entry"
    );

    // A set member not resident yet still counts, at its physical price.
    let wider = pools(&f, Some(&[0, 1, 3]), HighWaterRead::Peek);
    let wider_dense = row(pool(&wider, PoolId::ShDense), PoolPart::Slots);
    assert_eq!(
        bytes(&wider_dense.mandatory),
        bytes(&dense.mandatory) + u64::from(BRICK) * unit_bytes(dense)
    );

    // No set named: unavailable with the reason, never zero.
    let unnamed = pools(&f, None, HighWaterRead::Peek);
    for pool in &unnamed {
        for row in &pool.rows {
            assert!(
                matches!(&row.mandatory, Amount::Unavailable { reason } if reason.contains("mandatory")),
                "{row:?}"
            );
        }
    }
    eprintln!("[MemoryProof] SH mandatory priced in physical bytes; ran on GPU");
}

// Growth that retires inside a window still shows in that window's peak: the
// footprint peak holds the active and retiring generations together, after
// the retirement released. Each read names the take its peak counts from.
#[test]
fn window_peak_holds_retired_growth() {
    let test = "window_peak_holds_retired_growth";
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    let mut f = fixture(&device, &raw, bricks_with_rows(5), 2);
    let queue = UploadQueue::new(&device, raw, true);
    settle(&mut f, &device, &queue, &[0, 1]);
    let opened = pools(&f, None, HighWaterRead::TakeWindow);
    assert_eq!(
        pool(&opened, PoolId::ShDense).high_water_since,
        HighWaterSince::Created,
        "no window had taken the peak"
    );

    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                mandatory: vec![0, 1, 2, 3, 4],
                ..ShDrainBatch::default()
            },
            &[2, 3],
        )
        .unwrap();
    assert_eq!(outcome.accepted, [2, 3]);
    let held = hold_dense_retirement(&mut f);
    let grown = pools(&f, None, HighWaterRead::Peek);
    let dense = pool(&grown, PoolId::ShDense);
    let peak = dense.capacity_bytes() + dense.retiring_bytes;
    assert!(dense.retiring_bytes > 0);
    assert_eq!(dense.footprint_high_water_bytes, peak);
    let since_first_take = HighWaterSince::WindowTake { takes: 1 };
    assert_eq!(dense.high_water_since, since_first_take);

    held.store(true, std::sync::atomic::Ordering::Release);
    finish_retirement(&mut f, &device);
    let window = pools(&f, None, HighWaterRead::TakeWindow);
    let dense = pool(&window, PoolId::ShDense);
    assert_eq!(dense.retiring_bytes, 0, "the retirement released");
    assert_eq!(dense.footprint_high_water_bytes, peak, "the window kept it");
    assert_eq!(
        dense.high_water_since, since_first_take,
        "the take it closes"
    );
    let next = pools(&f, None, HighWaterRead::TakeWindow);
    let next = pool(&next, PoolId::ShDense);
    assert_eq!(
        next.footprint_high_water_bytes,
        dense.capacity_bytes(),
        "the next window starts from what the pool holds"
    );
    assert_eq!(
        next.high_water_since,
        HighWaterSince::WindowTake { takes: 2 }
    );
    eprintln!("[MemoryProof] window peak held retired growth; ran on GPU");
}

// Peeks, as the dev panel and the live section read, move no baseline: the
// window still reports the peak an eviction left behind.
#[test]
fn other_readers_leave_window_baseline() {
    let test = "other_readers_leave_window_baseline";
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    let mut f = fixture(&device, &raw, bricks_with_rows(4), 4);
    let queue = UploadQueue::new(&device, raw, true);
    settle(&mut f, &device, &queue, &[0, 1, 2]);
    pools(&f, None, HighWaterRead::TakeWindow);
    let peak = row(
        pool(&pools(&f, None, HighWaterRead::Peek), PoolId::ShDense),
        PoolPart::Slots,
    )
    .live_bytes;

    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                target_remove: vec![2],
                evictions: vec![2],
                ..ShDrainBatch::default()
            },
            &[],
        )
        .unwrap();
    assert_eq!(outcome.evicted, [2]);
    for _ in 0..3 {
        let read = pools(&f, None, HighWaterRead::Peek);
        let dense = row(pool(&read, PoolId::ShDense), PoolPart::Slots);
        assert!(dense.live_bytes < peak);
        assert_eq!(dense.high_water_bytes, peak, "a peek keeps the peak");
    }
    let window = pools(&f, None, HighWaterRead::TakeWindow);
    let dense = row(pool(&window, PoolId::ShDense), PoolPart::Slots);
    assert_eq!(
        dense.high_water_bytes, peak,
        "the window sees what peeks saw"
    );
    let after = pools(&f, None, HighWaterRead::Peek);
    let dense_after = row(pool(&after, PoolId::ShDense), PoolPart::Slots);
    assert_eq!(dense_after.high_water_bytes, dense_after.live_bytes);
    eprintln!("[MemoryProof] peeks left the window baseline; ran on GPU");
}
