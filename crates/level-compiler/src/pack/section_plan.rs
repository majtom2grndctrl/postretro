//! Final legacy section descriptors after pack-time presence policy.
//! See: context/lib/build_pipeline.md §PRL Compilation

use postretro_level_format::cluster_directory::{ClusterDirectorySection, ShMandatoryBoundEntry};
use postretro_level_format::lightmap_pool_bound::LightmapPoolBoundSection;
use postretro_level_format::probe_depth_tiles::{ProbeDepthTilesSection, moment_sign_bit_set};
use postretro_level_format::seam_windows::SeamWindowsSection;
use postretro_level_format::sh_body::ShBodyPresence;

use super::*;

/// Id 51's PRL table entry version. The loader does not check it: the
/// payload's own version (`CELL_RESIDENCY_SET_VERSION`) rejects a stale section.
const CELL_RESIDENCY_SET_CONTAINER_VERSION: u16 = 1;

/// Id 58's PRL table entry version. The payload's own leading version
/// (`LIGHTMAP_POOL_BOUND_VERSION`) is the epoch a loader checks.
const LIGHTMAP_POOL_BOUND_CONTAINER_VERSION: u16 = 1;

/// Id 63's PRL table entry version. The payload's own leading version
/// (`SEAM_WINDOWS_VERSION`) is the epoch a loader checks.
const SEAM_WINDOWS_CONTAINER_VERSION: u16 = 1;

/// Id 52's PRL table entry version. The payload's own leading version
/// (`ENVIRONMENT_VOLUMES_VERSION`) is the epoch a loader checks.
const ENVIRONMENT_VOLUMES_CONTAINER_VERSION: u16 = 1;

/// Id 53's PRL table entry version. The payload's own leading version
/// (`PUSH_FORCES_VERSION`) is the epoch a loader checks.
const PUSH_FORCES_CONTAINER_VERSION: u16 = 1;

/// Id 54's PRL table entry version. The payload's own leading version
/// (`REFLECTION_PROBES_VERSION`) is the epoch a loader checks.
const REFLECTION_PROBES_CONTAINER_VERSION: u16 = 1;

/// Id 59's PRL table entry version. The payload's own leading version
/// (`PROBE_DEPTH_TILES_VERSION`) is the epoch a loader checks.
const PROBE_DEPTH_TILES_CONTAINER_VERSION: u16 = 1;

