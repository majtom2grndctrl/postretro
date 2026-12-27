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
use postretro_level_format::assemblies::AssembliesSection;
use postretro_level_format::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
use postretro_level_format::blocking_volumes::{BlockingVolumeRecord, BlockingVolumesSection};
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
use postretro_level_format::surface_class::SurfaceClassSection;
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
pub(crate) use cluster_sh_payloads::ChunkMemoCounts;
use lightmap_pool_bound::{LightmapPoolBoundInputs, resolve_lightmap_pool_bound};

/// What pack's parallel and memoised parts run on: the stage cache, when the
/// build has one (the id-50 chunk memo), and the governor that bounds their
/// workers to `-j`.
#[derive(Clone, Copy)]
pub(crate) struct PackWork<'a> {
    pub(crate) cache: Option<&'a crate::cache::StageCache>,
    pub(crate) governor: &'a crate::governor::Governor,
}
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
        &PackWork {
            cache: None,
            governor: &crate::governor::Governor::new(1, false),
        },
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
    // SurfaceClass (id 64), written for every map.
    surface_classes: &SurfaceClassSection,
    // Sky (id 65); written only when a drawn face shows one.
    sky: Option<&postretro_level_format::sky::SkySection>,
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
    // BlockingVolumes (id 66); written only when non-empty.
    blocking_volumes: &[BlockingVolumeRecord],
    assemblies: Option<&AssembliesSection>,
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
    work: &PackWork<'_>,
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
            work,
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
        governor: work.governor,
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
    let chunk_memo = cluster_payload
        .as_ref()
        .map(cluster_sh_payloads::ClusterPayloadSpool::memo)
        .unwrap_or_default();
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
    let mut footprint = report_section_footprint(
        &descriptors,
        BoundReports {
            sh_mandatory: sh_bound.report,
            lightmap_pool: lightmap_pool.report,
        },
    );
    footprint.chunk_memo = chunk_memo;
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
mod tests;
