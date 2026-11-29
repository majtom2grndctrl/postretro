// Pack and write: serialize sections to .prl binary, validate via read-back.
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::Vec3;
use postretro_level_format::SectionId;
use postretro_level_format::alpha_lights::{
    ALPHA_LIGHT_LEAF_UNASSIGNED, AlphaFalloffModel, AlphaLightRecord, AlphaLightType,
    AlphaLightsSection, AlphaShadowType,
};
use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::{
    AnimatedBillboardDirectScatterDeltaVolumesSection,
    MAX_ANIMATED_BILLBOARD_DIRECT_SCATTER_SECTION_BYTES,
};
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
use postretro_level_format::bsp::BspLeavesSection;
use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cell_draw_index::CellDrawIndexSection;
use postretro_level_format::cell_locator::{
    CellLocatorChild, CellLocatorNodeRecord, CellLocatorSection,
};
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cell_visibility::CellVisibilitySection;
use postretro_level_format::cells::{
    CELL_FLAG_DRAWABLE, CELL_FLAG_EXTERIOR, CELL_FLAG_SOLID, CellRecord, CellsSection,
};
use postretro_level_format::chunk_light_list::ChunkLightListSection;
use postretro_level_format::cluster_directory::{
    CLUSTER_DIRECTORY_CONTAINER_VERSION, ClusterDirectoryValidationInputs,
};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::delta_sh_volumes::{AFFINITY_FACTOR, DeltaShVolumesSection};
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::emissive::EmissiveSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::fog_cell_masks::FogCellMasksSection;
use postretro_level_format::fog_volumes::{FogVolumeRecord, FogVolumesSection};
use postretro_level_format::ghost_links::GhostLinksSection;
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::light_influence::{InfluenceRecord, LightInfluenceSection};
use postretro_level_format::light_tags::LightTagsSection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::map_entity::{MapEntityRecord, MapEntitySection};
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::navmesh::NavMeshSection;
use postretro_level_format::portals::{PortalRecord, PortalsSection};
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::push_forces::PushForcesSection;
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_level_format::sdf_atlas::SdfAtlasSection;
use postretro_level_format::seams::SeamsSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;
use postretro_level_format::teleporters::TeleportersSection;
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
use postretro_level_format::trigger_volumes::TriggerVolumesSection;
#[cfg(test)]
use postretro_level_format::{read_container, read_section_data};
use std::path::Path;

use std::collections::{HashMap, HashSet};

use crate::geometry::GeometryResult;
use crate::light_namespaces::AlphaLightsNs;
use crate::map_data::{FalloffModel, LightType, ShadowType};
use crate::partition::{BspChild, BspTree, find_leaf_for_point};
use crate::portals::Portal;

// PRL table and NavMesh body versions are independent domains.
const NAVMESH_CONTAINER_VERSION: u16 = 1;

#[path = "pack_sections.rs"]
mod pack_sections;

pub(crate) use pack_sections::bvh_with_chunk_ranges;

mod finalized_sections;
#[cfg(test)]
pub(crate) use finalized_sections::direct_sh_delta_has_valid_csr_shape;
#[cfg(test)]
use finalized_sections::scatter_section_fits_pack_cap_with_limit;
pub(crate) use finalized_sections::{
    FinalizedShEmissionView, FinalizedShPack, FinalizedShPackSources,
};

#[path = "pack/cluster_sh_payloads.rs"]
mod cluster_sh_payloads;
pub(crate) use finalized_sections::{
    direct_sh_delta_covers_selection, direct_sh_delta_is_usable_for_selection,
};

mod spatial;
pub use spatial::{encode_cell_locator, encode_cells, encode_portals};

#[path = "pack_output.rs"]
mod pack_output;

pub(crate) use pack_output::PrlFootprint;
#[cfg(test)]
use pack_output::write_and_validate_sections;
use pack_output::{
    BoundReports, PlannedSection, report_section_footprint,
    write_and_validate_sections_with_cluster_directory_validation,
};

#[path = "pack/section_plan.rs"]
mod section_plan;

use section_plan::{FinalizedSectionPlanInputs, build_finalized_section_plan};

mod bound_report;
mod lightmap_pool_bound;
mod sh_mandatory_bound;
use lightmap_pool_bound::{LightmapPoolBoundInputs, resolve_lightmap_pool_bound};
pub(crate) use lightmap_pool_bound::{all_resident_layers, pool_demand};
use sh_mandatory_bound::{ShMandatoryBoundInputs, resolve_sh_mandatory_bound};

/// Convert translated map lights into an `AlphaLightsSection` for the format
/// crate. Strips animation curves; the direct lighting path uses the static
/// base properties only.
pub fn encode_alpha_lights(lights: &AlphaLightsNs<'_>, tree: &BspTree) -> AlphaLightsSection {
    let records: Vec<AlphaLightRecord> = lights
        .entries()
        .iter()
        .map(|entry| {
            let src_index = entry.source_index;
            let l = entry.light;
            let light_type = match l.light_type {
                LightType::Point => AlphaLightType::Point,
                LightType::Spot => AlphaLightType::Spot,
                LightType::Directional => AlphaLightType::Directional,
                LightType::Area => AlphaLightType::Area,
            };
            let falloff_model = match l.falloff_model {
                FalloffModel::Linear => AlphaFalloffModel::Linear,
                FalloffModel::InverseDistance => AlphaFalloffModel::InverseDistance,
                FalloffModel::InverseSquared => AlphaFalloffModel::InverseSquared,
            };

            let leaf_index = if tree.leaves.is_empty() {
                ALPHA_LIGHT_LEAF_UNASSIGNED
            } else {
                let idx = find_leaf_for_point(tree, l.origin);
                if tree.leaves[idx].is_solid && l.light_type == LightType::Area {
                    // An area light's centroid may sit inside a pillar its
                    // faces wrap. Only promotion reads the leaf at runtime,
                    // and an area light never promotes.
                    ALPHA_LIGHT_LEAF_UNASSIGNED
                } else if tree.leaves[idx].is_solid {
                    log::warn!(
                        "[Compiler] AlphaLights: light {src_index} at origin ({:.3}, {:.3}, {:.3}) is inside a solid leaf; marking unassigned",
                        l.origin.x,
                        l.origin.y,
                        l.origin.z,
                    );
                    ALPHA_LIGHT_LEAF_UNASSIGNED
                } else {
                    idx as u32
                }
            };

            AlphaLightRecord {
                origin: [l.origin.x, l.origin.y, l.origin.z],
                light_type,
                intensity: l.intensity,
                color: l.color,
                falloff_model,
                falloff_range: l.falloff_range,
                cone_angle_inner: l.cone_angle_inner.unwrap_or(0.0),
                cone_angle_outer: l.cone_angle_outer.unwrap_or(0.0),
                cone_direction: l.cone_direction.unwrap_or([0.0, 0.0, 0.0]),
                is_dynamic: l.is_dynamic,
                casts_entity_shadows: l.casts_entity_shadows,
                leaf_index,
                shadow_type: match l.shadow_type {
                    ShadowType::StaticLightMap => AlphaShadowType::StaticLightMap,
                    ShadowType::Sdf => AlphaShadowType::Sdf,
                },
            }
        })
        .collect();

    AlphaLightsSection { lights: records }
}

/// Encode per-light script tags, aligned with the AlphaLights record order.
/// Returns `None` when no light in the AlphaLights namespace carries a tag —
/// the caller omits the section entirely in that case so tag-less maps add
/// zero bytes.
pub fn encode_light_tags(lights: &AlphaLightsNs<'_>) -> Option<LightTagsSection> {
    if lights.entries().iter().all(|e| e.light.tags.is_empty()) {
        return None;
    }
    let tags = lights
        .entries()
        .iter()
        .map(|e| e.light.tags.join(" "))
        .collect();
    Some(LightTagsSection { tags })
}

/// Derive influence records from the AlphaLights namespace. Iteration order
/// matches AlphaLights — record `i` here corresponds to light `i` there.
pub fn encode_light_influence(lights: &AlphaLightsNs<'_>) -> LightInfluenceSection {
    let records = lights
        .entries()
        .iter()
        .map(|e| {
            let l = e.light;
            let (center, radius) = match l.light_type {
                LightType::Directional => ([0.0f32, 0.0, 0.0], f32::MAX),
                LightType::Point | LightType::Spot => {
                    let cx = l.origin.x as f32;
                    let cy = l.origin.y as f32;
                    let cz = l.origin.z as f32;
                    ([cx, cy, cz], l.falloff_range)
                }
                LightType::Area => {
                    let (center, radius) = l.reach_sphere();
                    (center.as_vec3().to_array(), radius as f32)
                }
            };
            InfluenceRecord { center, radius }
        })
        .collect();

    LightInfluenceSection { records }
}

/// Encode the collected non-light, non-worldspawn map entities into a
/// `MapEntitySection` for the runtime classname dispatch. Returns `None` when
/// the map carries no such entities — the caller omits the section so empty
/// maps add zero bytes.
///
/// Origin is narrowed from `f64` (compiler precision) to `f32` (engine /
/// runtime precision) at this boundary; angles are already engine-convention
/// `f32` from the format adapter.
pub fn encode_map_entities(
    entities: &[crate::map_data::MapEntityRecord],
) -> Option<MapEntitySection> {
    if entities.is_empty() {
        return None;
    }
    let entries = entities
        .iter()
        .map(|e| MapEntityRecord {
            classname: e.classname.clone(),
            origin: [e.origin.x as f32, e.origin.y as f32, e.origin.z as f32],
            angles: e.angles,
            key_values: e.key_values.clone(),
            tags: e.tags.clone(),
        })
        .collect();
    Some(MapEntitySection { entries })
}

/// Encode the resolved fog volume entities and the worldspawn
/// `fog_pixel_scale` into a `FogVolumesSection`. Always produces a section so
/// the pixel scale is honoured at runtime, even when the map carries no fog
/// brushes.
pub fn encode_fog_volumes(
    fog_volumes: &[crate::map_data::MapFogVolume],
    fog_pixel_scale: u32,
) -> FogVolumesSection {
    let volumes = fog_volumes
        .iter()
        .map(|v| {
            // Bake derived AABB metrics at compile time so the raymarch shader
            // can skip recomputing them per ray step. `half_ext` is clamped
            // away from zero to avoid infinities for degenerate volumes.
            let min = Vec3::from(v.min);
            let max = Vec3::from(v.max);
            let center = (min + max) * 0.5;
            let half_ext = ((max - min) * 0.5).max(Vec3::splat(1.0e-6));
            let inv_half_ext = Vec3::ONE / half_ext;
            // Semantic point entities (fog_lamp sphere, fog_tube capsule) have
            // no planes and use `radial_falloff` for their fade shape. For a
            // sphere (isotropic AABB), normalise by the sphere radius so
            // `radial_t == 1` at the actual sphere surface and the shader's
            // `pow(1 - radial_t, radial_falloff)` reaches 0 exactly there.
            // Using the AABB half-diagonal (= R*sqrt(3) for a sphere) would
            // push the zero-density point to the AABB corners, leaving visible
            // density at the sphere boundary and making the volume look boxy.
            // For anisotropic volumes (fog_tube) keep the half-diagonal as
            // before; improving capsule shaping requires a proper capsule SDF
            // and is left for a future pass.
            let is_sphere_semantic = v.planes.is_empty()
                && (half_ext.x - half_ext.y).abs() < 1.0e-3
                && (half_ext.y - half_ext.z).abs() < 1.0e-3;
            let half_diag = if is_sphere_semantic {
                half_ext.x
            } else {
                half_ext.length()
            };
            // Typed bool in IR → float discriminant at write time: radial-fade
            // producers (plane-bounded `fog_volume`, `fog_lamp`, `fog_tube`) → 0.0;
            // axis-aligned `fog_volume` (ellipsoid path) → 1.0.
            let shape_mode = if v.is_ellipsoid { 1.0 } else { 0.0 };

            FogVolumeRecord {
                min: v.min,
                density: v.density,
                max: v.max,
                edge_softness: v.edge_softness,
                glow: v.glow,
                radial_falloff: v.radial_falloff,
                center: center.to_array(),
                inv_half_ext: inv_half_ext.to_array(),
                half_diag,
                shape_mode,
                tint: v.tint,
                saturation: v.saturation,
                min_brightness: v.min_brightness,
                light_range: v.light_range,
                anisotropy: v.anisotropy,
                ambient_scatter: v.ambient_scatter,
                plane_count: v.planes.len() as u32,
                planes: v.planes.clone(),
                tags: v.tags.clone(),
            }
        })
        .collect();
    FogVolumesSection {
        pixel_scale: fog_pixel_scale,
        volumes,
    }
}

