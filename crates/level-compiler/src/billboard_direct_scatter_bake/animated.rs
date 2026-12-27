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

use super::{
    ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID, ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
    BillboardDirectScatterBakeInputs, segment_clear, visible_radiance_sum,
};
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::delta_sh_cache::ProbeEntryTally;
use crate::direct_sh_bake::for_each_cell_slot;
use crate::light_namespaces::AnimatedBakedLights;
use crate::light_seed_axis::light_seed_axis;
use crate::map_data::{MapLight, ShadowType};
use crate::probe_grid::ProbeGrid;
use crate::probe_light_memo::{
    ProbeLight, ProbeLightMemo, ProbeLightStage, bake_or_load_light_subblocks,
};
use crate::probe_reach::{ProbeReachScene, cells_probe_bounds};
use crate::ray_traversal::AtSky;
use crate::sh_bake::{RaytracingCtx, ShConfig, vec3_from};
use crate::texel_footprint::ProbeEarlyOut;

/// The animated scatter's per-light memo.
pub(crate) const ANIMATED_SCATTER_STAGE: ProbeLightStage = ProbeLightStage {
    id: ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID,
    version: ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
};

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
    bake_animated_billboard_direct_scatter_delta_volumes_with_tally(
        inputs,
        &inputs.own_grid(config),
        config,
        direct_deltas,
        cache,
        control,
    )
    .map(|(section, _)| section)
}

/// [`bake_animated_billboard_direct_scatter_delta_volumes_cached_controlled`]
/// and its per-entry tally. Each animated light's blocks over its id-45 cells
/// are one memo entry ([`ANIMATED_SCATTER_STAGE`]).
pub(crate) fn bake_animated_billboard_direct_scatter_delta_volumes_with_tally(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    grid: &ProbeGrid<'_>,
    config: &ShConfig,
    direct_deltas: &AnimatedDirectShDeltaVolumesSection,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> Option<(
    AnimatedBillboardDirectScatterDeltaVolumesSection,
    ProbeEntryTally,
)> {
    if !animated_scatter_layout_fits_pack_cap(direct_deltas) {
        log::warn!(
            "[Compiler] AnimatedBillboardDirectScatterDeltaVolumes skipped: predicted encoded section exceeds the {} byte pack cap",
            MAX_ANIMATED_BILLBOARD_DIRECT_SCATTER_SECTION_BYTES,
        );
        return None;
    }
    debug_assert!(
        grid.fits(config),
        "the build's grid is laid out at this spacing"
    );
    let layout = &grid.layout;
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

    let cells = csr_entry_cells(&direct_deltas.affinity_offsets);
    control.publish_total(direct_deltas.affinity_lights.len());
    let entries = inputs.animated_lights.entries();
    let affinity_dims = direct_deltas.affinity_dims;
    // Each light as its blocks read it: unit radiance (the runtime descriptor
    // applies colour and intensity), its content seed axis, its
    // early-out and, for a cached bake, its reach over its cells' probes.
    let unit_lights: Vec<MapLight> = entries
        .iter()
        .map(|entry| {
            let mut unit_light = entry.light.clone();
            unit_light.intensity = 1.0;
            unit_light.color = [1.0; 3];
            unit_light
        })
        .collect();
    let mut light_cells: Vec<Vec<u32>> = vec![Vec::new(); entries.len()];
    for (&light, &cell) in direct_deltas.affinity_lights.iter().zip(&cells) {
        light_cells[light as usize].push(cell);
    }
    let reach_scene =
        cache.map(|_| ProbeReachScene::new(inputs.sh_ctx.geometry, inputs.sh_ctx.primitives));
    let lights: Vec<ProbeLight<'_>> = (0..entries.len())
        .map(|index| ProbeLight {
            light: &unit_lights[index],
            seed_axis: light_seed_axis(&unit_lights[index]),
            early_out: ProbeEarlyOut::for_probe_point(
                inputs.animated_embedded_emitters.is_embedded(index),
            ),
            reach: match (&reach_scene, light_cells[index].is_empty()) {
                (Some(scene), false) => scene.light_reach(
                    &unit_lights[index],
                    cells_probe_bounds(layout, affinity_dims, &light_cells[index]),
                ),
                _ => [0; 32],
            },
        })
        .collect();
    let memo = cache.map(|cache| {
        ProbeLightMemo::new(cache, ANIMATED_SCATTER_STAGE, layout, affinity_dims, &[])
    });
    let ray_ctx = RaytracingCtx {
        // Direct-light visibility rays never bounce, so they stay colour-blind.
        bounce_materials: None,
        bvh: inputs.sh_ctx.bvh,
        primitives: inputs.sh_ctx.primitives,
        geometry: inputs.sh_ctx.geometry,
    };
    let baked = bake_or_load_light_subblocks(
        memo.as_ref(),
        &lights,
        &direct_deltas.affinity_lights,
        &cells,
        BILLBOARD_DIRECT_SCATTER_PROBES_PER_AFFINITY_ENTRY
            * BILLBOARD_DIRECT_SCATTER_DELTA_RGBA_F16_COUNT,
        control,
        |animated_index, affinity_cell| {
            let light = &lights[animated_index as usize];
            let at_sky = AtSky::for_light(light.light);
            let mut block = Vec::with_capacity(
                BILLBOARD_DIRECT_SCATTER_PROBES_PER_AFFINITY_ENTRY
                    * BILLBOARD_DIRECT_SCATTER_DELTA_RGBA_F16_COUNT,
            );
            for_each_cell_slot(layout, affinity_dims, affinity_cell, |probe| {
                let rgba =
                    probe
                        .filter(|&probe| layout.validity[probe] != 0)
                        .map_or([0; 4], |probe| {
                            encode_animated_scatter(
                                vec3_from(layout.probe_positions[probe]),
                                light.light,
                                light.seed_axis,
                                light.early_out,
                                layout.probe_seed(probe),
                                |from, to| segment_clear(&ray_ctx, from, to, at_sky),
                            )
                        });
                block.extend_from_slice(&rgba);
            });
            block
        },
    );
    let section = AnimatedBillboardDirectScatterDeltaVolumesSection {
        animation_descriptor_indices: direct_deltas.animation_descriptor_indices.clone(),
        affinity_factor: direct_deltas.affinity_factor,
        affinity_dims,
        affinity_offsets: direct_deltas.affinity_offsets.clone(),
        affinity_lights: direct_deltas.affinity_lights.clone(),
        delta_rgba: baked.subblocks,
    };
    debug_assert!(animated_layout_matches(direct_deltas, &section));
    debug_assert_eq!(
        section.delta_rgba.len(),
        direct_deltas.affinity_lights.len()
            * BILLBOARD_DIRECT_SCATTER_PROBES_PER_AFFINITY_ENTRY
            * BILLBOARD_DIRECT_SCATTER_DELTA_RGBA_F16_COUNT,
    );
    Some((section, baked.tally))
}

fn encode_animated_scatter(
    probe: Vec3,
    light: &MapLight,
    source_index: u64,
    early_out: ProbeEarlyOut,
    probe_seed: u64,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> [u16; 4] {
    let radiance =
        visible_radiance_sum(probe, [(light, source_index, early_out)], probe_seed, trace);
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
