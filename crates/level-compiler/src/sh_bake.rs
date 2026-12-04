// Octahedral irradiance atlas baker. Uses L2 SH as an intermediate projection.
// See: context/lib/build_pipeline.md

mod animation;
mod area_probe;
mod bounce;
mod depth_tiles;
mod grid;
mod lattice;
mod light_eval;
mod probe;
mod section;
mod sh_math;
mod trace;

pub use animation::validate_light_animations;
#[cfg(test)]
pub(crate) use area_probe::area_sh_projection;
#[cfg(test)]
pub(crate) use bounce::bounce_sample_index;
pub(crate) use bounce::{reflected_radiance, soft_visibility_seed};
pub(crate) use depth_tiles::{
    ProbeDepthTiles, TileRayTable, chebyshev_visibility, depth_tile_bytes, effective_tile_cap,
    fold_depth_tile_constants, probe_depth_bias, visibility_change,
};
pub(crate) use grid::{
    ProbeGridLayout, probe_grid_dims, probe_grid_layout, probe_grid_layout_of, probe_is_valid_pub,
    probe_lattice, vec3_from,
};
pub(crate) use lattice::{ProbeLattice, ProbeLatticeCoord, validity_diff};
pub(crate) use light_eval::{
    bounce_contribution, incident_radiance_at_point, light_reaches_point, spot_cone_parameters,
};
#[cfg(test)]
pub(crate) use probe::bake_probe;
#[cfg(test)]
pub(crate) use probe::probe_direct_joint_visibility;
pub(crate) use probe::{
    bake_probe_direct_rgb, bake_probe_direct_rgb_posed, bake_probe_indirect_rgb,
    bake_probe_with_source, probe_direct_light_term, probe_direct_sh, probe_gather_directions,
};
pub use section::log_stats;
#[cfg(test)]
pub(crate) use section::section_heap_bytes;
pub(crate) use section::{
    compact_section_from_dense_atlas, encode_sh_volume_section_bc6h, f16_bits_to_f32,
    sh_atlas_array_layout,
};
#[cfg(test)]
pub(crate) use sh_math::evaluate_sh_rgb;
pub(crate) use sh_math::pack_octahedral_irradiance_tile;
pub(crate) use trace::{
    Hit, bounce_hit, gather_hit, kept_over, lifted_origin, rehit, segment_clear,
};

pub(crate) use animation::animation_descriptor_for_light;
use depth_tiles::DepthTileSelector;
use sh_math::pack_octahedral_irradiance_atlas;

use std::collections::HashSet;

use bvh::bvh::Bvh;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
};
use postretro_level_format::sh_volume::{
    ANIMATED_SLOT_NONE, AnimationDescriptor, OCTAHEDRAL_PROBE_STRIDE, OctahedralAtlasTexel,
    OctahedralShProbe, OctahedralShVolumeSection,
};
use rayon::prelude::*;

use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::geometry::GeometryResult;
use crate::light_namespaces::{AnimatedBakedLights, StaticBakedLights};
use crate::lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT;
use crate::map_data::MapLight;
use crate::partition::BspTree;
use crate::surface_radiance::PatchGather;
#[cfg(test)]
use crate::texel_footprint::EmbeddedEmitters;

/// Default grid cell size in meters. Overridden by `--probe-spacing`.
pub const DEFAULT_PROBE_SPACING: f32 = 1.0;

pub(crate) const RAYS_PER_PROBE: u32 = 256;

// The delta bake's one-sample bounce strides a probe's rays across the
// emitter lattice; a whole number of passes is what makes every lattice
// sample equally likely.
const _: () = assert!(RAYS_PER_PROBE.is_multiple_of(DEFAULT_AREA_SAMPLE_COUNT));

/// Fallback albedo when a hit has no resolved diffuse mean. SH stays
/// indirect-only: lightmap carries the direct term; folding direct into SH would
/// double-count it at runtime.
const BOUNCE_ALBEDO: f32 = crate::surface_materials::stats::GREY_BOUNCE_ALBEDO;

pub(crate) const SKY_COLOR: [f32; 3] = [0.0, 0.0, 0.0];

/// Offset to avoid self-intersections at the probe origin and shadow-ray hit points.
/// This is the tracer's shared offset, re-exported so existing `sh_bake::RAY_EPSILON` paths resolve.
pub(crate) use crate::ray_traversal::RAY_EPSILON;

