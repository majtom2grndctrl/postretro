// Direct-at-probe octahedral SH baker: baked DIRECT light from STATIC lights for
// dynamic objects (entities / billboards).
//
// Sibling to the indirect octahedral SH bake (`sh_bake.rs`). The runtime symmetry
// target is: static surface = lightmap-direct + SH-indirect; entity/billboard =
// SH-direct + SH-indirect. This module bakes the SH-direct half.
//
// Per probe, this consumes the SAME `StaticBakedLights` set (in the same global
// order) the indirect/lightmap bakes consume, additionally restricted to
// `shadow_type == StaticLightMap` — an `Sdf`-typed light's DIRECT term is traced
// at runtime, so baking it here too would double-count it (the same disjoint-direct
// rule the static lightmap consumer applies). Animated/dynamic lights are already
// excluded by the `StaticBakedLights` filter (`!is_dynamic && animation.is_none()`);
// animated direct is owned by `lm_anim`.
//
// For each reaching static light at a probe:
//   radiance = incident_radiance_at_point(light, probe) * soft visibility(probe, light)
//   accumulate_sh_rgb along probe→light
// then after all lights apply_cosine_lobe_rgb and pack into the octahedral atlas.
//
// Light-reach culling: each light's reach is the SAME cull the direct delta
// bake uses (falloff-sphere AABB clip, portal-reachability flood, and
// policy-enabled spotlight-cone cull via
// `affinity_grid::decompose_affinity_for_lights`), a per-LIGHT→cell CSR. A
// culled light is provably zero-contribution at that probe, so baked
// coefficients stay byte-identical to an unculled bake.
//
// Per-light terms (`volume.rs`): each light bakes its raw, pre-lobe SH term at
// every probe of its cells, one cache entry per light keyed on its reach
// geometry and its cells by world-lattice identity
// (`probe_light_memo`). A probe then sums its lights' terms in CSR order —
// the order the per-probe accumulation added them — so a warm build that
// serves some lights from the cache reproduces the cold sum bit for bit.
//
// Embedded emitters: a light whose emitter sphere reaches into geometry
// (`texel_footprint::EmbeddedEmitters`, tested once per compile in the pipeline
// with the penumbra floor on) traces its full sample set at every probe, here
// and in the direct deltas and billboard scatter; the 4-probe early-out would
// store a probe that misses the embedded cap too bright. Unflagged lights keep
// the early-out and their bytes.
//
// See: context/lib/build_pipeline.md, context/lib/rendering_pipeline.md §4

use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
};
use rayon::prelude::*;

use crate::affinity_grid::{
    AFFINITY_FACTOR, AffinityReachInputs, AffinityReachPolicy, build_csr, csr_entry_cells,
    decompose_affinity_for_lights,
};
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::light_seed_axis::light_seed_axis;
use crate::map_data::{MapLight, ShadowType};
use crate::portals::Portal;
use crate::probe_light_memo::ProbeLight;
use crate::probe_reach::{ProbeReachScene, cells_probe_bounds};
use crate::sh_bake::{ProbeGridLayout, ShBakeCtx, ShConfig, probe_grid_layout, static_light_refs};
use crate::texel_footprint::{EmbeddedEmitters, ProbeEarlyOut};

mod emitters;
mod encode;
mod entity_deltas;
mod volume;

pub(crate) use emitters::{
    EmitterScene, bounce_embedded_emitters, direct_early_outs, probe_point_emitters,
};
#[cfg(test)]
use encode::bc6h_padded_atlas_dimensions;
pub use encode::{direct_dense_atlas_byte_size, encode_direct_section_bc6h};
#[cfg(test)]
pub(crate) use entity_deltas::DIRECT_SH_DELTA_STAGE;
pub(crate) use entity_deltas::bake_direct_sh_delta_volumes_controlled_with_tally;
#[cfg(test)]
use entity_deltas::bake_direct_sh_delta_volumes_with_reach_policy;
pub use entity_deltas::{
    DirectDeltaBakeStats, DirectDeltaBakeStatsRow, bake_direct_sh_delta_volumes,
    bake_direct_sh_delta_volumes_controlled,
};
pub(crate) use volume::{bake_direct_sh_volume_with_tally, for_each_cell_slot};