/// Borrowed inputs for the one-shot legacy PRL descriptor plan.
///
/// This is deliberately assembled only after direct/scatter policy has settled,
/// so metadata stages and serialization share one exact view of what will be
/// emitted. A future cluster payload adds one writer here without changing the
/// legacy section order or re-evaluating presence decisions.
pub(super) struct FinalizedSectionPlanInputs<'a> {
    pub(super) geo_result: &'a GeometryResult,
    pub(super) texture_cache_keys: &'a TextureCacheKeysSection,
    pub(super) cells: &'a CellsSection,
    pub(super) locator: &'a CellLocatorSection,
    pub(super) portals: &'a PortalsSection,
    pub(super) chunk_light_list: &'a ChunkLightListSection,
    pub(super) bvh: &'a BvhSection,
    pub(super) alpha_lights: &'a AlphaLightsSection,
    pub(super) light_influence: &'a LightInfluenceSection,
    pub(super) sh_volume: &'a OctahedralShVolumeSection,
    /// Id 59, written whenever id 34 is: header only for no tiles.
    pub(super) probe_depth_tiles: &'a ProbeDepthTilesSection,
    pub(super) lightmap: &'a LightmapSection,
    pub(super) direct_sh_volume: Option<&'a DirectShVolumeSection>,
    pub(super) entity_shadow_lights: Option<&'a EntityShadowLightsSection>,
    pub(super) direct_sh_delta_volumes: Option<&'a DirectShDeltaVolumesSection>,
    pub(super) shadowmask_atlas: Option<&'a ShadowmaskAtlasSection>,
    pub(super) animated_light_chunks: Option<&'a AnimatedLightChunksSection>,
    pub(super) animated_light_weight_maps: Option<&'a AnimatedLightWeightMapsSection>,
    pub(super) light_tags: Option<&'a LightTagsSection>,
    pub(super) delta_sh_volumes: Option<&'a DeltaShVolumesSection>,
    pub(super) animated_direct_sh_delta_volumes: Option<&'a AnimatedDirectShDeltaVolumesSection>,
    pub(super) billboard_direct_scatter_volume: Option<&'a BillboardDirectScatterVolumeSection>,
    pub(super) animated_billboard_direct_scatter_delta_volumes:
        Option<&'a AnimatedBillboardDirectScatterDeltaVolumesSection>,
    pub(super) data_script: Option<&'a DataScriptSection>,
    pub(super) map_entities: Option<&'a MapEntitySection>,
    pub(super) fog_volumes: &'a FogVolumesSection,
    pub(super) fog_cell_masks: Option<&'a FogCellMasksSection>,
    /// Id 60, written for every map.
    pub(super) emissive: &'a EmissiveSection,
    /// Id 62, written only when the map has an area light.
    pub(super) area_glow: Option<&'a postretro_level_format::area_glow::AreaGlowSection>,
    /// Id 64, written for every map.
    pub(super) surface_classes: &'a SurfaceClassSection,
    /// Sky (id 65), or `None` when no drawn face shows one.
    pub(super) sky: Option<&'a postretro_level_format::sky::SkySection>,
    pub(super) sdf_atlas: Option<&'a SdfAtlasSection>,
    pub(super) navmesh: Option<&'a NavMeshSection>,
    pub(super) kinematic_geometry: Option<&'a KinematicGeometrySection>,
    pub(super) trigger_volumes: Option<&'a TriggerVolumesSection>,
    pub(super) environment_volumes: &'a EnvironmentVolumesSection,
    pub(super) teleporters: &'a TeleportersSection,
    pub(super) ghost_links: &'a GhostLinksSection,
    pub(super) seams: &'a SeamsSection,
    pub(super) blocking_volumes: &'a [BlockingVolumeRecord],
    pub(super) assemblies: Option<&'a AssembliesSection>,
    pub(super) mover_probe_channel: Option<&'a MoverProbeChannelSection>,
    pub(super) push_forces: Option<&'a PushForcesSection>,
    pub(super) reflection_probes: Option<&'a ReflectionProbesSection>,
    pub(super) cell_draw_index: Option<&'a CellDrawIndexSection>,
    pub(super) cell_visibility: Option<&'a CellVisibilitySection>,
    pub(super) cell_residency_set: Option<&'a CellResidencySetSection>,
    /// How id 51 stores its body (`--section-codec`); id 50's spool is
    /// already stored.
    pub(super) section_codec: BlockCodec,
    pub(super) cluster_directory: &'a ClusterDirectorySection,
    /// Id 49's bound tail. Pack computes it after the directory is baked, from
    /// the node sets the chunks are encoded from.
    pub(super) sh_mandatory_bound: Vec<ShMandatoryBoundEntry>,
    /// Id 58, present when id 22 has blocks and id 51 is emitted.
    pub(super) lightmap_pool_bound: Option<LightmapPoolBoundSection>,
    /// Id 63, present when a seamless seam has a window.
    pub(super) seam_windows: Option<SeamWindowsSection>,
    pub(super) cluster_payload: Option<super::cluster_sh_payloads::ClusterPayloadSpool>,
    /// `--whole-load-sh`. See [`legacy_sh_body`].
    pub(super) whole_load_sh: bool,
}

/// Body presence for ids 27, 34, 35, 41 and 45. Only the whole-load path
/// (`POSTRETRO_SH_STREAMING=off`, or a PRL without id 50) reads the bodies;
/// streaming takes that payload from id 50. So the bodies are omitted unless
/// `--whole-load-sh` asks for them, and always written when no id 50 is.
pub(super) fn legacy_sh_body(emits_cluster_payload: bool, whole_load_sh: bool) -> ShBodyPresence {
    if emits_cluster_payload && !whole_load_sh {
        ShBodyPresence::Omitted
    } else {
        ShBodyPresence::Present
    }
}

