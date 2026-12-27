//! Packing without the pipeline: no parsed map, material stage or prebuilt
//! cluster directory, so those sections take their empty forms.
//! See: context/lib/build_pipeline.md §PRL Compilation

use super::*;

/// Compatibility entry point for callers without billboard scatter sections.
#[allow(clippy::too_many_arguments)]
pub fn pack_and_write_portals(
    output: &Path,
    geo_result: &GeometryResult,
    texture_cache_keys: &HashMap<String, [u8; 32]>,
    leaves: &BspLeavesSection,
    tree: &BspTree,
    portals: &PortalsSection,
    exterior_leaves: &HashSet<usize>,
    bvh: &BvhSection,
    bvh_chunk_ranges: &[(u32, u32)],
    alpha_lights: &AlphaLightsSection,
    light_influence: &LightInfluenceSection,
    sh_volume: &OctahedralShVolumeSection,
    direct_sh_volume: Option<&DirectShVolumeSection>,
    entity_shadow_lights: Option<&EntityShadowLightsSection>,
    direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
    lightmap: &LightmapSection,
    chunk_light_list: &ChunkLightListSection,
    animated_light_chunks: Option<&AnimatedLightChunksSection>,
    animated_light_weight_maps: Option<&AnimatedLightWeightMapsSection>,
    light_tags: Option<&LightTagsSection>,
    delta_sh_volumes: Option<&DeltaShVolumesSection>,
    data_script: Option<&DataScriptSection>,
    map_entities: Option<&MapEntitySection>,
    fog_volumes: &FogVolumesSection,
    fog_cell_masks: Option<&FogCellMasksSection>,
    sdf_atlas: Option<&SdfAtlasSection>,
    navmesh: Option<&NavMeshSection>,
    kinematic_geometry: Option<&KinematicGeometrySection>,
    trigger_volumes: Option<&TriggerVolumesSection>,
    cell_draw_index_section: Option<&CellDrawIndexSection>,
    cell_visibility_section: Option<&CellVisibilitySection>,
    animated_direct_sh_delta_volumes: Option<&AnimatedDirectShDeltaVolumesSection>,
) -> anyhow::Result<()> {
    pack_and_write_portals_with_billboard_scatter(
        output,
        geo_result,
        texture_cache_keys,
        leaves,
        tree,
        portals,
        exterior_leaves,
        bvh,
        bvh_chunk_ranges,
        alpha_lights,
        light_influence,
        sh_volume,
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
        sdf_atlas,
        navmesh,
        kinematic_geometry,
        trigger_volumes,
        cell_draw_index_section,
        cell_visibility_section,
        animated_direct_sh_delta_volumes,
        None,
        None,
    )
}

/// Write all required sections (geometry, texture names, texture cache keys,
/// cells, cell locator, portals, BVH, alpha lights, light influence,
/// lightmap, chunk light list, SH volume, and FogVolumes) and conditionally
/// write optional sections (direct SH volume, animated-light chunks and weight
/// maps, light tags, delta SH volumes, data script, map entities, and fog cell
/// masks, and animated direct-SH deltas) when their arguments are non-`None`. The direct SH volume is `None`
/// only when the map has no static (baked) lights at all — the loader treats
/// absence as direct = 0, so animated-only maps emit no direct section. A map
/// whose static-baked lights are all `ShadowType::Sdf` still emits a PRESENT
/// all-zero section: `Sdf` lights are dropped by `static_direct_lights` (their
/// direct term is runtime-traced), but the section itself is not omitted.
///
/// `texture_cache_keys` maps each texture name (as it appears in
/// `geo_result.texture_names.names`) to the 32-byte `.prm` filename key
/// produced by the texture-mip baker. Names absent from the map (no
/// authored PNG slots found) get an all-zero key, matching the baker's
/// "nothing to bake" sentinel.
#[allow(clippy::too_many_arguments)]
pub fn pack_and_write_portals_with_billboard_scatter(
    output: &Path,
    geo_result: &GeometryResult,
    texture_cache_keys: &HashMap<String, [u8; 32]>,
    leaves: &BspLeavesSection,
    tree: &BspTree,
    portals: &PortalsSection,
    exterior_leaves: &HashSet<usize>,
    bvh: &BvhSection,
    bvh_chunk_ranges: &[(u32, u32)],
    alpha_lights: &AlphaLightsSection,
    light_influence: &LightInfluenceSection,
    sh_volume: &OctahedralShVolumeSection,
    direct_sh_volume: Option<&DirectShVolumeSection>,
    entity_shadow_lights: Option<&EntityShadowLightsSection>,
    direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
    lightmap: &LightmapSection,
    chunk_light_list: &ChunkLightListSection,
    animated_light_chunks: Option<&AnimatedLightChunksSection>,
    animated_light_weight_maps: Option<&AnimatedLightWeightMapsSection>,
    light_tags: Option<&LightTagsSection>,
    delta_sh_volumes: Option<&DeltaShVolumesSection>,
    data_script: Option<&DataScriptSection>,
    map_entities: Option<&MapEntitySection>,
    fog_volumes: &FogVolumesSection,
    fog_cell_masks: Option<&FogCellMasksSection>,
    sdf_atlas: Option<&SdfAtlasSection>,
    navmesh: Option<&NavMeshSection>,
    kinematic_geometry: Option<&KinematicGeometrySection>,
    trigger_volumes: Option<&TriggerVolumesSection>,
    cell_draw_index_section: Option<&CellDrawIndexSection>,
    cell_visibility_section: Option<&CellVisibilitySection>,
    animated_direct_sh_delta_volumes: Option<&AnimatedDirectShDeltaVolumesSection>,
    billboard_direct_scatter_volume: Option<&BillboardDirectScatterVolumeSection>,
    animated_billboard_direct_scatter_delta_volumes: Option<
        &AnimatedBillboardDirectScatterDeltaVolumesSection,
    >,
) -> anyhow::Result<()> {
    // This standalone helper has no parsed map, so it writes the always-present
    // environment section with no volumes at the default level gravity.
    let environment_volumes = EnvironmentVolumesSection::default();
    // Nor a material stage: no texture is known to have an `_e` map, so every
    // texture packs no glow.
    let emissive = EmissiveSection::dark(geo_result.texture_names.names.len());
    // Nor a class pass: every texture is opaque.
    let surface_classes = SurfaceClassSection::opaque(geo_result.texture_names.names.len());
    pack_and_write_portals_with_billboard_scatter_finalized(
        output,
        geo_result,
        texture_cache_keys,
        leaves,
        tree,
        portals,
        exterior_leaves,
        bvh,
        bvh_chunk_ranges,
        alpha_lights,
        light_influence,
        sh_volume,
        // No bake here, so no tiles: id 59 rides id 34 header-only.
        &ProbeDepthTilesSection::default(),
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
        &emissive,
        None,
        &surface_classes,
        None,
        sdf_atlas,
        navmesh,
        kinematic_geometry,
        trigger_volumes,
        &environment_volumes,
        &TeleportersSection::default(),
        &GhostLinksSection::default(),
        &SeamsSection::default(),
        &[],
        &[],
        None,
        None,
        None,
        None,
        cell_draw_index_section,
        cell_visibility_section,
        None,
        animated_direct_sh_delta_volumes,
        billboard_direct_scatter_volume,
        animated_billboard_direct_scatter_delta_volumes,
        None,
        BlockCodec::default(),
        // No id 50 here, so the bodies are always written; the flag is moot.
        false,
        // No seam window to price.
        None,
        &PackWork {
            cache: None,
            governor: &crate::governor::Governor::new(1, false),
        },
    )
    .map(|_| ())
}
