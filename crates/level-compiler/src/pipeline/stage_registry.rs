//! Stable stage identities and ordered build-summary descriptors.
//! See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use crate::{map_data, map_needs_sdf_atlas};

/// Stable identity for one ordered compiler stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageId {
    Parsing,
    TextureValidation,
    Partitioning,
    DataScript,
    Visibility,
    Geometry,
    BvhBuild,
    CellVisibility,
    NavMesh,
    Materials,
    ShBake,
    DeltaShBake,
    DirectShBake,
    AnimatedDirectShBake,
    EntityShadowLights,
    DirectShDeltaBake,
    MoverPoseLight,
    BillboardDirectScatterBake,
    ChunkLightList,
    MoverProbeShadows,
    AtlasPreparation,
    CellResidencySet,
    LightmapBake,
    ShadowmaskAtlas,
    AnimatedLightChunks,
    AnimatedWeightMaps,
    MoverAnimatedShadows,
    SdfAtlasBake,
    TextureMips,
    ReflectionProbes,
    ClusterDirectory,
    Packing,
}

/// A stage's stable identity, Build Summary label, and predicted presence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageDescriptor {
    pub id: StageId,
    pub label: &'static str,
    pub predicted_present: bool,
}

impl StageId {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Parsing => "Parsing",
            Self::TextureValidation => "TexValidation",
            Self::Partitioning => "Partitioning",
            Self::DataScript => "DataScript",
            Self::Visibility => "Visibility",
            Self::Geometry => "Geometry",
            Self::BvhBuild => "BVH Build",
            Self::CellVisibility => "Cell Visibility",
            Self::NavMesh => "NavMesh",
            Self::Materials => "Materials",
            Self::ShBake => "SH Bake",
            Self::DeltaShBake => "Delta SH Bake",
            Self::DirectShBake => "Direct SH Bake",
            Self::AnimatedDirectShBake => "Animated Direct SH Bake",
            Self::EntityShadowLights => "EntityShadowLights",
            Self::DirectShDeltaBake => "Direct SH Delta Bake",
            Self::MoverPoseLight => "Mover Pose Light",
            Self::BillboardDirectScatterBake => "Billboard Direct Scatter Bake",
            Self::ChunkLightList => "ChunkLightList",
            Self::MoverProbeShadows => "Mover Probe Shadows",
            Self::AtlasPreparation => "Atlas Preparation",
            Self::CellResidencySet => "Cell Residency Set",
            Self::LightmapBake => "Lightmap Bake",
            Self::ShadowmaskAtlas => "ShadowmaskAtlas",
            Self::AnimatedLightChunks => "AnimLightChunks",
            Self::AnimatedWeightMaps => "AnimWeightMaps",
            Self::MoverAnimatedShadows => "Mover Anim Shadows",
            Self::SdfAtlasBake => "SDF Atlas Bake",
            Self::TextureMips => "TextureMips",
            Self::ReflectionProbes => "Reflection Probes",
            Self::ClusterDirectory => "ClusterDirectory",
            Self::Packing => "Packing",
        }
    }

    pub const fn progress_label(self) -> &'static str {
        match self {
            Self::Parsing => "Parsing map...",
            Self::TextureValidation => "Texture color-space validation...",
            Self::Partitioning => "BSP partitioning...",
            Self::DataScript => "Data script compilation...",
            Self::Visibility => "Visibility computation...",
            Self::Geometry => "Geometry extraction...",
            Self::BvhBuild => "BVH build...",
            Self::CellVisibility => "Cell visibility bake...",
            Self::NavMesh => "NavMesh bake...",
            Self::Materials => "World material bake...",
            Self::ShBake => "SH volume bake...",
            Self::DeltaShBake => "Delta SH volume bake...",
            Self::DirectShBake => "Direct SH volume bake...",
            Self::AnimatedDirectShBake => "Animated direct SH delta bake...",
            Self::EntityShadowLights => "Entity shadow light selection...",
            Self::DirectShDeltaBake => "Direct SH delta volume bake...",
            Self::MoverPoseLight => "Mover pose lighting bake...",
            Self::BillboardDirectScatterBake => "Billboard direct scatter bake...",
            Self::ChunkLightList => "Chunk light list bake...",
            Self::MoverProbeShadows => "Mover probe shadows...",
            Self::AtlasPreparation => "Atlas preparation...",
            Self::CellResidencySet => "Cell residency set bake...",
            Self::LightmapBake => "Lightmap bake...",
            Self::ShadowmaskAtlas => "Shadowmask atlas bake...",
            Self::AnimatedLightChunks => "Animated light chunks...",
            Self::AnimatedWeightMaps => "Animated light weight maps...",
            Self::MoverAnimatedShadows => "Mover animated light shadows...",
            Self::SdfAtlasBake => "SDF atlas bake...",
            Self::TextureMips => "Texture mip bake...",
            Self::ReflectionProbes => "Reflection probe capture...",
            Self::ClusterDirectory => "SH cluster directory...",
            Self::Packing => "Packing and writing...",
        }
    }
}

/// Execution order. Partitioning precedes DataScript because buried-light
/// classification needs the BSP, and the data script's light table must
/// already omit buried lights.
pub(crate) const ORDERED_STAGES: [StageId; 32] = [
    StageId::Parsing,
    StageId::Partitioning,
    StageId::DataScript,
    StageId::Visibility,
    StageId::Geometry,
    StageId::BvhBuild,
    StageId::CellVisibility,
    StageId::NavMesh,
    StageId::TextureValidation,
    StageId::Materials,
    StageId::ShBake,
    StageId::DeltaShBake,
    StageId::DirectShBake,
    StageId::AnimatedDirectShBake,
    StageId::EntityShadowLights,
    StageId::DirectShDeltaBake,
    StageId::MoverPoseLight,
    StageId::BillboardDirectScatterBake,
    StageId::ChunkLightList,
    StageId::MoverProbeShadows,
    StageId::AtlasPreparation,
    StageId::CellResidencySet,
    StageId::LightmapBake,
    StageId::ShadowmaskAtlas,
    StageId::AnimatedLightChunks,
    StageId::AnimatedWeightMaps,
    StageId::MoverAnimatedShadows,
    StageId::SdfAtlasBake,
    StageId::TextureMips,
    StageId::ReflectionProbes,
    StageId::ClusterDirectory,
    StageId::Packing,
];

impl StageId {
    /// The mover stages, which run only on a map with movers.
    pub(crate) const fn is_mover_stage(self) -> bool {
        matches!(
            self,
            Self::MoverPoseLight | Self::MoverProbeShadows | Self::MoverAnimatedShadows
        )
    }
}

/// Return the ordered stage descriptors predicted for parsed map content.
///
/// Prediction is side-effect free and can run before the bake worker starts.
/// SDF and mover presence use the same content predicates as execution.
pub fn planned_stages(map: &map_data::MapData) -> Vec<StageDescriptor> {
    planned_stages_for(
        map_needs_sdf_atlas(&map.lights),
        !map.kinematic_movers.is_empty(),
    )
}

pub(super) fn planned_stages_for(needs_sdf: bool, has_movers: bool) -> Vec<StageDescriptor> {
    ORDERED_STAGES
        .iter()
        .copied()
        .map(|id| StageDescriptor {
            id,
            label: id.label(),
            predicted_present: (id != StageId::SdfAtlasBake || needs_sdf)
                && (!id.is_mover_stage() || has_movers),
        })
        .collect()
}
