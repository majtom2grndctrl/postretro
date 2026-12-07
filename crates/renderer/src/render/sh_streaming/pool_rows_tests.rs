// Pure proofs of the SH pool rows over the real allocators: free runs with
// holes and a tail, sentinels reserved, and live ≤ high-water ≤ capacity.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::{FreeRun, FreeRuns, HighWater, HighWaterRead, PoolPart, PoolRoom, PoolRow};
use proptest::prelude::*;

use super::super::allocator::SparsePool;
use super::super::{FirstFitRanges, PoolRange};
use super::{RangesPart, SPARSE_TILE_F16_BYTES};

fn runs(row: &PoolRow) -> &FreeRuns {
    match &row.room {
        PoolRoom::Runs(runs) => runs,
        room => panic!("expected free runs, got {room:?}"),
    }
}

/// Every byte is live or free, and no free run starts inside a sentinel.
fn assert_bytes_accounted(row: &PoolRow, sentinel_bytes: u64) {
    let runs = runs(row);
    assert_eq!(
        row.live_bytes + runs.total_bytes,
        row.capacity_bytes,
        "{row:?}"
    );
    assert!(row.reserved_bytes <= row.live_bytes);
    assert!(
        runs.runs
            .iter()
            .all(|run| run.offset_bytes >= sentinel_bytes),
        "a sentinel is never free: {runs:?}"
    );
}

#[test]
fn first_fit_free_runs_count_holes_and_tail() {
    // Dense, 64 B slots: one hole, and a freed range at the high-water that
    // joins the room above into the tail.
    let mut dense = FirstFitRanges::default();
    for len in [3, 2, 4, 1] {
        dense.allocate(len).unwrap();
    }
    dense.release(PoolRange { start: 3, len: 2 }).unwrap();
    dense.release(PoolRange { start: 9, len: 1 }).unwrap();
    let row = RangesPart {
        part: PoolPart::Slots,
        ranges: &dense,
        sentinel: 0,
        unit_bytes: 64,
        capacity_bytes: 16 * 64,
    }
    .row(&HighWater::new(), HighWaterRead::Peek, Ok(0));
    assert_eq!(row.live_bytes, 7 * 64);
    assert_eq!(row.reserved_bytes, 0);
    let free = runs(&row);
    assert_eq!(free.count, 2);
    assert_eq!(
        free.runs,
        vec![
            FreeRun {
                offset_bytes: 3 * 64,
                bytes: 2 * 64,
                tail: false
            },
            FreeRun {
                offset_bytes: 9 * 64,
                bytes: (1 + 6) * 64,
                tail: true
            },
        ]
    );
    assert_eq!(free.tail_bytes, 7 * 64);
    assert_eq!(free.largest_bytes, 7 * 64);
    assert_bytes_accounted(&row, 0);

    // Sparse: entry pair zero and the dummy f16 word are live and reserved,
    // never free; an evicted row leaves a hole in each part.
    let mut sparse = SparsePool::new(3);
    sparse.install(0, 2, 3).unwrap(); // entries 1..3, f16 2..6
    sparse.install(1, 1, 1).unwrap(); // entries 3..4, f16 6..8
    sparse.install(2, 2, 2).unwrap(); // entries 4..6, f16 8..10
    sparse.evict(1).unwrap();
    let entries = RangesPart {
        part: PoolPart::Entries,
        ranges: &sparse.entries,
        sentinel: 1,
        unit_bytes: 8,
        capacity_bytes: 10 * 8,
    }
    .row(&HighWater::new(), HighWaterRead::Peek, Ok(0));
    assert_eq!(entries.live_bytes, (4 + 1) * 8);
    assert_eq!(entries.reserved_bytes, 8);
    let free = runs(&entries);
    assert_eq!(free.count, 2);
    assert_eq!(
        (free.runs[0].offset_bytes, free.runs[0].bytes),
        (3 * 8, 8),
        "the evicted row's hole"
    );
    assert_eq!(free.tail_bytes, 4 * 8, "6..10 above the high-water");
    assert_bytes_accounted(&entries, 8);

    let tiles = RangesPart {
        part: PoolPart::Tiles,
        ranges: &sparse.tiles,
        sentinel: 2,
        unit_bytes: SPARSE_TILE_F16_BYTES,
        // Buffer bytes need not be whole units' worth; the tail takes the rest.
        capacity_bytes: 24 * SPARSE_TILE_F16_BYTES + 1,
    }
    .row(&HighWater::new(), HighWaterRead::Peek, Ok(0));
    assert_eq!(
        tiles.live_bytes,
        (6 + 2) * 2,
        "f16 counts round up to words"
    );
    assert_eq!(tiles.reserved_bytes, 4);
    let free = runs(&tiles);
    assert_eq!((free.runs[0].offset_bytes, free.runs[0].bytes), (12, 4));
    assert_eq!(free.tail_bytes, 14 * 2 + 1);
    assert_bytes_accounted(&tiles, 4);
}

