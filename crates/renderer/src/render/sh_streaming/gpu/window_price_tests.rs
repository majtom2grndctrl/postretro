//! A streamed level's first SH pool and its tables, against their price.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Pool size)

use std::collections::BTreeMap;

use postretro_level_format::level_load_cost::{
    LevelLoad, LoadTerm, ShLoad, StreamedShLoad, price_level_load,
};
use postretro_level_format::pool_window_cost::{
    PoolWindow, WindowedPools, WindowedShPool, price_pool_window,
};
use postretro_level_format::sh_pool_size::ShPoolBound;

use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip, live_label_bytes};
use crate::render::level_load_price_tests::no_assets;
use crate::render::sh_streaming::pool_size::sh_pool_map;

/// Every streamed SH buffer and texture that scales with the level: the pool,
/// and the lattice tables beside it.
pub(super) const STREAMED_SH: [&str; 16] = [
    "Streamed SH Base Atlas Pool",
    "Streamed SH Total Atlas Pool",
    "Streamed Direct SH Base Atlas Pool",
    "Streamed Direct SH Atlas Pool",
    "Streamed Direct SH Intermediate Atlas Pool",
    "Streamed Direct SH Promotion Handoff Atlas Pool",
    "Streamed SH Depth Moments",
    "Streamed SH Compose Indirection",
    "Streamed SH Indirect Delta Pool",
    "Streamed SH Indirect Entry Pool",
    "Streamed SH Indirect CSR Row Pairs",
    "Streamed SH Indirect Compaction Metadata",
    "Streamed Direct SH Delta Tile Pool",
    "Streamed Direct SH Entry Pool",
    "Streamed Direct SH CSR Row Pairs",
    "Streamed Direct SH Compaction Metadata",
];

// A level with all three sparse families, its first pool at the whole map and
// at a window short of it.
#[test]
fn a_first_pool_and_its_tables_allocate_what_they_are_priced_at() {
    let test = "a_first_pool_and_its_tables_allocate_what_they_are_priced_at";
    let whole = ShPoolBound {
        dense_slots: u32::MAX,
        sparse: [27, 41, 45]
            .map(|section_id| (section_id, (u32::MAX, u32::MAX)))
            .into(),
    };
    for bound in [
        whole.clone(),
        ShPoolBound {
            dense_slots: 64,
            sparse: BTreeMap::from([(27, (2, 2_000)), (41, (2, 2_000)), (45, (2, 2_000))]),
        },
    ] {
        let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
            return;
        };
        let grid = [36, 4, 4];
        let map = SyntheticMap::new(grid, [1, 1, 1]);
        let mut f = UploadOrderSh::with_map(&device, &raw, 128, map);
        // The fixture's own pools go, so what is live after is this bound's.
        f.state.gpu = None;
        f.state.pool_bound = whole.clone();
        f.state.first_pool_bound = (bound != whole).then(|| bound.clone());
        f.state
            .initialize_gpu_with_limits(
                &device,
                &raw,
                &f.map.base(),
                &f.map.sources(),
                false,
                &mut f.sh,
                &f.pipelines,
                &f.weights,
                &device.limits(),
            )
            .unwrap();
        let held = live_label_bytes(&device, None, &STREAMED_SH);

        let pools = WindowedPools {
            sh: Some(WindowedShPool {
                map: sh_pool_map(
                    &f.map.base(),
                    &f.map.sources(),
                    f.state.direct_compose_required,
                    f.state.whole_dense_slots,
                )
                .unwrap(),
                whole_map: whole.clone(),
            }),
            lightmap: None,
        };
        let window = PoolWindow {
            sh: bound,
            ..PoolWindow::default()
        };
        let window = price_pool_window(&pools, &window).unwrap();
        let active = f.state.gpu.as_ref().unwrap().active_capacity_bytes;
        assert_eq!(window.first_pool.sh, active);

        let sources = f.map.sources();
        let tables = price_level_load(
            &LevelLoad {
                sh: Some(ShLoad::Streamed(StreamedShLoad {
                    grid_dimensions: grid,
                    direct: sources.direct.is_some(),
                    animated_direct: sources.animated_direct_delta.is_some(),
                })),
                ..LevelLoad::default()
            },
            &mut no_assets(),
        )
        .bytes(LoadTerm::ShVolumes);
        assert_eq!(held, window.first_pool.sh + tables);
    }
}
