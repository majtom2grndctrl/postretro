//! The one figure for what every level shares, against what a renderer
//! allocates at the scene size and shadow tier the figure assumes.
//! See: context/lib/resource_management.md; testing_guide.md §3 (GPU tests)

use postretro_level_format::memory_target::{
    SHARED_COST_EXTENT, SHARED_SCREEN_TARGET_BYTES, SHARED_SHADOW_BYTES,
    SHARED_SMALL_RESOURCE_BYTES, SHARED_TEXT_SHADOW_BYTES,
};
use postretro_memory::{Family, Lifetime, RowState};

use super::dynamic_depth_cache::DynamicCacheAllocation;
use super::shadow_tier::{ShadowCaches, ShadowTier};
use crate::render::gpu_test_harness::{live_label_bytes, offscreen_renderer_or_skip};

const SHADOWS: [&str; 6] = [
    "Spot Shadow Map Array",
    "Cube Shadow Depth Array",
    "Promoted Spot World Depth Cache",
    "Promoted Cube World Depth Cache",
    "Dynamic Spot World Depth Cache",
    "Dynamic Cube World Depth Cache",
];

/// Every screen target but the UI's depth, which the first UI draw makes.
const SCREEN_TARGETS: [&str; 7] = [
    "Depth Texture",
    "Ghost Depth Texture",
    "Scene Color Texture",
    "Bloom Down Texture",
    "Bloom Blur Texture",
    "UI Layer Texture",
    "SDF Shadow Factor Target",
];

/// The one-texel layer bound while no UI draws, under the UI layer's label.
const EMPTY_UI_LAYER_BYTES: u64 = 4;

const EVERY_DYNAMIC: DynamicCacheAllocation = DynamicCacheAllocation {
    spot: true,
    cube: true,
};

#[test]
fn a_renderer_with_no_level_allocates_the_shared_cost() {
    let test = "a_renderer_with_no_level_allocates_the_shared_cost";
    let [width, height] = SHARED_COST_EXTENT;
    let Some(renderer) = offscreen_renderer_or_skip(test, width, height) else {
        return;
    };
    if !renderer.cube_array_supported {
        eprintln!("skipping {test}: the adapter has no cube arrays, so no cube shadow maps");
        return;
    }
    // Levels make the caches they need; the figure counts every one.
    {
        let _claim = postretro_memory::scope(Family::Shadows, Lifetime::Device);
        let tier = &renderer.full().shadow_tier;
        tier.promoted(&renderer.device, true);
        tier.dynamic(&renderer.device, EVERY_DYNAMIC);
    }

    let shadows = live_label_bytes(&renderer.device, None, &SHADOWS);
    assert_eq!(shadows, SHARED_SHADOW_BYTES);
    // The live cube maps are no tier's.
    let resolution = renderer.full().shadow_tier.resolution();
    let cubes = live_label_bytes(&renderer.device, None, &SHADOWS[1..2]);
    let every = ShadowCaches {
        promoted: true,
        dynamic: EVERY_DYNAMIC,
    };
    assert_eq!(shadows - cubes, ShadowTier::bytes_of_new(resolution, every));
    assert_eq!(renderer.full().shadow_tier.bytes_to_make(every), 0);

    let screen = live_label_bytes(&renderer.device, None, &SCREEN_TARGETS);
    let ui_depth = u64::from(width) * u64::from(height) * 4;
    assert_eq!(
        screen - EMPTY_UI_LAYER_BYTES + ui_depth,
        SHARED_SCREEN_TARGET_BYTES
    );

    let text_shadow = live_label_bytes(&renderer.device, None, &["UI Text Shadow Atlas"]);
    assert_eq!(text_shadow, SHARED_TEXT_SHADOW_BYTES);

    let held: u64 = renderer
        .device
        .ledger()
        .snapshot()
        .rows
        .iter()
        .filter(|row| row.state == RowState::Live)
        .map(|row| &row.row)
        .filter(|row| row.lifetime == Lifetime::Device && row.family != Family::Debug)
        .map(|row| row.bytes)
        .sum();
    let small = held - shadows - screen - text_shadow;
    assert!(
        small <= SHARED_SMALL_RESOURCE_BYTES,
        "{small} bytes of other device resources"
    );
}