/// Cache stage id for the direct SH bake's per-light memo on the shared
/// `StageCache` ([`volume::DIRECT_SH_STAGE`]).
pub const DIRECT_SH_STAGE_ID: &str = "direct_sh_volume";

/// Bump when the direct SH bake's output computation changes (the radiance
/// assembly, the reach cull, atlas packing, or cached payload layout).
/// Versions independently from the indirect SH stages and from the
/// section-internal `DIRECT_SH_VOLUME_VERSION` (which guards the on-disk format).
/// 7: the probe and affinity grids anchor to the world lattice. 8: one entry
/// per light holding its raw terms, keyed on its reach geometry and its
/// cells by world-lattice identity; probes seed from their lattice
/// coordinate. Folded by the id-41/45 per-light memos and the mover direct
/// memo, so they re-key too. 9: each light seeds on its content
/// ([`light_seed_axis`]), never its list position.
pub const DIRECT_SH_STAGE_VERSION: u32 = 9;

const TILE_DIMENSION: u32 = DEFAULT_IRRADIANCE_TILE_DIMENSION;
const TILE_BORDER: u32 = DEFAULT_IRRADIANCE_TILE_BORDER;

/// What the direct SH delta memos (ids 41, 45) fold beside the shared
/// prefix: the probe-direct radiance's stage version and the tile shape.
pub(crate) fn probe_direct_tile_constants() -> Vec<u8> {
    [DIRECT_SH_STAGE_VERSION, TILE_DIMENSION, TILE_BORDER]
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// Inputs for the direct-at-probe SH bake. Mirrors `delta_sh_bake::DeltaBakeInputs`
/// (same BVH/geometry/BSP tree + the portal graph the reach cull floods over),
/// but carries the FULL `ShBakeCtx` so the probe grid is byte-identical in
/// position/validity to the indirect bake (NO second grid).
pub struct DirectBakeInputs<'a, 'b> {
    pub sh_ctx: &'a ShBakeCtx<'b>,
    pub portals: &'a [Portal],
    /// Static lights whose emitter sphere reaches into geometry, keyed by
    /// position in `sh_ctx.static_lights` (the global index the seeds use):
    /// [`probe_point_emitters`]. Flagged lights trace their full sample set.
    pub(crate) embedded_emitters: &'a EmbeddedEmitters,
}

/// Build the empty (`grid_dimensions == [0,0,0]`) direct section for empty
/// geometry, matching the "no SH section" degradation path at runtime.
fn empty_section() -> DirectShVolumeSection {
    DirectShVolumeSection {
        grid_origin: [0.0, 0.0, 0.0],
        cell_size: [0.0, 0.0, 0.0],
        grid_dimensions: [0, 0, 0],
        tile_dimension: TILE_DIMENSION,
        tile_border: TILE_BORDER,
        atlas_dimensions: [0, 0],
        layer_count: 0,
        tiles_per_layer: 0,
        atlas_tiles_per_row: 0,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        atlas: Vec::new(),
    }
}

/// The static-direct light set: `StaticBakedLights` (global order) further
/// restricted to `shadow_type == StaticLightMap`. `Sdf`-typed lights are dropped
/// — their direct term is runtime-traced, so baking it here would double-count.
/// Animated/dynamic lights are already excluded by the `StaticBakedLights` filter.
/// Returns `(lights, global_indices)`: `global_indices[i]` is `lights[i]`'s
/// position in the full `static_lights` slice, which its embedded-emitter
/// flag is looked up by. Its seed axis is its content ([`light_seed_axis`]).
pub(crate) fn static_direct_lights<'a>(
    static_lights: &[&'a MapLight],
) -> (Vec<&'a MapLight>, Vec<u64>) {
    let mut lights = Vec::new();
    let mut global_indices = Vec::new();
    for (i, &light) in static_lights.iter().enumerate() {
        if light.shadow_type == ShadowType::StaticLightMap {
            lights.push(light);
            global_indices.push(i as u64);
        }
    }
    (lights, global_indices)
}

#[cfg(test)]
/// Per-probe reaching-light index lists, derived from falloff, portal, and
/// spotlight-cone reach culling.
///
/// `decompose_affinity_for_lights` produces a per-LIGHT→affinity-cell CSR
/// (`per_light_cells`). We invert it ONCE into cell→light-list, then map each
/// probe to its affinity cell so the per-probe bake reads its cell's light list.
/// A light reaches a probe iff the light reaches the probe's affinity cell.
///
/// Indices in the returned lists index the `direct_lights` slice passed to
/// `decompose_affinity_for_lights` — i.e. the post-`static_direct_lights` set —
/// NOT the global `static_lights` slice. The caller maps them back to global
/// indices for the soft-visibility seed.
pub(crate) struct ReachIndex {
    /// `cell_lights[c]` is the ascending list of `direct_lights` indices reaching
    /// affinity cell `c` (linear x-fastest index in the affinity grid).
    pub(crate) cell_lights: Vec<Vec<u32>>,
    affinity_dims: [u32; 3],
}

#[cfg(test)]
impl ReachIndex {
    /// Affinity-cell linear index (x-fastest) for a probe at grid coords
    /// `(px, py, pz)`. One affinity cell spans `AFFINITY_FACTOR` probes per axis.
    pub(crate) fn cell_for_probe(&self, px: u32, py: u32, pz: u32) -> usize {
        let cx = px / AFFINITY_FACTOR;
        let cy = py / AFFINITY_FACTOR;
        let cz = pz / AFFINITY_FACTOR;
        let nx = self.affinity_dims[0] as usize;
        let ny = self.affinity_dims[1] as usize;
        cx as usize + cy as usize * nx + cz as usize * nx * ny
    }
}

#[cfg(test)]
/// Build the per-cell reaching-light index by running the reach decomposition over
/// `direct_lights` and inverting the per-light CSR into a cell-keyed one.
pub(crate) fn build_reach_index(
    inputs: &DirectBakeInputs<'_, '_>,
    direct_lights: &[&MapLight],
    probe_spacing: f32,
) -> ReachIndex {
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
        probe_spacing,
    };
    let decomposition =
        decompose_affinity_for_lights(&reach, direct_lights, AffinityReachPolicy::DIRECT);
    let cell_count = decomposition.affinity_cell_count();

    // Invert per_light_cells (light → cells) into cell → lights, once. Iterating
    // lights in ascending order keeps each cell's list ascending (deterministic).
    let mut cell_lights: Vec<Vec<u32>> = vec![Vec::new(); cell_count];
    for (light, cells) in decomposition.per_light_cells.iter().enumerate() {
        for &cell in cells {
            cell_lights[cell as usize].push(light as u32);
        }
    }

    ReachIndex {
        cell_lights,
        affinity_dims: decomposition.affinity_dims,
    }
}

