// Reflection-probe stage cache identity: the key over every input the capture reads, and the entry's framing.
// See: context/lib/build_pipeline.md §Build Cache

use std::collections::BTreeSet;

use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_TILE_BORDER,
    ReflectionProbesSection,
};

use super::capture::SUPERSAMPLE_OFFSETS;
use super::capture_exclusion::ProbeExclusion;
use super::emissive_factor::{AreaGlowFaces, EmissiveFaceFactors};
use super::exclusion::{ExclusionConstants, ScreenSpaceLayers, classifies};
use super::placement::PlacedProbe;
use super::prefilter::{colour_mip_count, key_bytes as prefilter_key_bytes};
use super::reference::REFERENCE_MEAN_SAMPLES;
use super::sdf_lights::SdfLights;
use super::sh_sample::PRODUCTION_PROBE_OCCLUSION;
use super::shading::PRODUCTION_INDIRECT_WEIGHT;
use super::share::ShareReport;
use super::{ReflectionProbeInputs, STAGE_ID, STAGE_VERSION};
use crate::cache::CacheKey;
use crate::digest::{GeometryDigests, GeometryState, fold};
use crate::map_data::{BrushVolume, ReflectionCapture, TextureProjection};

#[cfg(test)]
#[path = "stage_key_legacy.rs"]
mod legacy;
#[cfg(test)]
pub(super) use legacy::{legacy_cache_key, legacy_placement_geometry};

/// The cache entry: the section, then each probe's share report, so a warm
/// build logs the covered share a cold one does.
pub(super) fn cache_payload(section: &ReflectionProbesSection, reports: &[ShareReport]) -> Vec<u8> {
    let bytes = section.to_bytes();
    let mut out = Vec::with_capacity(8 + bytes.len() + reports.len() * ShareReport::BYTES);
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(&bytes);
    for report in reports {
        report.to_bytes(&mut out);
    }
    out
}

pub(super) fn parse_cache_payload(
    bytes: &[u8],
) -> anyhow::Result<(ReflectionProbesSection, Vec<ShareReport>)> {
    let len = bytes
        .get(..8)
        .map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes")) as usize)
        .ok_or_else(|| anyhow::anyhow!("truncated entry"))?;
    let body = bytes
        .get(8..8 + len)
        .ok_or_else(|| anyhow::anyhow!("truncated section"))?;
    let section = ReflectionProbesSection::from_bytes(body)?;
    let rest = &bytes[8 + len..];
    anyhow::ensure!(
        rest.len() == section.probes.len() * ShareReport::BYTES,
        "share reports do not match the probe count"
    );
    let reports = rest
        .chunks(ShareReport::BYTES)
        .map(|chunk| ShareReport::from_bytes(chunk).expect("chunk has the report size"))
        .collect();
    Ok((section, reports))
}

/// The capture key's first sections: the geometry, the BVH primitives over
/// it and id 52. Geometry carries the positions the BVH is built over, the
/// UVs and the lightmap UVs and block ids the capture interpolates; it folds
/// as the stamped state's whole digest. Tests only: a build calls
/// [`world_prefix_with`] with the scene it shares with placement.
#[cfg(test)]
pub(super) fn world_prefix(inputs: &ReflectionProbeInputs<'_>) -> anyhow::Result<blake3::Hasher> {
    world_prefix_with(inputs, &TracedScene::of(inputs)?)
}

/// [`world_prefix`] over a [`TracedScene`] the caller also hands
/// [`placement_prefix_with`], so a build builds and hashes the BVH
/// primitives once. The folded bytes are the same.
pub(super) fn world_prefix_with(
    inputs: &ReflectionProbeInputs<'_>,
    scene: &TracedScene,
) -> anyhow::Result<blake3::Hasher> {
    let geometry = stamped_digests(inputs)?;
    let mut hasher = blake3::Hasher::new();
    fold(&mut hasher, "geometry", geometry.whole());
    scene.fold_into(&mut hasher);
    Ok(hasher)
}

/// The placement memo key's first sections: the geometry placement reads,
/// then the BVH primitives and id 52. Its tracer hits positions through the
/// indices and face ranges, and its box fit reads the hit's normal, so those
/// fold, with each face's stable id, all as the stamped state's component
/// digests. Texture and lightmap UVs, tangents and lightmap and animated
/// blocks stay out: only the capture reads them, so an edit that moves only
/// them, such as an animated light's move re-packing its blocks, still hits
/// placement.
///
/// Takes a [`TracedScene`] shared with [`world_prefix_with`], so a build
/// builds and hashes the BVH primitives once.
pub(super) fn placement_prefix_with(
    inputs: &ReflectionProbeInputs<'_>,
    scene: &TracedScene,
) -> anyhow::Result<blake3::Hasher> {
    let mut hasher = placement_geometry(stamped_digests(inputs)?);
    scene.fold_into(&mut hasher);
    Ok(hasher)
}

