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
// Per-probe light-reach culling: before the per-probe shadow-ray pass, each
// probe's reaching-light set is derived from the SAME reach cull the direct
// delta bake uses (falloff-sphere AABB clip, portal-reachability flood, and
// policy-enabled spotlight-cone cull via `affinity_grid::decompose_affinity_for_lights`).
// That yields a per-LIGHT→cell
// CSR; this module inverts it ONCE into cell→lights, then maps each probe to its
// affinity cell to read its reaching-light set. A culled light is provably
// zero-contribution at that probe, so baked coefficients stay byte-identical to an
// unculled bake. The falloff and cone stages reject only cells outside the light's
// reach; the portal stage shares the delta bake's disjoint-reach contract.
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
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION, IrradianceAtlasArrayLayout,
    irradiance_array_tile_location,
};
use postretro_level_format::sh_volume::OctahedralAtlasTexel;
use rayon::prelude::*;

use crate::affinity_grid::{
    AFFINITY_FACTOR, AffinityReachInputs, AffinityReachPolicy, decompose_affinity_for_lights,
};
use crate::bake_content_keys::geometry_content_hash;
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::map_data::{MapLight, ShadowType};
use crate::portals::Portal;
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, ShBakeCtx, ShConfig, bake_probe_direct_rgb,
    pack_octahedral_irradiance_tile, probe_grid_layout, sh_atlas_array_layout, static_light_refs,
    vec3_from,
};
use crate::texel_footprint::{EmbeddedEmitters, ProbeEarlyOut};

mod emitters;
mod encode;
mod entity_deltas;

pub(crate) use emitters::{
    EmitterScene, bounce_embedded_emitters, direct_early_outs, probe_point_emitters,
};
#[cfg(test)]
use encode::bc6h_padded_atlas_dimensions;
pub use encode::{direct_dense_atlas_byte_size, encode_direct_section_bc6h};
#[cfg(test)]
use entity_deltas::bake_direct_sh_delta_volumes_with_reach_policy;
#[cfg(test)]
pub(crate) use entity_deltas::{
    DIRECT_SH_DELTA_STAGE, bake_direct_sh_delta_volumes_controlled_with_tally,
};
pub use entity_deltas::{
    DirectDeltaBakeStats, DirectDeltaBakeStatsRow, bake_direct_sh_delta_volumes,
    bake_direct_sh_delta_volumes_controlled,
};

/// Cache stage id for the whole-section direct SH bake on the shared `StageCache`.
pub const DIRECT_SH_STAGE_ID: &str = "direct_sh_volume";

/// Bump when the direct SH bake's output computation changes (the radiance
/// assembly, the reach cull, atlas packing, or cached section payload layout).
/// Versions independently from the indirect SH stages and from the
/// section-internal `DIRECT_SH_VOLUME_VERSION` (which guards the on-disk format).
/// 7: the probe and affinity grids anchor to the world lattice. Folded by the
/// id-41/45 per-light memos and the mover direct memo, so they re-key too.
pub const DIRECT_SH_STAGE_VERSION: u32 = 7;

const TILE_DIMENSION: u32 = DEFAULT_IRRADIANCE_TILE_DIMENSION;
const TILE_BORDER: u32 = DEFAULT_IRRADIANCE_TILE_BORDER;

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
/// position in the full `static_lights` slice (the soft-visibility seed axis that
/// keeps culled and unculled bakes byte-identical).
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

/// Bake the dense direct SH atlas without touching the cache. Returns the
/// lossless intermediate section (`IRRADIANCE_FORMAT_RGBA16F`); BC6H encoding
/// happens at emit time via [`encode_direct_section_bc6h`]. The cache stores this
/// lossless form so the cache key covers inputs, not the output format — matching
/// the lightmap stage's encode-on-emit pattern. Empty geometry yields the
/// empty-section degradation path (`grid_dimensions == [0,0,0]`).
pub fn bake_direct_sh_volume(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
) -> DirectShVolumeSection {
    bake_direct_sh_volume_controlled(inputs, config, &BakeControl::unrestricted())
}