/// Rotates the Fibonacci lattice off the (0,0,1) axis so axis-aligned light directions
/// don't land on a degenerate sample. No RNG — identical input yields byte-identical output.
pub(crate) const SAMPLING_LATTICE_OFFSET: u64 = 0x5048_4542_414b_4552; // "PHBAKER"

/// How the bounce resolves a soft light's shadow at a gather-ray hit. A hard
/// light traces its one hard ray either way, bit for bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BounceVisibility {
    /// One emitter sample per (hit, light), stratified across the probe's
    /// gather rays (`bounce_sample_index`). The animated delta bake (id 27)
    /// ships this; the SH base (id 34) gathers from patches instead.
    OneSample,
    /// `soft_visibility`'s probe-and-escalate set at every hit: the bake
    /// before stratification, kept as the parity reference. A light the set
    /// flags (keyed by its global `static_lights` index) traces its full set
    /// with no early-out, the probe-point bakes' embedded-emitter rule.
    #[cfg(test)]
    FullSet(&'static EmbeddedEmitters),
    /// [`Self::FullSet`] with every hit's seed re-avalanched under this salt:
    /// another draw of the full set's own lattice-rotation noise, the parity
    /// measurement's control.
    #[cfg(test)]
    FullSetReseeded(u64, &'static EmbeddedEmitters),
}

/// Where a probe gather ray's hit takes its outgoing radiance from. Either
/// way the ray, its hit and its distance are the same, so the depth moments
/// are too.
#[derive(Clone, Copy)]
pub(crate) enum RadianceSource<'a> {
    /// Shade every static light at the hit, resolving soft shadows by the
    /// visibility mode: the per-hit estimator. The variant is test-only (the
    /// SH base's per-hit parity reference); the delta bake uses the same
    /// estimator (`sample_radiance_rgb`) without this enum.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the test-only reference bakes construct it")
    )]
    Lights(BounceVisibility),
    /// Read the surface radiance cache's patch at the hit; traces no shadow
    /// ray. The SH base bake, warm and cold (`surface_radiance::bake_sh_base`).
    Patches(&'a PatchGather<'a>),
    /// [`Self::Patches`] with the probe's hits already known, one per ray in
    /// direction order: traced or re-evaluated from their ray records
    /// (`surface_radiance::RecordSession`). The directions are the same.
    Recorded {
        gather: &'a PatchGather<'a>,
        hits: &'a [Option<Hit>],
    },
    /// The mover probe channel's posed gather: the static patches and a
    /// mover posed at one terminus, its brushes nearer than a static hit
    /// where a ray meets them first (`mover_probe_channel::PosedGather`).
    Posed(&'a crate::mover_probe_channel::PosedGather<'a>),
}

/// Shared between the base SH baker and per-light delta SH baker (`delta_sh_bake.rs`).
pub(crate) struct RaytracingCtx<'a> {
    pub bounce_materials: Option<&'a crate::surface_materials::stats::BounceMaterials>,
    pub bvh: &'a Bvh<f32, 3>,
    pub primitives: &'a [BvhPrimitive],
    pub geometry: &'a GeometryResult,
}

pub struct ShBakeCtx<'a> {
    pub bounce_materials: Option<&'a crate::surface_materials::stats::BounceMaterials>,
    pub bvh: &'a Bvh<f32, 3>,
    pub primitives: &'a [BvhPrimitive],
    pub geometry: &'a GeometryResult,
    pub tree: &'a BspTree,
    /// Probes in these leaves are flagged invalid — out-of-map radiance pollutes
    /// trilinear interpolation at the playable edge.
    pub exterior_leaves: &'a HashSet<usize>,
    pub static_lights: &'a StaticBakedLights<'a>,
    pub animated_lights: &'a AnimatedBakedLights<'a>,
    /// Total `MapLight` count before static/animated filtering. Sizes the
    /// `slot_for_map_light` table emitted with `OctahedralShVolumeSection`.
    pub total_light_count: usize,
}

