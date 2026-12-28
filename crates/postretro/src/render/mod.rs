// Binary-side render facade: re-export the GPU renderer crate and keep CPU-only
// splash decoding local to the engine boot path.
// See: context/lib/rendering_pipeline.md §7.8

pub mod splash;

#[cfg(test)]
mod font_weight_fixture_test;
#[cfg(test)]
mod text_shadow_fixture_test;
#[cfg(test)]
mod ui_lifecycle_render_test;

#[cfg(feature = "dev-tools")]
pub(crate) mod blocking_volume_diagnostics;
#[cfg(feature = "dev-tools")]
pub(crate) mod nav_diagnostics;

#[cfg(feature = "dev-tools")]
pub mod debug_ui {
    pub use postretro_renderer::{
        CpuTimingPanel, DebugUi, LightmapStreamingTab, NetworkLagLever, NetworkSessionRole,
        StreamingDrainCapLever, draw_diagnostics_panel,
    };
}

#[allow(unused_imports)]
pub use postretro_renderer::{
    BloomRenderProfile, BloomResolution, BvhOverlayBudget, BvhOverlayColorMode,
    BvhOverlayDepthMode, BvhOverlayState, CachedModel, CameraCullDiagnostics, CameraCullPath,
    CaptureAdapterIdentity, CaptureGpuTimingPass, CaptureGpuTimingState, CaptureGpuTimingWindow,
    CapturePromotionPin, CapturePromotionRow, CellOverlayState, ClearColor, DEFAULT_AMBIENT_FLOOR,
    DEFAULT_DYNAMIC_DIRECT_SCALE, DEFAULT_INDIRECT_SCALE, FirstPersonPass, FrameResult, FrameScene,
    KinematicMoverInstance, LevelBuildError, LevelBuildEvent, LevelBuildPart,
    LevelBuildSnapshotInputs, LevelGeometry, LevelGeometryParts, LevelGeometryRangeError,
    LevelInstallError, LevelSetBuilder, LevelSetBuilderProbe, LevelSetId, LightTermMask,
    LightmapResidencyReport, LoadedSpriteArt, LocatorDiagnostics, MemoryReads, ModelCacheCommit,
    ModelCacheHandle, ModelCacheOffer, ModelContentKey, ModelEntryIdentity, MoverOccluderAabb,
    MoverTravel, PendingLevelSet, PortalOverlayState, PresentHandle, ReflectionProbePoolOccupancy,
    ReflectionProbeResidencyReport, Renderer, ResidencyAllocation, ResidencyAllocationShape,
    ResidencyAllocationState, ResidencySource, SPLASH_CLEAR_COLOR, SdfShadowMode,
    ShResidencyReport, ShSampleRegion, ShSampleRegionSets, ShStreamingLifecycleSummary,
    SmokeCollectionRequest, SpatialCellSetDiagnostics, SpatialDiagnostics, SpriteCollectionDraw,
    SpriteCollectionLoad, SpriteCollectionRegistration, StreamingReachLever, WorldWireframeMode,
    level_world_to_geometry, lightmap_family_inputs, sprite_specular_exponent_is_valid,
    validate_level_geometry_ranges, windowed_level_pools,
};

#[allow(unused_imports)]
pub use postretro_renderer::{
    BesideRelease, GuardedChange, GuardedPools, LevelSetMiss, LightmapPoolResize,
    LightmapPoolResizeEnd, LightmapPoolStepCause, ShPoolResize, ShPoolResizeEnd, ShPoolStepKind,
    ShPoolStepStage, WeighedChange,
};

#[cfg(feature = "dev-tools")]
#[allow(unused_imports)]
pub use postretro_renderer::{
    AgentDiagnosticsRow, BLOCKS_EVERYONE_COLOR, BLOCKS_NPCS_COLOR, BLOCKS_PLAYERS_COLOR,
    DeltaVolumeMeta, DoorOccluderDiagnosticsRow, FrameTimingSnapshot, MarkerMode,
    ShDiagnosticsState, TriggerDiagnosticsRow,
};
