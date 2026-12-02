// The entity-shadow direct SH deltas (id 41): selected lights, per-light memo and sub-block bake.
// See: context/lib/build_pipeline.md §PRL section IDs

use postretro_level_format::delta_sh_volumes::{
    AFFINITY_FACTOR as FORMAT_AFFINITY_FACTOR,
    DEFAULT_DELTA_PROBE_F16_STRIDE as FORMAT_DEFAULT_DELTA_PROBE_F16_STRIDE,
    DELTA_TILE_TEXEL_F16_COUNT, PROBES_PER_CELL as FORMAT_PROBES_PER_CELL, delta_probe_f16_stride,
};
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;

use super::{DirectBakeInputs, TILE_BORDER, TILE_DIMENSION, probe_direct_tile_constants};
use crate::affinity_grid::{
    AFFINITY_FACTOR, AffinityReachInputs, AffinityReachPolicy, build_csr, csr_entry_cells,
    decompose_affinity_for_lights,
};
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::delta_sh_cache::ProbeEntryTally;
use crate::light_namespaces::AlphaLightsNs;
use crate::light_seed_axis::light_seed_axis;
use crate::map_data::{MapLight, ShadowType};
use crate::probe_light_memo::{
    ProbeLight, ProbeLightMemo, ProbeLightStage, bake_or_load_light_subblocks,
};
use crate::probe_reach::{ProbeReachScene, cells_probe_bounds};
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, ShConfig, bake_probe_direct_rgb,
    pack_octahedral_irradiance_tile, probe_grid_layout, vec3_from,
};
use crate::texel_footprint::ProbeEarlyOut;

/// The entity-shadow direct deltas' (id 41) per-light memo: one entry per
/// selected light holding its raw pre-drop sub-blocks at their valid probes.
/// Bump the version when the sub-block bake or the memo payload changes;
/// independent of the base direct-SH cache and the on-disk section format.
/// Version 2: the payload keeps valid probes only. Version 3: affinity
/// cells anchor to the world lattice. Version 4: the key folds the light's
/// reach geometry and its cells by world-lattice identity, never the whole
/// world or grid, and probes seed from their lattice coordinate. Version 5:
/// each light seeds on its content, never its static index.
pub(crate) const DIRECT_SH_DELTA_STAGE: ProbeLightStage = ProbeLightStage {
    id: "direct_sh_delta_light",
    version: 5,
};

/// Bake sparse per-selected-light direct SH deltas. `affinity_lights` entries are
/// selection slots in the post-filtered `selected` slice, never AlphaLights,
/// source-light, or `EntityShadowLightsSection::light_indices` indices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectDeltaBakeStats {
    /// One nonempty selected-light slot, ordered by descending payload bytes.
    pub(crate) rows: Vec<DirectDeltaBakeStatsRow>,
    pub(crate) total_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectDeltaBakeStatsRow {
    pub(crate) selection_slot: usize,
    /// Stable identity: position in `StaticBakedLights`.
    pub(crate) static_index: u64,
    pub(crate) csr_entry_count: usize,
    pub(crate) byte_total: usize,
}

pub fn bake_direct_sh_delta_volumes(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    alpha_lights: &AlphaLightsNs<'_>,
    entity_shadow_lights: &EntityShadowLightsSection,
) -> Option<(DirectShDeltaVolumesSection, DirectDeltaBakeStats)> {
    bake_direct_sh_delta_volumes_controlled(
        inputs,
        config,
        alpha_lights,
        entity_shadow_lights,
        None,
        &BakeControl::unrestricted(),
    )
}