impl<'a> ShBakeCtx<'a> {
    pub(crate) fn ray_ctx(&self) -> RaytracingCtx<'a> {
        RaytracingCtx {
            bounce_materials: self.bounce_materials,
            bvh: self.bvh,
            primitives: self.primitives,
            geometry: self.geometry,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BakedProbe {
    pub(crate) coefficients: [f32; 27],
    pub(crate) metadata: OctahedralShProbe,
}

impl Default for BakedProbe {
    fn default() -> Self {
        Self {
            coefficients: [0.0; 27],
            metadata: OctahedralShProbe::default(),
        }
    }
}

/// CLI-driven configuration for the SH volume bake.
#[derive(serde::Serialize)]
pub struct ShConfig {
    pub probe_spacing: f32,
}

/// Collect the static-baked light slice in `static_lights` (global) order — the
/// order the per-hit radiance sum iterates and the SH base's layer plan reads.
pub(crate) fn static_light_refs<'a>(inputs: &ShBakeCtx<'a>) -> Vec<&'a MapLight> {
    inputs
        .static_lights
        .entries()
        .iter()
        .map(|e| e.light)
        .collect()
}

/// The SH base's per-hit reference: the whole volume baked by shading every
/// static light at each gather hit with the one-sample bounce, where
/// production gathers from patches (`surface_radiance::bake_sh_base`).
/// Returns an empty section (`grid_dimensions == [0,0,0]`) for empty
/// geometry, matching the "no SH section" degradation path at runtime.
#[cfg(test)]
pub(crate) fn bake_sh_volume(
    inputs: &ShBakeCtx<'_>,
    config: &ShConfig,
) -> OctahedralShVolumeSection {
    bake_sh_volume_controlled(inputs, config, &BakeControl::unrestricted())
}

/// [`bake_sh_volume`] under `control`.
#[cfg(test)]
pub(crate) fn bake_sh_volume_controlled(
    inputs: &ShBakeCtx<'_>,
    config: &ShConfig,
    control: &BakeControl,
) -> OctahedralShVolumeSection {
    bake_sh_volume_with_visibility(inputs, config, control, BounceVisibility::OneSample)
}

/// The per-hit reference with the bounce's soft-light visibility chosen:
/// [`BounceVisibility::OneSample`] is [`bake_sh_volume`]; the full-set modes
/// are the parity reference.
#[cfg(test)]
pub(crate) fn bake_sh_volume_with_visibility(
    inputs: &ShBakeCtx<'_>,
    config: &ShConfig,
    control: &BakeControl,
    visibility: BounceVisibility,
) -> OctahedralShVolumeSection {
    bake_sh_volume_with_source(inputs, config, control, RadianceSource::Lights(visibility))
}

/// The whole-volume bake with the gather hits' radiance source chosen,
/// publishing one unit per probe. Production resolves its own layout and
/// calls [`bake_sh_volume_over`].
#[cfg(test)]
pub(crate) fn bake_sh_volume_with_source(
    inputs: &ShBakeCtx<'_>,
    config: &ShConfig,
    control: &BakeControl,
    source: RadianceSource<'_>,
) -> OctahedralShVolumeSection {
    let layout = probe_grid_layout(inputs, config);
    if !layout.is_empty() {
        control.publish_total(layout.total_probes());
    }
    bake_sh_volume_over(
        inputs,
        &layout,
        control,
        source,
        postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES,
    )
    .section
}

/// One whole-volume gather: id 34 and, from the same gather rays, the probe
/// depth tiles (id 59).
pub(crate) struct GatheredVolume {
    pub(crate) section: OctahedralShVolumeSection,
    pub(crate) depth_tiles: ProbeDepthTiles,
}

/// The whole-volume bake over a resolved probe `layout`, advancing
/// `control` one unit per probe; the caller publishes the total. Each valid
/// probe's gather distances also bin into its depth tile, kept when it
/// changes the probe's visibility, at most `tile_cap` of them. Returns an
/// empty section (`grid_dimensions == [0,0,0]`) and no tiles for an empty
/// layout.
pub(crate) fn bake_sh_volume_over(
    inputs: &ShBakeCtx<'_>,
    layout: &ProbeGridLayout,
    control: &BakeControl,
    source: RadianceSource<'_>,
    tile_cap: u32,
) -> GatheredVolume {
    gather_volume_with(inputs, layout, tile_cap, |gather| {
        (0..layout.total_probes())
            .into_par_iter()
            .map(|i| {
                let _permit = control.governor().enter();
                let probe = gather.bake(i, source);
                control.advance_fresh(1);
                probe
            })
            .collect()
    })
}