/// Fail the build on the id-34 and id-59 contents the loader refuses: a valid
/// probe whose averaged depth moment has its sign bit set, which the moment
/// texel would read as a tile reference, and a tile naming a probe outside
/// id 34's lattice or an invalid one.
fn refuse_what_the_loader_refuses(
    sh_volume: &OctahedralShVolumeSection,
    probe_depth_tiles: &ProbeDepthTilesSection,
) -> anyhow::Result<()> {
    if let Some((index, probe)) = sh_volume.probes.iter().enumerate().find(|(_, probe)| {
        probe.validity != 0 && moment_sign_bit_set(probe.mean_distance, probe.mean_sq_distance)
    }) {
        anyhow::bail!(
            "OctahedralShVolume valid probe {index} carries a negative depth moment \
             (E[d] bits {:#06x}, E[d²] bits {:#06x}), which the loader refuses",
            probe.mean_distance,
            probe.mean_sq_distance
        );
    }
    probe_depth_tiles
        .validate_against_lattice(sh_volume.grid_dimensions, |probe| {
            sh_volume
                .probes
                .get(probe as usize)
                .is_some_and(|record| record.validity != 0)
        })
        .map_err(|error| anyhow::anyhow!("ProbeDepthTiles does not fit id 34: {error}"))
}

/// The first Geometry face with no triangle. The runtime recovers each face's
/// index range from its one BVH leaf, and such a face has none, so a level
/// whose loader stamps a per-face stream (id 42's owners, id 60's volume ids)
/// would be refused.
fn first_face_without_a_triangle(geo_result: &GeometryResult) -> Option<usize> {
    geo_result
        .face_index_ranges
        .iter()
        .position(|range| range.index_count == 0)
}

/// Fail the build on id 60 face lists the loader cannot stamp: once any
/// volume lists a face, it recovers every face's range from the BVH leaves,
/// and a face with no triangle anywhere in Geometry refuses the level.
/// Membership never lists such a face itself. A backstop: the build already
/// refuses this right after membership resolves, naming volume and brush.
fn refuse_unstampable_emissive_members(
    emissive: &EmissiveSection,
    geo_result: &GeometryResult,
) -> anyhow::Result<()> {
    if emissive
        .volumes
        .iter()
        .all(|volume| volume.faces.is_empty())
    {
        return Ok(());
    }
    if let Some(face) = first_face_without_a_triangle(geo_result) {
        anyhow::bail!(
            "Emissive volume membership needs a triangle on every Geometry face, but face {face} \
             has none"
        );
    }
    Ok(())
}