/// Build a `DataScriptSection` from already-compiled bytes and the resolved
/// source path. The compiler reads the source, runs `scripts-build` for `.ts`
/// inputs (or passes Luau through unchanged), then hands the result here for
/// embedding in the PRL.
pub fn encode_data_script(compiled_bytes: Vec<u8>, source_path: String) -> DataScriptSection {
    DataScriptSection {
        compiled_bytes,
        source_path,
    }
}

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
        sdf_atlas,
        navmesh,
        kinematic_geometry,
        trigger_volumes,
        &environment_volumes,
        &TeleportersSection::default(),
        &GhostLinksSection::default(),
        &SeamsSection::default(),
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
    )
    .map(|_| ())
}

/// Pack and publish the PRL; the payload footprint of the sections written.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_and_write_portals_with_billboard_scatter_finalized(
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
    // ProbeDepthTiles (id 59), written with id 34; header only for no tiles.
    probe_depth_tiles: &ProbeDepthTilesSection,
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
    // Emissive (id 60), written for every map.
    emissive: &EmissiveSection,
    // AreaGlow (id 62); written only when the map has an area light.
    area_glow: Option<&postretro_level_format::area_glow::AreaGlowSection>,
    sdf_atlas: Option<&SdfAtlasSection>,
    navmesh: Option<&NavMeshSection>,
    kinematic_geometry: Option<&KinematicGeometrySection>,
    trigger_volumes: Option<&TriggerVolumesSection>,
    environment_volumes: &EnvironmentVolumesSection,
    teleporters: &TeleportersSection,
    // GhostLinks (id 56); written only when non-empty.
    ghost_links: &GhostLinksSection,
    // Seams (id 61); written only when non-empty.
    seams: &SeamsSection,
    // MoverProbeChannel (id 57), or `None` when no mover changes the probe
    // data.
    mover_probe_channel: Option<&MoverProbeChannelSection>,
    // PushForces (id 53), or `None` when every force is 1.
    push_forces: Option<&PushForcesSection>,
    // ReflectionProbes (id 54), or `None` when no probe was kept.
    reflection_probes: Option<&ReflectionProbesSection>,
    // CellDrawIndex (id 37), or `None` for zero-leaf maps. Emission is
    // independent of portal presence.
    cell_draw_index_section: Option<&CellDrawIndexSection>,
    // CellVisibility (id 46). The section stays optional for old PRLs; current
    // compiler output always provides it.
    cell_visibility_section: Option<&CellVisibilitySection>,
    // CellResidencySet (id 51); `None` when the level has no usable portals.
    cell_residency_set_section: Option<&CellResidencySetSection>,
    animated_direct_sh_delta_volumes: Option<&AnimatedDirectShDeltaVolumesSection>,
    billboard_direct_scatter_volume: Option<&BillboardDirectScatterVolumeSection>,
    animated_billboard_direct_scatter_delta_volumes: Option<
        &AnimatedBillboardDirectScatterDeltaVolumesSection,
    >,
    prebuilt_cluster: Option<(
        FinalizedShPack<'_>,
        &crate::cluster_directory_bake::ClusterDirectoryBake,
    )>,
    // How ids 50 and 51 store their bytes (`--section-codec`).
    section_codec: BlockCodec,
    // `--whole-load-sh`: write the bodies of ids 27/34/35/41/45 even though
    // id 50 carries their payload. Without id 50 they are always written.
    whole_load_sh: bool,
) -> anyhow::Result<PrlFootprint> {
    let texture_cache_keys_section = TextureCacheKeysSection {
        keys: geo_result
            .texture_names
            .names
            .iter()
            .map(|name| texture_cache_keys.get(name).copied().unwrap_or([0u8; 32]))
            .collect(),
    };
    let cells_section = encode_cells(leaves, portals, exterior_leaves)?;
    let locator_section = encode_cell_locator(tree)?;
    let bvh_section = bvh_with_chunk_ranges(bvh, bvh_chunk_ranges);
    anyhow::ensure!(
        bvh.leaves.is_empty() || cell_draw_index_section.is_some(),
        "CellDrawIndex section is required when Bvh contains {} leaf/leaves",
        bvh.leaves.len()
    );
    anyhow::ensure!(
        !bvh.leaves.is_empty() || cell_draw_index_section.is_none(),
        "CellDrawIndex section must be omitted when Bvh has no leaves"
    );
    let finalized_sh = match prebuilt_cluster {
        Some((pack, _)) => pack.emission,
        None => FinalizedShEmissionView::new(
            sh_volume,
            direct_sh_volume,
            delta_sh_volumes,
            entity_shadow_lights,
            direct_sh_delta_volumes,
            animated_direct_sh_delta_volumes,
            billboard_direct_scatter_volume,
            animated_billboard_direct_scatter_delta_volumes,
            mover_probe_channel,
        )?,
    };
    // Keep the pre-BC6H packed sources borrowed through descriptor planning and
    // staged emission. Id 50 gathers and independently re-encodes its isolated
    // cells from these sources; the established legacy bodies still use only
    // `finalized_sh` below.
    let finalized_sh_sources = prebuilt_cluster.map(|(pack, _)| pack.sources);
    let direct_sh_volume = finalized_sh.direct;
    let delta_sh_volumes = finalized_sh.delta;
    let entity_shadow_lights = finalized_sh.shadow_selection;
    let direct_sh_delta_volumes = finalized_sh.direct_delta;
    let animated_direct_sh_delta_volumes = finalized_sh.animated_direct_delta;
    let billboard_direct_scatter_volume = finalized_sh.billboard;
    let animated_billboard_direct_scatter_delta_volumes = finalized_sh.animated_billboard_delta;
    let owned_cluster_bake;
    // The standalone pack helper has no parsed MapData or generated portal
    // geometry. Its historical/default path must therefore remain explicitly
    // no-hint; the production pipeline resolves authored hints before it calls
    // this packer with a prebuilt directory.
    let empty_streaming_hints = crate::streaming_hints::ResolvedStreamingHints::default();
    let cluster_bake = match prebuilt_cluster {
        Some((_, bake)) => bake,
        None => {
            owned_cluster_bake = crate::cluster_directory_bake::bake_cluster_directory(
                &cells_section,
                portals,
                &bvh_section,
                &locator_section,
                finalized_sh,
                &empty_streaming_hints,
            )?;
            &owned_cluster_bake
        }
    };
    let cluster_payload = match finalized_sh_sources {
        Some(sources) => Some(cluster_sh_payloads::build_cluster_payload_spool(
            output,
            &cluster_bake.directory,
            finalized_sh,
            sources,
            section_codec,
        )?),
        // The legacy public pack helper has no borrowed pre-BC6H source to
        // gather from. It remains behavior-compatible; the production pipeline
        // always supplies the finalized pack and therefore emits id 50.
        None => None,
    };
    let sh_bound = resolve_sh_mandatory_bound(ShMandatoryBoundInputs {
        directory: &cluster_bake.directory,
        cells: &cells_section,
        residency: cell_residency_set_section,
        emission: finalized_sh,
        demand: cluster_payload
            .as_ref()
            .map(cluster_sh_payloads::ClusterPayloadSpool::storage_demand),
    })?;
    let lightmap_pool = resolve_lightmap_pool_bound(LightmapPoolBoundInputs {
        lightmap,
        shadowmask: shadowmask_atlas,
        cells: &cells_section,
        directory: &cluster_bake.directory,
        residency: cell_residency_set_section,
    })?;
    log::info!(
        "[Compiler] SH cluster directory: {} clusters, {} ranges, {} active affinity cells, {} covering references, max {} adaptive nodes visited/cluster, {} bytes, <= {} bytes construction metadata, {:.3} ms",
        cluster_bake.stats.cluster_count,
        cluster_bake.stats.range_count,
        cluster_bake.stats.active_affinity_cells,
        cluster_bake.stats.covering_references,
        cluster_bake.stats.maximum_visited_nodes_per_cluster,
        cluster_bake.stats.directory_bytes,
        cluster_bake.stats.construction_metadata_bytes,
        cluster_bake.stats.elapsed.as_secs_f64() * 1000.0,
    );
    let sections = build_finalized_section_plan(FinalizedSectionPlanInputs {
        geo_result,
        texture_cache_keys: &texture_cache_keys_section,
        cells: &cells_section,
        locator: &locator_section,
        portals,
        chunk_light_list,
        bvh: &bvh_section,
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
        sdf_atlas,
        navmesh,
        kinematic_geometry,
        trigger_volumes,
        environment_volumes,
        teleporters,
        ghost_links,
        seams,
        mover_probe_channel,
        push_forces,
        reflection_probes,
        cell_draw_index: cell_draw_index_section,
        cell_visibility: cell_visibility_section,
        cell_residency_set: cell_residency_set_section,
        section_codec,
        cluster_directory: &cluster_bake.directory,
        sh_mandatory_bound: sh_bound.entries,
        lightmap_pool_bound: lightmap_pool.section,
        cluster_payload,
        whole_load_sh,
    })?;
    let descriptors: Vec<_> = sections
        .iter()
        .map(|section| section.descriptor.clone())
        .collect();
    let footprint = report_section_footprint(
        &descriptors,
        BoundReports {
            sh_mandatory: sh_bound.report,
            lightmap_pool: lightmap_pool.report,
        },
    );
    let largest_payload_bytes = footprint
        .sections
        .iter()
        .map(|section| section.payload_bytes)
        .max()
        .unwrap_or(0);
    write_and_validate_sections_with_cluster_directory_validation(
        output,
        sections,
        Some(ClusterDirectoryValidationInputs {
            cells: &cells_section,
            portals,
            bvh: &bvh_section,
            cell_locator: &locator_section,
            sh: finalized_sh.inventory(),
        }),
    )?;

    for section in &footprint.sections {
        match section.section_name {
            Some(section_name) => log::info!(
                "[Compiler] PRL section footprint: id {} ({section_name:?}), {} payload bytes",
                section.section_id,
                section.payload_bytes,
            ),
            None => log::info!(
                "[Compiler] PRL section footprint: id {}, {} payload bytes",
                section.section_id,
                section.payload_bytes,
            ),
        }
    }
    log::info!(
        "[Compiler] Serialize footprint: {} sections, {} payload bytes, {largest_payload_bytes} byte largest payload; header and section-table bytes excluded; writes materialize one payload at a time",
        footprint.sections.len(),
        footprint.payload_bytes,
    );

    Ok(footprint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::bsp::BspLeafRecord;
    use postretro_level_format::bvh::{BVH_NODE_FLAG_LEAF, BvhLeaf, BvhNode as FlatBvhNode};
    use postretro_level_format::cell_draw_index::{CellDrawIndexSection, Span};
    use postretro_level_format::cell_visibility::CellVisibilitySection;
    use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
    use postretro_level_format::texture_names::TextureNamesSection;
    use std::io::Cursor;

    fn sample_geo_result() -> GeometryResult {
        GeometryResult {
            geometry: GeometrySection {
                vertices: vec![
                    Vertex::new(
                        [1.0, 2.0, 3.0],
                        [0.25, 0.75],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                    Vertex::new(
                        [4.0, 5.0, 6.0],
                        [0.5, 0.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                    Vertex::new(
                        [7.0, 8.0, 9.0],
                        [1.0, 1.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                ],
                indices: vec![0, 1, 2],
                faces: vec![FaceMeta {
                    leaf_index: 0,
                    texture_index: 0,
                }],
            },
            texture_names: TextureNamesSection {
                names: vec!["test_texture".to_string()],
            },
            face_index_ranges: vec![crate::geometry::FaceIndexRange {
                index_offset: 0,
                index_count: 3,
            }],
            face_ids: Vec::new(),
        }
    }

    fn empty_geo_result() -> GeometryResult {
        GeometryResult {
            geometry: GeometrySection {
                vertices: Vec::new(),
                indices: Vec::new(),
                faces: Vec::new(),
            },
            texture_names: TextureNamesSection { names: Vec::new() },
            face_index_ranges: Vec::new(),
            face_ids: Vec::new(),
        }
    }

    fn sample_leaves() -> BspLeavesSection {
        BspLeavesSection {
            leaves: vec![
                BspLeafRecord {
                    face_start: 0,
                    face_count: 1,
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [32.0, 64.0, 64.0],
                    is_solid: 0,
                },
                BspLeafRecord {
                    face_start: 0,
                    face_count: 0,
                    bounds_min: [32.0, 0.0, 0.0],
                    bounds_max: [64.0, 64.0, 64.0],
                    is_solid: 1,
                },
            ],
        }
    }

    fn empty_draw_leaves() -> BspLeavesSection {
        let mut leaves = sample_leaves();
        leaves.leaves[0].face_count = 0;
        leaves
    }

    fn sample_tree() -> BspTree {
        BspTree {
            nodes: vec![crate::partition::BspNode {
                plane_normal: glam::DVec3::X,
                plane_distance: 32.0,
                front: crate::partition::BspChild::Leaf(0),
                back: crate::partition::BspChild::Leaf(1),
                parent: None,
            }],
            leaves: vec![
                crate::partition::BspLeaf {
                    face_indices: vec![0],
                    bounds: crate::partition::Aabb {
                        min: glam::DVec3::new(0.0, 0.0, 0.0),
                        max: glam::DVec3::new(32.0, 64.0, 64.0),
                    },
                    is_solid: false,
                    defining_planes: Vec::new(),
                },
                crate::partition::BspLeaf {
                    face_indices: Vec::new(),
                    bounds: crate::partition::Aabb {
                        min: glam::DVec3::new(32.0, 0.0, 0.0),
                        max: glam::DVec3::new(64.0, 64.0, 64.0),
                    },
                    is_solid: true,
                    defining_planes: Vec::new(),
                },
            ],
        }
    }

    fn sample_bvh() -> BvhSection {
        BvhSection {
            nodes: vec![FlatBvhNode {
                aabb_min: [0.0, 0.0, 0.0],
                skip_index: 1,
                aabb_max: [1.0, 1.0, 1.0],
                left_child_or_leaf_index: 0,
                flags: BVH_NODE_FLAG_LEAF,
                _padding: 0,
            }],
            leaves: vec![BvhLeaf {
                aabb_min: [0.0, 0.0, 0.0],
                material_bucket_id: 0,
                aabb_max: [1.0, 1.0, 1.0],
                index_offset: 0,
                index_count: 3,
                cell_id: 0,
                chunk_range_start: 0,
                chunk_range_count: 0,
            }],
            root_node_index: 0,
        }
    }

    fn empty_bvh() -> BvhSection {
        BvhSection {
            nodes: Vec::new(),
            leaves: Vec::new(),
            root_node_index: 0,
        }
    }

    fn sample_cell_draw_index_section() -> CellDrawIndexSection {
        CellDrawIndexSection {
            cell_count: 2,
            span_count: 1,
            cell_span_offset: vec![0, 1, 1],
            spans: vec![Span {
                leaf_start: 0,
                leaf_count: 1,
            }],
        }
    }

    fn minimal_kinematic_geometry_section() -> KinematicGeometrySection {
        use postretro_level_format::kinematic_geometry::{
            KINEMATIC_GEOMETRY_VERSION, KinematicMoverRecord, KinematicWaypointRecord,
        };

        let geometry = sample_geo_result().geometry;
        KinematicGeometrySection {
            version: KINEMATIC_GEOMETRY_VERSION,
            movers: vec![KinematicMoverRecord {
                mover_id: 0,
                name: "lift_a".to_string(),
                tags: vec!["platform".to_string()],
                origin: [0.0, 0.0, 0.0],
                path: "wp_a".to_string(),
                speed: 1.0,
                wait_ms: 0.0,
                move_mode: 0,
                start_on_spawn: true,
                vertices: geometry.vertices,
                indices: geometry.indices,
                face_meta: geometry.faces,
                spin_axis: [0.0; 3],
                spin_speed_deg_s: 0.0,
                spin_accel_deg_s2: 0.0,
                carry_yaw: false,
                block_policy: "displace".to_string(),
                crush_damage: 0.0,
                crush_interval_ms: 0.0,
                auto_close_ms: None,
                open_event: None,
                close_event: None,
                blocked_event: None,
                crush_event: None,
                sealed_portal_ids: Vec::new(),
                carried_lights: Vec::new(),
                open_sound: None,
                close_sound: None,
                blocked_sound: None,
                crush_sound: None,
                crush_damage_type: None,
            }],
            waypoints: vec![
                KinematicWaypointRecord {
                    name: "wp_a".to_string(),
                    next: "wp_b".to_string(),
                    origin: [0.0, 0.0, 0.0],
                },
                KinematicWaypointRecord {
                    name: "wp_b".to_string(),
                    next: String::new(),
                    origin: [0.0, 1.0, 0.0],
                },
            ],
        }
    }

    fn empty_alpha_lights() -> AlphaLightsSection {
        AlphaLightsSection::default()
    }

    fn empty_light_influence() -> LightInfluenceSection {
        LightInfluenceSection::default()
    }

    fn empty_sh_volume() -> OctahedralShVolumeSection {
        use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;

        OctahedralShVolumeSection {
            grid_origin: [0.0, 0.0, 0.0],
            cell_size: [1.0, 1.0, 1.0],
            grid_dimensions: [0, 0, 0],
            probe_stride: postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions: [0, 0],
            layer_count: 0,
            tiles_per_layer: 0,
            atlas_tiles_per_row: 0,
            probes: Vec::new(),
            irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
            compact_atlas: Vec::new(),
            animation_descriptors: Vec::new(),
            slot_for_map_light: Vec::new(),
        }
    }

    fn minimal_direct_sh_volume() -> DirectShVolumeSection {
        use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
        use postretro_level_format::octahedral::{
            DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
            irradiance_atlas_array_layout,
        };

        let grid = [1, 1, 1];
        let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
        let atlas_layout = irradiance_atlas_array_layout(grid, tile_dimension, 8192).unwrap();
        let atlas_dimensions = [atlas_layout.atlas_width, atlas_layout.atlas_height];
        let padded_w = atlas_dimensions[0].div_ceil(4) * 4;
        let padded_h = atlas_dimensions[1].div_ceil(4) * 4;
        let atlas_len =
            atlas_layout.layer_count as usize * (padded_w / 4 * padded_h / 4) as usize * 16;

        DirectShVolumeSection {
            grid_origin: [0.0, 0.0, 0.0],
            cell_size: [1.0, 1.0, 1.0],
            grid_dimensions: grid,
            tile_dimension,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions,
            layer_count: atlas_layout.layer_count,
            tiles_per_layer: atlas_layout.tiles_per_layer,
            atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
            irradiance_format: IRRADIANCE_FORMAT_BC6H,
            atlas: vec![0; atlas_len],
        }
    }

    fn minimal_sh_volume() -> OctahedralShVolumeSection {
        use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
        use postretro_level_format::octahedral::{
            DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
            irradiance_atlas_array_layout,
        };
        use postretro_level_format::sh_volume::{AnimationDescriptor, OctahedralShProbe};

        let grid = [1, 1, 1];
        let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
        let atlas_layout = irradiance_atlas_array_layout(grid, tile_dimension, 8192).unwrap();
        let atlas_dimensions = [atlas_layout.atlas_width, atlas_layout.atlas_height];
        let padded_w = atlas_dimensions[0].div_ceil(4) * 4;
        let padded_h = atlas_dimensions[1].div_ceil(4) * 4;
        let atlas_len =
            atlas_layout.layer_count as usize * (padded_w / 4 * padded_h / 4) as usize * 16;
        OctahedralShVolumeSection {
            grid_origin: [0.0; 3],
            cell_size: [1.0; 3],
            grid_dimensions: grid,
            probe_stride: postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions,
            layer_count: atlas_layout.layer_count,
            tiles_per_layer: atlas_layout.tiles_per_layer,
            atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
            probes: vec![OctahedralShProbe {
                validity: 1,
                ..OctahedralShProbe::default()
            }],
            irradiance_format: IRRADIANCE_FORMAT_BC6H,
            compact_atlas: vec![0; atlas_len],
            animation_descriptors: vec![AnimationDescriptor::default()],
            slot_for_map_light: Vec::new(),
        }
    }

    fn minimal_direct_sh_delta_volumes() -> DirectShDeltaVolumesSection {
        use postretro_level_format::delta_sh_volumes::{
            AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE, PROBES_PER_CELL,
        };
        use postretro_level_format::octahedral::{
            DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
        };

        DirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [1, 1, 1],
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            valid_probe_masks: vec![u64::MAX],
            cell_levels: vec![0u8; 1],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: vec![0; PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE],
        }
    }

    /// One affinity cell, one light, every probe valid: a nonempty body for the
    /// id 27 and id 45 body checks.
    fn one_cell_animated_delta() -> AnimatedDirectShDeltaVolumesSection {
        use postretro_level_format::delta_sh_volumes::{
            DEFAULT_DELTA_PROBE_F16_STRIDE, PROBES_PER_CELL,
        };

        AnimatedDirectShDeltaVolumesSection {
            affinity_dims: [1, 1, 1],
            animation_descriptor_indices: vec![0],
            valid_probe_masks: vec![u64::MAX],
            cell_levels: vec![0u8; 1],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_subblocks: vec![0; PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE],
            ..minimal_animated_direct_sh_delta_volumes()
        }
    }

    fn one_cell_delta() -> DeltaShVolumesSection {
        let animated = one_cell_animated_delta();
        DeltaShVolumesSection {
            affinity_factor: animated.affinity_factor,
            affinity_dims: animated.affinity_dims,
            tile_dimension: animated.tile_dimension,
            tile_border: animated.tile_border,
            animation_descriptor_indices: animated.animation_descriptor_indices,
            valid_probe_masks: animated.valid_probe_masks,
            cell_levels: animated.cell_levels,
            affinity_offsets: animated.affinity_offsets,
            affinity_lights: animated.affinity_lights,
            delta_subblocks: animated.delta_subblocks,
        }
    }

    fn minimal_animated_direct_sh_delta_volumes() -> AnimatedDirectShDeltaVolumesSection {
        AnimatedDirectShDeltaVolumesSection {
            affinity_factor: AFFINITY_FACTOR,
            affinity_dims: [0, 0, 0],
            tile_dimension: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_BORDER,
            animation_descriptor_indices: Vec::new(),
            valid_probe_masks: Vec::new(),
            cell_levels: Vec::new(),
            affinity_offsets: vec![0],
            affinity_lights: Vec::new(),
            delta_subblocks: Vec::new(),
        }
    }

    #[test]
    fn direct_delta_csr_shape_uses_the_per_cell_valid_probe_masks() {
        use postretro_level_format::delta_sh_volumes::DEFAULT_DELTA_PROBE_F16_STRIDE;

        let mut section = minimal_direct_sh_delta_volumes();
        section.affinity_dims = [2, 1, 1];
        section.valid_probe_masks = vec![(1u64 << 1) | (1u64 << 63), 0];
        section.cell_levels = vec![0u8; 2];
        section.affinity_offsets = vec![0, 1, 2];
        section.affinity_lights = vec![0, 0];
        section.delta_subblocks = vec![0; 2 * DEFAULT_DELTA_PROBE_F16_STRIDE];

        assert!(direct_sh_delta_has_valid_csr_shape(&section));

        section.delta_subblocks.push(0);
        assert!(
            !direct_sh_delta_has_valid_csr_shape(&section),
            "the pack guard must reject a dense-64 payload when the descriptor stores only two tiles"
        );
    }

    #[test]
    fn scatter_pack_guard_withholds_encoded_section_above_cap() {
        let section = AnimatedBillboardDirectScatterDeltaVolumesSection {
            animation_descriptor_indices: vec![0],
            affinity_factor: 4,
            affinity_dims: [1, 1, 1],
            affinity_offsets: vec![0, 1],
            affinity_lights: vec![0],
            delta_rgba: vec![0; 64 * 4],
        };
        let encoded_bytes = section.encoded_len().expect("fixture encoded size");

        assert!(scatter_section_fits_pack_cap_with_limit(
            &section,
            encoded_bytes,
        ));
        assert!(!scatter_section_fits_pack_cap_with_limit(
            &section,
            encoded_bytes - 1,
        ));
    }

    fn placeholder_lightmap() -> LightmapSection {
        LightmapSection::empty(2)
    }

    /// `extents.len()` BC6H blocks at the given extents, direction scale 2.
    fn lightmap_with_blocks(extents: &[(u16, u16)]) -> LightmapSection {
        use postretro_level_format::lightmap::LightmapBlock;
        let mut section = LightmapSection::empty(2);
        let header = section.header();
        section.blocks = extents
            .iter()
            .enumerate()
            .map(|(cell, &(w, h))| LightmapBlock {
                codec: postretro_level_format::coded_plane::BlockCodec::Raw,
                cell_id: cell as u32,
                width: w,
                height: h,
                irradiance: vec![0; header.irradiance_len(w.into(), h.into()).unwrap() as usize],
                direction: vec![0; header.direction_len(w.into(), h.into()).unwrap() as usize],
            })
            .collect();
        section
    }

    /// Fully visible groups for each of `lightmap`'s blocks, and one unowned
    /// entry per face of [`sample_geo_result`], the geometry every shadowmask
    /// pack fixture writes beside it.
    fn shadowmask_for(lightmap: &LightmapSection) -> ShadowmaskAtlasSection {
        ShadowmaskAtlasSection::whole_block(
            vec![
                postretro_level_format::shadowmask_atlas::NO_FACE_OWNERS;
                sample_geo_result().geometry.faces.len()
            ],
            lightmap
                .blocks
                .iter()
                .map(|block| {
                    let len = postretro_level_format::shadowmask_atlas::group_plane_len(
                        block.width.into(),
                        block.height.into(),
                    )
                    .unwrap() as usize;
                    [vec![255; len], vec![255; len]]
                })
                .collect(),
            lightmap.blocks.iter().map(|b| (b.width, b.height)),
        )
    }

    fn minimal_shadowmask_atlas() -> ShadowmaskAtlasSection {
        shadowmask_for(&lightmap_with_blocks(&[(4, 4)]))
    }

    fn placeholder_chunk_light_list() -> ChunkLightListSection {
        ChunkLightListSection::placeholder()
    }

    // Regression: changing the NavMesh body epoch accidentally changed the PRL table epoch.
    #[test]
    fn packed_navmesh_keeps_container_version_one_and_body_at_current_version() {
        let navmesh = NavMeshSection {
            version: postretro_level_format::navmesh::NAVMESH_VERSION,
            origin: [0.0, 0.0, 0.0],
            cell_size: 0.25,
            dim_x: 1,
            dim_z: 1,
            agent_radius: 0.4,
            agent_height: 1.8,
            step_height: 0.5,
            max_slope_deg: 45.0,
            regions: vec![postretro_level_format::navmesh::NavRegion {
                x0: 0,
                z0: 0,
                x1: 1,
                z1: 1,
                floor_y_min: 0.0,
                floor_y_max: 0.0,
            }],
            portals: Vec::new(),
            gates: Vec::new(),
            links: Vec::new(),
        };
        let sections = vec![postretro_level_format::SectionBlob {
            section_id: SectionId::NavMesh as u32,
            version: NAVMESH_CONTAINER_VERSION,
            data: navmesh.to_bytes(),
        }];

        let mut prl_bytes = Vec::new();
        postretro_level_format::write_prl(&mut prl_bytes, &sections)
            .expect("navmesh PRL should serialize");

        let mut cursor = Cursor::new(&prl_bytes);
        let meta = read_container(&mut cursor).expect("navmesh PRL table should decode");
        let entry = meta
            .find_section(SectionId::NavMesh as u32)
            .expect("navmesh table entry should exist");
        assert_eq!(entry.version, 1, "E10 must not change the PRL table epoch");

        let body = read_section_data(&mut cursor, &meta, SectionId::NavMesh as u32)
            .expect("navmesh body should be readable")
            .expect("navmesh body should exist");
        let decoded = NavMeshSection::from_bytes(&body).expect("navmesh body should decode");
        assert_eq!(
            decoded.version,
            postretro_level_format::navmesh::NAVMESH_VERSION,
            "the body carries its own version, apart from the table epoch"
        );
    }

    #[test]
    fn encode_cells_preserves_leaf_ids_and_derives_sorted_unique_portal_refs() {
        let leaves = BspLeavesSection {
            leaves: vec![
                BspLeafRecord {
                    face_start: 5,
                    face_count: 2,
                    bounds_min: [0.0, 0.0, 0.0],
                    bounds_max: [1.0, 1.0, 1.0],
                    is_solid: 0,
                },
                BspLeafRecord {
                    face_start: 0,
                    face_count: 0,
                    bounds_min: [1.0, 0.0, 0.0],
                    bounds_max: [2.0, 1.0, 1.0],
                    is_solid: 0,
                },
                BspLeafRecord {
                    face_start: 99,
                    face_count: 0,
                    bounds_min: [2.0, 0.0, 0.0],
                    bounds_max: [3.0, 1.0, 1.0],
                    is_solid: 0,
                },
                BspLeafRecord {
                    face_start: 42,
                    face_count: 0,
                    bounds_min: [3.0, 0.0, 0.0],
                    bounds_max: [4.0, 1.0, 1.0],
                    is_solid: 1,
                },
            ],
        };
        let portals = PortalsSection {
            vertices: Vec::new(),
            portals: vec![
                PortalRecord {
                    vertex_start: 0,
                    vertex_count: 0,
                    front_leaf: 0,
                    back_leaf: 1,
                },
                PortalRecord {
                    vertex_start: 0,
                    vertex_count: 0,
                    front_leaf: 1,
                    back_leaf: 2,
                },
                PortalRecord {
                    vertex_start: 0,
                    vertex_count: 0,
                    front_leaf: 1,
                    back_leaf: 1,
                },
            ],
        };
        let exterior = HashSet::from([2usize]);

        let section = encode_cells(&leaves, &portals, &exterior).unwrap();

        assert_eq!(section.cells.len(), 4);
        assert_eq!(section.cells[0].flags, CELL_FLAG_DRAWABLE);
        assert_eq!(section.cells[0].face_start, 5);
        assert_eq!(section.cells[1].flags, 0, "empty interior is not exterior");
        assert_eq!(section.cells[2].flags, CELL_FLAG_EXTERIOR);
        assert_eq!(section.cells[2].face_start, 0);
        assert_eq!(section.cells[3].flags, CELL_FLAG_SOLID);
        assert_eq!(section.cells[3].face_start, 0);

        let cell_1_refs = &section.portal_refs[section.cells[1].portal_ref_start as usize
            ..(section.cells[1].portal_ref_start + section.cells[1].portal_ref_count) as usize];
        assert_eq!(cell_1_refs, &[0, 1, 2]);
    }

    #[test]
    fn pack_write_portals_produces_valid_prl_file() {
        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let output = dir.join("test_pack_portals.prl");

        let geo_result = sample_geo_result();
        let leaves = sample_leaves();
        let portals = PortalsSection {
            vertices: vec![[32.0, 0.0, 0.0], [32.0, 64.0, 0.0], [32.0, 64.0, 64.0]],
            portals: vec![PortalRecord {
                vertex_start: 0,
                vertex_count: 3,
                front_leaf: 0,
                back_leaf: 1,
            }],
        };
        let bvh = sample_bvh();

        let alpha_lights = empty_alpha_lights();
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        let animated_direct_sh_delta_volumes = minimal_animated_direct_sh_delta_volumes();
        let cell_visibility_section = CellVisibilitySection {
            cell_count: 2,
            component_ids: vec![0, 0],
            coupled_pairs: vec![],
        };
        pack_and_write_portals(
            &output,
            &geo_result,
            &texture_cache_keys,
            &leaves,
            &sample_tree(),
            &portals,
            &HashSet::new(),
            &bvh,
            &[],
            &alpha_lights,
            &empty_light_influence(),
            &empty_sh_volume(),
            None,
            None,
            None,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            Some(&sample_cell_draw_index_section()),
            Some(&cell_visibility_section),
            Some(&animated_direct_sh_delta_volumes),
        )
        .expect("pack_and_write_portals should succeed");

        let data = std::fs::read(&output).expect("should read output file");
        assert_eq!(&data[0..4], b"PRL\0");

        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        // Baseline modern sections plus CellVisibility, section 45,
        // always-emitted FogVolumes, EnvironmentVolumes and Emissive, the
        // required CellDrawIndex, and ProbeDepthTiles beside id 34.
        assert_eq!(meta.header.section_count, 20);
        assert!(
            meta.find_section(SectionId::EnvironmentVolumes as u32)
                .is_some()
        );
        assert!(meta.find_section(SectionId::Emissive as u32).is_some());
        assert!(
            meta.find_section(SectionId::ClusterDirectory as u32)
                .is_some()
        );

        assert!(meta.find_section(SectionId::Geometry as u32).is_some());
        assert!(meta.find_section(SectionId::TextureNames as u32).is_some());
        assert!(
            meta.find_section(SectionId::TextureCacheKeys as u32)
                .is_some()
        );
        assert!(meta.find_section(SectionId::BspNodes as u32).is_none());
        assert!(meta.find_section(SectionId::BspLeaves as u32).is_none());
        assert!(meta.find_section(SectionId::Cells as u32).is_some());
        assert!(meta.find_section(SectionId::CellLocator as u32).is_some());
        assert!(meta.find_section(SectionId::Portals as u32).is_some());
        assert!(meta.find_section(SectionId::Bvh as u32).is_some());
        assert!(meta.find_section(SectionId::CellDrawIndex as u32).is_some());
        assert!(
            meta.find_section(SectionId::CellVisibility as u32)
                .is_some()
        );
        assert!(meta.find_section(SectionId::AlphaLights as u32).is_some());
        assert!(
            meta.find_section(SectionId::LightInfluence as u32)
                .is_some()
        );
        assert!(
            meta.find_section(SectionId::OctahedralShVolume as u32)
                .is_some()
        );
        assert!(meta.find_section(SectionId::Lightmap as u32).is_some());
        assert!(
            meta.find_section(SectionId::AnimatedDirectShDeltaVolumes as u32)
                .is_some(),
            "the baked animated direct delta must reach PRL serialization"
        );
        assert!(
            meta.find_section(SectionId::DirectShVolume as u32)
                .is_none(),
            "the section-45-only path must not require a static direct-SH base"
        );

        let _ = std::fs::remove_file(&output);
    }

    #[test]
    fn pack_write_emits_kinematic_geometry_section_when_present() {
        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let output = dir.join("test_pack_kinematic_geometry.prl");

        let geo_result = sample_geo_result();
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        let kinematic = minimal_kinematic_geometry_section();
        pack_and_write_portals(
            &output,
            &geo_result,
            &texture_cache_keys,
            &sample_leaves(),
            &sample_tree(),
            &PortalsSection {
                vertices: vec![],
                portals: vec![],
            },
            &HashSet::new(),
            &sample_bvh(),
            &[],
            &empty_alpha_lights(),
            &empty_light_influence(),
            &empty_sh_volume(),
            None,
            None,
            None,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            Some(&kinematic),
            None,
            Some(&sample_cell_draw_index_section()),
            None,
            None,
        )
        .expect("pack should succeed");

        let data = std::fs::read(&output).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::KinematicGeometry as u32)
                .is_some()
        );

        let _ = std::fs::remove_file(&output);
    }

    #[test]
    fn pack_write_emits_entity_shadow_lights_only_with_direct_sh_and_usable_deltas() {
        fn write_with(
            output: &Path,
            direct_sh_volume: Option<&DirectShVolumeSection>,
            entity_shadow_lights: Option<&EntityShadowLightsSection>,
            direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
        ) {
            let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
            pack_and_write_portals(
                output,
                &sample_geo_result(),
                &texture_cache_keys,
                &sample_leaves(),
                &sample_tree(),
                &PortalsSection {
                    vertices: vec![],
                    portals: vec![],
                },
                &HashSet::new(),
                &sample_bvh(),
                &[],
                &empty_alpha_lights(),
                &empty_light_influence(),
                &minimal_sh_volume(),
                direct_sh_volume,
                entity_shadow_lights,
                direct_sh_delta_volumes,
                None,
                &placeholder_lightmap(),
                &placeholder_chunk_light_list(),
                None,
                None,
                None,
                None,
                None,
                None,
                &FogVolumesSection::default(),
                None,
                None,
                None,
                None,
                None,
                Some(&sample_cell_draw_index_section()),
                None,
                None,
            )
            .expect("pack should succeed");
        }

        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let direct = minimal_direct_sh_volume();
        let selected = EntityShadowLightsSection {
            light_indices: vec![0],
        };
        let delta = minimal_direct_sh_delta_volumes();

        let output_with_direct = dir.join("test_pack_entity_shadow_with_direct.prl");
        write_with(
            &output_with_direct,
            Some(&direct),
            Some(&selected),
            Some(&delta),
        );
        let data = std::fs::read(&output_with_direct).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::EntityShadowLights as u32)
                .is_some()
        );

        let output_without_delta = dir.join("test_pack_entity_shadow_without_delta.prl");
        write_with(&output_without_delta, Some(&direct), Some(&selected), None);
        let data = std::fs::read(&output_without_delta).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::EntityShadowLights as u32)
                .is_none()
        );

        let output_without_direct = dir.join("test_pack_entity_shadow_without_direct.prl");
        write_with(&output_without_direct, None, Some(&selected), Some(&delta));
        let data = std::fs::read(&output_without_direct).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::EntityShadowLights as u32)
                .is_none()
        );

        let empty_selection = EntityShadowLightsSection {
            light_indices: Vec::new(),
        };
        let output_empty = dir.join("test_pack_entity_shadow_empty_selection.prl");
        write_with(&output_empty, Some(&direct), Some(&empty_selection), None);
        let data = std::fs::read(&output_empty).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::EntityShadowLights as u32)
                .is_none()
        );

        let _ = std::fs::remove_file(&output_with_direct);
        let _ = std::fs::remove_file(&output_without_delta);
        let _ = std::fs::remove_file(&output_without_direct);
        let _ = std::fs::remove_file(&output_empty);
    }

    // The legacy public helper emits no id 50, so nothing but the bodies
    // could load its SH: it writes them whatever the flag would say.
    #[test]
    fn pack_without_id_50_writes_every_sh_body() {
        use postretro_level_format::sh_body::{ShBodyPresence, read_sh_body_presence};

        let output = std::env::temp_dir()
            .join("postretro_test_pack")
            .join("test_pack_without_id_50_writes_sh_bodies.prl");
        let _ = std::fs::create_dir_all(output.parent().unwrap());
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        let direct = minimal_direct_sh_volume();
        let selected = EntityShadowLightsSection {
            light_indices: vec![0],
        };
        let delta = minimal_direct_sh_delta_volumes();
        let animated_delta = one_cell_delta();
        let animated_direct = one_cell_animated_delta();
        pack_and_write_portals(
            &output,
            &sample_geo_result(),
            &texture_cache_keys,
            &sample_leaves(),
            &sample_tree(),
            &PortalsSection {
                vertices: vec![],
                portals: vec![],
            },
            &HashSet::new(),
            &sample_bvh(),
            &[],
            &empty_alpha_lights(),
            &empty_light_influence(),
            &minimal_sh_volume(),
            Some(&direct),
            Some(&selected),
            Some(&delta),
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            Some(&animated_delta),
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            Some(&sample_cell_draw_index_section()),
            None,
            Some(&animated_direct),
        )
        .expect("pack should succeed");

        let data = std::fs::read(&output).expect("should read output file");
        let _ = std::fs::remove_file(&output);
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::ClusterShPayloads as u32)
                .is_none()
        );
        let mut section = |id: SectionId| {
            read_section_data(&mut cursor, &meta, id as u32)
                .expect("section reads")
                .unwrap_or_else(|| panic!("{id:?} is written"))
        };
        let base = section(SectionId::OctahedralShVolume);
        let direct_bytes = section(SectionId::DirectShVolume);
        let delta_bytes = section(SectionId::DirectShDeltaVolumes);
        let id_27 = section(SectionId::DeltaShVolumes);
        let id_45 = section(SectionId::AnimatedDirectShDeltaVolumes);
        for (id, bytes) in [
            (SectionId::OctahedralShVolume, &base),
            (SectionId::DirectShVolume, &direct_bytes),
            (SectionId::DirectShDeltaVolumes, &delta_bytes),
            (SectionId::DeltaShVolumes, &id_27),
            (SectionId::AnimatedDirectShDeltaVolumes, &id_45),
        ] {
            assert_eq!(
                read_sh_body_presence(id, bytes).expect("flag reads"),
                ShBodyPresence::Present,
                "{id:?}"
            );
        }
        assert_eq!(
            OctahedralShVolumeSection::from_bytes(&base)
                .expect("id 34 decodes whole")
                .compact_atlas,
            minimal_sh_volume().compact_atlas
        );
        assert_eq!(
            DirectShVolumeSection::from_bytes(&direct_bytes)
                .expect("id 35 decodes whole")
                .atlas,
            direct.atlas
        );
        assert_eq!(
            DirectShDeltaVolumesSection::from_bytes(&delta_bytes)
                .expect("id 41 decodes whole")
                .delta_subblocks,
            delta.delta_subblocks
        );
        assert_eq!(
            DeltaShVolumesSection::from_bytes(&id_27)
                .expect("id 27 decodes whole")
                .delta_subblocks,
            animated_delta.delta_subblocks
        );
        assert_eq!(
            AnimatedDirectShDeltaVolumesSection::from_bytes(&id_45)
                .expect("id 45 decodes whole")
                .delta_subblocks,
            animated_direct.delta_subblocks
        );
    }

    #[test]
    fn pack_write_emits_direct_sh_delta_only_with_direct_sh_and_selection() {
        fn write_with(
            output: &Path,
            direct_sh_volume: Option<&DirectShVolumeSection>,
            entity_shadow_lights: Option<&EntityShadowLightsSection>,
            direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
        ) {
            let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
            pack_and_write_portals(
                output,
                &sample_geo_result(),
                &texture_cache_keys,
                &sample_leaves(),
                &sample_tree(),
                &PortalsSection {
                    vertices: vec![],
                    portals: vec![],
                },
                &HashSet::new(),
                &sample_bvh(),
                &[],
                &empty_alpha_lights(),
                &empty_light_influence(),
                &minimal_sh_volume(),
                direct_sh_volume,
                entity_shadow_lights,
                direct_sh_delta_volumes,
                None,
                &placeholder_lightmap(),
                &placeholder_chunk_light_list(),
                None,
                None,
                None,
                None,
                None,
                None,
                &FogVolumesSection::default(),
                None,
                None,
                None,
                None,
                None,
                Some(&sample_cell_draw_index_section()),
                None,
                None,
            )
            .expect("pack should succeed");
        }

        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let direct = minimal_direct_sh_volume();
        let selected = EntityShadowLightsSection {
            light_indices: vec![0],
        };
        let delta = minimal_direct_sh_delta_volumes();

        let output_all = dir.join("test_pack_direct_delta_all_inputs.prl");
        write_with(&output_all, Some(&direct), Some(&selected), Some(&delta));
        let data = std::fs::read(&output_all).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::DirectShDeltaVolumes as u32)
                .is_some()
        );

        let output_no_selection = dir.join("test_pack_direct_delta_no_selection.prl");
        write_with(&output_no_selection, Some(&direct), None, Some(&delta));
        let data = std::fs::read(&output_no_selection).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::DirectShDeltaVolumes as u32)
                .is_none()
        );

        let output_no_direct = dir.join("test_pack_direct_delta_no_direct.prl");
        write_with(&output_no_direct, None, Some(&selected), Some(&delta));
        let data = std::fs::read(&output_no_direct).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::DirectShDeltaVolumes as u32)
                .is_none()
        );

        let partial_selection = EntityShadowLightsSection {
            light_indices: vec![0, 1],
        };
        let output_partial = dir.join("test_pack_direct_delta_partial_selection.prl");
        write_with(
            &output_partial,
            Some(&direct),
            Some(&partial_selection),
            Some(&delta),
        );
        let data = std::fs::read(&output_partial).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::DirectShDeltaVolumes as u32)
                .is_none()
        );
        assert!(
            meta.find_section(SectionId::EntityShadowLights as u32)
                .is_none()
        );

        let _ = std::fs::remove_file(&output_all);
        let _ = std::fs::remove_file(&output_no_selection);
        let _ = std::fs::remove_file(&output_no_direct);
        let _ = std::fs::remove_file(&output_partial);
    }

    #[test]
    fn shadowmask_footprint_payload_is_half_the_raw_rgba_arithmetic() {
        let (width, height, block_count) = (64u32, 32u32, 3u32);
        let raw_payload = (width * height * block_count * 4) as usize;
        let lightmap = lightmap_with_blocks(&[(64, 32); 3]);
        let shadowmask = shadowmask_for(&lightmap);
        let blob_bytes: usize = shadowmask
            .blocks
            .iter()
            .map(|[a, b]| a.len() + b.len())
            .sum();
        let header_and_owner_table = shadowmask.byte_len() - blob_bytes;
        let output = std::env::temp_dir().join(format!(
            "postretro_test_pack_shadowmask_footprint_{}.prl",
            std::process::id()
        ));

        let capture = postretro_test_log_capture::LogCapture::start();
        write_pack_with_lightmap_and_shadowmask(
            &output,
            &lightmap,
            Some(&minimal_direct_sh_volume()),
            Some(&EntityShadowLightsSection {
                light_indices: vec![0],
            }),
            Some(&minimal_direct_sh_delta_volumes()),
            Some(&shadowmask),
        );
        let expected_payload = raw_payload / 2;
        assert_eq!(
            expected_payload,
            (2 * width * height * block_count) as usize
        );
        capture.assert_logged_once(
            log::Level::Info,
            &format!(
                "[Compiler] PRL section footprint: id 42 (ShadowmaskAtlas), {} payload bytes",
                header_and_owner_table + expected_payload
            ),
        );
        let _ = std::fs::remove_file(&output);
    }

    fn write_pack_with_shadowmask(
        output: &Path,
        direct_sh_volume: Option<&DirectShVolumeSection>,
        entity_shadow_lights: Option<&EntityShadowLightsSection>,
        direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
        shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
    ) {
        write_pack_with_lightmap_and_shadowmask(
            output,
            &lightmap_with_blocks(&[(4, 4)]),
            direct_sh_volume,
            entity_shadow_lights,
            direct_sh_delta_volumes,
            shadowmask_atlas,
        );
    }

    fn write_pack_with_lightmap_and_shadowmask(
        output: &Path,
        lightmap: &LightmapSection,
        direct_sh_volume: Option<&DirectShVolumeSection>,
        entity_shadow_lights: Option<&EntityShadowLightsSection>,
        direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
        shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
    ) {
        try_pack_with_geometry(
            output,
            &sample_geo_result(),
            lightmap,
            direct_sh_volume,
            entity_shadow_lights,
            direct_sh_delta_volumes,
            shadowmask_atlas,
        )
        .expect("pack should succeed");
    }

    fn try_pack_with_geometry(
        output: &Path,
        geo_result: &GeometryResult,
        lightmap: &LightmapSection,
        direct_sh_volume: Option<&DirectShVolumeSection>,
        entity_shadow_lights: Option<&EntityShadowLightsSection>,
        direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
        shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
    ) -> anyhow::Result<()> {
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        pack_and_write_portals(
            output,
            geo_result,
            &texture_cache_keys,
            &sample_leaves(),
            &sample_tree(),
            &PortalsSection {
                vertices: vec![],
                portals: vec![],
            },
            &HashSet::new(),
            &sample_bvh(),
            &[],
            &empty_alpha_lights(),
            &empty_light_influence(),
            &minimal_sh_volume(),
            direct_sh_volume,
            entity_shadow_lights,
            direct_sh_delta_volumes,
            shadowmask_atlas,
            lightmap,
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            Some(&sample_cell_draw_index_section()),
            None,
            None,
        )
    }

    // The runtime reaches a face's vertices through its one BVH leaf, so a
    // level with id 42 refuses a face with no triangle.
    #[test]
    fn pack_refuses_shadowmask_owners_when_a_face_has_no_triangle() {
        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let mut geo = sample_geo_result();
        geo.face_index_ranges[0].index_count = 0;
        let error = try_pack_with_geometry(
            &dir.join("test_pack_shadowmask_empty_face.prl"),
            &geo,
            &lightmap_with_blocks(&[(4, 4)]),
            None,
            None,
            None,
            Some(&minimal_shadowmask_atlas()),
        )
        .expect_err("a face with no triangle must refuse id 42");
        assert!(error.to_string().contains("but face 0 has none"), "{error}");
    }

    // The loader rejects an owner table whose length differs from id 17's face
    // count or whose entries name no static spec light, so pack refuses to
    // write either.
    #[test]
    fn pack_refuses_an_owner_table_the_loader_would_reject() {
        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let lightmap = lightmap_with_blocks(&[(4, 4)]);
        let pack = |name: &str, shadowmask: &ShadowmaskAtlasSection| {
            try_pack_with_geometry(
                &dir.join(name),
                &sample_geo_result(),
                &lightmap,
                None,
                None,
                None,
                Some(shadowmask),
            )
        };

        let mut extra_entry = shadowmask_for(&lightmap);
        extra_entry
            .owners
            .push(postretro_level_format::shadowmask_atlas::NO_FACE_OWNERS);
        let error = pack("test_pack_shadowmask_owner_count.prl", &extra_entry)
            .expect_err("an owner entry per face, no more, must be enforced");
        assert!(
            error
                .to_string()
                .contains("owner-entry count is 2 but Geometry's face count is 1"),
            "{error}"
        );

        // The fixture's AlphaLights is empty, so no owner index names a light.
        let mut unknown_owner = shadowmask_for(&lightmap);
        unknown_owner.owners[0][0] = 0;
        let error = pack("test_pack_shadowmask_owner_index.prl", &unknown_owner)
            .expect_err("an owner past the static spec-light count must be refused");
        assert!(
            error
                .to_string()
                .contains("ShadowmaskAtlas owner table is invalid"),
            "{error}"
        );
        let _ = std::fs::remove_file(dir.join("test_pack_shadowmask_owner_count.prl"));
        let _ = std::fs::remove_file(dir.join("test_pack_shadowmask_owner_index.prl"));
    }

    // Id 42 carries per-face owners and is written whatever ids 40 and 41 hold.
    #[test]
    fn pack_write_emits_shadowmask_whatever_the_entity_shadow_sections_hold() {
        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let direct = minimal_direct_sh_volume();
        let selected = EntityShadowLightsSection {
            light_indices: vec![0],
        };
        let delta = minimal_direct_sh_delta_volumes();
        let shadowmask = minimal_shadowmask_atlas();

        let output_valid = dir.join("test_pack_shadowmask_valid.prl");
        write_pack_with_shadowmask(
            &output_valid,
            Some(&direct),
            Some(&selected),
            Some(&delta),
            Some(&shadowmask),
        );
        let data = std::fs::read(&output_valid).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::ShadowmaskAtlas as u32)
                .is_some()
        );

        let output_no_delta = dir.join("test_pack_shadowmask_no_delta.prl");
        write_pack_with_shadowmask(
            &output_no_delta,
            Some(&direct),
            None,
            None,
            Some(&shadowmask),
        );
        let data = std::fs::read(&output_no_delta).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::ShadowmaskAtlas as u32)
                .is_some()
        );
        assert!(
            meta.find_section(SectionId::EntityShadowLights as u32)
                .is_none()
        );

        let _ = std::fs::remove_file(&output_valid);
        let _ = std::fs::remove_file(&output_no_delta);
    }

    #[test]
    fn pack_write_omits_entity_shadow_sections_for_malformed_direct_delta_csr() {
        fn write_with_delta(output: &Path, delta: &DirectShDeltaVolumesSection) {
            let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
            let direct = minimal_direct_sh_volume();
            let selected = EntityShadowLightsSection {
                light_indices: vec![0],
            };
            pack_and_write_portals(
                output,
                &sample_geo_result(),
                &texture_cache_keys,
                &sample_leaves(),
                &sample_tree(),
                &PortalsSection {
                    vertices: vec![],
                    portals: vec![],
                },
                &HashSet::new(),
                &sample_bvh(),
                &[],
                &empty_alpha_lights(),
                &empty_light_influence(),
                &minimal_sh_volume(),
                Some(&direct),
                Some(&selected),
                Some(delta),
                None,
                &placeholder_lightmap(),
                &placeholder_chunk_light_list(),
                None,
                None,
                None,
                None,
                None,
                None,
                &FogVolumesSection::default(),
                None,
                None,
                None,
                None,
                None,
                Some(&sample_cell_draw_index_section()),
                None,
                None,
            )
            .expect("pack should succeed");
        }

        fn assert_shadow_sections_omitted(output: &Path) {
            let data = std::fs::read(output).expect("should read output file");
            let mut cursor = Cursor::new(&data);
            let meta = read_container(&mut cursor).expect("should read container");
            assert!(
                meta.find_section(SectionId::EntityShadowLights as u32)
                    .is_none()
            );
            assert!(
                meta.find_section(SectionId::DirectShDeltaVolumes as u32)
                    .is_none()
            );
        }

        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let base_delta = minimal_direct_sh_delta_volumes();

        let cases = [
            ("bad_offset_len", {
                let mut delta = base_delta.clone();
                delta.affinity_offsets = vec![0];
                delta
            }),
            ("bad_first_offset", {
                let mut delta = base_delta.clone();
                delta.affinity_offsets = vec![1, 1];
                delta
            }),
            ("bad_trailing_offset", {
                let mut delta = base_delta.clone();
                delta.affinity_offsets = vec![0, 2];
                delta
            }),
            ("bad_subblock_len", {
                let mut delta = base_delta.clone();
                delta.delta_subblocks.pop();
                delta
            }),
        ];

        for (name, delta) in cases {
            let output = dir.join(format!("test_pack_direct_delta_{name}.prl"));
            write_with_delta(&output, &delta);
            assert_shadow_sections_omitted(&output);
            let _ = std::fs::remove_file(&output);
        }
    }

    #[test]
    fn pack_write_rejects_missing_cell_draw_index_for_non_empty_bvh() {
        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let output = dir.join("test_pack_missing_cell_draw_index.prl");

        let geo_result = sample_geo_result();
        let leaves = sample_leaves();
        let portals = PortalsSection {
            vertices: vec![],
            portals: vec![],
        };
        let bvh = sample_bvh();
        let alpha_lights = empty_alpha_lights();
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();

        let result = pack_and_write_portals(
            &output,
            &geo_result,
            &texture_cache_keys,
            &leaves,
            &sample_tree(),
            &portals,
            &HashSet::new(),
            &bvh,
            &[],
            &alpha_lights,
            &empty_light_influence(),
            &empty_sh_volume(),
            None,
            None,
            None,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let msg = result.expect_err("non-empty BVH without CellDrawIndex must fail");
        assert!(
            msg.to_string()
                .contains("CellDrawIndex section is required"),
            "got: {msg}"
        );
        let _ = std::fs::remove_file(&output);
    }

    #[test]
    fn pack_write_allows_empty_bvh_without_cell_draw_index() {
        let dir = std::env::temp_dir().join("postretro_test_pack");
        let _ = std::fs::create_dir_all(&dir);
        let output = dir.join("test_pack_empty_bvh_no_cell_draw_index.prl");

        let geo_result = empty_geo_result();
        let leaves = empty_draw_leaves();
        let portals = PortalsSection {
            vertices: vec![],
            portals: vec![],
        };
        let bvh = empty_bvh();
        let alpha_lights = empty_alpha_lights();
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();

        pack_and_write_portals(
            &output,
            &geo_result,
            &texture_cache_keys,
            &leaves,
            &sample_tree(),
            &portals,
            &HashSet::new(),
            &bvh,
            &[],
            &alpha_lights,
            &empty_light_influence(),
            &empty_sh_volume(),
            None,
            None,
            None,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("empty BVH may omit CellDrawIndex");

        let data = std::fs::read(&output).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(meta.find_section(SectionId::Bvh as u32).is_some());
        assert!(meta.find_section(SectionId::CellDrawIndex as u32).is_none());
        let _ = std::fs::remove_file(&output);
    }

    #[test]
    fn pack_write_rejects_nonexistent_directory() {
        let output = Path::new("/nonexistent/deeply/nested/dir/test.prl");
        let geo_result = sample_geo_result();
        let leaves = sample_leaves();
        let portals = PortalsSection {
            vertices: vec![],
            portals: vec![],
        };
        let bvh = sample_bvh();
        let alpha_lights = empty_alpha_lights();
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();

        let result = pack_and_write_portals(
            output,
            &geo_result,
            &texture_cache_keys,
            &leaves,
            &sample_tree(),
            &portals,
            &HashSet::new(),
            &bvh,
            &[],
            &alpha_lights,
            &empty_light_influence(),
            &empty_sh_volume(),
            None,
            None,
            None,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            Some(&sample_cell_draw_index_section()),
            None,
            None,
        );
        assert!(result.is_err());
        let msg = result.unwrap_err().to_string();
        assert!(
            msg.contains("output directory does not exist"),
            "expected directory error, got: {msg}"
        );
    }

    #[test]
    fn full_pipeline_portal_mode_produces_valid_prl() {
        let map_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root")
            .join("content/dev/maps/campaign-test.map");

        let map_data =
            crate::parse::parse_map_file(&map_path, crate::map_format::MapFormat::IdTech2)
                .expect("campaign-test.map should parse");
        // The production partition: runtime cells and the portals between them.
        let shipped = crate::pipeline::runtime_cells::ShippedCells::build(
            &map_data.brush_volumes,
            &map_data.kinematic_movers,
        )
        .expect("occluder partition should succeed");
        let result = &shipped.partition.result;
        let cell_tree = &shipped.runtime.cells.tree;
        let exterior = &shipped.runtime.cells.exterior_cells;
        let generated_portals = &shipped.runtime.portals;

        let geo_result = crate::geometry::extract_geometry(&result.faces, cell_tree, exterior);
        let vis_result = crate::visibility::encode_vis(cell_tree, exterior);

        let (bvh, primitives, bvh_section) =
            crate::bvh_build::build_bvh(&geo_result).expect("bvh build should succeed");

        let static_lights =
            crate::light_namespaces::StaticBakedLights::from_lights(&map_data.lights);
        let animated_lights =
            crate::light_namespaces::AnimatedBakedLights::from_lights(&map_data.lights);
        let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&map_data.lights);
        let sh_inputs = crate::sh_bake::ShBakeCtx {
            bounce_materials: None,
            bvh: &bvh,
            primitives: &primitives,
            geometry: &geo_result,
            tree: cell_tree,
            exterior_leaves: exterior,
            static_lights: &static_lights,
            animated_lights: &animated_lights,
            total_light_count: map_data.lights.len(),
        };
        let sh_volume = crate::sh_bake::bake_sh_volume(
            &sh_inputs,
            &crate::sh_bake::ShConfig { probe_spacing: 4.0 },
        );

        let portals_section = encode_portals(generated_portals).unwrap();

        let dir = std::env::temp_dir().join("postretro_test_pipeline");
        let _ = std::fs::create_dir_all(&dir);
        let output = dir.join("test_pipeline_portals.prl");

        let alpha_lights = encode_alpha_lights(&alpha_ns, cell_tree);
        let light_influence = encode_light_influence(&alpha_ns);
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        let cell_draw_index_section = crate::cell_draw_index_bake::bake_cell_draw_index(
            &bvh_section.leaves,
            &vis_result.leaves_section.leaves,
        );
        pack_and_write_portals(
            &output,
            &geo_result,
            &texture_cache_keys,
            &vis_result.leaves_section,
            cell_tree,
            &portals_section,
            exterior,
            &bvh_section,
            &[],
            &alpha_lights,
            &light_influence,
            &sh_volume,
            None,
            None,
            None,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            cell_draw_index_section.as_ref(),
            None,
            None,
        )
        .expect("full pipeline portal pack should succeed");

        let data = std::fs::read(&output).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");

        // Baseline modern sections plus always-emitted FogVolumes,
        // EnvironmentVolumes and Emissive, required CellDrawIndex, and
        // ProbeDepthTiles beside id 34.
        assert_eq!(meta.header.section_count, 18);
        assert!(
            meta.find_section(SectionId::EnvironmentVolumes as u32)
                .is_some()
        );
        assert!(
            meta.find_section(SectionId::ClusterDirectory as u32)
                .is_some()
        );
        assert!(meta.find_section(SectionId::Geometry as u32).is_some());
        assert!(meta.find_section(SectionId::TextureNames as u32).is_some());
        assert!(
            meta.find_section(SectionId::TextureCacheKeys as u32)
                .is_some()
        );
        assert!(meta.find_section(SectionId::Portals as u32).is_some());
        assert!(meta.find_section(SectionId::Bvh as u32).is_some());
        assert!(meta.find_section(SectionId::CellDrawIndex as u32).is_some());
        assert!(meta.find_section(SectionId::AlphaLights as u32).is_some());
        assert!(
            meta.find_section(SectionId::LightInfluence as u32)
                .is_some()
        );
        assert!(
            meta.find_section(SectionId::OctahedralShVolume as u32)
                .is_some()
        );
        assert!(meta.find_section(SectionId::Lightmap as u32).is_some());
        assert!(meta.find_section(SectionId::BspNodes as u32).is_none());
        assert!(meta.find_section(SectionId::BspLeaves as u32).is_none());
        assert!(meta.find_section(SectionId::Cells as u32).is_some());
        assert!(meta.find_section(SectionId::CellLocator as u32).is_some());
        assert!(meta.find_section(SectionId::FogVolumes as u32).is_some());

        let _ = std::fs::remove_file(&output);
    }

    // Regression: the closet fixture's compiler-generated portal ids were never
    // exercised across PRL packing and runtime loading, so portal-order drift
    // could silently make a closed door block the wrong portal. Built on the
    // production partition, whose door splitters bound the doorway in the
    // occluder tier: the closet's walls stay exempt.
    #[test]
    fn closet_reveal_compiler_loader_portal_ids_block_and_restore_interior() {
        use glam::Vec3;
        use postretro_visibility::VisibleCells;

        let map_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|path| path.parent())
            .expect("workspace root")
            .join("content/dev/maps/closet-reveal.map");
        let map_data =
            crate::parse::parse_map_file(&map_path, crate::map_format::MapFormat::IdTech2)
                .expect("closet-reveal.map should parse");
        // The production partition: occluder tier, door splitters and the
        // runtime cells and portals every later stage reads.
        let shipped = crate::pipeline::runtime_cells::ShippedCells::build(
            &map_data.brush_volumes,
            &map_data.kinematic_movers,
        )
        .expect("occluder partition should succeed");
        let result = &shipped.partition.result;
        let cell_tree = &shipped.runtime.cells.tree;
        let exterior = &shipped.runtime.cells.exterior_cells;
        let generated_portals = &shipped.runtime.portals;
        let vis_result = crate::visibility::encode_vis(cell_tree, exterior);
        let mut geo_result = crate::geometry::extract_geometry(&result.faces, cell_tree, exterior);
        let kinematic_geometry = crate::kinematic_geometry::encode_kinematic_geometry_section(
            &map_data.kinematic_movers,
            &map_data.kinematic_waypoints,
            &[],
            generated_portals,
            &mut geo_result.texture_names,
        )
        .expect("closet fixture should emit kinematic geometry");
        let (_, _, bvh_section) =
            crate::bvh_build::build_bvh(&geo_result).expect("BVH build should succeed");
        let cell_draw_index_section = crate::cell_draw_index_bake::bake_cell_draw_index(
            &bvh_section.leaves,
            &vis_result.leaves_section.leaves,
        );
        let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&map_data.lights);
        let alpha_lights = encode_alpha_lights(&alpha_ns, cell_tree);
        let light_influence = encode_light_influence(&alpha_ns);
        let map_entities = encode_map_entities(&map_data.map_entities);
        let portals = encode_portals(generated_portals).unwrap();
        let texture_cache_keys = HashMap::new();

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should follow Unix epoch")
            .as_nanos();
        let output = std::env::temp_dir().join(format!(
            "postretro-closet-reveal-{}-{unique}.prl",
            std::process::id()
        ));
        // Lighting is unrelated to this seam. Existing valid placeholders keep
        // the regression on the production geometry/portal/pack/load path
        // without turning it into a cold-bake test.
        pack_and_write_portals(
            &output,
            &geo_result,
            &texture_cache_keys,
            &vis_result.leaves_section,
            cell_tree,
            &portals,
            exterior,
            &bvh_section,
            &[],
            &alpha_lights,
            &light_influence,
            &empty_sh_volume(),
            None,
            None,
            None,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            map_entities.as_ref(),
            &FogVolumesSection::default(),
            None,
            None,
            None,
            Some(&kinematic_geometry),
            None,
            cell_draw_index_section.as_ref(),
            None,
            None,
        )
        .expect("closet fixture should pack into a loader-valid PRL");

        let world = postretro_level_loader::load_prl(
            output
                .to_str()
                .expect("temporary PRL path should be valid UTF-8"),
        )
        .expect("production loader should read the compiled closet PRL");
        std::fs::remove_file(&output).expect("temporary closet PRL should be removable");

        let mover = world
            .kinematic_geometry
            .movers
            .iter()
            .find(|mover| mover.name == "closet_door")
            .expect("loaded closet door mover");
        assert!(
            !mover.sealed_portal_ids.is_empty(),
            "the production compiler must associate the closed closet door with a portal"
        );
        assert!(
            mover
                .sealed_portal_ids
                .iter()
                .all(|&portal_id| (portal_id as usize) < world.portals.len()),
            "every loaded association must index the loaded portal array"
        );

        // The camera stands at eye height over the spawn: the spawn origin
        // lies on the floor plane, which the tree may file with the floor.
        let player_position = Vec3::from(
            world
                .map_entities
                .iter()
                .find(|entity| entity.classname == "player_spawn")
                .expect("loaded player spawn")
                .origin,
        ) + Vec3::Y * 1.5;
        let closet_position = Vec3::from(
            world
                .map_entities
                .iter()
                .find(|entity| entity.classname == "reference_enemy")
                .expect("loaded closet enemy")
                .origin,
        );
        let player_cell = world.locate_cell(player_position) as u32;
        let closet_cell = world.locate_cell(closet_position) as u32;
        assert_ne!(
            player_cell, closet_cell,
            "fixture must straddle the closet door"
        );

        let view_direction = (closet_position - player_position).normalize();
        let view = glam::camera::rh::view::look_at_mat4(
            player_position,
            player_position + view_direction,
            Vec3::Y,
        );
        let view_proj = glam::camera::rh::proj::directx::perspective(
            std::f32::consts::FRAC_PI_2,
            1.0,
            0.01,
            100.0,
        ) * view;
        let visible_ids = |blocked_portals: &[bool]| {
            let (result, _) = postretro_visibility::determine_visible_cells(
                player_position,
                view_proj,
                &world,
                blocked_portals,
                false,
                &mut postretro_visibility::PortalWalkScratch::new(),
                postretro_visibility::TimingGate::OFF,
            );
            match result.visible_cells {
                VisibleCells::Culled(ids) => ids,
                VisibleCells::DrawAll => panic!("closet fixture must use portal visibility"),
            }
        };

        let open_visible = visible_ids(&[]);
        assert!(
            open_visible.contains(&closet_cell),
            "the loaded closet interior must be visible through the unblocked portal"
        );

        let mut blocked_portals = vec![false; world.portals.len()];
        for &portal_id in &mover.sealed_portal_ids {
            blocked_portals[portal_id as usize] = true;
        }
        let closed_visible = visible_ids(&blocked_portals);
        assert!(
            closed_visible.contains(&player_cell),
            "blocking the closet door must retain the camera cell"
        );
        assert!(
            !closed_visible.contains(&closet_cell),
            "blocking compiler-associated portal ids must hide the loaded closet interior"
        );
    }

    /// A curated set of small fixture maps must compile end-to-end and emit an
    /// SH volume section. The bake uses a coarse spacing (4 m) to keep test
    /// time bounded — the probe count is a design parameter, not what this test
    /// is exercising.
    ///
    /// This is a fixture smoke test, not full-map coverage. The large perf/stress
    /// maps (`stress-warren*`, `campaign-test`, `occlusion-test`) are deliberately
    /// absent: they stress the runtime, and baking them here costs minutes
    /// without adding SH-bake coverage these small maps don't already give.
    #[test]
    fn small_fixture_maps_compile_with_sh_section() {
        // Small fixtures that exercise the SH bake quickly. Add new small maps
        // here as needed; do NOT add perf/stress maps — their bake time would
        // dominate this smoke test.
        const FIXTURE_MAPS: &[&str] = &[
            "combat-demo.map",
            "gate-heavily-lit.map",
            "soft_shadow_test.map",
            "anim-demo.map",
            "test_animated_weight_maps_single.map",
            "test_animated_weight_maps_mixed.map",
            "test_animated_weight_maps_cap.map",
            "test_animated_weight_maps_occluded.map",
        ];

        let maps_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root")
            .join("content/dev/maps");

        for map_name in FIXTURE_MAPS {
            let path = maps_dir.join(map_name);
            assert!(
                path.exists(),
                "fixture map {} is missing; update FIXTURE_MAPS",
                path.display()
            );
            let map_data =
                crate::parse::parse_map_file(&path, crate::map_format::MapFormat::IdTech2)
                    .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
            let shipped = crate::pipeline::runtime_cells::ShippedCells::build(
                &map_data.brush_volumes,
                &map_data.kinematic_movers,
            )
            .unwrap_or_else(|e| panic!("failed to partition {}: {e}", path.display()));
            let cell_tree = &shipped.runtime.cells.tree;
            let exterior = &shipped.runtime.cells.exterior_cells;
            let geo_result = crate::geometry::extract_geometry(
                &shipped.partition.result.faces,
                cell_tree,
                exterior,
            );
            let (bvh, primitives, _) = crate::bvh_build::build_bvh(&geo_result)
                .unwrap_or_else(|e| panic!("bvh build failed on {}: {e}", path.display()));

            let static_lights =
                crate::light_namespaces::StaticBakedLights::from_lights(&map_data.lights);
            let animated_lights =
                crate::light_namespaces::AnimatedBakedLights::from_lights(&map_data.lights);
            let sh_inputs = crate::sh_bake::ShBakeCtx {
                bounce_materials: None,
                bvh: &bvh,
                primitives: &primitives,
                geometry: &geo_result,
                tree: cell_tree,
                exterior_leaves: exterior,
                static_lights: &static_lights,
                animated_lights: &animated_lights,
                total_light_count: map_data.lights.len(),
            };
            let section = crate::sh_bake::bake_sh_volume(
                &sh_inputs,
                &crate::sh_bake::ShConfig { probe_spacing: 4.0 },
            );

            // Every real test map has geometry, so the grid must have at
            // least 1 probe along each axis, and the section must round-trip.
            let dims = section.grid_dimensions;
            assert!(
                dims[0] > 0 && dims[1] > 0 && dims[2] > 0,
                "{} produced an empty SH grid",
                path.display()
            );
            let bytes = section.to_bytes();
            let restored =
                postretro_level_format::sh_volume::OctahedralShVolumeSection::from_bytes(&bytes)
                    .unwrap_or_else(|e| {
                        panic!("sh volume round-trip failed for {}: {e}", path.display())
                    });
            assert_eq!(section, restored);
        }
    }

    #[test]
    fn encode_light_influence_derives_correct_bounds() {
        use crate::map_data::{FalloffModel, LightType, MapLight};
        use glam::DVec3;

        let lights = vec![
            MapLight {
                origin: DVec3::new(10.0, 20.0, 30.0),
                carrier: String::new(),
                light_type: LightType::Point,
                intensity: 1.0,
                color: [1.0, 1.0, 1.0],
                falloff_model: FalloffModel::InverseSquared,
                falloff_range: 50.0,
                light_size: 0.0,
                angular_diameter: 0.0,
                cone_angle_inner: None,
                cone_angle_outer: None,
                cone_direction: None,
                animation: None,
                bake_only: false,
                is_dynamic: false,
                casts_entity_shadows: false,
                is_animated: false,
                tags: vec![],
                shadow_type: crate::map_data::ShadowType::StaticLightMap,
                area: None,
            },
            MapLight {
                origin: DVec3::new(-4.0, 1.0, 0.5),
                carrier: String::new(),
                light_type: LightType::Spot,
                intensity: 1.5,
                color: [1.0, 0.8, 0.6],
                falloff_model: FalloffModel::Linear,
                falloff_range: 25.0,
                light_size: 0.0,
                angular_diameter: 0.0,
                cone_angle_inner: Some(0.5),
                cone_angle_outer: Some(0.8),
                cone_direction: Some([0.0, -1.0, 0.0]),
                animation: None,
                bake_only: false,
                is_dynamic: false,
                casts_entity_shadows: false,
                is_animated: false,
                tags: vec![],
                shadow_type: crate::map_data::ShadowType::StaticLightMap,
                area: None,
            },
            MapLight {
                origin: DVec3::new(0.0, 100.0, 0.0),
                carrier: String::new(),
                light_type: LightType::Directional,
                intensity: 0.9,
                color: [0.9, 0.95, 1.0],
                falloff_model: FalloffModel::Linear,
                falloff_range: 0.0,
                light_size: 0.0,
                angular_diameter: 0.0,
                cone_angle_inner: None,
                cone_angle_outer: None,
                cone_direction: Some([0.0, -1.0, 0.0]),
                animation: None,
                bake_only: false,
                is_dynamic: false,
                casts_entity_shadows: false,
                is_animated: false,
                tags: vec![],
                shadow_type: crate::map_data::ShadowType::StaticLightMap,
                area: None,
            },
        ];

        let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&lights);
        let section = encode_light_influence(&alpha_ns);
        assert_eq!(section.records.len(), 3);

        // Point: center = position (f64→f32), radius = falloff_range.
        assert_eq!(section.records[0].center, [10.0, 20.0, 30.0]);
        assert_eq!(section.records[0].radius, 50.0);

        // Spot: same derivation as Point.
        assert_eq!(section.records[1].center, [-4.0, 1.0, 0.5]);
        assert_eq!(section.records[1].radius, 25.0);

        // Directional: center zeroed, radius = f32::MAX sentinel.
        assert_eq!(section.records[2].center, [0.0, 0.0, 0.0]);
        assert_eq!(section.records[2].radius, f32::MAX);
    }

    #[test]
    fn encode_alpha_lights_assigns_leaf_indices_and_flags_solid_leaf_lights() {
        use crate::map_data::{FalloffModel, LightType, MapLight};
        use crate::partition::{Aabb, BspChild, BspLeaf, BspNode, BspTree};
        use glam::DVec3;

        // Trivial tree: split on X = 0; back leaf (0) is empty, front leaf (1)
        // is solid. A light at +X lands in the solid leaf (sentinel); a light
        // at -X lands in the empty leaf (real index).
        let tree = BspTree {
            nodes: vec![BspNode {
                plane_normal: DVec3::X,
                plane_distance: 0.0,
                front: BspChild::Leaf(1),
                back: BspChild::Leaf(0),
                parent: None,
            }],
            leaves: vec![
                BspLeaf {
                    face_indices: vec![],
                    bounds: Aabb::empty(),
                    is_solid: false,
                    defining_planes: Vec::new(),
                },
                BspLeaf {
                    face_indices: vec![],
                    bounds: Aabb::empty(),
                    is_solid: true,
                    defining_planes: Vec::new(),
                },
            ],
        };

        let mk = |origin: DVec3| MapLight {
            origin,
            carrier: String::new(),
            light_type: LightType::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 10.0,
            light_size: 0.0,
            angular_diameter: 0.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            animation: None,
            bake_only: false,
            is_dynamic: false,
            casts_entity_shadows: false,
            is_animated: false,
            tags: vec![],
            shadow_type: crate::map_data::ShadowType::StaticLightMap,
            area: None,
        };

        let lights = vec![
            mk(DVec3::new(-5.0, 0.0, 0.0)),
            mk(DVec3::new(5.0, 0.0, 0.0)),
        ];

        let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&lights);
        let capture = postretro_test_log_capture::LogCapture::start();
        let section = encode_alpha_lights(&alpha_ns, &tree);
        assert_eq!(section.lights.len(), 2);
        assert_eq!(section.lights[0].leaf_index, 0);
        assert_eq!(
            section.lights[1].leaf_index,
            postretro_level_format::alpha_lights::ALPHA_LIGHT_LEAF_UNASSIGNED
        );
        capture.assert_logged_once(
            log::Level::Warn,
            "light 1 at origin (5.000, 0.000, 0.000) is inside a solid leaf",
        );
    }

    // An area light whose centroid sits in solid (inside the pillar its faces
    // wrap) is marked unassigned without a warning; one in open space keeps
    // its leaf. Its record is the v5 area record: type 3, centroid origin,
    // reach as range, InverseSquared, zero cone fields, baked lightmap shadow.
    #[test]
    fn encode_alpha_lights_marks_an_area_light_in_solid_unassigned_silently() {
        use crate::area_light::test_lights::{area_light, ceiling_panel};
        use crate::partition::{Aabb, BspChild, BspLeaf, BspNode, BspTree};
        use glam::DVec3;
        use postretro_level_format::alpha_lights::{
            ALPHA_LIGHT_LEAF_UNASSIGNED, AlphaFalloffModel, AlphaLightType, AlphaShadowType,
        };

        // Split on X = 0: back leaf (0) open, front leaf (1) solid.
        let leaf = |is_solid| BspLeaf {
            face_indices: vec![],
            bounds: Aabb::empty(),
            is_solid,
            defining_planes: Vec::new(),
        };
        let tree = BspTree {
            nodes: vec![BspNode {
                plane_normal: DVec3::X,
                plane_distance: 0.0,
                front: BspChild::Leaf(1),
                back: BspChild::Leaf(0),
                parent: None,
            }],
            leaves: vec![leaf(false), leaf(true)],
        };
        let in_solid = area_light(
            vec![ceiling_panel([4.0, 6.0], [-1.0, 1.0], 2.0)],
            300.0,
            None,
        );
        let in_open = area_light(
            vec![ceiling_panel([-6.0, -4.0], [-1.0, 1.0], 2.0)],
            300.0,
            Some(7.5),
        );
        let lights = vec![in_solid.clone(), in_open];
        let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&lights);

        let capture = postretro_test_log_capture::LogCapture::start();
        let section = encode_alpha_lights(&alpha_ns, &tree);
        capture.assert_not_logged(log::Level::Warn, "inside a solid leaf");

        assert_eq!(section.lights[0].leaf_index, ALPHA_LIGHT_LEAF_UNASSIGNED);
        assert_eq!(section.lights[1].leaf_index, 0);
        let record = &section.lights[0];
        assert_eq!(record.light_type, AlphaLightType::Area);
        assert_eq!(
            record.origin,
            [in_solid.origin.x, in_solid.origin.y, in_solid.origin.z]
        );
        assert_eq!(record.falloff_range, in_solid.falloff_range);
        assert_eq!(record.falloff_model, AlphaFalloffModel::InverseSquared);
        assert_eq!(
            (
                record.cone_angle_inner,
                record.cone_angle_outer,
                record.cone_direction
            ),
            (0.0, 0.0, [0.0; 3])
        );
        assert_eq!(record.shadow_type, AlphaShadowType::StaticLightMap);
        assert!(!record.is_dynamic && !record.casts_entity_shadows);
        assert_eq!(section.lights[1].falloff_range, 7.5);
    }
}