/// One probe gather's shared inputs: the fixed direction set, the static
/// lights, the miss distance and the depth-tile selector every valid probe's
/// distances bin into.
pub(crate) struct ProbeGather<'g> {
    inputs: &'g ShBakeCtx<'g>,
    layout: &'g ProbeGridLayout,
    directions: &'g [glam::Vec3],
    static_lights: &'g [&'g MapLight],
    selector: &'g DepthTileSelector<'g>,
}

impl ProbeGather<'_> {
    /// Probe `probe` gathered from `source`: its coefficients and moments,
    /// its distances binned into its depth tile when it is valid. An
    /// invalid probe traces nothing and reads no source.
    pub(crate) fn bake(&self, probe: usize, source: RadianceSource<'_>) -> BakedProbe {
        let valid = self.layout.validity[probe] != 0;
        let mut distances = [0.0f32; RAYS_PER_PROBE as usize];
        let baked = bake_probe_with_source(
            self.directions,
            self.inputs,
            vec3_from(self.layout.probe_positions[probe]),
            self.static_lights,
            // Whole-volume bake: the slice IS the global set, so identity.
            None,
            self.layout.far_sentinel,
            valid,
            probe as u64,
            source,
            &mut distances,
        );
        if valid {
            self.selector.consider(probe, &baked.metadata, &distances);
        }
        baked
    }
}

