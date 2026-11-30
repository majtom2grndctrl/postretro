// Per-animated-light sparse octahedral delta irradiance baker (CSR / affinity-cell form).
//
// For each animated light, bakes the light's **indirect-only** (bounced)
// unit-radiance transport contribution into octahedral irradiance tiles — but
// ONLY at base-grid probes that fall
// inside an affinity cell the light reaches (from `affinity_grid::decompose_affinity`).
//
// Indirect-only is a deliberate split: the animated light's DIRECT contribution
// already lives in `lm_anim` (the animated weight-map bake, occlusion-tested);
// folding it into the delta too would double-count it. Base and delta
// irradiance both store bounce only. See `context/lib/rendering_pipeline.md §4`
// (Animated SH delta volumes).
// The result is stored as a CSR index keyed by affinity cell:
//
//   - `affinity_offsets[c]..affinity_offsets[c+1]` is cell `c`'s slice of
//     `affinity_lights` (the animated-light indices touching that cell).
//   - `delta_subblocks` is index-parallel to `affinity_lights`: one dense
//     64-probe sub-block per CSR entry, x-fastest in-cell order
//     `local = lx + ly*4 + lz*16`; each probe slot is one row-major RGB16F
//     octahedral tile matching the base irradiance atlas tile geometry.
//
// The runtime compose pass reads one per-cell light list per workgroup and adds
// `delta × authored_radiance × curve_modulation(t)` to the base irradiance atlas.
//
// Sub-blocks are COINCIDENT with base SH probes 1:1: the base-probe global coords
// of in-cell probe `local` in cell `(cx,cy,cz)` are `(cx*4+lx, cy*4+ly, cz*4+lz)`
// and its world position is `base_origin + global_coords * base_spacing` — the
// same origin/spacing the base SH grid uses (`probe_grid_layout`).
//
// Index-space contract: `affinity_lights[i]` and
// `animation_descriptor_indices[affinity_lights[i]]` both index
// `AnimatedBakedLights.entries()` — same iteration order, no remap.
//
// Wire format: `context/lib/build_pipeline.md §PRL section IDs`

use std::collections::HashSet;

use crate::bake_control::BakeControl;
use bvh::bvh::Bvh;
use glam::{DVec3, Vec3};
use postretro_level_format::delta_sh_volumes::{
    AFFINITY_FACTOR as FORMAT_AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE,
    DELTA_TILE_TEXEL_F16_COUNT, DeltaShVolumesSection, PROBES_PER_CELL,
};
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
};

use crate::affinity_grid::{
    AFFINITY_FACTOR, AffinityInputs, build_csr, csr_entry_cells, decompose_affinity,
};
use crate::bvh_build::BvhPrimitive;
use crate::cache::StageCache;
use crate::delta_sh_cache::{
    DeltaShCacheInputs, DeltaShCacheTally, bake_or_load_delta_subblocks, encoded_key_light,
};
use crate::geometry::GeometryResult;
use crate::light_namespaces::AnimatedBakedLights;
use crate::map_data::{LightType, MapLight};
use crate::partition::BspTree;
use crate::portals::Portal;
use crate::sh_bake::{
    BounceVisibility, RaytracingCtx, bake_probe_indirect_rgb, pack_octahedral_irradiance_tile,
    probe_is_valid_pub, probe_lattice,
};

// The compiler-side affinity factor (cell geometry) and the format-side
// factor (written into the section, validated by the loader) must agree, or
// the bake would emit a section whose stored factor matches the engine while
// its actual cell geometry used a different one.
const _: () = assert!(AFFINITY_FACTOR as u8 == FORMAT_AFFINITY_FACTOR);

/// AABB padding past the light's falloff sphere, meters. Extends coverage
/// slightly beyond the falloff radius so boundary probes inside included
/// cells aren't dropped from their sub-block. Mirrors `affinity_grid`.
const AABB_PADDING_METERS: f64 = 0.5;

/// Hard cap on directional-light AABB size, meters. Directional lights
/// nominally cover the whole world, but the delta volume only needs to
/// span the playable geometry — the world AABB substitutes for the
/// "infinite" influence sphere.
const DIRECTIONAL_FALLBACK_RANGE_METERS: f64 = 100.0;