/// The geometry [`placement_prefix_with`] folds, by component digest.
pub(super) fn placement_geometry(geometry: &GeometryDigests) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    for (label, digest) in [
        ("vertex positions", geometry.positions),
        ("vertex normals", geometry.normals),
        ("indices", geometry.indices),
        ("face ranges", geometry.face_ranges),
        ("face geometry ids", geometry.face_geometry_ids),
        ("face variants", geometry.face_variants),
    ] {
        fold(&mut hasher, label, digest);
    }
    hasher
}

/// The stamped state's digests, which every cached build holds.
fn stamped_digests<'a>(inputs: &ReflectionProbeInputs<'a>) -> anyhow::Result<&'a GeometryDigests> {
    let geometry = inputs.geometry_digests.ok_or_else(|| {
        anyhow::anyhow!("a cached reflection-probe build needs the stamped geometry's digests")
    })?;
    debug_assert_eq!(geometry.state, GeometryState::Stamped);
    Ok(geometry)
}

/// The BVH primitives over the geometry, then id 52: what both prefixes
/// fold after their geometry. Built once per build.
pub(super) struct TracedScene {
    primitives: Vec<u8>,
    environment_volumes: crate::digest::Digest,
}

impl TracedScene {
    pub(super) fn of(inputs: &ReflectionProbeInputs<'_>) -> anyhow::Result<Self> {
        let primitives: Vec<u8> = inputs
            .primitives
            .iter()
            .flat_map(|p| [p.index_offset, p.index_count])
            .flat_map(u32::to_le_bytes)
            .collect();
        Ok(Self {
            primitives,
            environment_volumes: inputs.environment_volumes.digest()?,
        })
    }

    fn fold_into(&self, hasher: &mut blake3::Hasher) {
        fold_section(hasher, "bvh primitives", &self.primitives);
        fold(hasher, "environment volumes", self.environment_volumes);
    }
}

