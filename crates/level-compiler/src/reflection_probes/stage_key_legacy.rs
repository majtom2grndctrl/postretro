// Test-only copy of the reflection-probe capture key as it stood before digest-once keys,
// the oracle the miss-equivalence test compares the digest key against.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use std::collections::BTreeSet;

use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_TILE_BORDER,
    REFLECTION_PROBE_TILE_DIMENSION,
};

use super::super::capture::SUPERSAMPLE_OFFSETS;
use super::super::capture_exclusion::ProbeExclusion;
use super::super::emissive_factor::{AreaGlowFaces, EmissiveFaceFactors};
use super::super::exclusion::{ExclusionConstants, ScreenSpaceLayers, classifies};
use super::super::placement::PlacedProbe;
use super::super::prefilter::{colour_mip_count, key_bytes as prefilter_key_bytes};
use super::super::reference::REFERENCE_MEAN_SAMPLES;
use super::super::sdf_lights::SdfLights;
use super::super::sh_sample::PRODUCTION_PROBE_OCCLUSION;
use super::super::shading::PRODUCTION_INDIRECT_WEIGHT;
use super::super::{ReflectionProbeInputs, STAGE_ID};
use super::{exclusion_bytes, fold_section};
use crate::cache::CacheKey;
use crate::map_data::ReflectionCapture;

/// The stage version the legacy key was filed under.
const STAGE_VERSION: u32 = 17;

/// The legacy capture key: `world_prefix` then `cache_key_from`, serialising
/// the geometry and every section it reads.
pub(in crate::reflection_probes) fn legacy_cache_key(
    inputs: &ReflectionProbeInputs<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    constants: &ExclusionConstants,
    tracer_epoch: u32,
) -> anyhow::Result<CacheKey> {
    cache_key_from(
        world_prefix(inputs),
        inputs,
        probes,
        exclusions,
        constants,
        tracer_epoch,
    )
}

fn world_prefix(inputs: &ReflectionProbeInputs<'_>) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    fold_section(
        &mut hasher,
        "geometry",
        &postcard::to_allocvec(inputs.geometry).expect("postcard serialize geometry"),
    );
    fold_traced_scene(&mut hasher, inputs);
    hasher
}

fn fold_traced_scene(hasher: &mut blake3::Hasher, inputs: &ReflectionProbeInputs<'_>) {
    let primitives: Vec<u8> = inputs
        .primitives
        .iter()
        .flat_map(|p| [p.index_offset, p.index_count])
        .flat_map(u32::to_le_bytes)
        .collect();
    fold_section(hasher, "bvh primitives", &primitives);
    fold_section(
        hasher,
        "environment volumes",
        &inputs.environment_volumes.to_bytes(),
    );
}