/// The static-direct lights' reach as a CSR over the affinity grid: each
/// light's cells (falloff, portal and spotlight-cone cull, as
/// [`build_reach_index`] reads them), and the cell-major entries the
/// per-light bakes of ids 35 and 47 fill and their per-cell sums read, each
/// cell's lights ascending.
pub(crate) struct DirectReachCsr {
    pub(crate) affinity_dims: [u32; 3],
    pub(crate) per_light_cells: Vec<Vec<u32>>,
    pub(crate) offsets: Vec<u32>,
    pub(crate) lights: Vec<u32>,
    pub(crate) cells: Vec<u32>,
}

pub(crate) fn direct_reach_csr(
    inputs: &DirectBakeInputs<'_, '_>,
    direct_lights: &[&MapLight],
    probe_spacing: f32,
) -> DirectReachCsr {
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
        probe_spacing,
    };
    let decomposition =
        decompose_affinity_for_lights(&reach, direct_lights, AffinityReachPolicy::DIRECT);
    let (offsets, lights) = build_csr(
        &decomposition.per_light_cells,
        decomposition.affinity_cell_count(),
    );
    let cells = csr_entry_cells(&offsets);
    DirectReachCsr {
        affinity_dims: decomposition.affinity_dims,
        per_light_cells: decomposition.per_light_cells,
        offsets,
        lights,
        cells,
    }
}

