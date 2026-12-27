//! What a seam window's bound costs a loaded level, by the build's own pricing.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_level_format::pool_window_cost::{
    WindowedLightmapPools, WindowedPools, WindowedShPool,
};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::sh_residency::WholeShPool;

use super::ShResidencyDrainError;
use super::sh_streaming::sh_pool_map;

/// The pools of `world` a window sizes, before its set is built: `sh` from its
/// residency plan, `lightmap` its planned pools' sizing, each `None` where the
/// load streams none.
pub fn windowed_level_pools(
    world: &LevelWorld,
    sh: Option<WholeShPool>,
    lightmap: Option<WindowedLightmapPools>,
) -> Result<WindowedPools, ShResidencyDrainError> {
    let sh = match world.sh_stream_manifest().zip(sh) {
        Some((manifest, whole)) => {
            let sources = manifest.sources();
            // A mover's records alone make the build compose direct SH
            // (`gate_direct_compose`). One it would drop still counts here:
            // the price never falls short.
            let movers = world
                .mover_probe_channel()
                .is_some_and(|channel| !channel.direct_records.is_empty());
            let direct_compose = sources.direct_delta.is_some()
                || sources.animated_direct_delta.is_some()
                || (movers && sources.direct.is_some());
            let map = sh_pool_map(manifest.base(), sources, direct_compose, whole.dense_slots)?;
            Some(WindowedShPool {
                map,
                whole_map: whole.bound,
            })
        }
        None => None,
    };
    Ok(WindowedPools { sh, lightmap })
}
