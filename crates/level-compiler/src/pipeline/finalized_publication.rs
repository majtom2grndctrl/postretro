//! Final post-bake metadata and PRL publication handoff.
//!
//! This keeps final presence decisions, the cluster-directory inventory, and
//! final serialization adjacent without retaining cloned SH atlas payloads.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use postretro_level_format::alpha_lights::AlphaLightsSection;
use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::assemblies::AssembliesSection;
use postretro_level_format::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
use postretro_level_format::blocking_volumes::BlockingVolumeRecord;
use postretro_level_format::bsp::BspLeavesSection;
use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cell_draw_index::CellDrawIndexSection;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cell_visibility::CellVisibilitySection;
use postretro_level_format::chunk_light_list::ChunkLightListSection;
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::emissive::EmissiveSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::fog_cell_masks::FogCellMasksSection;
use postretro_level_format::fog_volumes::FogVolumesSection;
use postretro_level_format::ghost_links::GhostLinksSection;
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::light_influence::LightInfluenceSection;
use postretro_level_format::light_tags::LightTagsSection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::map_entity::MapEntitySection;
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::navmesh::NavMeshSection;
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::push_forces::PushForcesSection;
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_level_format::sdf_atlas::SdfAtlasSection;
use postretro_level_format::seams::SeamsSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;
use postretro_level_format::surface_class::SurfaceClassSection;
use postretro_level_format::teleporters::TeleportersSection;
use postretro_level_format::trigger_volumes::TriggerVolumesSection;

use super::cell_partition::CellPartitionPlan;
use super::pack;
use crate::cluster_directory_bake::ClusterDirectoryBake;
use crate::geometry::GeometryResult;
use crate::partition::BspTree;
use crate::seam_windows::SeamWindowCells;

/// Final post-bake data shared by directory construction and serialization.
///
/// `sh_pack.sources` deliberately borrows the pre-BC6H RGBA16F atlases until
/// the final staged PRL write completes. Legacy sections still serialize the
/// encoded `sh_pack.emission` view.
pub(super) struct FinalizedClusterMetadata<'a> {
    portals: PortalsSection,
    sh_pack: pack::FinalizedShPack<'a>,
    cluster_directory: ClusterDirectoryBake,
}

/// Inputs that determine the final cluster-directory metadata inventory.
pub(super) struct FinalizedClusterMetadataInputs<'a> {
    /// Cells, portals, hints, and partition resolved during atlas preparation.
    pub(super) partition: CellPartitionPlan,
    pub(super) tree: &'a BspTree,
    pub(super) bvh: &'a BvhSection,
    pub(super) bvh_chunk_ranges: &'a [(u32, u32)],
    pub(super) packed_sh_volume: &'a OctahedralShVolumeSection,
    pub(super) packed_direct: Option<&'a DirectShVolumeSection>,
    pub(super) sh_volume: &'a OctahedralShVolumeSection,
    pub(super) direct_sh_volume: Option<&'a DirectShVolumeSection>,
    pub(super) delta_sh_volumes: Option<&'a DeltaShVolumesSection>,
    pub(super) entity_shadow_lights: Option<&'a EntityShadowLightsSection>,
    pub(super) direct_sh_delta_volumes: Option<&'a DirectShDeltaVolumesSection>,
    pub(super) animated_direct_sh_delta_volumes: Option<&'a AnimatedDirectShDeltaVolumesSection>,
    pub(super) billboard_direct_scatter_volume: Option<&'a BillboardDirectScatterVolumeSection>,
    pub(super) animated_billboard_direct_scatter_delta_volumes:
        Option<&'a AnimatedBillboardDirectScatterDeltaVolumesSection>,
    /// MoverProbeChannel (id 57): ids 49 and 50 list it when its payload
    /// streams.
    pub(super) mover_probe_channel: Option<&'a MoverProbeChannelSection>,
}