/// [`bake_sh_volume_over`] with every probe gathered by `gather_probes`,
/// which returns each probe's result in grid order through
/// [`ProbeGather::bake`]: the volume and depth tiles assembled from them.
pub(crate) fn gather_volume_with(
    inputs: &ShBakeCtx<'_>,
    layout: &ProbeGridLayout,
    tile_cap: u32,
    gather_probes: impl FnOnce(&ProbeGather<'_>) -> Vec<BakedProbe>,
) -> GatheredVolume {
    if layout.is_empty() {
        let section = OctahedralShVolumeSection {
            grid_origin: [0.0, 0.0, 0.0],
            cell_size: layout.cell_size,
            grid_dimensions: [0, 0, 0],
            probe_stride: OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions: [0, 0],
            layer_count: 0,
            tiles_per_layer: 0,
            atlas_tiles_per_row: 0,
            probes: Vec::new(),
            irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
            compact_atlas: Vec::new(),
            animation_descriptors: Vec::new(),
            slot_for_map_light: vec![ANIMATED_SLOT_NONE; inputs.total_light_count],
        };
        return GatheredVolume {
            section,
            depth_tiles: ProbeDepthTiles::default(),
        };
    }

    let origin = layout.origin;
    let dims = layout.dims;
    let total = layout.total_probes();
    let cell_size = layout.cell_size;

    let static_lights: Vec<&MapLight> = static_light_refs(inputs);
    let (animation_descriptors, slot_for_map_light) = animation_tables(inputs);
    // One fixed direction set for every probe, made once.
    let directions = probe_gather_directions();
    #[cfg(test)]
    let _held = [
        crate::live_bytes::hold_vec("probe gather directions", &directions),
        crate::live_bytes::hold_vec("per-light metadata", &static_lights),
        crate::live_bytes::hold(
            "id-34 section",
            ((animation_descriptors.capacity() * size_of::<AnimationDescriptor>())
                + slot_for_map_light.capacity() * size_of::<u32>()) as u64,
        ),
        crate::live_bytes::hold("dense SH volume", (total * size_of::<BakedProbe>()) as u64),
    ];
    let selector = DepthTileSelector::new(layout, &directions, tile_cap);
    #[cfg(test)]
    let heap_held = crate::live_bytes::hold("probe depth tiles", selector.reserved_bytes());

    let baked_probes: Vec<BakedProbe> = gather_probes(&ProbeGather {
        inputs,
        layout,
        directions: &directions,
        static_lights: &static_lights,
        selector: &selector,
    });
    debug_assert_eq!(
        baked_probes.len(),
        total,
        "one gathered probe per grid probe"
    );
    let depth_tiles = selector.finish();
    #[cfg(test)]
    let _tiles_held = crate::live_bytes::hold("probe depth tiles", depth_tiles.heap_bytes());
    #[cfg(test)]
    drop(heap_held);
    let base_probes: Vec<OctahedralShProbe> = baked_probes.iter().map(|p| p.metadata).collect();
    #[cfg(test)]
    let _probes_held = crate::live_bytes::hold_vec("id-34 section", &base_probes);
    let atlas_layout = sh_atlas_array_layout(dims, DEFAULT_IRRADIANCE_TILE_DIMENSION)
        .unwrap_or_else(|e| panic!("{e}"));
    let atlas_texels = pack_octahedral_irradiance_atlas(
        &baked_probes,
        dims,
        DEFAULT_IRRADIANCE_TILE_DIMENSION,
        DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_layout,
    );
    #[cfg(test)]
    let _atlas_held = crate::live_bytes::hold_vec("dense SH volume", &atlas_texels);

    let section = OctahedralShVolumeSection {
        grid_origin: [origin.x as f32, origin.y as f32, origin.z as f32],
        cell_size,
        grid_dimensions: dims,
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions: [atlas_layout.atlas_width, atlas_layout.atlas_height],
        layer_count: atlas_layout.layer_count,
        tiles_per_layer: atlas_layout.tiles_per_layer,
        atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
        probes: base_probes,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: Vec::new(),
        animation_descriptors,
        slot_for_map_light,
    };
    GatheredVolume {
        section: compact_section_from_dense_atlas(section, &atlas_texels),
        depth_tiles,
    }
}

/// The id-34 section's animation tables: one runtime descriptor per animated
/// light, and the map-light-index to animated-slot table the runtime
/// animation lookup reads. They follow the animated light set alone, never
/// a probe ray, so every build derives them afresh; planning uses the same
/// metadata before probe rays run. Per-light monochrome SH layers are gone:
/// animated indirect is the SH compose pass's delta volumes.
pub(crate) fn animation_tables(inputs: &ShBakeCtx<'_>) -> (Vec<AnimationDescriptor>, Vec<u32>) {
    let descriptors = inputs
        .animated_lights
        .entries()
        .iter()
        .map(|entry| animation_descriptor_for_light(entry.light))
        .collect();
    let slots = inputs
        .animated_lights
        .slot_for_source_lights(inputs.total_light_count);
    (descriptors, slots)
}

/// Fold every code constant the probe gather reads into `hasher`: its ray
/// count and lattice rotation, the self-intersection offset, the sky colour,
/// the grey bounce fallback, and the tile geometry and format of the
/// gathered volume. A cache key over the gather's output folds these, so
/// changing one misses it without relying on a stage-version bump.
pub(crate) fn fold_gather_constants(hasher: &mut blake3::Hasher) {
    hasher.update(&RAYS_PER_PROBE.to_le_bytes());
    hasher.update(&SAMPLING_LATTICE_OFFSET.to_le_bytes());
    hasher.update(&RAY_EPSILON.to_le_bytes());
    for channel in SKY_COLOR {
        hasher.update(&channel.to_le_bytes());
    }
    hasher.update(&BOUNCE_ALBEDO.to_le_bytes());
    hasher.update(&DEFAULT_IRRADIANCE_TILE_DIMENSION.to_le_bytes());
    hasher.update(&DEFAULT_IRRADIANCE_TILE_BORDER.to_le_bytes());
    hasher.update(&IRRADIANCE_FORMAT_RGBA16F.to_le_bytes());
}

/// Host bytes the whole-volume bake of a `dims` grid holds, by
/// representation: what the SH base working-set gate prices before the bake.
/// None includes the animation tables, which follow the animated lights
/// ([`animation_table_bytes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShVolumeBytes {
    /// The probe layout, every probe's position and validity: resident from
    /// before the gather to the end of the stage.
    pub(crate) layout: u64,
    /// Every probe's baked coefficients and metadata plus the dense atlas
    /// they pack into, one tile in flight and the gather's shared direction
    /// set: co-resident while the bake compacts the atlas.
    pub(crate) dense: u64,
    /// One section the bake returns: probe metadata plus an atlas no larger
    /// than the dense one.
    pub(crate) section: u64,
    /// That atlas bound alone. Compaction holds the compact atlas twice, as
    /// texels and as the section's bytes.
    pub(crate) atlas: u64,
    /// One serialized section without animation tables: the build-cache
    /// entry's payload.
    pub(crate) encoded: u64,
}