/// Cache stage id for raw indirect-delta `(affinity cell, light)` sub-blocks.
/// It must remain distinct from the animated-direct and entity-shadow delta
/// stages because their payloads share the same dense f16 shape.
pub(crate) const INDIRECT_DELTA_SH_STAGE_ID: &str = "indirect_delta_sh_subblock";

/// Bump when the indirect-delta sub-block computation or its key inputs change.
/// v5: indirect bounce reads keyed, per-texture diffuse means.
/// v6: the base grid anchors to the world lattice; the key's geometry hash
/// fixes the origin, so the same geometry now bakes at other positions.
pub(crate) const INDIRECT_DELTA_SH_STAGE_VERSION: u32 = 6;

/// Inputs for the delta SH bake. Mirrors `sh_bake::ShBakeCtx` (same BVH,
/// same geometry, same BSP tree) plus the animated-light envelope and the
/// portal graph the affinity decomposition floods over.
pub struct DeltaBakeInputs<'a> {
    pub bounce_materials: Option<&'a crate::surface_materials::stats::BounceMaterials>,
    pub bvh: &'a Bvh<f32, 3>,
    pub primitives: &'a [BvhPrimitive],
    pub geometry: &'a GeometryResult,
    pub tree: &'a BspTree,
    pub exterior_leaves: &'a HashSet<usize>,
    pub portals: &'a [Portal],
    pub animated_lights: &'a AnimatedBakedLights<'a>,
}

/// Bake the sparse delta SH section. Returns `None` when the envelope is empty —
/// the caller should omit the `DeltaShVolumes` section entirely in that case (an
/// empty section is wasted bytes).
///
/// One pass: invert the affinity decomposition into a CSR index, then bake one
/// 64-probe sub-block per CSR entry. CSR entries and sub-blocks are produced
/// together so `affinity_lights` and `delta_subblocks` stay index-parallel.
pub fn bake_delta_sh_volumes(
    inputs: &DeltaBakeInputs<'_>,
    config: &crate::sh_bake::ShConfig,
) -> Option<DeltaShVolumesSection> {
    bake_delta_sh_volumes_controlled(inputs, config, None, &BakeControl::unrestricted())
}

