// The lightmap and mask pools a level gets, all-resident or streamed, against
// what the compiler prices them at.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_format::level_load_cost::{
    LevelLoad, LevelLoadCost, LightmapLoad, LoadTerm, price_level_load,
};
use postretro_level_format::pool_window_cost::{
    PoolWindow, WindowedLightmapPools, WindowedPools, price_pool_window,
};
use postretro_render_cpu::lightmap_pool::StreamedPoolSizing;

use super::super::super::{plan_static_pool, plan_streaming_pool};
use super::*;
use crate::render::gpu_test_harness::live_label_bytes;
use crate::render::level_load_price_tests::no_assets;

const LIGHTMAP_POOL: [&str; 2] = ["Lightmap Irradiance Pool", "Lightmap Direction Pool"];
const MASK_POOL: [&str; 1] = ["Shadowmask Pool"];
const BLOCK_TABLE: [&str; 2] = ["Lightmap Block Table", "Lightmap Block Table (streamed)"];
/// Two blocks too tall to share a layer.
const EXTENTS: [(u32, u32); 2] = [(2048, 1100), (2048, 1100)];

fn load_price(level: &BlockFixture, streamed: bool) -> LevelLoadCost {
    price_level_load(
        &LevelLoad {
            lightmap: Some(LightmapLoad {
                lightmap: &level.index,
                shadowmask: level.shadowmask.as_ref(),
                streamed,
            }),
            ..LevelLoad::default()
        },
        &mut no_assets(),
    )
}

#[test]
fn an_all_resident_lightmap_allocates_what_its_load_is_priced_at() {
    let test = "an_all_resident_lightmap_allocates_what_its_load_is_priced_at";
    let Some(ctx) = bc_gpu_or_skip(test) else {
        return;
    };
    let level = fixture(&EXTENTS);
    let pool = plan_static_pool(
        Some(&level.index),
        level.shadowmask.as_ref(),
        &level.payloads,
        8192,
        256,
    );
    let payloads = GpuLightingPayloads {
        blocks: level.payloads.clone(),
    };
    let resources = level_resources(&ctx, &level, &pool, payloads, 0);
    let held = |labels: &[&str]| live_label_bytes(&ctx.device, None, labels);
    let price = load_price(&level, false);
    assert!(held(&MASK_POOL) > 0, "the fixture stores masks");
    assert_eq!(
        held(&LIGHTMAP_POOL) + held(&BLOCK_TABLE),
        price.bytes(LoadTerm::Lightmap)
    );
    assert_eq!(held(&MASK_POOL), price.bytes(LoadTerm::Shadowmask));
    drop(resources);
}

#[test]
fn a_streamed_lightmap_allocates_its_window_price_beside_its_block_table() {
    let test = "a_streamed_lightmap_allocates_its_window_price_beside_its_block_table";
    let Some(ctx) = bc_gpu_or_skip(test) else {
        return;
    };
    let level = fixture(&EXTENTS);
    let bound = PerPool::both(1);
    let pool = plan_streaming_pool(
        Some(&level.index),
        level.shadowmask.as_ref(),
        TAG,
        StreamedPoolSizing::from_bound(bound),
        8192,
        256,
    );
    let resources = level_resources(&ctx, &level, &pool, GpuLightingPayloads::default(), 0);
    let held = |labels: &[&str]| live_label_bytes(&ctx.device, None, labels);
    let window = price_pool_window(
        &WindowedPools {
            sh: None,
            lightmap: WindowedLightmapPools::of_indices(&level.index, level.shadowmask.as_ref()),
        },
        &PoolWindow {
            lightmap: bound,
            ..PoolWindow::default()
        },
    )
    .expect("a lightmap window always prices");
    assert_eq!(
        PerPool {
            lightmap: held(&LIGHTMAP_POOL),
            mask: held(&MASK_POOL),
        },
        window.first_pool.lightmap
    );
    let price = load_price(&level, true);
    assert_eq!(held(&BLOCK_TABLE), price.bytes(LoadTerm::Lightmap));
    assert_eq!(price.bytes(LoadTerm::Shadowmask), 0);
    drop(resources);
}
