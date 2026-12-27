// Pack and write: the root of the packing modules. It declares them and
// re-exports what the pipeline calls; each submodule encodes one family of
// sections, plans and writes the .prl, or reports the bounds it prints.
// See: context/lib/build_pipeline.md §PRL Compilation

use postretro_level_format::SectionId;
use postretro_level_format::alpha_lights::AlphaLightsSection;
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
use postretro_level_format::fog_volumes::FogVolumesSection;
use postretro_level_format::ghost_links::GhostLinksSection;
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::level_load_cost::{LevelLoad, LevelModels, MeshLoad};
use postretro_level_format::light_influence::LightInfluenceSection;
use postretro_level_format::light_tags::LightTagsSection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::map_entity::MapEntitySection;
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
use crate::partition::{BspChild, BspTree};
use crate::portals::Portal;
use crate::seam_windows::SeamWindowCells;

// PRL table and NavMesh body versions are independent domains.
const NAVMESH_CONTAINER_VERSION: u16 = 1;

#[path = "pack_sections.rs"]
mod pack_sections;

pub(crate) use pack_sections::bvh_with_chunk_ranges;

mod authored_records;
pub use authored_records::{encode_data_script, encode_fog_volumes, encode_map_entities};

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

mod light_records;
pub use light_records::{encode_alpha_lights, encode_light_influence, encode_light_tags};

mod publish;
pub(crate) use publish::pack_and_write_portals_with_billboard_scatter_finalized;

mod spatial;
pub use spatial::{encode_cell_locator, encode_cells, encode_portals};

mod standalone;
pub use standalone::{pack_and_write_portals, pack_and_write_portals_with_billboard_scatter};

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
mod seam_share;
mod seam_windows;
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
pub(crate) use seam_share::LevelAssetRoots;
use seam_share::{SeamShareInputs, StreamedShPool, resolve_seam_share};
use seam_windows::{SeamWindowsInputs, seam_windows_section};
use sh_mandatory_bound::{ShMandatoryBoundInputs, resolve_sh_mandatory_bound};

#[cfg(test)]
mod tests;
