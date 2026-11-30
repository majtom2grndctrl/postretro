// Animated billboard direct-scatter deltas (id 48): unit-radiance blocks over id 45's CSR.
// See: context/lib/build_pipeline.md §PRL section IDs

use glam::Vec3;
use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::{
    AnimatedBillboardDirectScatterDeltaVolumesSection,
    BILLBOARD_DIRECT_SCATTER_DELTA_RGBA_F16_COUNT,
    BILLBOARD_DIRECT_SCATTER_PROBES_PER_AFFINITY_ENTRY,
    MAX_ANIMATED_BILLBOARD_DIRECT_SCATTER_SECTION_BYTES,
};
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::lightmap::f32_to_f16_bits;
use rayon::prelude::*;

use super::{
    ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID, ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
    BillboardDirectScatterBakeInputs, common_cache_hasher, segment_clear, visible_radiance_sum,
};
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::light_namespaces::AnimatedBakedLights;
use crate::map_data::{MapLight, ShadowType};
use crate::sh_bake::{ProbeGridLayout, RaytracingCtx, ShConfig, probe_grid_layout, vec3_from};
use crate::texel_footprint::ProbeEarlyOut;

pub(crate) fn has_animated_static_light_map_entries(
    direct_deltas: &AnimatedDirectShDeltaVolumesSection,
    animated_lights: &AnimatedBakedLights<'_>,
) -> bool {
    direct_deltas.affinity_lights.iter().any(|&index| {
        animated_lights
            .entries()
            .get(index as usize)
            .is_some_and(|entry| entry.light.shadow_type == ShadowType::StaticLightMap)
    })
}

/// Predict section 48's exact packed size from finalized id 45 before a cache
/// lookup or dense bake can materialize its 64-probe blocks.
pub(crate) fn animated_scatter_layout_fits_pack_cap(
    direct_deltas: &AnimatedDirectShDeltaVolumesSection,
) -> bool {
    animated_scatter_layout_fits_pack_cap_with_limit(
        direct_deltas,
        MAX_ANIMATED_BILLBOARD_DIRECT_SCATTER_SECTION_BYTES,
    )
}

pub(super) fn animated_scatter_layout_fits_pack_cap_with_limit(
    direct_deltas: &AnimatedDirectShDeltaVolumesSection,
    max_encoded_bytes: u64,
) -> bool {
    AnimatedBillboardDirectScatterDeltaVolumesSection::encoded_len_for_layout(
        direct_deltas.animation_descriptor_indices.len(),
        direct_deltas.affinity_offsets.len(),
        direct_deltas.affinity_lights.len(),
    )
    .is_some_and(|bytes| bytes <= max_encoded_bytes)
}