/// Warm builds pass the shared `StageCache`, cold builds `None`; both bake
/// the same bytes.
pub fn bake_direct_sh_delta_volumes_controlled(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    alpha_lights: &AlphaLightsNs<'_>,
    entity_shadow_lights: &EntityShadowLightsSection,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> Option<(DirectShDeltaVolumesSection, DirectDeltaBakeStats)> {
    bake_direct_sh_delta_volumes_controlled_with_tally(
        inputs,
        config,
        alpha_lights,
        entity_shadow_lights,
        cache,
        control,
    )
    .0
}

/// The stage bake plus its per-entry tally. The pipeline only consumes the
/// reconstructed section and pre-drop stats. With no cache the tally reports
/// every CSR entry as a miss.
pub(crate) fn bake_direct_sh_delta_volumes_controlled_with_tally(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    alpha_lights: &AlphaLightsNs<'_>,
    entity_shadow_lights: &EntityShadowLightsSection,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> (
    Option<(DirectShDeltaVolumesSection, DirectDeltaBakeStats)>,
    ProbeEntryTally,
) {
    bake_direct_sh_delta_volumes_with_reach_policy(
        inputs,
        config,
        alpha_lights,
        entity_shadow_lights,
        cache,
        control,
        AffinityReachPolicy::SELECTED_DIRECT,
    )
}

pub(super) fn bake_direct_sh_delta_volumes_with_reach_policy(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    alpha_lights: &AlphaLightsNs<'_>,
    entity_shadow_lights: &EntityShadowLightsSection,
    cache: Option<&StageCache>,
    control: &BakeControl,
    reach_policy: AffinityReachPolicy,
) -> (
    Option<(DirectShDeltaVolumesSection, DirectDeltaBakeStats)>,
    ProbeEntryTally,
) {
    if entity_shadow_lights.light_indices.is_empty()
        || inputs.sh_ctx.geometry.geometry.vertices.is_empty()
    {
        return (None, ProbeEntryTally::default());
    }

    let layout = probe_grid_layout(inputs.sh_ctx, config);
    if layout.is_empty() {
        return (None, ProbeEntryTally::default());
    }

    let selected = selected_direct_lights(inputs, alpha_lights, entity_shadow_lights);
    if selected.is_empty() {
        return (None, ProbeEntryTally::default());
    }
    let selected_lights: Vec<&MapLight> = selected.iter().map(|entry| entry.light).collect();

    let geometry_vertices: Vec<[f32; 3]> = inputs
        .sh_ctx
        .geometry
        .geometry
        .vertices
        .iter()
        .map(|v| v.position)
        .collect();
    let reach = AffinityReachInputs {
        geometry_vertices: &geometry_vertices,
        tree: inputs.sh_ctx.tree,
        exterior_leaves: inputs.sh_ctx.exterior_leaves,
        portals: inputs.portals,
        probe_spacing: config.probe_spacing,
    };
    let decomposition = decompose_affinity_for_lights(&reach, &selected_lights, reach_policy);
    let affinity_dims = decomposition.affinity_dims;
    let affinity_cell_count = decomposition.affinity_cell_count();
    let (affinity_offsets, affinity_lights) =
        build_csr(&decomposition.per_light_cells, affinity_cell_count);
    if affinity_lights.is_empty() {
        control.publish_total(0);
        return (None, ProbeEntryTally::default());
    }
    control.publish_total(affinity_lights.len());

    let csr_cells = csr_entry_cells(&affinity_offsets);
    // The memo keys each selected light as the sub-block bake reads it: the
    // authored light, its content seed axis, its early-out (by static index)
    // and its reach geometry. The selection slot only orders the CSR, so it is not
    // keyed. Only a cached bake reads the keys, so only it finds the reach.
    let reach_scene =
        cache.map(|_| ProbeReachScene::new(inputs.sh_ctx.geometry, inputs.sh_ctx.primitives));
    let memo_lights: Vec<ProbeLight<'_>> = selected
        .iter()
        .zip(&decomposition.per_light_cells)
        .map(|(entry, cells)| ProbeLight {
            light: entry.light,
            seed_axis: light_seed_axis(entry.light),
            early_out: direct_delta_early_out(inputs, entry.static_index),
            reach: reach_scene.as_ref().map_or([0; 32], |scene| {
                scene.light_reach(
                    entry.light,
                    cells_probe_bounds(&layout, affinity_dims, cells),
                )
            }),
        })
        .collect();
    let memo = cache.map(|cache| {
        ProbeLightMemo::new(
            cache,
            DIRECT_SH_DELTA_STAGE,
            &layout,
            affinity_dims,
            &probe_direct_tile_constants(),
        )
    });
    let baked_subblocks = bake_or_load_light_subblocks(
        memo.as_ref(),
        &memo_lights,
        &affinity_lights,
        &csr_cells,
        FORMAT_PROBES_PER_CELL * delta_probe_f16_stride(TILE_DIMENSION),
        control,
        |selection_index, cell| {
            let selection_slot = usize::try_from(selection_index)
                .expect("direct SH delta selection indices fit usize");
            let light = memo_lights
                .get(selection_slot)
                .expect("direct SH delta CSR entry must index the selected-light slice");
            bake_direct_delta_subblock(inputs, &layout, light, cell)
        },
    );

    let section = DirectShDeltaVolumesSection {
        affinity_factor: FORMAT_AFFINITY_FACTOR,
        affinity_dims,
        tile_dimension: TILE_DIMENSION,
        tile_border: TILE_BORDER,
        valid_probe_masks: vec![u64::MAX; affinity_cell_count],
        cell_levels: vec![0u8; affinity_cell_count],
        affinity_offsets,
        affinity_lights,
        delta_subblocks: baked_subblocks.subblocks,
    };
    let stats = direct_delta_bake_stats(&section, &selected);
    debug_assert_eq!(
        stats.total_bytes,
        section.delta_subblocks.len() * std::mem::size_of::<u16>()
    );

    (Some((section, stats)), baked_subblocks.tally)
}

#[derive(Clone, Copy)]
struct SelectedDirectLight<'a> {
    light: &'a MapLight,
    static_index: u64,
}

/// Rebuild direct-delta diagnostics from the raw pre-drop section. The section
/// stores selection slots, so the corresponding global static-light index must
/// come from the freshly resolved selection list rather than from the payload.
fn direct_delta_bake_stats(
    section: &DirectShDeltaVolumesSection,
    selected: &[SelectedDirectLight<'_>],
) -> DirectDeltaBakeStats {
    assert!(
        !section.affinity_lights.is_empty(),
        "direct SH delta stats require at least one CSR entry"
    );
    assert_eq!(
        section.delta_subblocks.len() % section.affinity_lights.len(),
        0,
        "direct SH delta raw sub-block payloads must stay entry-parallel"
    );

    // `build_csr` numbers each entry by its position in `selected`, so these are
    // selection slots rather than AlphaLights/source-light ids. The bake reads
    // the same producer contract above when resolving each selected light.
    let mut csr_entry_counts = vec![0usize; selected.len()];
    for &selection_index in &section.affinity_lights {
        let selection_slot =
            usize::try_from(selection_index).expect("direct SH delta selection indices fit usize");
        let Some(count) = csr_entry_counts.get_mut(selection_slot) else {
            unreachable!("direct SH delta CSR entry must index the selected-light slice");
        };
        *count += 1;
    }

    let per_entry_payload_bytes =
        section.delta_subblocks.len() / section.affinity_lights.len() * std::mem::size_of::<u16>();
    let mut rows: Vec<_> = selected
        .iter()
        .enumerate()
        .filter_map(|(selection_slot, selected_light)| {
            let csr_entry_count = csr_entry_counts[selection_slot];
            (csr_entry_count != 0).then_some(DirectDeltaBakeStatsRow {
                selection_slot,
                static_index: selected_light.static_index,
                csr_entry_count,
                byte_total: csr_entry_count * per_entry_payload_bytes,
            })
        })
        .collect();
    rows.sort_unstable_by(|left, right| {
        right
            .byte_total
            .cmp(&left.byte_total)
            .then_with(|| left.selection_slot.cmp(&right.selection_slot))
    });
    let total_bytes = rows.iter().map(|row| row.byte_total).sum();

    DirectDeltaBakeStats { rows, total_bytes }
}

fn selected_direct_lights<'a>(
    inputs: &DirectBakeInputs<'_, 'a>,
    alpha_lights: &AlphaLightsNs<'a>,
    entity_shadow_lights: &EntityShadowLightsSection,
) -> Vec<SelectedDirectLight<'a>> {
    use std::collections::HashMap;

    let source_by_alpha = alpha_lights
        .entries()
        .iter()
        .enumerate()
        .map(|(alpha_index, entry)| (alpha_index as u32, entry.source_index))
        .collect::<HashMap<_, _>>();

    let direct_by_source = inputs
        .sh_ctx
        .static_lights
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.light.shadow_type == ShadowType::StaticLightMap)
        .map(|(static_index, entry)| {
            (
                entry.source_index,
                SelectedDirectLight {
                    light: entry.light,
                    static_index: static_index as u64,
                },
            )
        })
        .collect::<HashMap<_, _>>();

    entity_shadow_lights
        .light_indices
        .iter()
        .filter_map(|alpha_index| {
            source_by_alpha
                .get(alpha_index)
                .and_then(|source_index| direct_by_source.get(source_index))
                .copied()
        })
        .collect()
}