pub fn bake_direct_sh_volume_controlled(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    control: &BakeControl,
) -> DirectShVolumeSection {
    let layout = probe_grid_layout(inputs.sh_ctx, config);
    if layout.is_empty() {
        return empty_section();
    }

    let static_lights = static_light_refs(inputs.sh_ctx);
    let (direct_lights, global_indices) = static_direct_lights(&static_lights);
    let early_outs = direct_early_outs(inputs.embedded_emitters, &global_indices);
    let reach = build_reach_index(inputs, &direct_lights, config.probe_spacing);

    let dims = layout.dims;
    let total = layout.total_probes();
    control.publish_total(total);
    let nx = dims[0] as usize;
    let ny = dims[1] as usize;

    // Per-probe direct SH tiles, order-preserving fan-out (no float reduce, no
    // HashMap iteration) so the encoded atlas is byte-identical across runs.
    let tiles: Vec<Vec<OctahedralAtlasTexel>> = (0..total)
        .into_par_iter()
        .map(|probe_index| {
            let _permit = control.governor().enter();
            let tile = bake_probe_tile(
                inputs,
                &layout,
                &direct_lights,
                &global_indices,
                &early_outs,
                &reach,
                probe_index,
                nx,
                ny,
            );
            control.advance(1);
            tile
        })
        .collect();

    let atlas_layout =
        sh_atlas_array_layout(dims, TILE_DIMENSION).unwrap_or_else(|e| panic!("{e}"));
    let atlas = pack_atlas(&tiles, atlas_layout);

    DirectShVolumeSection {
        grid_origin: [
            layout.origin.x as f32,
            layout.origin.y as f32,
            layout.origin.z as f32,
        ],
        cell_size: layout.cell_size,
        grid_dimensions: dims,
        tile_dimension: TILE_DIMENSION,
        tile_border: TILE_BORDER,
        atlas_dimensions: [atlas_layout.atlas_width, atlas_layout.atlas_height],
        layer_count: atlas_layout.layer_count,
        tiles_per_layer: atlas_layout.tiles_per_layer,
        atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        atlas,
    }
}

/// Bake one probe's packed octahedral direct-SH tile. Invalid probes pack the
/// all-zero tile (matching the indirect bake). The probe's reaching-light set is
/// read from its affinity cell; culled lights never enter the radiance sum.
#[allow(clippy::too_many_arguments)]
fn bake_probe_tile(
    inputs: &DirectBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    direct_lights: &[&MapLight],
    global_indices: &[u64],
    early_outs: &[ProbeEarlyOut],
    reach: &ReachIndex,
    probe_index: usize,
    nx: usize,
    ny: usize,
) -> Vec<OctahedralAtlasTexel> {
    let valid = layout.validity[probe_index] != 0;
    if !valid {
        return pack_octahedral_irradiance_tile(&[0.0; 27], false, TILE_DIMENSION, TILE_BORDER);
    }

    // Probe grid coords (x-fastest linear order, matching `sh_bake`).
    let pz = (probe_index / (nx * ny)) as u32;
    let rem = probe_index - pz as usize * nx * ny;
    let py = (rem / nx) as u32;
    let px = (rem - py as usize * nx) as u32;

    let cell = reach.cell_for_probe(px, py, pz);
    let reaching = reach
        .cell_lights
        .get(cell)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    // Gather the reaching subset (light refs + their global static_lights index).
    let lights: Vec<&MapLight> = reaching
        .iter()
        .map(|&i| direct_lights[i as usize])
        .collect();
    let seed_indices: Vec<u64> = reaching
        .iter()
        .map(|&i| global_indices[i as usize])
        .collect();
    let light_early_outs: Vec<ProbeEarlyOut> =
        reaching.iter().map(|&i| early_outs[i as usize]).collect();

    let ctx = RaytracingCtx {
        // Direct-light visibility rays never bounce, so they stay colour-blind.
        bounce_materials: None,
        bvh: inputs.sh_ctx.bvh,
        primitives: inputs.sh_ctx.primitives,
        geometry: inputs.sh_ctx.geometry,
    };
    let probe_pos = vec3_from(layout.probe_positions[probe_index]);
    let coefficients = bake_probe_direct_rgb(
        &ctx,
        probe_pos,
        &lights,
        &seed_indices,
        &light_early_outs,
        probe_index as u64,
    );
    pack_octahedral_irradiance_tile(&coefficients, true, TILE_DIMENSION, TILE_BORDER)
}