#[derive(Debug, Clone)]
enum Op {
    /// An install of `len` units; a mandatory one grows the pool to fit,
    /// an optional one past capacity is refused and undone.
    Allocate { len: u32, mandatory: bool },
    /// An eviction of the `index`-th live range, modulo the live count.
    Release { index: usize },
    /// Growth ahead of demand: whole extra units of capacity.
    Grow { units: u32 },
    /// A playback window snapshot.
    Window,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (1u32..=12, any::<bool>()).prop_map(|(len, mandatory)| Op::Allocate { len, mandatory }),
        3 => any::<usize>().prop_map(|index| Op::Release { index }),
        1 => (1u32..=16).prop_map(|units| Op::Grow { units }),
        1 => Just(Op::Window),
    ]
}

proptest! {
    // live ≤ high-water ≤ capacity after every install, eviction, growth and
    // window close, and the high-water is exactly the live peak since the
    // last window, held within capacity.
    #[test]
    fn pool_rows_order_live_highwater_capacity(
        sentinel in 0u32..=2,
        unit_bytes in 1u64..=64,
        slack_bytes in 0u64..=7,
        initial_units in 4u32..=32,
        ops in prop::collection::vec(op(), 1..80),
    ) {
        let mut ranges = match sentinel {
            0 => FirstFitRanges::default(),
            1 => SparsePool::new(0).entries,
            _ => SparsePool::new(0).tiles,
        };
        let mut live: Vec<PoolRange> = Vec::new();
        let mut capacity_units = initial_units.max(sentinel);
        let peak = HighWater::new();
        let mut model_peak = u64::from(sentinel);
        for op in ops {
            let mut read = HighWaterRead::Peek;
            match op {
                Op::Allocate { len, mandatory } => {
                    let (range, undo) = ranges.allocate_undoable(len).unwrap();
                    if ranges.capacity > capacity_units {
                        if mandatory {
                            capacity_units = ranges.capacity;
                        } else {
                            ranges.undo_allocation(undo);
                            continue;
                        }
                    }
                    live.push(range);
                }
                Op::Release { index } => {
                    if live.is_empty() {
                        continue;
                    }
                    let range = live.swap_remove(index % live.len());
                    ranges.release(range).unwrap();
                }
                Op::Grow { units } => capacity_units += units,
                Op::Window => read = HighWaterRead::TakeWindow,
            }
            let live_units = u64::from(ranges.live_units() + sentinel);
            // Upkeep as installs land.
            peak.observe(live_units);
            model_peak = model_peak.max(live_units);
            let capacity_bytes = u64::from(capacity_units) * unit_bytes + slack_bytes;
            let row = RangesPart {
                part: PoolPart::Slots,
                ranges: &ranges,
                sentinel,
                unit_bytes,
                capacity_bytes,
            }
            .row(&peak, read, Ok(0));
            prop_assert!(row.live_bytes <= row.high_water_bytes);
            prop_assert!(row.high_water_bytes <= row.capacity_bytes);
            prop_assert_eq!(row.live_bytes, live_units * unit_bytes);
            prop_assert_eq!(row.high_water_bytes, (model_peak * unit_bytes).min(capacity_bytes));
            prop_assert_eq!(row.live_bytes + runs(&row).total_bytes, capacity_bytes);
            prop_assert!(runs(&row).runs.iter().all(|run| run.offset_bytes >= u64::from(sentinel) * unit_bytes));
            if read == HighWaterRead::TakeWindow {
                model_peak = live_units;
            }
        }
    }
}