/// The early-out a selected light's sub-blocks bake with, from its static
/// index's embedded-emitter flag.
fn direct_delta_early_out(inputs: &DirectBakeInputs<'_, '_>, static_index: u64) -> ProbeEarlyOut {
    ProbeEarlyOut::for_probe_point(inputs.embedded_emitters.is_embedded(static_index as usize))
}

fn bake_direct_delta_subblock(
    inputs: &DirectBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    light: &ProbeLight<'_>,
    affinity_cell: u32,
) -> Vec<u16> {
    let nx = layout.dims[0] as usize;
    let ny = layout.dims[1] as usize;
    let cell_x = affinity_cell % (layout.dims[0].div_ceil(AFFINITY_FACTOR));
    let cell_y = (affinity_cell / layout.dims[0].div_ceil(AFFINITY_FACTOR))
        % layout.dims[1].div_ceil(AFFINITY_FACTOR);
    let cell_z = affinity_cell
        / (layout.dims[0].div_ceil(AFFINITY_FACTOR) * layout.dims[1].div_ceil(AFFINITY_FACTOR));

    let ctx = RaytracingCtx {
        // Direct-light visibility rays never bounce, so they stay colour-blind.
        bounce_materials: None,
        bvh: inputs.sh_ctx.bvh,
        primitives: inputs.sh_ctx.primitives,
        geometry: inputs.sh_ctx.geometry,
    };
    let early_out = light.early_out;
    let mut out =
        Vec::with_capacity(FORMAT_PROBES_PER_CELL * FORMAT_DEFAULT_DELTA_PROBE_F16_STRIDE);

    for local_z in 0..AFFINITY_FACTOR {
        for local_y in 0..AFFINITY_FACTOR {
            for local_x in 0..AFFINITY_FACTOR {
                let px = cell_x * AFFINITY_FACTOR + local_x;
                let py = cell_y * AFFINITY_FACTOR + local_y;
                let pz = cell_z * AFFINITY_FACTOR + local_z;
                let tile = if px < layout.dims[0] && py < layout.dims[1] && pz < layout.dims[2] {
                    let probe_index = pz as usize * nx * ny + py as usize * nx + px as usize;
                    if layout.validity[probe_index] != 0 {
                        let probe_pos = vec3_from(layout.probe_positions[probe_index]);
                        let coefficients = bake_probe_direct_rgb(
                            &ctx,
                            probe_pos,
                            &[light.light],
                            &[light.seed_axis],
                            &[early_out],
                            layout.probe_seed(probe_index),
                        );
                        pack_octahedral_irradiance_tile(
                            &coefficients,
                            true,
                            TILE_DIMENSION,
                            TILE_BORDER,
                        )
                    } else {
                        pack_octahedral_irradiance_tile(
                            &[0.0; 27],
                            false,
                            TILE_DIMENSION,
                            TILE_BORDER,
                        )
                    }
                } else {
                    pack_octahedral_irradiance_tile(&[0.0; 27], false, TILE_DIMENSION, TILE_BORDER)
                };
                for texel in tile {
                    out.extend_from_slice(&texel.rgba[..DELTA_TILE_TEXEL_F16_COUNT]);
                }
            }
        }
    }

    out
}