/// Pack per-probe octahedral tiles into the dense near-square atlas, then
/// serialize to the row-major `Rgba16Float` byte blob (the lossless intermediate
/// variant). Byte layout matches the indirect `OctahedralShVolumeSection` atlas
/// block, so the BC6H encoder in [`encode_direct_section_bc6h`] reads a familiar input.
fn pack_atlas(
    tiles: &[Vec<OctahedralAtlasTexel>],
    atlas_layout: IrradianceAtlasArrayLayout,
) -> Vec<u8> {
    let atlas_width = atlas_layout.atlas_width as usize;
    let layer_texel_count = atlas_width * atlas_layout.atlas_height as usize;
    let atlas_texel_count = atlas_layout.layer_count as usize * layer_texel_count;
    let mut atlas = vec![OctahedralAtlasTexel::default(); atlas_texel_count];
    for (probe_index, tile) in tiles.iter().enumerate() {
        let [layer, tile_x, tile_y] = irradiance_array_tile_location(
            probe_index,
            atlas_layout.tiles_per_layer,
            atlas_layout.atlas_tiles_per_row,
        );
        let origin = [tile_x * TILE_DIMENSION, tile_y * TILE_DIMENSION];
        let layer_offset = layer as usize * layer_texel_count;
        for tile_y in 0..TILE_DIMENSION {
            for tile_x in 0..TILE_DIMENSION {
                let texel = tile[(tile_y * TILE_DIMENSION + tile_x) as usize];
                let atlas_x = origin[0] + tile_x;
                let atlas_y = origin[1] + tile_y;
                let off = layer_offset + atlas_y as usize * atlas_width + atlas_x as usize;
                atlas[off] = texel;
            }
        }
    }

    // Row-major f16×4 RGBA, little-endian — byte-identical to the indirect atlas
    // texel block. Stored verbatim under `irradiance_len`.
    let mut bytes = Vec::with_capacity(atlas_texel_count * 8);
    for texel in &atlas {
        for channel in &texel.rgba {
            bytes.extend_from_slice(&channel.to_le_bytes());
        }
    }
    bytes
}

// ---------------------------------------------------------------------------
// Cache

/// Single whole-section cache key for the direct SH bake. Folds the geometry
/// content hash, `probe_spacing`, the probe-grid layout sub-key (origin / cell
/// size / dims — the SAME grid-derivation input the indirect key uses), the
/// per-probe validity bytes (derived from `tree`/`exterior_leaves`, not covered by
/// the geometry hash), and the static-direct light set (postcard-encoded, in
/// global order, each paired with its global index). A grid/geometry/static-light
/// change invalidates this entry in lockstep with the indirect SH entries; the
/// indirect entry is otherwise untouched (distinct `stage_id`). Last comes
/// `tracer_epoch` (`ray_traversal::TRACER_EPOCH`): probe direct traces shadow
/// rays.
fn direct_cache_key(
    inputs: &DirectBakeInputs<'_, '_>,
    layout: &ProbeGridLayout,
    direct_lights: &[&MapLight],
    global_indices: &[u64],
    probe_spacing: f32,
    geom_hash: &[u8; 32],
    tracer_epoch: u32,
) -> CacheKey {
    let mut hasher = blake3::Hasher::new();

    // Geometry content hash — SH shadow rays trace full geometry.
    hasher.update(geom_hash);

    // Probe-grid layout descriptor (origin / cell size / dims).
    hasher.update(&probe_spacing.to_le_bytes());
    for v in [layout.origin.x, layout.origin.y, layout.origin.z] {
        hasher.update(&v.to_le_bytes());
    }
    for v in &layout.cell_size {
        hasher.update(&v.to_le_bytes());
    }
    for v in &layout.dims {
        hasher.update(&v.to_le_bytes());
    }

    // Per-probe validity (derives from tree / exterior_leaves, which the geometry
    // content hash does not cover — same rationale as the per-group SH key).
    for &v in &layout.validity {
        hasher.update(&[v]);
    }

    // Static-direct light set, in global order, each with its global index so a
    // reorder (which would change the per-probe sum order) invalidates.
    hasher.update(&(direct_lights.len() as u32).to_le_bytes());
    for (light, &global_index) in direct_lights.iter().zip(global_indices.iter()) {
        hasher.update(&(global_index as u32).to_le_bytes());
        let encoded = postcard::to_allocvec(light).expect("postcard serialize MapLight");
        hasher.update(&(encoded.len() as u32).to_le_bytes());
        hasher.update(&encoded);
    }

    // The portal graph drives the reach cull; fold the leaf-pair adjacency (the
    // only portal data the flood reads) so a portal change re-bakes. The portal
    // polygon geometry never affects the cull, so it is intentionally excluded.
    hasher.update(&(inputs.portals.len() as u32).to_le_bytes());
    for portal in inputs.portals {
        hasher.update(&(portal.front_leaf as u64).to_le_bytes());
        hasher.update(&(portal.back_leaf as u64).to_le_bytes());
    }

    // Flagged embedded emitters trace their full set. The flags derive from the
    // keyed lights and geometry, but only with the penumbra floor on, so the
    // flagged set itself is folded: toggling the floor re-keys a map that
    // flags a light, and no other.
    inputs.embedded_emitters.hash_keys(&mut hasher);

    hasher.update(&tracer_epoch.to_le_bytes());

    let digest = hasher.finalize();
    CacheKey::new(
        DIRECT_SH_STAGE_ID,
        DIRECT_SH_STAGE_VERSION,
        digest.as_bytes(),
    )
}

