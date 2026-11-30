// Normal-free direct scatter baker for billboard shading.
// See: context/lib/build_pipeline.md §PRL section IDs

use glam::Vec3;
use postretro_level_format::billboard_direct_scatter_volume::{
    BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16, BillboardDirectScatterVolumeSection,
};
use postretro_level_format::lightmap::f32_to_f16_bits;
use rayon::prelude::*;

use crate::bake_content_keys::geometry_content_hash;
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::direct_sh_bake::{
    DirectBakeInputs, ReachIndex, build_reach_index, direct_early_outs, static_direct_lights,
};
use crate::light_namespaces::AnimatedBakedLights;
use crate::lightmap_bake::{DEFAULT_AREA_SAMPLE_COUNT, soft_visibility_early_out};
use crate::map_data::MapLight;
use crate::portals::Portal;
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, ShBakeCtx, ShConfig, incident_radiance_at_point,
    probe_grid_layout, static_light_refs, vec3_from,
};
use crate::texel_footprint::{EmbeddedEmitters, ProbeEarlyOut};

mod animated;

pub use animated::bake_animated_billboard_direct_scatter_delta_volumes_cached_controlled;
#[cfg(test)]
use animated::{
    animated_cache_key, animated_layout_matches, animated_scatter_layout_fits_pack_cap_with_limit,
};
pub(crate) use animated::{
    animated_scatter_layout_fits_pack_cap, has_animated_static_light_map_entries,
};

/// Cache stage for dense, normal-free static billboard scatter.
pub const BILLBOARD_DIRECT_SCATTER_STAGE_ID: &str = "billboard_direct_scatter";
/// Bump only when the static scatter calculation or its cached payload changes.
/// 5: the probe grid anchors to the world lattice.
pub const BILLBOARD_DIRECT_SCATTER_STAGE_VERSION: u32 = 5;

/// Cache stage for dense, normal-free animated billboard scatter deltas.
pub const ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID: &str = "animated_billboard_direct_scatter";
/// Bump only when the animated scatter calculation or its cached payload changes.
/// 4: the probe and affinity grids anchor to the world lattice.
pub const ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION: u32 = 4;

// Matches `sh_bake`'s direct-light seed with its ray axis fixed at zero, so a
// soft penumbra samples the same emitter lattice in normal-free scatter and
// direct-SH transport.
const SCATTER_SEED_OFFSET: u64 = 0x5048_4542_414B_4552; // "PHBAKER"

/// Shared geometry, light namespaces, and portal graph for both scatter bakes.
pub struct BillboardDirectScatterBakeInputs<'a, 'b> {
    pub sh_ctx: &'a ShBakeCtx<'b>,
    pub portals: &'a [Portal],
    pub animated_lights: &'a AnimatedBakedLights<'b>,
    /// Static lights whose emitter sphere reaches into geometry, keyed by
    /// global static index ([`crate::direct_sh_bake::probe_point_emitters`]).
    pub(crate) static_embedded_emitters: &'a EmbeddedEmitters,
    /// Animated lights whose emitter sphere reaches into geometry, keyed by
    /// position in `animated_lights`
    /// ([`crate::animated_direct_sh_bake::embedded_emitters`]).
    pub(crate) animated_embedded_emitters: &'a EmbeddedEmitters,
}