/// [`ShVolumeBytes`] for a `dims` grid, or `None` when a product overflows.
/// A grid too large for the atlas layout prices one tile per probe; the bake
/// refuses that grid itself.
pub(crate) fn sh_volume_bytes(dims: [u32; 3]) -> Option<ShVolumeBytes> {
    let probes = u64::from(dims[0])
        .checked_mul(u64::from(dims[1]))?
        .checked_mul(u64::from(dims[2]))?;
    if probes == 0 {
        return Some(ShVolumeBytes {
            layout: 0,
            dense: 0,
            section: 0,
            atlas: 0,
            encoded: 0,
        });
    }
    let tile_texels = u64::from(DEFAULT_IRRADIANCE_TILE_DIMENSION).pow(2);
    let atlas_texels = match sh_atlas_array_layout(dims, DEFAULT_IRRADIANCE_TILE_DIMENSION) {
        Ok(layout) => u64::from(layout.layer_count)
            .checked_mul(u64::from(layout.atlas_width))?
            .checked_mul(u64::from(layout.atlas_height))?,
        Err(_) => probes.checked_mul(tile_texels)?,
    };
    let texel = size_of::<OctahedralAtlasTexel>() as u64;
    let atlas = atlas_texels.checked_mul(texel)?;
    let layout = probes.checked_mul((size_of::<glam::DVec3>() + size_of::<u8>()) as u64)?;
    // One tile in flight while the atlas packs: its interior and its
    // bordered texels.
    let tile_scratch = 2 * tile_texels * texel;
    let directions = u64::from(RAYS_PER_PROBE) * size_of::<glam::Vec3>() as u64;
    let dense = probes
        .checked_mul(size_of::<BakedProbe>() as u64)?
        .checked_add(atlas)?
        .checked_add(tile_scratch + directions)?;
    let section = probes
        .checked_mul(size_of::<OctahedralShProbe>() as u64)?
        .checked_add(atlas)?;
    // The header, one record per probe, the atlas, and the two empty
    // tables' counts.
    let encoded = probes
        .checked_mul(u64::from(OCTAHEDRAL_PROBE_STRIDE))?
        .checked_add(atlas)?
        .checked_add((OctahedralShVolumeSection::HEADER_SIZE + 2 * size_of::<u32>()) as u64)?;
    Some(ShVolumeBytes {
        layout,
        dense,
        section,
        atlas,
        encoded,
    })
}

/// Host bytes of id 34's animation tables over `animated` among
/// `total_light_count` map lights: what [`animation_tables`] builds, by
/// capacity. Traces nothing.
pub(crate) fn animation_table_bytes(
    animated: &AnimatedBakedLights<'_>,
    total_light_count: usize,
) -> u64 {
    let descriptors: usize = animated
        .entries()
        .iter()
        .map(|entry| {
            let descriptor = animation_descriptor_for_light(entry.light);
            size_of::<AnimationDescriptor>()
                + descriptor.brightness.capacity() * size_of::<f32>()
                + (descriptor.color.capacity() + descriptor.direction.capacity())
                    * size_of::<[f32; 3]>()
        })
        .sum();
    (descriptors + total_light_count * size_of::<u32>()) as u64
}

#[cfg(test)]
pub(crate) mod bounce_parity_tests;

#[cfg(test)]
mod animation_tests;
#[cfg(test)]
mod bounce_estimator_tests;
#[cfg(test)]
mod bounce_tests;
#[cfg(test)]
mod colour_tests;
#[cfg(test)]
mod depth_tiles_fixture_tests;
#[cfg(test)]
pub(crate) mod depth_tiles_test_fixtures;
#[cfg(test)]
mod empty_material_tests;
#[cfg(test)]
mod grid_tests;
#[cfg(test)]
mod light_eval_tests;
#[cfg(test)]
mod moments_tests;
#[cfg(test)]
mod patch_source_tests;
#[cfg(test)]
mod section_tests;
#[cfg(test)]
mod sh_math_tests;
#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod trace_locality_tests;
#[cfg(test)]
mod trace_tests;
#[cfg(test)]
mod volume_tests;