pub fn bake_delta_sh_volumes_controlled(
    inputs: &DeltaBakeInputs<'_>,
    config: &crate::sh_bake::ShConfig,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> Option<DeltaShVolumesSection> {
    bake_delta_sh_volumes_controlled_with_tally(inputs, config, cache, control).0
}

/// Test-facing cache accounting for the indirect delta bake. The public bake
/// API intentionally remains section-only; pipeline diagnostics do not need
/// cache-locality data, while the cross-bake regression suite does.
pub(crate) fn bake_delta_sh_volumes_controlled_with_tally(
    inputs: &DeltaBakeInputs<'_>,
    config: &crate::sh_bake::ShConfig,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> (Option<DeltaShVolumesSection>, DeltaShCacheTally) {
    bake_delta_sh_volumes_with_visibility(
        inputs,
        config,
        cache,
        control,
        BounceVisibility::OneSample,
    )
}

/// The delta bake with the bounce's soft-light visibility chosen; production
/// passes [`BounceVisibility::OneSample`]. The mode is not keyed: only that
/// mode ever reaches the cache, and every other mode must pass `cache: None`.
pub(crate) fn bake_delta_sh_volumes_with_visibility(
    inputs: &DeltaBakeInputs<'_>,
    config: &crate::sh_bake::ShConfig,
    cache: Option<&StageCache>,
    control: &BakeControl,
    visibility: BounceVisibility,
) -> (Option<DeltaShVolumesSection>, DeltaShCacheTally) {
    debug_assert!(
        cache.is_none() || visibility == BounceVisibility::OneSample,
        "only the one-sample bounce may bake through the cache"
    );
    if inputs.animated_lights.is_empty() {
        return (None, DeltaShCacheTally::default());
    }
    if inputs.geometry.geometry.vertices.is_empty() {
        return (None, DeltaShCacheTally::default());
    }
    let probe_spacing = config.probe_spacing;
    let animated_light_count = inputs.animated_lights.len();

    // Base SH grid origin/spacing — these MUST match `probe_grid_layout` so the
    // affinity cells (and thus the baked sub-blocks) land on real base probes.
    // The origin is a world-lattice point, so `origin + n × spacing` below is
    // the base probe's own exact position.
    let base_origin = probe_lattice(inputs.geometry, probe_spacing)
        .expect("the geometry was checked non-empty above")
        .origin();

    // Affinity decomposition: per-light affinity-cell lists + grid dims. Shares
    // the same world AABB / spacing as the base grid (the `geometry_vertices`
    // and `probe_spacing` are identical to `probe_grid_layout`'s).
    let geometry_vertices = vertex_positions(inputs);
    let decomposition = decompose_affinity(&AffinityInputs {
        geometry_vertices: &geometry_vertices,
        tree: inputs.tree,
        exterior_leaves: inputs.exterior_leaves,
        portals: inputs.portals,
        animated_lights: inputs.animated_lights,
        probe_spacing,
    });
    let affinity_dims = decomposition.affinity_dims;
    let affinity_cell_count = decomposition.affinity_cell_count();

    // --- CSR index: invert `per_light_cells` (light → cells) into cell → lights.
    let (affinity_offsets, affinity_lights) =
        build_csr(&decomposition.per_light_cells, affinity_cell_count);
    control.publish_total(affinity_lights.len());

    // Bake-time invariants the loader also enforces.
    assert_eq!(
        affinity_offsets.len(),
        affinity_cell_count + 1,
        "affinity_offsets must hold one entry per cell plus a trailing total"
    );
    debug_assert_eq!(
        *affinity_offsets.last().expect("offsets non-empty") as usize,
        affinity_lights.len(),
        "trailing CSR offset must equal the flat light-list length"
    );
    for &light in &affinity_lights {
        assert!(
            (light as usize) < animated_light_count,
            "affinity_lights entry {light} out of range (animated_light_count = {animated_light_count})"
        );
    }

    // --- Per-light logging (AC #2): emitted-cell vs full-AABB probe counts.
    log_per_light_culling(
        inputs,
        &decomposition.per_light_cells,
        base_origin,
        probe_spacing,
    );

    // --- Sub-blocks: one dense 64-probe block per CSR entry, index-parallel to
    // `affinity_lights`. The shared cache holds this raw pre-drop payload, so
    // every downstream delta pass remains identical for hit and miss paths.
    let entries = inputs.animated_lights.entries();
    let csr_cells = csr_entry_cells(&affinity_offsets);
    let valid_probe_masks = valid_probe_masks(inputs, affinity_dims, base_origin, probe_spacing);
    let keyed_lights: Vec<MapLight> = entries
        .iter()
        .map(|entry| unit_radiance_light(entry.light))
        .collect();
    let light_axes: Vec<u64> = keyed_lights.iter().map(indirect_light_axis).collect();
    // Indirect soft-visibility is seeded from stable cell/probe coordinates and
    // each light's content axis, all already folded in the entry key. Unlike the
    // two direct-delta bakes it has no light-global seed axis to add.
    let light_seed_axes = vec![0; keyed_lights.len()];
    let bounce_hash = cache.and_then(|_| {
        crate::bake_content_keys::bounce_material_hash(inputs.bounce_materials, inputs.geometry)
    });
    let cached_subblocks = bake_or_load_delta_subblocks(
        &DeltaShCacheInputs {
            bounce_hash: bounce_hash.as_ref(),
            stage_id: INDIRECT_DELTA_SH_STAGE_ID,
            stage_version: INDIRECT_DELTA_SH_STAGE_VERSION,
            geometry_hash: crate::bake_content_keys::geometry_content_hash(inputs.geometry),
            affinity_dims,
            affinity_lights: &affinity_lights,
            csr_entry_cells: &csr_cells,
            valid_probe_masks: &valid_probe_masks,
            probe_spacing,
            light_seed_axes: &light_seed_axes,
            expected_subblock_f16_len: PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE,
            tracer_epoch: crate::ray_traversal::TRACER_EPOCH,
        },
        &keyed_lights,
        cache,
        control,
        |light_index, cell| {
            bake_subblock(
                inputs,
                &keyed_lights[light_index as usize],
                light_axes[light_index as usize],
                cell,
                affinity_dims,
                base_origin,
                probe_spacing,
                visibility,
            )
        },
    );

    let animation_descriptor_indices: Vec<u32> = (0..animated_light_count as u32).collect();
    let section = DeltaShVolumesSection {
        affinity_factor: FORMAT_AFFINITY_FACTOR,
        affinity_dims,
        tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        animation_descriptor_indices,
        // The indirect bake writes a dense L0 block for every probe (including
        // invalid zeros), preserving the pre-existing wire contract. These
        // all-valid masks are intentionally unrelated to the cache's private
        // per-cell validity fold above; downstream compaction owns the section
        // masks as before.
        valid_probe_masks: vec![u64::MAX; affinity_cell_count],
        cell_levels: vec![0u8; affinity_cell_count],
        affinity_offsets,
        affinity_lights,
        delta_subblocks: cached_subblocks.subblocks,
    };
    debug_assert_eq!(
        section.expected_delta_subblock_f16_count(),
        Some(section.delta_subblocks.len()),
        "the dense bake must still satisfy the section's descriptor-driven payload identity"
    );

    (Some(section), cached_subblocks.tally)
}

/// Log emitted-cell vs full-AABB probe counts per animated light (AC #2). The
/// emitted count is the affinity-clipped probe count actually baked; the
/// full-AABB count is what the old dense per-light grid would have produced.
pub fn log_stats(section: &DeltaShVolumesSection) {
    let total_probes = section.affinity_lights.len() * PROBES_PER_CELL;
    log::info!(
        "[Compiler] DeltaShVolumes: {} animated light(s), {} CSR entries, {total_probes} emitted probes, affinity_dims {}x{}x{}",
        section.animation_descriptor_indices.len(),
        section.affinity_lights.len(),
        section.affinity_dims[0],
        section.affinity_dims[1],
        section.affinity_dims[2],
    );
}

// ---------------------------------------------------------------------------
// Per-entry sub-block bake

/// Bake one dense 64-probe sub-block for `(cell, light)`. Returns the
/// flat probe payload (`PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE` halves):
/// one RGB16F octahedral tile per probe, x-fastest in-cell order.
///
/// Per-probe clip (see module doc): cell inclusion is portal-granular; affinity
/// decomposition already dropped cells the light can't reach through portals.
/// Within an included cell each probe is additionally clipped by the
/// light's AABB and the solid/exterior validity gate (`probe_is_valid_pub`, the
/// same gate the dense bake used). Probes outside the AABB or in an invalid leaf
/// are written all-zero. The portal-reachability clip stays cell-granular and
/// uses the affinity-cell centroid rather than per-probe portal tests.
// Each argument is a distinct input to the sub-block: the bake context, the
// keyed light and its seed axis, the cell and grid frame, and the bounce mode.
#[allow(clippy::too_many_arguments)]
fn bake_subblock(
    inputs: &DeltaBakeInputs<'_>,
    unit_light: &MapLight,
    light_axis: u64,
    cell: u32,
    affinity_dims: [u32; 3],
    base_origin: DVec3,
    base_spacing: f32,
    visibility: BounceVisibility,
) -> Vec<u16> {
    let (light_min, light_max) = light_aabb(unit_light, world_aabb_for_directional(inputs));

    let ctx = RaytracingCtx {
        bounce_materials: inputs.bounce_materials,
        bvh: inputs.bvh,
        primitives: inputs.primitives,
        geometry: inputs.geometry,
    };

    let mut out = vec![0u16; PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE];
    for local in 0..PROBES_PER_CELL {
        // In-cell local coords, x-fastest: local = lx + ly*4 + lz*16. Matches the
        // compose shader's `local_invocation_index` for @workgroup_size(4,4,4).
        // Base-probe global coords, then world position (coincident with the
        // base SH probe at the same global coords). This shared helper is also
        // what derives the cache key's per-cell validity mask.
        let pos_d = delta_probe_position(cell, local, affinity_dims, base_origin, base_spacing);

        // Per-probe AABB clip + solid/exterior validity gate. Out-of-region probes
        // inside an included cell stay zero (their slot is already zero-filled).
        if !point_in_aabb(pos_d, light_min, light_max) {
            continue;
        }
        if !probe_is_valid_pub(inputs.tree, inputs.exterior_leaves, pos_d) {
            continue;
        }

        let pos = Vec3::new(pos_d.x as f32, pos_d.y as f32, pos_d.z as f32);
        // Indirect-only: the same bounce math as the base bake. The animated
        // light's DIRECT contribution lives in `lm_anim` (occlusion-tested),
        // so baking it here too would double-count. Delta irradiance is indirect-only.
        // Stable per-probe index for the soft-visibility seed: the affinity cell
        // plus the in-cell local slot uniquely (and deterministically) identify
        // this delta probe across separate processes — no RNG, no hash order.
        // Base-vs-delta numeric collisions are harmless: each bake writes a
        // separate PRL section (DeltaShVolumes vs OctahedralShVolume) and the
        // two are never combined — a shared seed just reuses the same lattice
        // rotation, never mixing values between the bakes.
        let probe_index = cell as u64 * PROBES_PER_CELL as u64 + local as u64;
        let indirect =
            bake_probe_indirect_rgb(&ctx, pos, unit_light, light_axis, probe_index, visibility);
        let tile = pack_octahedral_irradiance_tile(
            &indirect,
            true,
            DEFAULT_IRRADIANCE_TILE_DIMENSION,
            DEFAULT_IRRADIANCE_TILE_BORDER,
        );

        let base = local * DEFAULT_DELTA_PROBE_F16_STRIDE;
        for (texel_index, texel) in tile.iter().enumerate() {
            let dst = base + texel_index * DELTA_TILE_TEXEL_F16_COUNT;
            out[dst..dst + DELTA_TILE_TEXEL_F16_COUNT]
                .copy_from_slice(&texel.rgba[..DELTA_TILE_TEXEL_F16_COUNT]);
        }
    }

    out
}

/// Soft-visibility seed axis for one keyed unit light: the first eight bytes
/// of a digest of the bytes its cache key folds. Animated lights sharing a cell
/// would otherwise share one axis, and so the same stratification offsets and
/// lattice rotations, correlating their one-sample noise when deltas compose. A
/// list position would decorrelate them too, but would change bytes under an
/// unchanged key whenever lights reorder.
pub(crate) fn indirect_light_axis(unit_light: &MapLight) -> u64 {
    let digest = blake3::hash(&encoded_key_light(unit_light));
    let mut axis = [0u8; 8];
    axis.copy_from_slice(&digest.as_bytes()[..8]);
    u64::from_le_bytes(axis)
}

/// Normalize a delta's single light to unit radiance. The runtime descriptor
/// supplies authored color and intensity during composition, so neither may
/// affect this transport payload or its cache key.
pub(crate) fn unit_radiance_light(light: &MapLight) -> MapLight {
    let mut unit_light = light.clone();
    unit_light.color = [1.0, 1.0, 1.0];
    unit_light.intensity = 1.0;
    unit_light
}

/// Per-cell validity for cache keys. This mirrors the precise `pos_d` and
/// `probe_is_valid_pub` gate in `bake_subblock`; BSP/exterior changes are not
/// represented by the render-geometry content hash alone.
fn valid_probe_masks(
    inputs: &DeltaBakeInputs<'_>,
    affinity_dims: [u32; 3],
    base_origin: DVec3,
    base_spacing: f32,
) -> Vec<u64> {
    let affinity_cell_count = affinity_dims[0] * affinity_dims[1] * affinity_dims[2];
    (0..affinity_cell_count)
        .map(|cell| {
            let mut mask = 0u64;
            for local in 0..PROBES_PER_CELL {
                let pos_d =
                    delta_probe_position(cell, local, affinity_dims, base_origin, base_spacing);
                if probe_is_valid_pub(inputs.tree, inputs.exterior_leaves, pos_d) {
                    mask |= 1u64 << local;
                }
            }
            mask
        })
        .collect()
}

fn delta_probe_position(
    cell: u32,
    local: usize,
    affinity_dims: [u32; 3],
    base_origin: DVec3,
    base_spacing: f32,
) -> DVec3 {
    let nx = affinity_dims[0];
    let ny = affinity_dims[1];
    let cell_x = cell % nx;
    let cell_y = (cell / nx) % ny;
    let cell_z = cell / (nx * ny);
    let lx = (local % AFFINITY_FACTOR as usize) as u32;
    let ly = ((local / AFFINITY_FACTOR as usize) % AFFINITY_FACTOR as usize) as u32;
    let lz = (local / (AFFINITY_FACTOR as usize * AFFINITY_FACTOR as usize)) as u32;
    let spacing = base_spacing as f64;

    DVec3::new(
        base_origin.x + (cell_x * AFFINITY_FACTOR + lx) as f64 * spacing,
        base_origin.y + (cell_y * AFFINITY_FACTOR + ly) as f64 * spacing,
        base_origin.z + (cell_z * AFFINITY_FACTOR + lz) as f64 * spacing,
    )
}

// ---------------------------------------------------------------------------
// Per-light culling logging (AC #2)

fn log_per_light_culling(
    inputs: &DeltaBakeInputs<'_>,
    per_light_cells: &[Vec<u32>],
    base_origin: DVec3,
    base_spacing: f32,
) {
    let world = world_aabb_for_directional(inputs);
    for (i, (entry, cells)) in inputs
        .animated_lights
        .entries()
        .iter()
        .zip(per_light_cells.iter())
        .enumerate()
    {
        let emitted_probes = cells.len() * PROBES_PER_CELL;
        let full_aabb_probes = full_aabb_probe_count(entry.light, world, base_spacing);
        let _ = base_origin;
        log::info!(
            "[Compiler]   delta light {i}: {emitted_probes} emitted probes ({} cells) vs {full_aabb_probes} full-AABB probes",
            cells.len(),
        );
    }
}

/// Probe count the OLD dense per-light grid would have produced for this light's
/// full AABB (one probe per base-spacing cell over the padded AABB extents).
/// Mirrors the retired dense `grid_dimensions` so the log compares like for like.
fn full_aabb_probe_count(light: &MapLight, world: (DVec3, DVec3), spacing: f32) -> usize {
    let (min, max) = light_aabb(light, world);
    let extents = (max - min).max(DVec3::splat(0.0));
    let spacing = spacing.max(1.0e-4) as f64;
    let dim = |e: f64| ((e / spacing).ceil() as usize + 1).max(1);
    dim(extents.x) * dim(extents.y) * dim(extents.z)
}

// ---------------------------------------------------------------------------
// Geometry helpers — mirror affinity_grid / sh_bake so the sub-blocks land on
// real base probes and the AABBs match the affinity decomposition.

fn light_aabb(light: &MapLight, world_aabb: (DVec3, DVec3)) -> (DVec3, DVec3) {
    match light.light_type {
        LightType::Directional => world_aabb,
        LightType::Point | LightType::Spot => {
            let r = ((light.falloff_range as f64) + AABB_PADDING_METERS).max(0.01);
            let center = DVec3::new(light.origin.x, light.origin.y, light.origin.z);
            (center - DVec3::splat(r), center + DVec3::splat(r))
        }
        // The reach sphere holds every point within reach of a polygon.
        LightType::Area => {
            let (center, radius) = light.reach_sphere();
            let r = (radius + AABB_PADDING_METERS).max(0.01);
            (center - DVec3::splat(r), center + DVec3::splat(r))
        }
    }
}

fn point_in_aabb(p: DVec3, min: DVec3, max: DVec3) -> bool {
    p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y && p.z >= min.z && p.z <= max.z
}

/// Vertex positions as `[[f32;3]]` for the affinity decomposition.
fn vertex_positions(inputs: &DeltaBakeInputs<'_>) -> Vec<[f32; 3]> {
    inputs
        .geometry
        .geometry
        .vertices
        .iter()
        .map(|v| v.position)
        .collect()
}

/// Substitute world AABB used as the directional-light influence volume — the
/// extracted geometry's vertex bounds, matching `affinity_grid`. Falls back to a
/// small box around the origin when the geometry is empty (test fixtures).
fn world_aabb_for_directional(inputs: &DeltaBakeInputs<'_>) -> (DVec3, DVec3) {
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for v in &inputs.geometry.geometry.vertices {
        let p = DVec3::new(
            v.position[0] as f64,
            v.position[1] as f64,
            v.position[2] as f64,
        );
        min = min.min(p);
        max = max.max(p);
    }
    if !min.x.is_finite() {
        let r = DIRECTIONAL_FALLBACK_RANGE_METERS;
        return (DVec3::splat(-r), DVec3::splat(r));
    }
    (min, max)
}

#[cfg(test)]
mod tests;