/// Build the finalized SH inventory, derived cell metadata, and cluster
/// directory in the order they are consumed by the final PRL publication.
pub(super) fn build_finalized_cluster_metadata<'a>(
    inputs: FinalizedClusterMetadataInputs<'a>,
) -> anyhow::Result<FinalizedClusterMetadata<'a>> {
    let CellPartitionPlan {
        portals,
        cells,
        streaming_hints,
        partition,
    } = inputs.partition;
    let locator = pack::encode_cell_locator(inputs.tree)?;
    let bvh = pack::bvh_with_chunk_ranges(inputs.bvh, inputs.bvh_chunk_ranges);
    let sources = pack::FinalizedShPackSources::new(inputs.packed_sh_volume, inputs.packed_direct)?;
    let emission = pack::FinalizedShEmissionView::new(
        inputs.sh_volume,
        inputs.direct_sh_volume,
        inputs.delta_sh_volumes,
        inputs.entity_shadow_lights,
        inputs.direct_sh_delta_volumes,
        inputs.animated_direct_sh_delta_volumes,
        inputs.billboard_direct_scatter_volume,
        inputs.animated_billboard_direct_scatter_delta_volumes,
        inputs.mover_probe_channel,
    )?;
    let sh_pack = pack::FinalizedShPack::new(emission, sources)?;
    let cluster_directory = crate::cluster_directory_bake::bake_cluster_directory_from_partition(
        &cells,
        &portals,
        &bvh,
        &locator,
        sh_pack.emission,
        &streaming_hints,
        partition,
    )?;

    Ok(FinalizedClusterMetadata {
        portals,
        sh_pack,
        cluster_directory,
    })
}

/// Inputs held only through the final staged PRL write.
pub(super) struct FinalizedPrlPackInputs<'a> {
    pub(super) output: &'a Path,
    pub(super) geo_result: &'a GeometryResult,
    pub(super) texture_cache_keys: &'a HashMap<String, [u8; 32]>,
    pub(super) leaves: &'a BspLeavesSection,
    pub(super) tree: &'a BspTree,
    pub(super) exterior_leaves: &'a HashSet<usize>,
    pub(super) bvh: &'a BvhSection,
    pub(super) bvh_chunk_ranges: &'a [(u32, u32)],
    pub(super) alpha_lights: &'a AlphaLightsSection,
    pub(super) light_influence: &'a LightInfluenceSection,
    pub(super) sh_volume: &'a OctahedralShVolumeSection,
    /// ProbeDepthTiles (id 59), written with id 34; header only for no tiles.
    pub(super) probe_depth_tiles: &'a ProbeDepthTilesSection,
    pub(super) direct_sh_volume: Option<&'a DirectShVolumeSection>,
    pub(super) entity_shadow_lights: Option<&'a EntityShadowLightsSection>,
    pub(super) direct_sh_delta_volumes: Option<&'a DirectShDeltaVolumesSection>,
    pub(super) shadowmask_atlas: Option<&'a ShadowmaskAtlasSection>,
    pub(super) lightmap: &'a LightmapSection,
    pub(super) chunk_light_list: &'a ChunkLightListSection,
    pub(super) animated_light_chunks: Option<&'a AnimatedLightChunksSection>,
    pub(super) animated_light_weight_maps: Option<&'a AnimatedLightWeightMapsSection>,
    pub(super) light_tags: Option<&'a LightTagsSection>,
    pub(super) delta_sh_volumes: Option<&'a DeltaShVolumesSection>,
    pub(super) data_script: Option<&'a DataScriptSection>,
    pub(super) map_entities: Option<&'a MapEntitySection>,
    pub(super) fog_volumes: &'a FogVolumesSection,
    pub(super) fog_cell_masks: Option<&'a FogCellMasksSection>,
    /// Emissive (id 60): written for every map.
    pub(super) emissive: &'a EmissiveSection,
    /// AreaGlow (id 62): written only when the map has an area light.
    pub(super) area_glow: Option<&'a postretro_level_format::area_glow::AreaGlowSection>,
    /// SurfaceClass (id 64): written for every map.
    pub(super) surface_classes: &'a SurfaceClassSection,
    /// Sky (id 65): written only when a drawn face shows one.
    pub(super) sky: Option<&'a postretro_level_format::sky::SkySection>,
    pub(super) sdf_atlas: Option<&'a SdfAtlasSection>,
    pub(super) navmesh: Option<&'a NavMeshSection>,
    pub(super) kinematic_geometry: Option<&'a KinematicGeometrySection>,
    pub(super) trigger_volumes: Option<&'a TriggerVolumesSection>,
    pub(super) environment_volumes: &'a EnvironmentVolumesSection,
    pub(super) teleporters: &'a TeleportersSection,
    /// GhostLinks (id 56); written only when the map has a link.
    pub(super) ghost_links: &'a GhostLinksSection,
    /// Seams (id 61); written only when the map has a seam.
    pub(super) seams: &'a SeamsSection,
    /// SeamWindows (id 63); written only when a seamless seam has a window.
    pub(super) seam_windows: &'a [SeamWindowCells],
    /// BlockingVolumes (id 66); written only when the map has a volume.
    pub(super) blocking_volumes: &'a [BlockingVolumeRecord],
    pub(super) assemblies: Option<&'a AssembliesSection>,
    /// MoverProbeChannel (id 57); written only when it has an entry.
    pub(super) mover_probe_channel: Option<&'a MoverProbeChannelSection>,
    pub(super) push_forces: Option<&'a PushForcesSection>,
    /// ReflectionProbes (id 54), or `None` when no probe was kept.
    pub(super) reflection_probes: Option<&'a ReflectionProbesSection>,
    pub(super) cell_draw_index: Option<&'a CellDrawIndexSection>,
    pub(super) cell_visibility: Option<&'a CellVisibilitySection>,
    /// CellResidencySet (id 51), or `None` when the level has no usable portals.
    pub(super) cell_residency_set: Option<&'a CellResidencySetSection>,
    /// How ids 50 and 51 store their bytes (`--section-codec`).
    pub(super) section_codec: BlockCodec,
    pub(super) animated_direct_sh_delta_volumes: Option<&'a AnimatedDirectShDeltaVolumesSection>,
    pub(super) billboard_direct_scatter_volume: Option<&'a BillboardDirectScatterVolumeSection>,
    pub(super) animated_billboard_direct_scatter_delta_volumes:
        Option<&'a AnimatedBillboardDirectScatterDeltaVolumesSection>,
    /// `--whole-load-sh`: also write the bodies of ids 27/34/35/41/45.
    pub(super) whole_load_sh: bool,
    pub(super) asset_roots: pack::LevelAssetRoots<'a>,
    pub(super) metadata: FinalizedClusterMetadata<'a>,
    /// The id-50 chunk memo's cache and the governor pack's parallel parts
    /// run on.
    pub(super) work: pack::PackWork<'a>,
}