/// Each static-direct light as its per-light probe bakes key it: the
/// authored light, its content seed axis ([`light_seed_axis`]), its
/// early-out and, when `keyed` (a cached bake), its reach geometry over the probes of
/// the cells it reaches.
pub(crate) fn static_probe_lights<'l>(
    inputs: &DirectBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    csr: &DirectReachCsr,
    direct_lights: &[&'l MapLight],
    early_outs: &[ProbeEarlyOut],
    keyed: bool,
) -> Vec<ProbeLight<'l>> {
    let scene =
        keyed.then(|| ProbeReachScene::new(inputs.sh_ctx.geometry, inputs.sh_ctx.primitives));
    direct_lights
        .par_iter()
        .enumerate()
        .map(|(index, &light)| ProbeLight {
            light,
            seed_axis: light_seed_axis(light),
            early_out: early_outs[index],
            reach: scene.as_ref().map_or([0; 32], |scene| {
                scene.light_reach(
                    light,
                    cells_probe_bounds(layout, csr.affinity_dims, &csr.per_light_cells[index]),
                )
            }),
        })
        .collect()
}

/// [`bake_direct_sh_volume_cached_controlled`] with no cache.
pub fn bake_direct_sh_volume(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
) -> DirectShVolumeSection {
    bake_direct_sh_volume_controlled(inputs, config, &BakeControl::unrestricted())
}

/// [`bake_direct_sh_volume_cached_controlled`] with no cache.
pub fn bake_direct_sh_volume_controlled(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    control: &BakeControl,
) -> DirectShVolumeSection {
    bake_direct_sh_volume_with_tally(inputs, config, None, control).0
}

pub fn bake_direct_sh_volume_cached(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    cache: Option<&StageCache>,
) -> DirectShVolumeSection {
    bake_direct_sh_volume_cached_controlled(inputs, config, cache, &BakeControl::unrestricted())
}

/// Bake the direct SH section (id 35), through the shared `StageCache` per
/// light when one is supplied ([`bake_direct_sh_volume_with_tally`]). Warm
/// and cold bake the same bytes: the reach cull is the strict provably-zero
/// falloff, portal and spotlight-cone test in both.
pub fn bake_direct_sh_volume_cached_controlled(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> DirectShVolumeSection {
    bake_direct_sh_volume_with_tally(inputs, config, cache, control).0
}

/// Log a per-light cull-savings summary mirroring `delta_sh_bake::log_per_light_culling`:
/// for each static-direct light, the probe count reachable through the cull (its
/// affinity cells × probes-per-cell) vs the full probe grid. Returns the number of
/// lights culled to zero probes for the portal/falloff regression test.
pub fn log_cull_savings(inputs: &DirectBakeInputs<'_, '_>, config: &ShConfig) -> usize {
    let layout = probe_grid_layout(inputs.sh_ctx, config);
    if layout.is_empty() {
        return 0;
    }
    let static_lights = static_light_refs(inputs.sh_ctx);
    let (direct_lights, _) = static_direct_lights(&static_lights);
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
    let decomposition =
        decompose_affinity_for_lights(&reach, &direct_lights, AffinityReachPolicy::DIRECT);

    let total_cells = decomposition.affinity_cell_count();
    let probes_per_cell = (AFFINITY_FACTOR * AFFINITY_FACTOR * AFFINITY_FACTOR) as usize;
    let full_probes = layout.total_probes();
    // A light is "culled" when falloff, portal reach, or spotlight-cone rejection
    // drops an affinity cell. Dropped probes are provably zero-contribution: out
    // of range, outside the cone, or unreachable through the portal graph.
    let mut culled_count = 0usize;
    for (i, cells) in decomposition.per_light_cells.iter().enumerate() {
        let reach_probes = cells.len() * probes_per_cell;
        if cells.len() < total_cells {
            culled_count += 1;
        }
        log::info!(
            "[Compiler]   direct light {i}: reaches {} of {total_cells} cells (~{reach_probes} probes) vs {full_probes} grid probes",
            cells.len(),
        );
    }
    log::info!(
        "[Compiler] DirectShVolume cull: {} of {} static-direct light(s) had cells dropped by the reach test",
        culled_count,
        decomposition.per_light_cells.len(),
    );
    culled_count
}

#[cfg(test)]
mod tests;