/// One labelled, length-prefixed section of a key.
fn fold_section(hasher: &mut blake3::Hasher, label: &str, bytes: &[u8]) {
    hasher.update(label.as_bytes());
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

/// [`cache_key_from`] over this level's [`world_prefix`].
#[cfg(test)]
pub(super) fn cache_key(
    inputs: &ReflectionProbeInputs<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    constants: &ExclusionConstants,
    tracer_epoch: u32,
) -> anyhow::Result<CacheKey> {
    cache_key_from(
        world_prefix(inputs)?,
        inputs,
        probes,
        exclusions,
        constants,
        tracer_epoch,
    )
}

/// `blake3` over every input the capture reads, in a fixed order, plus the
/// constants that shape its output, continuing `world` ([`world_prefix`]).
/// Placement enters as its output: every probe's box, capture point, bound
/// faces and, unless up, its facing. Exclusion enters as its inputs and
/// output: the override table and the rule's `constants`, then each probe's
/// `exclusions` (parallel to `probes`) with what the capture reads of the
/// brushes CSG may hide, since geometry shows only what survived it.
/// `tracer_epoch` is `ray_traversal::TRACER_EPOCH`: primary and shadow rays
/// trace.
pub(super) fn cache_key_from(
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
    fold_section(&mut hasher, "placement", &placement);
    // The gate itself, not only the world faces it places: toggling it
    // re-bakes even a map whose placement it leaves unchanged.
    fold_section(
        &mut hasher,
        "glossy reflections",
        &[u8::from(inputs.glossy_reflections)],
    );
    // The colour chain's prefilter, only where it writes mips: a section
    // binding only water keeps mip 0 alone, and its key.
    let mip_count = colour_mip_count(probes, inputs.tile);
    if mip_count > 1 {
        fold_section(
            &mut hasher,
            "colour mips",
            &prefilter_key_bytes(mip_count, inputs.tile),
        );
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
    fold_section(&mut hasher, "capture overrides", &overrides);
    fold_section(&mut hasher, "exclusion constants", &constants.key_bytes());
    // The floor layer's stride keys a glossy floor's thin rule; only a level
    // with such a probe keys it, so a water-only level's key is unchanged.
    if probes
        .iter()
        .any(|probe| classifies(probe) && ScreenSpaceLayers::of(probe).reads_floor_stride())
    {
        fold_section(
            &mut hasher,
            "floor exclusion constants",
            &constants.floor_key_bytes(),
        );
    }
    fold_section(
        &mut hasher,
        "exclusions",
        &exclusion_bytes(inputs, exclusions),
    );
    fold(&mut hasher, "sh volume", inputs.sh_volume.digest()?);
    fold(
        &mut hasher,
        "probe depth tiles",
        inputs.depth_tiles.digest()?,
    );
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
    fold_section(&mut hasher, "materials", &materials);
    // Each member face's volume factor, max × colour: the reference state
    // the capture shades its emissive at.
    fold_section(
        &mut hasher,
        "emissive volumes",
        &EmissiveFaceFactors::key_bytes(inputs.emissive_volumes),
    );
    // Each area face's glow (id 62): `_glow` keys this stage alone. Only a
    // map with an area light has the section, so no other map's key moves.
    if let Some(area_glow) = inputs.area_glow {
        fold_section(
            &mut hasher,
            "area glow",
            &AreaGlowFaces::key_bytes(area_glow),
        );
    }
    // The animated lights the capture reads: their baked direct and bounce as
    // the level ships them (an absent section digests as no bytes), and their
    // runtime descriptors (whose clamped cycle mean is each light's
    // reference).
    fold(
        &mut hasher,
        "animated weight maps",
        inputs.animated_weight_maps.digest()?,
    );
    fold(&mut hasher, "delta sh", inputs.delta_sh.digest()?);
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
    fold_section(
        &mut hasher,
        "animated direct descriptor table",
        &animated_direct_table,
    );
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
    fold_section(&mut hasher, "animation descriptors", &descriptors);
    // The sdf lights the runtime selects and their chunk windows.
    fold_section(
        &mut hasher,
        "sdf lights",
        &SdfLights::new(inputs.alpha_lights, inputs.chunk_light_list)
            .key_bytes(inputs.chunk_light_list),
    );
    let mut constants = Vec::new();
    for value in [
        inputs.tile.dimension(),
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
    fold_section(&mut hasher, "constants", &constants);
    fold_section(&mut hasher, "tracer epoch", &tracer_epoch.to_le_bytes());
    fold(&mut hasher, "lightmap", inputs.lightmap.digest()?);
    Ok(CacheKey::new(
        STAGE_ID,
        STAGE_VERSION,
        hasher.finalize().as_bytes(),
    ))
}

/// Per probe: its transparent faces, its excluded brushes and their post-cut
/// faces (the mask), each excluded hull's planes (its exit test) and
/// contacts, and every kept contact candidate's post-cut faces (the fill's
/// pool), planes (kept solid) and sides (the fill's covering test, material
/// and projection). CSG hides
/// what an excluded hull buries, so the geometry alone does not necessarily
/// tell a flush pillar from a sunk one.
fn exclusion_bytes(
    inputs: &ReflectionProbeInputs<'_>,
    exclusions: &[ProbeExclusion<'_>],
) -> Vec<u8> {
    let mut out = Vec::new();
    let u32s = |out: &mut Vec<u8>, values: &[u32]| {
        out.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            out.extend_from_slice(&value.to_le_bytes());
        }
    };
    for exclusion in exclusions {
        u32s(&mut out, exclusion.transparent_faces());
        let excluded = exclusion.excluded();
        u32s(&mut out, excluded);
        for (slot, &brush) in excluded.iter().enumerate() {
            u32s(&mut out, exclusion.faces_of(slot));
            hull_planes(&mut out, &inputs.brush_volumes[brush as usize]);
            let (kept, others) = exclusion.contacts_of(slot);
            u32s(&mut out, &kept);
            u32s(&mut out, &others);
        }
        let kept: Vec<u32> = exclusion.kept_contacts().collect();
        u32s(&mut out, &kept);
        for &brush in &kept {
            u32s(&mut out, exclusion.brush_faces(brush));
            let volume = &inputs.brush_volumes[brush as usize];
            hull_planes(&mut out, volume);
            hull_sides(&mut out, volume);
        }
    }
    out
}

fn f64s(out: &mut Vec<u8>, values: impl IntoIterator<Item = f64>) {
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn hull_planes(out: &mut Vec<u8>, volume: &BrushVolume) {
    out.extend_from_slice(&(volume.planes.len() as u64).to_le_bytes());
    for plane in &volume.planes {
        f64s(
            out,
            plane.normal.to_array().into_iter().chain([plane.distance]),
        );
    }
}

fn hull_sides(out: &mut Vec<u8>, volume: &BrushVolume) {
    out.extend_from_slice(&(volume.sides.len() as u64).to_le_bytes());
    for side in &volume.sides {
        f64s(
            out,
            side.normal.to_array().into_iter().chain([side.distance]),
        );
        out.extend_from_slice(&(side.vertices.len() as u64).to_le_bytes());
        f64s(out, side.vertices.iter().flat_map(|v| v.to_array()));
        out.extend_from_slice(&(side.texture.len() as u64).to_le_bytes());
        out.extend_from_slice(side.texture.as_bytes());
        match &side.tex_projection {
            TextureProjection::Standard {
                u_offset,
                v_offset,
                angle,
                scale_u,
                scale_v,
            } => {
                out.push(0);
                f64s(out, [*u_offset, *v_offset, *angle, *scale_u, *scale_v]);
            }
            TextureProjection::Valve {
                u_axis,
                u_offset,
                v_axis,
                v_offset,
                scale_u,
                scale_v,
            } => {
                out.push(1);
                f64s(
                    out,
                    u_axis
                        .to_array()
                        .into_iter()
                        .chain([*u_offset])
                        .chain(v_axis.to_array())
                        .chain([*v_offset, *scale_u, *scale_v]),
                );
            }
        }
    }
}