/// Publish a final PRL using the previously baked metadata and exact SH view;
/// the payload footprint of the sections written.
pub(super) fn write_finalized_prl(
    inputs: FinalizedPrlPackInputs<'_>,
) -> anyhow::Result<crate::pack::PrlFootprint> {
    let FinalizedPrlPackInputs {
        output,
        geo_result,
        texture_cache_keys,
        leaves,
        tree,
        exterior_leaves,
        bvh,
        bvh_chunk_ranges,
        alpha_lights,
        light_influence,
        sh_volume,
        probe_depth_tiles,
        direct_sh_volume,
        entity_shadow_lights,
        direct_sh_delta_volumes,
        shadowmask_atlas,
        lightmap,
        chunk_light_list,
        animated_light_chunks,
        animated_light_weight_maps,
        light_tags,
        delta_sh_volumes,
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
        seam_windows,
        blocking_volumes,
        assemblies,
        mover_probe_channel,
        push_forces,
        reflection_probes,
        cell_draw_index,
        cell_visibility,
        cell_residency_set,
        section_codec,
        animated_direct_sh_delta_volumes,
        billboard_direct_scatter_volume,
        animated_billboard_direct_scatter_delta_volumes,
        whole_load_sh,
        asset_roots,
        work,
        metadata:
            FinalizedClusterMetadata {
                portals,
                sh_pack,
                cluster_directory,
            },
    } = inputs;

    pack::pack_and_write_portals_with_billboard_scatter_finalized(
        output,
        geo_result,
        texture_cache_keys,
        leaves,
        tree,
        &portals,
        exterior_leaves,
        bvh,
        bvh_chunk_ranges,
        alpha_lights,
        light_influence,
        sh_volume,
        probe_depth_tiles,
        direct_sh_volume,
        entity_shadow_lights,
        direct_sh_delta_volumes,
        shadowmask_atlas,
        lightmap,
        chunk_light_list,
        animated_light_chunks,
        animated_light_weight_maps,
        light_tags,
        delta_sh_volumes,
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
        seam_windows,
        blocking_volumes,
        assemblies,
        mover_probe_channel,
        push_forces,
        reflection_probes,
        cell_draw_index,
        cell_visibility,
        cell_residency_set,
        animated_direct_sh_delta_volumes,
        billboard_direct_scatter_volume,
        animated_billboard_direct_scatter_delta_volumes,
        Some((sh_pack, &cluster_directory)),
        section_codec,
        whole_load_sh,
        Some(asset_roots),
        &work,
    )
}
