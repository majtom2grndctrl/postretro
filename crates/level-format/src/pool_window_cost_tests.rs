use std::collections::BTreeMap;

use super::*;
use crate::lightmap::{IRRADIANCE_FORMAT_BC6H, LightmapBlock, LightmapSection};
use crate::sh_pool_size::ShSparseFamily;

const INDIRECT: u32 = 27;
const ANIMATED_DIRECT: u32 = 45;
const MIB: u64 = 1024 * 1024;
/// BC6H with direction at half resolution, and BC5.
const LAYER_BYTES: PerPool<u64> = PerPool {
    lightmap: 6 * MIB,
    mask: 4 * MIB,
};

fn bound(dense_slots: u32, indirect: (u32, u32), animated: (u32, u32)) -> ShPoolBound {
    ShPoolBound {
        dense_slots,
        sparse: BTreeMap::from([(INDIRECT, indirect), (ANIMATED_DIRECT, animated)]),
    }
}

fn sh_pool() -> WindowedShPool {
    let family = |section_id, whole| ShSparseFamily {
        section_id,
        cell_count: 2_000,
        whole,
        descriptor_indices: Some(8),
    };
    WindowedShPool {
        map: ShPoolMap {
            dense_slots: 100_000,
            slot_bytes: 2_176,
            families: vec![
                family(INDIRECT, (40_000, 4_000_000)),
                family(ANIMATED_DIRECT, (5_000, 500_000)),
            ],
        },
        whole_map: bound(40_000, (16_000, 1_600_000), (2_000, 200_000)),
    }
}

fn sh_window(sh: ShPoolBound) -> WindowCost {
    let pools = WindowedPools {
        sh: Some(sh_pool()),
        lightmap: None,
    };
    let window = PoolWindow {
        sh,
        lightmap: PerPool::default(),
    };
    price_pool_window(&pools, &window).unwrap()
}

fn lightmap_window(all_resident: PerPool<u32>, lightmap: PerPool<u32>) -> WindowCost {
    let pools = WindowedPools {
        sh: None,
        lightmap: Some(WindowedLightmapPools {
            all_resident,
            layer_bytes: LAYER_BYTES,
        }),
    };
    let window = PoolWindow {
        sh: ShPoolBound::default(),
        lightmap,
    };
    price_pool_window(&pools, &window).unwrap()
}

// A shrink copies tiles between arrays of one layer size, so a small window
// still pays for one of the live pool's large layers.
#[test]
fn a_shrink_pays_for_whole_session_layers_and_a_first_pool_picks_its_own() {
    let cost = sh_window(bound(1_000, (400, 43_201), (50, 5_400)));
    assert_eq!(cost.first_pool.sh, 4_042_832);
    assert_eq!(cost.shrink.sh, 13_878_352);
    assert_eq!(cost.larger(), cost.shrink);
}

#[test]
fn a_window_as_large_as_the_whole_map_costs_the_same_in_both_roles() {
    let cost = sh_window(sh_pool().whole_map);
    assert_eq!(cost.shrink, cost.first_pool);
}

#[test]
fn a_small_lightmap_window_pays_the_floor_and_its_spare_layer() {
    let cost = lightmap_window(PerPool::both(100), PerPool::both(1));
    let floor = PerPool {
        lightmap: 96 * MIB + 6 * MIB,
        mask: 96 * MIB + 4 * MIB,
    };
    assert_eq!(cost.first_pool.lightmap, floor);
    assert_eq!(cost.shrink.lightmap, floor);
}

#[test]
fn a_lightmap_window_past_the_floor_pays_its_margin_up_to_the_levels_own_blocks() {
    let cost = lightmap_window(
        PerPool {
            lightmap: 1_000,
            mask: 90,
        },
        PerPool {
            lightmap: 80,
            mask: 100,
        },
    );
    assert_eq!(
        cost.first_pool.lightmap,
        PerPool {
            lightmap: 101 * 6 * MIB,
            mask: 114 * 4 * MIB,
        }
    );
}

#[test]
fn a_family_the_level_does_not_stream_costs_no_window_bytes() {
    let window = PoolWindow {
        sh: bound(1_000, (400, 43_201), (50, 5_400)),
        lightmap: PerPool::both(10),
    };
    let cost = price_pool_window(&WindowedPools::default(), &window).unwrap();
    assert_eq!(cost.larger(), WindowRoleBytes::default());
}

#[test]
fn a_total_joins_the_sh_pool_and_both_lightmap_pools() {
    let bytes = WindowRoleBytes {
        sh: 1,
        lightmap: PerPool {
            lightmap: 20,
            mask: 300,
        },
    };
    assert_eq!(bytes.total(), 321);
}

#[test]
fn a_levels_block_index_gives_its_layers_and_their_bytes() {
    let block = |cell_id| LightmapBlock {
        cell_id,
        width: 2048,
        height: 1024,
        codec: Default::default(),
        irradiance: Vec::new(),
        direction: Vec::new(),
    };
    let section = LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        mode: Default::default(),
        blocks: vec![block(0), block(1), block(2)],
    };
    assert_eq!(
        WindowedLightmapPools::of_indices(&section.index(), None),
        Some(WindowedLightmapPools {
            all_resident: PerPool {
                lightmap: 2,
                mask: 0
            },
            layer_bytes: LAYER_BYTES,
        })
    );
}