/// Bake the normal-free direct-scatter base. A zero-RGB base is emitted only
/// when an animated scatter section with entries needs section 47 as its grid
/// and validity anchor. Static-only maps with no contributing
/// `static_light_map` source still omit section 47.
pub fn bake_billboard_direct_scatter_volume_cached_controlled(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    config: &ShConfig,
    animated_anchor_required: bool,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> Option<BillboardDirectScatterVolumeSection> {
    let static_lights = static_light_refs(inputs.sh_ctx);
    let (direct_lights, global_indices) = static_direct_lights(&static_lights);
    if !scatter_base_required(!direct_lights.is_empty(), animated_anchor_required) {
        return None;
    }

    let layout = probe_grid_layout(inputs.sh_ctx, config);
    if layout.is_empty() {
        return None;
    }

    let direct_inputs = DirectBakeInputs {
        sh_ctx: inputs.sh_ctx,
        portals: inputs.portals,
        embedded_emitters: inputs.static_embedded_emitters,
    };
    let key = static_cache_key(
        inputs,
        &layout,
        &direct_lights,
        &global_indices,
        config.probe_spacing,
        crate::ray_traversal::TRACER_EPOCH,
    );
    if let Some(cache) = cache {
        if let Some(bytes) = cache.get(&key) {
            match BillboardDirectScatterVolumeSection::from_bytes(&bytes) {
                Ok(section) => {
                    log::info!("[cache] billboard_direct_scatter hit");
                    control.publish_total(layout.total_probes());
                    control.governor().checkpoint();
                    control.advance(layout.total_probes());
                    return Some(section);
                }
                Err(error) => {
                    log::warn!(
                        "[cache] corrupt billboard_direct_scatter entry, re-baking: {error}"
                    );
                }
            }
        } else {
            log::info!("[cache] billboard_direct_scatter miss");
        }
    }

    let reach = build_reach_index(&direct_inputs, &direct_lights, config.probe_spacing);
    let section = bake_static_scatter(
        inputs,
        &layout,
        &direct_lights,
        &global_indices,
        &reach,
        control,
    );
    if let Some(cache) = cache {
        cache.put(&key, &section.to_bytes());
    }
    Some(section)
}

fn scatter_base_required(has_static_direct: bool, has_animated_entries: bool) -> bool {
    has_static_direct || has_animated_entries
}

fn bake_static_scatter(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    direct_lights: &[&MapLight],
    global_indices: &[u64],
    reach: &ReachIndex,
    control: &BakeControl,
) -> BillboardDirectScatterVolumeSection {
    let dims = layout.dims;
    let nx = dims[0] as usize;
    let ny = dims[1] as usize;
    let early_outs = direct_early_outs(inputs.static_embedded_emitters, global_indices);
    control.publish_total(layout.total_probes());
    let scatter_rgba: Vec<u16> = (0..layout.total_probes())
        .into_par_iter()
        .flat_map(|probe_index| {
            let _permit = control.governor().enter();
            let rgba = static_probe_scatter(
                inputs,
                layout,
                direct_lights,
                global_indices,
                &early_outs,
                reach,
                probe_index,
                nx,
                ny,
            );
            control.advance(1);
            rgba
        })
        .collect();
    BillboardDirectScatterVolumeSection {
        grid_origin: [
            layout.origin.x as f32,
            layout.origin.y as f32,
            layout.origin.z as f32,
        ],
        cell_size: layout.cell_size,
        grid_dimensions: dims,
        scatter_rgba,
    }
}

#[allow(clippy::too_many_arguments)]
fn static_probe_scatter(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    direct_lights: &[&MapLight],
    global_indices: &[u64],
    early_outs: &[ProbeEarlyOut],
    reach: &ReachIndex,
    probe_index: usize,
    nx: usize,
    ny: usize,
) -> [u16; 4] {
    if layout.validity[probe_index] == 0 {
        return [0; 4];
    }
    let (px, py, pz) = probe_coordinates(probe_index, nx, ny);
    let reaching = reach
        .cell_lights
        .get(reach.cell_for_probe(px, py, pz))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let ray_ctx = RaytracingCtx {
        // Direct-light visibility rays never bounce, so they stay colour-blind.
        bounce_materials: None,
        bvh: inputs.sh_ctx.bvh,
        primitives: inputs.sh_ctx.primitives,
        geometry: inputs.sh_ctx.geometry,
    };
    encode_static_scatter(
        vec3_from(layout.probe_positions[probe_index]),
        reaching.iter().map(|&index| {
            let index = index as usize;
            (
                direct_lights[index],
                global_indices[index],
                early_outs[index],
            )
        }),
        probe_index as u64,
        |from, to| segment_clear(&ray_ctx, from, to),
    )
}

fn encode_static_scatter<'a>(
    probe: Vec3,
    lights: impl IntoIterator<Item = (&'a MapLight, u64, ProbeEarlyOut)>,
    probe_index: u64,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> [u16; 4] {
    let radiance = visible_radiance_sum(probe, lights, probe_index, trace);
    [
        f32_to_f16_bits(radiance.x),
        f32_to_f16_bits(radiance.y),
        f32_to_f16_bits(radiance.z),
        BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16,
    ]
}

/// Direct radiance without a surface cosine or SH projection. `light` remains
/// the only authority for point falloff, spotlight cones, and directional
/// intensity; soft visibility (`soft_visibility_early_out`) remains the shadow
/// authority. Each light's early-out is [`ProbeEarlyOut::for_probe_point`] of
/// its embedded-emitter flag: a flagged light traces its full set, as in direct
/// SH.
pub(crate) fn visible_radiance_sum<'a>(
    probe: Vec3,
    lights: impl IntoIterator<Item = (&'a MapLight, u64, ProbeEarlyOut)>,
    probe_index: u64,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for (light, global_index, early_out) in lights {
        let Some((radiance, direction)) = incident_radiance_at_point(light, probe) else {
            continue;
        };
        let visibility = soft_visibility_early_out(
            probe,
            direction,
            light,
            scatter_visibility_seed(probe_index, global_index),
            DEFAULT_AREA_SAMPLE_COUNT,
            early_out,
            &trace,
        );
        sum += radiance * visibility;
    }
    sum
}

fn probe_coordinates(probe_index: usize, nx: usize, ny: usize) -> (u32, u32, u32) {
    let pz = (probe_index / (nx * ny)) as u32;
    let remainder = probe_index - pz as usize * nx * ny;
    let py = (remainder / nx) as u32;
    let px = (remainder - py as usize * nx) as u32;
    (px, py, pz)
}

fn static_cache_key(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    lights: &[&MapLight],
    global_indices: &[u64],
    probe_spacing: f32,
    tracer_epoch: u32,
) -> CacheKey {
    let mut hasher = common_cache_hasher(inputs, layout, probe_spacing, tracer_epoch);
    hasher.update(&(lights.len() as u32).to_le_bytes());
    for (light, &global_index) in lights.iter().zip(global_indices) {
        hasher.update(&global_index.to_le_bytes());
        let encoded = postcard::to_allocvec(*light).expect("postcard serialize MapLight");
        hasher.update(&(encoded.len() as u32).to_le_bytes());
        hasher.update(&encoded);
    }
    // Flagged lights trace their full set; the flags exist only with the
    // penumbra floor on, so the flagged set is keyed (as for direct SH).
    inputs.static_embedded_emitters.hash_keys(&mut hasher);
    CacheKey::new(
        BILLBOARD_DIRECT_SCATTER_STAGE_ID,
        BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
        hasher.finalize().as_bytes(),
    )
}

/// What both scatter keys fold first: geometry, the probe grid, the portal
/// adjacency, then `tracer_epoch` (`ray_traversal::TRACER_EPOCH`), since
/// scatter visibility traces.
fn common_cache_hasher(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    probe_spacing: f32,
    tracer_epoch: u32,
) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&geometry_content_hash(inputs.sh_ctx.geometry));
    hasher.update(&probe_spacing.to_le_bytes());
    for value in [layout.origin.x, layout.origin.y, layout.origin.z] {
        hasher.update(&value.to_le_bytes());
    }
    for value in &layout.cell_size {
        hasher.update(&value.to_le_bytes());
    }
    for value in &layout.dims {
        hasher.update(&value.to_le_bytes());
    }
    hasher.update(&layout.validity);
    hasher.update(&(inputs.portals.len() as u32).to_le_bytes());
    for portal in inputs.portals {
        hasher.update(&(portal.front_leaf as u64).to_le_bytes());
        hasher.update(&(portal.back_leaf as u64).to_le_bytes());
    }
    hasher.update(&tracer_epoch.to_le_bytes());
    hasher
}

fn scatter_visibility_seed(probe_index: u64, light_index: u64) -> u64 {
    let mut value = SCATTER_SEED_OFFSET
        ^ probe_index.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ light_index.wrapping_mul(0x94D0_49BB_1331_11EB);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

pub(crate) fn segment_clear(ctx: &RaytracingCtx<'_>, from: Vec3, to: Vec3) -> bool {
    crate::ray_traversal::segment_clear(ctx.bvh, ctx.primitives, ctx.geometry, from, to)
}

#[cfg(test)]
mod tests;
