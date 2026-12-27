//! Measurement helper: frame-thread time a shrink's clearing takes of a play
//! drain, over nodes of one brick and merged nodes of the two largest scales,
//! where a move's cost is its probe words. Prints only.
//!
//! Run: cargo test --release -p postretro-renderer --lib sh_clearing_cost \
//!        -- --ignored --nocapture --test-threads=1
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::pool_resize_support::Level;
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::drain_meter::ShDrainPhase;
use crate::render::sh_streaming::{ShPoolResize, ShPoolResizeEnd};
use crate::render::stream_thread::StreamThread;
use crate::render::uploads::stream_landing::LandingPolicy;

/// Clusters of `1 << scale` bricks an axis, each one stored node, over layers
/// of `per_layer` tiles that hold them all.
struct Shape {
    name: &'static str,
    scale: u8,
    clusters: u32,
    per_layer: u32,
}

const SHAPES: [Shape; 3] = [
    Shape {
        name: "one brick, 64 slots, 3 sparse rows",
        scale: 0,
        clusters: 256,
        per_layer: 1024,
    },
    Shape {
        name: "scale 2, 8 slots, 4,096 probes",
        scale: 2,
        clusters: 16,
        per_layer: 16,
    },
    Shape {
        name: "scale 3, 8 slots, 32,768 probes",
        scale: 3,
        clusters: 8,
        per_layer: 16,
    },
];

fn level(device: &GpuDevice, raw: &wgpu::Queue, shape: &Shape) -> Level {
    let side = 1u32 << shape.scale;
    let grid = [4 * side * shape.clusters, 4 * side, 4 * side];
    let mut map = SyntheticMap::new(grid, [side; 3]);
    let slots = if shape.scale == 0 {
        64
    } else {
        let rows: Vec<u32> = (0..map.row_count()).collect();
        let clusters = shape.clusters as usize;
        map = map
            .direct_base_only()
            .with_empty_rows(27, &rows)
            .with_density_levels(&vec![1; clusters])
            .with_node_scales(&vec![shape.scale; clusters]);
        8
    };
    let layers = (slots * shape.clusters).div_ceil(shape.per_layer);
    let atlas = AtlasShape {
        tiles_per_row: if shape.scale == 0 { 32 } else { 4 },
        tiles_per_layer: shape.per_layer,
        layers,
        slots: layers * shape.per_layer,
    };
    Level::new(device, raw, map, atlas, true)
}

/// Every cluster in, then the lower half out again, landed at once.
fn fill(level: &mut Level, clusters: u32) {
    level.f.state.set_landing_policy(LandingPolicy::Synchronous);
    for cluster in 0..clusters {
        level.want(cluster);
        level.drain();
    }
    for cluster in 0..clusters / 2 {
        level.leave(cluster);
    }
    for _ in 0..4 {
        level.drain();
        level.compose();
    }
    let kept = (clusters / 2..clusters).collect();
    assert_eq!(level.f.state.sampleable, kept);
}

fn records(level: &Level) -> u64 {
    let counters = level.f.state.growth.counters;
    counters.nodes_moved + counters.rows_moved
}

#[test]
#[ignore = "measurement: prints the clearing step's cost a drain"]
fn sh_clearing_cost() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH clearing cost") else {
        return;
    };
    for shape in &SHAPES {
        let mut level = level(&device, &raw, shape);
        let thread = StreamThread::spawn(device.clone()).expect("spawn the stream thread");
        level.f.state.attach_stream(&thread, &Default::default());
        fill(&mut level, shape.clusters);
        level.f.state.set_landing_policy(LandingPolicy::Bounded);
        let slots = level.f.state.dense_slots.live_units();
        let rows = if shape.scale == 0 {
            shape.clusters / 2
        } else {
            level.f.map.row_count()
        };
        let bound = level.window_of(slots, rows);
        level
            .f
            .state
            .ask_pool_resize(ShPoolResize::Shrink(bound))
            .unwrap();
        // (clearing, its send) of each drain that moved a record.
        let mut spent: Vec<(u64, u64)> = Vec::new();
        for _ in 0..4096 {
            thread.wait_idle();
            let moved = records(&level);
            level.f.state.meter.open(true);
            let before = level.f.state.meter.counters();
            level.drain();
            let took = level.f.state.meter.counters().since(before);
            level.f.state.meter.close();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            if records(&level) > moved {
                spent.push((
                    took.phase(ShDrainPhase::PoolGrowth),
                    took.phase(ShDrainPhase::StreamSend),
                ));
            }
            assert_ne!(
                level.f.state.take_pool_resize_end(),
                Some(ShPoolResizeEnd::DoesNotFit)
            );
            if level.f.state.growth.is_creating() {
                break;
            }
        }
        let records = records(&level);
        let stat = |values: Vec<u64>| {
            let mut values = values;
            values.sort_unstable();
            let at = |percent: usize| values[(values.len() - 1) * percent / 100] as f64 / 1e3;
            (at(50), at(100))
        };
        let clearing = stat(spent.iter().map(|&(clearing, _)| clearing).collect());
        let send = stat(spent.iter().map(|&(_, send)| send).collect());
        eprintln!(
            "[ShClearingCost] {}: {records} records over {} drains; clearing p50 {:.1} us, max \
             {:.1} us; send p50 {:.1} us, max {:.1} us",
            shape.name,
            spent.len(),
            clearing.0,
            clearing.1,
            send.0,
            send.1,
        );
    }
}