/// Bake unit-radiance animated scatter deltas. The supplied section-45 output
/// is the authority for descriptor mapping and CSR entry order; this function
/// copies that layout verbatim and only supplies the dense 4×4×4 RGB blocks.
pub fn bake_animated_billboard_direct_scatter_delta_volumes_cached_controlled(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    config: &ShConfig,
    direct_deltas: &AnimatedDirectShDeltaVolumesSection,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> Option<AnimatedBillboardDirectScatterDeltaVolumesSection> {
    if !animated_scatter_layout_fits_pack_cap(direct_deltas) {
        log::warn!(
            "[Compiler] AnimatedBillboardDirectScatterDeltaVolumes skipped: predicted encoded section exceeds the {} byte pack cap",
            MAX_ANIMATED_BILLBOARD_DIRECT_SCATTER_SECTION_BYTES,
        );
        return None;
    }
    let layout = probe_grid_layout(inputs.sh_ctx, config);
    if layout.is_empty() {
        return None;
    }
    if direct_deltas.animation_descriptor_indices.len() != inputs.animated_lights.len() {
        log::warn!(
            "[Compiler] AnimatedBillboardDirectScatterDeltaVolumes skipped: section-45 descriptor count {} does not match {} animated baked lights",
            direct_deltas.animation_descriptor_indices.len(),
            inputs.animated_lights.len(),
        );
        return None;
    }
    if direct_deltas
        .affinity_lights
        .iter()
        .any(|&index| index as usize >= inputs.animated_lights.len())
    {
        log::warn!(
            "[Compiler] AnimatedBillboardDirectScatterDeltaVolumes skipped: section-45 CSR references an out-of-range animated baked light"
        );
        return None;
    }

    let key = animated_cache_key(
        inputs,
        &layout,
        config.probe_spacing,
        direct_deltas,
        crate::ray_traversal::TRACER_EPOCH,
    );
    if let Some(cache) = cache {
        if let Some(bytes) = cache.get(&key) {
            match AnimatedBillboardDirectScatterDeltaVolumesSection::from_bytes(&bytes) {
                Ok(section) if animated_layout_matches(direct_deltas, &section) => {
                    log::info!("[cache] animated_billboard_direct_scatter hit");
                    control.publish_total(direct_deltas.affinity_lights.len());
                    control.governor().checkpoint();
                    control.advance(direct_deltas.affinity_lights.len());
                    return Some(section);
                }
                Ok(_) => {
                    log::warn!(
                        "[cache] animated_billboard_direct_scatter layout mismatch, re-baking"
                    );
                }
                Err(error) => {
                    log::warn!(
                        "[cache] corrupt animated_billboard_direct_scatter entry, re-baking: {error}"
                    );
                }
            }
        } else {
            log::info!("[cache] animated_billboard_direct_scatter miss");
        }
    }

    let cells = csr_entry_cells(&direct_deltas.affinity_offsets);
    control.publish_total(direct_deltas.affinity_lights.len());
    let entries = inputs.animated_lights.entries();
    let delta_rgba: Vec<u16> = direct_deltas
        .affinity_lights
        .par_iter()
        .zip(cells.par_iter())
        .flat_map(|(&animated_index, &affinity_cell)| {
            let _permit = control.governor().enter();
            let entry = &entries[animated_index as usize];
            let block = bake_animated_scatter_block(
                inputs,
                &layout,
                entry.light,
                entry.source_index as u64,
                ProbeEarlyOut::for_probe_point(
                    inputs
                        .animated_embedded_emitters
                        .is_embedded(animated_index as usize),
                ),
                affinity_cell,
                direct_deltas.affinity_dims,
            );
            control.advance(1);
            block
        })
        .collect();
    let section = AnimatedBillboardDirectScatterDeltaVolumesSection {
        animation_descriptor_indices: direct_deltas.animation_descriptor_indices.clone(),
        affinity_factor: direct_deltas.affinity_factor,
        affinity_dims: direct_deltas.affinity_dims,
        affinity_offsets: direct_deltas.affinity_offsets.clone(),
        affinity_lights: direct_deltas.affinity_lights.clone(),
        delta_rgba,
    };
    debug_assert!(animated_layout_matches(direct_deltas, &section));
    debug_assert_eq!(
        section.delta_rgba.len(),
        direct_deltas.affinity_lights.len()
            * BILLBOARD_DIRECT_SCATTER_PROBES_PER_AFFINITY_ENTRY
            * BILLBOARD_DIRECT_SCATTER_DELTA_RGBA_F16_COUNT,
    );
    if let Some(cache) = cache {
        cache.put(&key, &section.to_bytes());
    }
    Some(section)
}

fn bake_animated_scatter_block(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    light: &MapLight,
    source_index: u64,
    early_out: ProbeEarlyOut,
    affinity_cell: u32,
    affinity_dims: [u32; 3],
) -> Vec<u16> {
    let cell_x = affinity_cell % affinity_dims[0];
    let cell_y = (affinity_cell / affinity_dims[0]) % affinity_dims[1];
    let cell_z = affinity_cell / (affinity_dims[0] * affinity_dims[1]);
    let nx = layout.dims[0] as usize;
    let ny = layout.dims[1] as usize;
    let ray_ctx = RaytracingCtx {
        // Direct-light visibility rays never bounce, so they stay colour-blind.
        bounce_materials: None,
        bvh: inputs.sh_ctx.bvh,
        primitives: inputs.sh_ctx.primitives,
        geometry: inputs.sh_ctx.geometry,
    };
    let mut unit_light = light.clone();
    unit_light.intensity = 1.0;
    unit_light.color = [1.0; 3];

    let mut out = Vec::with_capacity(
        BILLBOARD_DIRECT_SCATTER_PROBES_PER_AFFINITY_ENTRY
            * BILLBOARD_DIRECT_SCATTER_DELTA_RGBA_F16_COUNT,
    );
    for local_z in 0..4 {
        for local_y in 0..4 {
            for local_x in 0..4 {
                let px = cell_x * 4 + local_x;
                let py = cell_y * 4 + local_y;
                let pz = cell_z * 4 + local_z;
                let rgba = if px < layout.dims[0] && py < layout.dims[1] && pz < layout.dims[2] {
                    let probe_index = pz as usize * nx * ny + py as usize * nx + px as usize;
                    if layout.validity[probe_index] == 0 {
                        [0; 4]
                    } else {
                        encode_animated_scatter(
                            vec3_from(layout.probe_positions[probe_index]),
                            &unit_light,
                            source_index,
                            early_out,
                            probe_index as u64,
                            |from, to| segment_clear(&ray_ctx, from, to),
                        )
                    }
                } else {
                    [0; 4]
                };
                out.extend_from_slice(&rgba);
            }
        }
    }
    out
}

fn encode_animated_scatter(
    probe: Vec3,
    light: &MapLight,
    source_index: u64,
    early_out: ProbeEarlyOut,
    probe_index: u64,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> [u16; 4] {
    let radiance = visible_radiance_sum(
        probe,
        [(light, source_index, early_out)],
        probe_index,
        trace,
    );
    [
        f32_to_f16_bits(radiance.x),
        f32_to_f16_bits(radiance.y),
        f32_to_f16_bits(radiance.z),
        0,
    ]
}

fn csr_entry_cells(offsets: &[u32]) -> Vec<u32> {
    let mut cells = Vec::with_capacity(offsets.last().copied().unwrap_or_default() as usize);
    for (cell, pair) in offsets.windows(2).enumerate() {
        cells.extend(std::iter::repeat_n(
            cell as u32,
            (pair[1] - pair[0]) as usize,
        ));
    }
    cells
}

pub(super) fn animated_layout_matches(
    direct: &AnimatedDirectShDeltaVolumesSection,
    scatter: &AnimatedBillboardDirectScatterDeltaVolumesSection,
) -> bool {
    scatter.animation_descriptor_indices == direct.animation_descriptor_indices
        && scatter.affinity_factor == direct.affinity_factor
        && scatter.affinity_dims == direct.affinity_dims
        && scatter.affinity_offsets == direct.affinity_offsets
        && scatter.affinity_lights == direct.affinity_lights
}

pub(super) fn animated_cache_key(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    probe_spacing: f32,
    direct_deltas: &AnimatedDirectShDeltaVolumesSection,
    tracer_epoch: u32,
) -> CacheKey {
    let mut hasher = common_cache_hasher(inputs, layout, probe_spacing, tracer_epoch);
    hasher.update(&(inputs.animated_lights.len() as u32).to_le_bytes());
    for entry in inputs.animated_lights.entries() {
        hasher.update(&(entry.source_index as u64).to_le_bytes());
        let mut unit_light = entry.light.clone();
        unit_light.intensity = 1.0;
        unit_light.color = [1.0; 3];
        let encoded = postcard::to_allocvec(&unit_light).expect("postcard serialize MapLight");
        hasher.update(&(encoded.len() as u32).to_le_bytes());
        hasher.update(&encoded);
    }
    // Keep this cache tied to the final id-45 layout, but not its SH tile
    // payload: scatter reuses the descriptor/CSR contract, not SH coefficients.
    for descriptor in &direct_deltas.animation_descriptor_indices {
        hasher.update(&descriptor.to_le_bytes());
    }
    for offset in &direct_deltas.affinity_offsets {
        hasher.update(&offset.to_le_bytes());
    }
    for light in &direct_deltas.affinity_lights {
        hasher.update(&light.to_le_bytes());
    }
    inputs.animated_embedded_emitters.hash_keys(&mut hasher);
    CacheKey::new(
        ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID,
        ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
        hasher.finalize().as_bytes(),
    )
}