/// Build the legacy PRL descriptor plan in its established on-disk order.
pub(super) fn build_finalized_section_plan<'a>(
    inputs: FinalizedSectionPlanInputs<'a>,
) -> anyhow::Result<Vec<PlannedSection<'a>>> {
    let FinalizedSectionPlanInputs {
        geo_result,
        texture_cache_keys,
        cells,
        locator,
        portals,
        chunk_light_list,
        bvh,
        alpha_lights,
        light_influence,
        sh_volume,
        probe_depth_tiles,
        lightmap,
        direct_sh_volume,
        entity_shadow_lights,
        direct_sh_delta_volumes,
        shadowmask_atlas,
        animated_light_chunks,
        animated_light_weight_maps,
        light_tags,
        delta_sh_volumes,
        animated_direct_sh_delta_volumes,
        billboard_direct_scatter_volume,
        animated_billboard_direct_scatter_delta_volumes,
        data_script,
        map_entities,
        fog_volumes,
        fog_cell_masks,
        emissive,
        area_glow,
        surface_classes,
        sky,
        sdf_atlas,
        navmesh,
        kinematic_geometry,
        trigger_volumes,
        environment_volumes,
        teleporters,
        ghost_links,
        seams,
        blocking_volumes,
        assemblies,
        mover_probe_channel,
        push_forces,
        reflection_probes,
        cell_draw_index,
        cell_visibility,
        cell_residency_set,
        section_codec,
        cluster_directory,
        sh_mandatory_bound,
        lightmap_pool_bound,
        seam_windows,
        cluster_payload,
        whole_load_sh,
    } = inputs;

    let sh_body = legacy_sh_body(cluster_payload.is_some(), whole_load_sh);
    let sh_volume_len = sh_volume.try_byte_len_with_body(sh_body).map_err(|error| {
        anyhow::anyhow!("OctahedralShVolume violates its wire contract: {error}")
    })?;
    let has_usable_direct_sh_deltas = direct_sh_delta_volumes.is_some();
    let mut sections = Vec::new();
    sections.push(PlannedSection::new(
        SectionId::Geometry as u32,
        postretro_level_format::geometry::GEOMETRY_CONTAINER_VERSION,
        geo_result.geometry.byte_len(),
        || Ok(geo_result.geometry.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::TextureNames as u32,
        1,
        geo_result.texture_names.byte_len(),
        || Ok(geo_result.texture_names.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::TextureCacheKeys as u32,
        1,
        texture_cache_keys.byte_len(),
        || Ok(texture_cache_keys.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::Cells as u32,
        1,
        cells.byte_len(),
        || Ok(cells.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::CellLocator as u32,
        1,
        locator.byte_len(),
        || Ok(locator.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::Portals as u32,
        1,
        portals.byte_len(),
        || Ok(portals.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::ChunkLightList as u32,
        1,
        chunk_light_list.byte_len(),
        || Ok(chunk_light_list.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::Bvh as u32,
        1,
        bvh.byte_len(),
        || Ok(bvh.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::AlphaLights as u32,
        1,
        alpha_lights.byte_len(),
        || Ok(alpha_lights.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::LightInfluence as u32,
        1,
        light_influence.byte_len(),
        || Ok(light_influence.to_bytes()),
    ));
    sections.push(PlannedSection::new(
        SectionId::OctahedralShVolume as u32,
        1,
        sh_volume_len,
        move || {
            sh_volume.try_to_bytes_with_body(sh_body).map_err(|error| {
                anyhow::anyhow!("OctahedralShVolume violates its wire contract: {error}")
            })
        },
    ));
    refuse_what_the_loader_refuses(sh_volume, probe_depth_tiles)?;
    sections.push(PlannedSection::new(
        SectionId::ProbeDepthTiles as u32,
        PROBE_DEPTH_TILES_CONTAINER_VERSION,
        probe_depth_tiles.encoded_len(),
        || Ok(probe_depth_tiles.to_bytes()),
    ));
    sections.push(PlannedSection::with_writer(
        SectionId::Lightmap as u32,
        1,
        lightmap.byte_len() as u64,
        |writer| Ok(lightmap.write_to(writer)?),
    ));
    if let Some(section) = direct_sh_volume {
        let len = section.try_byte_len_with_body(sh_body).map_err(|error| {
            anyhow::anyhow!("DirectShVolume violates its wire contract: {error}")
        })?;
        sections.push(PlannedSection::new(
            SectionId::DirectShVolume as u32,
            1,
            len,
            move || {
                section.try_to_bytes_with_body(sh_body).map_err(|error| {
                    anyhow::anyhow!("DirectShVolume violates its wire contract: {error}")
                })
            },
        ));
    }
    if has_usable_direct_sh_deltas {
        if let Some(section) =
            entity_shadow_lights.filter(|section| !section.light_indices.is_empty())
        {
            sections.push(PlannedSection::new(
                SectionId::EntityShadowLights as u32,
                1,
                section.byte_len(),
                || Ok(section.to_bytes()),
            ));
        }
        if let Some(section) = direct_sh_delta_volumes {
            sections.push(PlannedSection::new(
                SectionId::DirectShDeltaVolumes as u32,
                1,
                section.byte_len_with_body(sh_body),
                move || Ok(section.to_bytes_with_body(sh_body)),
            ));
        }
    }
    // Id 42 carries per-face owners, independent of ids 40 and 41.
    if let Some(section) = shadowmask_atlas {
        // The runtime finds each face's vertices through its one BVH leaf, and
        // a face with no triangle has none, so every owned level must have a
        // triangle on every face.
        if let Some(face) = first_face_without_a_triangle(geo_result) {
            anyhow::bail!(
                "ShadowmaskAtlas owners need a triangle on every Geometry face, but face {face} has none"
            );
        }
        // Id 42 block `i` pairs with id 22 block `i`; the loader rejects a
        // count mismatch, so refuse to write one.
        anyhow::ensure!(
            section.blocks.len() == lightmap.blocks.len(),
            "ShadowmaskAtlas has {} blocks but Lightmap has {}",
            section.blocks.len(),
            lightmap.blocks.len()
        );
        // The loader validates the owner table against id 17's face count and
        // the static spec-light count (`!is_dynamic` id-18 records, the index
        // space an owner names), so refuse to write a table it would reject.
        anyhow::ensure!(
            section.owners.len() == geo_result.geometry.faces.len(),
            "ShadowmaskAtlas's owner-entry count is {} but Geometry's face count is {}",
            section.owners.len(),
            geo_result.geometry.faces.len()
        );
        let static_spec_light_count = alpha_lights
            .lights
            .iter()
            .filter(|light| !light.is_dynamic)
            .count();
        let static_spec_light_count = u32::try_from(static_spec_light_count).unwrap_or(u32::MAX);
        for (face, owners) in section.owners.iter().enumerate() {
            postretro_level_format::shadowmask_atlas::validate_face_owners(
                face,
                owners,
                static_spec_light_count,
            )
            .map_err(|error| anyhow::anyhow!("ShadowmaskAtlas owner table is invalid: {error}"))?;
        }
        sections.push(PlannedSection::with_writer(
            SectionId::ShadowmaskAtlas as u32,
            2,
            section.byte_len() as u64,
            |writer| Ok(section.write_to(writer)?),
        ));
    }
    if let Some(section) = animated_light_chunks {
        sections.push(PlannedSection::new(
            SectionId::AnimatedLightChunks as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = animated_light_weight_maps {
        sections.push(PlannedSection::new(
            SectionId::AnimatedLightWeightMaps as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = light_tags {
        sections.push(PlannedSection::new(
            SectionId::LightTags as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = delta_sh_volumes {
        sections.push(PlannedSection::new(
            SectionId::DeltaShVolumes as u32,
            1,
            section.byte_len_with_body(sh_body),
            move || Ok(section.to_bytes_with_body(sh_body)),
        ));
    }
    if let Some(section) = animated_direct_sh_delta_volumes {
        let len = section.try_byte_len_with_body(sh_body).map_err(|error| {
            anyhow::anyhow!("AnimatedDirectShDeltaVolumes violates its wire contract: {error}")
        })?;
        sections.push(PlannedSection::new(
            SectionId::AnimatedDirectShDeltaVolumes as u32,
            1,
            len,
            move || {
                section.try_to_bytes_with_body(sh_body).map_err(|error| {
                    anyhow::anyhow!(
                        "AnimatedDirectShDeltaVolumes violates its wire contract: {error}"
                    )
                })
            },
        ));
    }
    if let Some(section) = billboard_direct_scatter_volume {
        let len = section.try_byte_len().map_err(|error| {
            anyhow::anyhow!("BillboardDirectScatterVolume violates its wire contract: {error}")
        })?;
        sections.push(PlannedSection::new(
            SectionId::BillboardDirectScatterVolume as u32,
            1,
            len,
            || {
                section.try_to_bytes().map_err(|error| {
                    anyhow::anyhow!(
                        "BillboardDirectScatterVolume violates its wire contract: {error}"
                    )
                })
            },
        ));
    }
    if let Some(section) = animated_billboard_direct_scatter_delta_volumes {
        let len = section.try_byte_len().map_err(|error| {
            anyhow::anyhow!(
                "AnimatedBillboardDirectScatterDeltaVolumes violates its wire contract: {error}"
            )
        })?;
        sections.push(PlannedSection::new(
            SectionId::AnimatedBillboardDirectScatterDeltaVolumes as u32,
            1,
            len,
            || {
                section.try_to_bytes().map_err(|error| {
                    anyhow::anyhow!(
                        "AnimatedBillboardDirectScatterDeltaVolumes violates its wire contract: {error}"
                    )
                })
            },
        ));
    }
    if let Some(section) = data_script {
        sections.push(PlannedSection::new(
            SectionId::DataScript as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = map_entities {
        sections.push(PlannedSection::new(
            SectionId::MapEntity as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    sections.push(PlannedSection::new(
        SectionId::FogVolumes as u32,
        1,
        fog_volumes.byte_len(),
        || Ok(fog_volumes.to_bytes()),
    ));
    if let Some(section) = fog_cell_masks {
        sections.push(PlannedSection::new(
            SectionId::FogCellMasks as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    anyhow::ensure!(
        emissive.textures.len() == geo_result.texture_names.names.len(),
        "Emissive carries {} texture records for {} texture names",
        emissive.textures.len(),
        geo_result.texture_names.names.len()
    );
    refuse_unstampable_emissive_members(emissive, geo_result)?;
    sections.push(PlannedSection::new(
        SectionId::Emissive as u32,
        postretro_level_format::emissive::EMISSIVE_VERSION,
        emissive.byte_len(),
        || Ok(emissive.to_bytes()),
    ));
    // Absent means no area light; a map without one writes no id 62, so its
    // bytes stay what they were before area glow existed. Its face cap and
    // triangle check run where the compiler builds it, before reflection
    // capture.
    if let Some(section) = area_glow {
        sections.push(PlannedSection::new(
            SectionId::AreaGlow as u32,
            postretro_level_format::area_glow::AREA_GLOW_VERSION,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    anyhow::ensure!(
        surface_classes.textures.len() == geo_result.texture_names.names.len(),
        "SurfaceClass carries {} texture records for {} texture names",
        surface_classes.textures.len(),
        geo_result.texture_names.names.len()
    );
    sections.push(PlannedSection::new(
        SectionId::SurfaceClass as u32,
        postretro_level_format::surface_class::SURFACE_CLASS_VERSION,
        surface_classes.byte_len(),
        || Ok(surface_classes.to_bytes()),
    ));
    if let Some(section) = sky {
        // Refused here as the loader would refuse it.
        section
            .validate_against_level(surface_classes)
            .map_err(|error| anyhow::anyhow!("Sky is invalid: {error}"))?;
        // Streamed: its images are most of it, and a copy would hold them twice.
        sections.push(PlannedSection::with_writer(
            SectionId::Sky as u32,
            postretro_level_format::sky::SKY_VERSION,
            section.byte_len() as u64,
            |writer| Ok(section.write_to(writer)?),
        ));
    }
    if let Some(section) = sdf_atlas {
        sections.push(PlannedSection::new(
            SectionId::SdfAtlas as u32,
            postretro_level_format::sdf_atlas::SDF_ATLAS_VERSION as u16,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = navmesh {
        sections.push(PlannedSection::new(
            SectionId::NavMesh as u32,
            NAVMESH_CONTAINER_VERSION,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = kinematic_geometry {
        sections.push(PlannedSection::new(
            SectionId::KinematicGeometry as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if !teleporters.teleporters.is_empty() {
        sections.push(PlannedSection::new(
            SectionId::Teleporters as u32,
            1,
            teleporters.byte_len(),
            || Ok(teleporters.to_bytes()),
        ));
    }
    // Absent means no links; an empty section would not decode.
    if !ghost_links.links.is_empty() {
        sections.push(PlannedSection::new(
            SectionId::GhostLinks as u32,
            1,
            ghost_links.byte_len(),
            || Ok(ghost_links.to_bytes()),
        ));
    }
    // Absent means no seams; packed only when the map has one.
    if !seams.seams.is_empty() {
        sections.push(PlannedSection::new(
            SectionId::Seams as u32,
            1,
            seams.byte_len(),
            || Ok(seams.to_bytes()),
        ));
    }
    // Absent means no volumes; an empty section would not decode.
    if !blocking_volumes.is_empty() {
        let section = BlockingVolumesSection {
            volumes: blocking_volumes.to_vec(),
        };
        sections.push(PlannedSection::new(
            SectionId::BlockingVolumes as u32,
            1,
            section.byte_len(),
            move || Ok(section.to_bytes()),
        ));
    }
    // Absent means no entity a script can reach is in a map group.
    if let Some(section) = assemblies {
        sections.push(PlannedSection::new(
            SectionId::Assemblies as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    // Absent means no mover changes the probe data; never written empty.
    if let Some(section) = mover_probe_channel {
        sections.push(PlannedSection::new(
            SectionId::MoverProbeChannel as u32,
            1,
            section.encoded_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = trigger_volumes {
        sections.push(PlannedSection::new(
            SectionId::TriggerVolumes as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    // Always written: it carries the level default gravity even with no volumes.
    sections.push(PlannedSection::new(
        SectionId::EnvironmentVolumes as u32,
        ENVIRONMENT_VOLUMES_CONTAINER_VERSION,
        environment_volumes.byte_len(),
        || Ok(environment_volumes.to_bytes()),
    ));
    if let Some(section) = push_forces {
        sections.push(PlannedSection::new(
            SectionId::PushForces as u32,
            PUSH_FORCES_CONTAINER_VERSION,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = reflection_probes {
        sections.push(PlannedSection::new(
            SectionId::ReflectionProbes as u32,
            REFLECTION_PROBES_CONTAINER_VERSION,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = cell_draw_index {
        sections.push(PlannedSection::new(
            SectionId::CellDrawIndex as u32,
            1,
            section.byte_len(),
            || Ok(section.to_bytes()),
        ));
    }
    if let Some(section) = cell_visibility {
        let len = section.try_byte_len().map_err(|error| {
            anyhow::anyhow!("CellVisibility violates its wire contract: {error}")
        })?;
        sections.push(PlannedSection::new(
            SectionId::CellVisibility as u32,
            1,
            len,
            || {
                section.to_bytes().map_err(|error| {
                    anyhow::anyhow!("CellVisibility violates its wire contract: {error}")
                })
            },
        ));
    }
    let cluster_directory = ClusterDirectorySection {
        mandatory_bound: sh_mandatory_bound,
        ..cluster_directory.clone()
    };
    let cluster_directory_len = cluster_directory.byte_len()?;
    sections.push(PlannedSection::new(
        SectionId::ClusterDirectory as u32,
        CLUSTER_DIRECTORY_CONTAINER_VERSION,
        cluster_directory_len,
        move || {
            cluster_directory.try_to_bytes().map_err(|error| {
                anyhow::anyhow!("ClusterDirectory violates its wire contract: {error}")
            })
        },
    ));
    if let Some(section) = cell_residency_set {
        // One whole-section frame, coded here so its stored length is known.
        let bytes = section.to_bytes(section_codec);
        sections.push(PlannedSection::new(
            SectionId::CellResidencySet as u32,
            CELL_RESIDENCY_SET_CONTAINER_VERSION,
            bytes.len(),
            move || Ok(bytes),
        ));
    }
    if let Some(section) = lightmap_pool_bound {
        let bytes = section.to_bytes();
        sections.push(PlannedSection::new(
            SectionId::LightmapPoolBound as u32,
            LIGHTMAP_POOL_BOUND_CONTAINER_VERSION,
            bytes.len(),
            move || Ok(bytes),
        ));
    }
    if let Some(section) = seam_windows {
        let bytes = section.to_bytes()?;
        sections.push(PlannedSection::new(
            SectionId::SeamWindows as u32,
            SEAM_WINDOWS_CONTAINER_VERSION,
            bytes.len(),
            move || Ok(bytes),
        ));
    }
    if let Some(cluster_payload) = cluster_payload {
        sections.push(cluster_payload.into_planned_section()?);
    }

    Ok(sections)
}

#[cfg(test)]
#[path = "section_plan_tests.rs"]
mod tests;