/// Bake the direct SH section, going through the shared `StageCache` when one is
/// supplied. Produces the section + atlas (`IRRADIANCE_FORMAT_RGBA16F` lossless
/// intermediate) and handles the whole-section cache get/put around the full bake.
/// The cold `--no-cache` path passes `cache == None` and runs the exact uncached
/// bake (matching the indirect cold path).
///
/// The cull is the STRICT provably-zero falloff+portal+spot-cone test in BOTH warm
/// and cold modes, so the bake output is byte-identical whether or not a cache is
/// present.
pub fn bake_direct_sh_volume_cached(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    cache: Option<&StageCache>,
) -> DirectShVolumeSection {
    bake_direct_sh_volume_cached_controlled(inputs, config, cache, &BakeControl::unrestricted())
}

pub fn bake_direct_sh_volume_cached_controlled(
    inputs: &DirectBakeInputs<'_, '_>,
    config: &ShConfig,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> DirectShVolumeSection {
    let Some(cache) = cache else {
        return bake_direct_sh_volume_controlled(inputs, config, control);
    };

    let layout = probe_grid_layout(inputs.sh_ctx, config);
    if layout.is_empty() {
        // Empty geometry: nothing to cache; the section is trivial.
        return empty_section();
    }
    let static_lights = static_light_refs(inputs.sh_ctx);
    let (direct_lights, global_indices) = static_direct_lights(&static_lights);
    let geom_hash = geometry_content_hash(inputs.sh_ctx.geometry);
    let key = direct_cache_key(
        inputs,
        &layout,
        &direct_lights,
        &global_indices,
        config.probe_spacing,
        &geom_hash,
        crate::ray_traversal::TRACER_EPOCH,
    );

    if let Some(bytes) = cache.get(&key) {
        match DirectShVolumeSection::from_bytes(&bytes) {
            Ok(section) => {
                log::info!("[cache] direct_sh_volume hit");
                // Cache-hit path never reaches the controlled worker, so publish the
                // total here instead — exactly once, matching the miss path's single
                // `publish_total` call inside `bake_direct_sh_volume_controlled`.
                control.publish_total(layout.total_probes());
                // Whole-section cache-hit fast-advance on the orchestrator thread:
                // honor pause only, no permit (the per-probe parallel bake path is
                // what needs a permit).
                control.governor().checkpoint();
                control.advance(layout.total_probes());
                return section;
            }
            Err(e) => {
                log::warn!("[cache] corrupt direct_sh_volume entry, re-baking: {e}");
            }
        }
    } else {
        log::info!("[cache] direct_sh_volume miss");
    }

    let section = bake_direct_sh_volume_controlled(inputs, config, control);
    cache.put(&key, &section.to_bytes());
    section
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