fn cache_key_from(
    mut hasher: blake3::Hasher,
    inputs: &ReflectionProbeInputs<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    constants: &ExclusionConstants,
    tracer_epoch: u32,
) -> anyhow::Result<CacheKey> {
    anyhow::ensure!(
        exclusions.len() == probes.len(),
        "{} exclusion(s) for {} probe(s)",
        exclusions.len(),
        probes.len()
    );
    let mut section = |label: &str, bytes: &[u8]| fold_section(&mut hasher, label, bytes);
    let mut placement = Vec::new();
    for probe in probes {
        placement.extend_from_slice(&probe.source_entity.to_le_bytes());
        for value in probe
            .box_min
            .iter()
            .chain(&probe.box_max)
            .chain(&probe.capture_point)
        {
            placement.extend_from_slice(&value.to_le_bytes());
        }
        placement.extend_from_slice(&(probe.fluid_faces.len() as u64).to_le_bytes());
        for &(volume, face) in &probe.fluid_faces {
            placement.extend_from_slice(&volume.to_le_bytes());
            placement.extend_from_slice(&face.to_le_bytes());
        }
        placement.extend_from_slice(&(probe.world_faces.len() as u64).to_le_bytes());
        for face in &probe.world_faces {
            placement.extend_from_slice(&face.to_le_bytes());
        }
        // The hemisphere the shares cover. Up-facing probes add nothing, so
        // water's key is unchanged.
        if !probe.facing.is_up() {
            for value in probe.facing.normal().to_array() {
                placement.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    section("placement", &placement);
    // The gate itself, not only the world faces it places: toggling it
    // re-bakes even a map whose placement it leaves unchanged.
    section("glossy reflections", &[u8::from(inputs.glossy_reflections)]);
    // The colour chain's prefilter, only where it writes mips: a section
    // binding only water keeps mip 0 alone, and its key.
    let mip_count = colour_mip_count(probes);
    if mip_count > 1 {
        section("colour mips", &prefilter_key_bytes(mip_count));
    }
    // Resolved values only: an edit that resolves the same keys the same.
    let overrides: Vec<u8> = inputs
        .capture_override
        .iter()
        .map(|&value| match value {
            ReflectionCapture::Auto => 0,
            ReflectionCapture::Always => 1,
            ReflectionCapture::Never => 2,
        })
        .collect();
    section("capture overrides", &overrides);
    section("exclusion constants", &constants.key_bytes());
    // The floor layer's stride keys a glossy floor's thin rule; only a level
    // with such a probe keys it, so a water-only level's key is unchanged.
    if probes
        .iter()
        .any(|probe| classifies(probe) && ScreenSpaceLayers::of(probe).reads_floor_stride())
    {
        section("floor exclusion constants", &constants.floor_key_bytes());
    }
    section("exclusions", &exclusion_bytes(inputs, exclusions));
    section(
        "sh volume",
        &inputs
            .sh_volume
            .try_to_bytes()
            .map_err(|e| anyhow::anyhow!("packed SH volume violates its wire contract: {e}"))?,
    );
    section("probe depth tiles", &inputs.depth_tiles.to_bytes());
    // Only the materials a face of the static world can show.
    let used: BTreeSet<u32> = inputs
        .geometry
        .geometry
        .faces
        .iter()
        .map(|face| face.texture_index)
        .collect();
    // A fluid-only texture is no static-world face's, so its strength never
    // keys the capture.
    let mut materials = Vec::new();
    for index in used {
        let Some(name) = inputs.geometry.texture_names.names.get(index as usize) else {
            continue;
        };
        materials.extend_from_slice(&index.to_le_bytes());
        materials.extend_from_slice(&(name.len() as u64).to_le_bytes());
        materials.extend_from_slice(name.as_bytes());
        materials.extend_from_slice(&inputs.texture_keys.get(name).copied().unwrap_or([0; 32]));
        let strength = inputs
            .emissive_textures
            .get(index as usize)
            .map_or(0.0, |texture| texture.strength);
        materials.extend_from_slice(&strength.to_le_bytes());
    }
    section("materials", &materials);
    // Each member face's volume factor, max × colour: the reference state
    // the capture shades its emissive at.
    section(
        "emissive volumes",
        &EmissiveFaceFactors::key_bytes(inputs.emissive_volumes),
    );
    // Each area face's glow (id 62): `_glow` keys this stage alone. Only a
    // map with an area light has the section, so no other map's key moves.
    if let Some(area_glow) = inputs.area_glow {
        section("area glow", &AreaGlowFaces::key_bytes(area_glow));
    }
    // The animated lights the capture reads: their baked direct and bounce as
    // the level ships them, and their runtime descriptors (whose clamped cycle
    // mean is each light's reference).
    section(
        "animated weight maps",
        &inputs
            .animated_weight_maps
            .as_ref()
            .map(AnimatedLightWeightMapsSection::to_bytes)
            .unwrap_or_default(),
    );
    section(
        "delta sh",
        &inputs
            .delta_sh
            .as_ref()
            .map(DeltaShVolumesSection::to_bytes)
            .unwrap_or_default(),
    );
    // Id 45's descriptor table, which only the roster check reads: it runs
    // on a miss, so a table that stops being the identity must miss. The
    // rest of id 45 never reaches the capture and stays out of the key.
    // Absent and empty differ, as the check skips an absent table.
    let animated_direct_table: Vec<u8> = inputs
        .animated_direct_sh
        .map(|section| {
            std::iter::once(section.animation_descriptor_indices.len() as u32)
                .chain(section.animation_descriptor_indices.iter().copied())
                .flat_map(u32::to_le_bytes)
                .collect()
        })
        .unwrap_or_default();
    section("animated direct descriptor table", &animated_direct_table);
    let mut descriptors = Vec::new();
    for d in &inputs.sh_volume.animation_descriptors {
        for v in [d.period, d.phase]
            .into_iter()
            .chain(d.base_color)
            .chain(d.brightness.iter().copied())
            .chain(d.color.iter().flatten().copied())
        {
            descriptors.extend_from_slice(&v.to_le_bytes());
        }
        descriptors.extend_from_slice(&(d.brightness.len() as u32).to_le_bytes());
        descriptors.extend_from_slice(&(d.color.len() as u32).to_le_bytes());
    }
    section("animation descriptors", &descriptors);
    // The sdf lights the runtime selects and their chunk windows.
    section(
        "sdf lights",
        &SdfLights::new(inputs.alpha_lights, inputs.chunk_light_list)
            .key_bytes(inputs.chunk_light_list),
    );
    let mut constants = Vec::new();
    for value in [
        REFLECTION_PROBE_TILE_DIMENSION,
        REFLECTION_PROBE_TILE_BORDER,
        u32::from(PRODUCTION_PROBE_OCCLUSION),
        REFERENCE_MEAN_SAMPLES,
        REFLECTION_PROBE_LIGHTS_PER_PROBE as u32,
    ] {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    for value in SUPERSAMPLE_OFFSETS
        .iter()
        .flatten()
        .copied()
        .chain([PRODUCTION_INDIRECT_WEIGHT])
    {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    section("constants", &constants);
    section("tracer epoch", &tracer_epoch.to_le_bytes());
    drop(section);
    // Id 22 streams into the hasher: it can be the largest input.
    hasher.update(b"lightmap");
    inputs
        .lightmap
        .write_to(&mut hasher)
        .map_err(|e| anyhow::anyhow!("hashing the lightmap section: {e}"))?;
    Ok(CacheKey::new(
        STAGE_ID,
        STAGE_VERSION,
        hasher.finalize().as_bytes(),
    ))
}

/// The geometry the legacy placement prefix folded, field by field: vertex
/// positions and normals, indices, face ranges and face ids.
pub(in crate::reflection_probes) fn legacy_placement_geometry(
    geometry: &crate::geometry::GeometryResult,
) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    let vertices: Vec<u8> = geometry
        .geometry
        .vertices
        .iter()
        .flat_map(|vertex| {
            let position = vertex.position.into_iter().flat_map(f32::to_le_bytes);
            position.chain(vertex.normal_oct.into_iter().flat_map(u16::to_le_bytes))
        })
        .collect();
    fold_section(&mut hasher, "vertex positions and normals", &vertices);
    let indices: Vec<u8> = geometry
        .geometry
        .indices
        .iter()
        .flat_map(|index| index.to_le_bytes())
        .collect();
    fold_section(&mut hasher, "indices", &indices);
    let ranges: Vec<u8> = geometry
        .face_index_ranges
        .iter()
        .flat_map(|range| [range.index_offset, range.index_count])
        .flat_map(u32::to_le_bytes)
        .collect();
    fold_section(&mut hasher, "face ranges", &ranges);
    let ids: Vec<u8> = geometry
        .face_ids
        .iter()
        .flat_map(|id| {
            id.geometry
                .to_le_bytes()
                .into_iter()
                .chain(id.variant.to_le_bytes())
        })
        .collect();
    fold_section(&mut hasher, "face ids", &ids);
    hasher
}
