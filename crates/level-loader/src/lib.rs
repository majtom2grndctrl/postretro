//! CPU-only runtime PRL loading and level data.
//! See: context/lib/build_pipeline.md §PRL Compilation

#[cfg(feature = "load-prl")]
mod drain_bounds;
#[cfg(feature = "load-prl")]
mod lightmap_stream;
mod load_progress;
mod portal_planes;
#[cfg(feature = "load-prl")]
mod priced_load;
mod prl;
#[cfg(feature = "load-prl")]
mod prl_animated_atlas;
#[cfg(feature = "load-prl")]
mod prl_assemblies;
#[cfg(feature = "load-prl")]
mod prl_blocking_volumes;
#[cfg(feature = "load-prl")]
mod prl_container;
#[cfg(feature = "load-prl")]
mod prl_emissive_stream;
#[cfg(feature = "load-prl")]
mod prl_environment;
#[cfg(feature = "load-prl")]
mod prl_face_ranges;
#[cfg(feature = "load-prl")]
mod prl_file;
#[cfg(feature = "load-prl")]
mod prl_ghost_links;
#[cfg(feature = "load-prl")]
mod prl_lighting;
#[cfg(feature = "load-prl")]
mod prl_lightmap;
#[cfg(all(test, feature = "load-prl"))]
mod prl_load_progress_tests;
#[cfg(all(test, feature = "load-prl"))]
mod prl_load_test_fixtures;
#[cfg(feature = "load-prl")]
mod prl_loader;
#[cfg(feature = "load-prl")]
mod prl_probe_depth_tiles;
mod prl_queries;
#[cfg(all(test, feature = "load-prl"))]
mod prl_residency_set_tests;
#[cfg(feature = "load-prl")]
mod prl_seam_windows;
#[cfg(feature = "load-prl")]
mod prl_seams;
#[cfg(feature = "load-prl")]
mod prl_sky;
#[cfg(feature = "load-prl")]
mod prl_spec_owners;
#[cfg(feature = "load-prl")]
mod prl_streaming;
#[cfg(feature = "load-prl")]
mod prl_teleporters;
#[cfg(feature = "load-prl")]
mod prl_world_face_bounds;
#[cfg(feature = "load-prl")]
mod prl_world_probe_stream;
#[cfg(feature = "load-prl")]
mod reflection_probe_mode;
#[cfg(feature = "load-prl")]
mod reflection_probe_stream;
#[cfg(feature = "load-prl")]
mod sh_stream;
#[cfg(all(test, feature = "load-prl"))]
mod sh_stream_codec_tests;
#[cfg(all(test, feature = "load-prl"))]
mod sh_stream_tests;

#[cfg(feature = "load-prl")]
pub use drain_bounds::{DrainBounds, LightmapLeft, ProbeLeft, ShLeft};
#[cfg(feature = "load-prl")]
pub use lightmap_stream::{
    LIGHTMAP_STREAMING_VAR, LightmapBlockClass, LightmapBlockFileRanges, LightmapDrainBatch,
    LightmapDrainOutcome, LightmapPoolReport, LightmapRefusal, LightmapStorage,
    LightmapStreamManifest, LightmapStreamingMode, LightmapTarget, PoolReport,
    PreparedLightmapBlock, requested_lightmap_streaming_mode,
};
pub use load_progress::{
    LOAD_PHASE_WEIGHT_PARSE, LOAD_PHASE_WEIGHT_PREP, LOAD_PHASE_WEIGHT_SETTLING,
    LOAD_PHASE_WEIGHT_UPLOAD, LevelLoadProgress, LoadPhase, LoadProgress,
};
pub use portal_planes::PortalPlane;
pub use prl::{
    CellData, CellId, CellLocatorChild, CellLocatorNodeData, CellLocatorSide, CellLocatorTrace,
    CellLocatorTraceStep, CellVisibility, CoupledCellPair, CouplingTuple, FalloffModel, LevelWorld,
    LevelWorldValidationError, LightType, MapLight, PortalData, ShadowType,
};
#[cfg(feature = "load-prl")]
pub use prl::{
    CellDrawIndex, FaceMeta, KinematicGeometry, LightmapMode, LoadedKinematicMover,
    LoadedMemberLight, LoadedPathNode, MoverLightRamp, PrlLoadError,
};
#[cfg(feature = "load-prl")]
pub use prl_file::PrlReadCounters;
#[cfg(feature = "load-prl")]
pub use prl_lighting::LevelWorldLighting;
#[cfg(feature = "load-prl")]
pub use prl_lightmap::GpuLightingPayloads;
#[cfg(feature = "load-prl")]
pub use prl_loader::{
    CompleteHandOuts, EntitiesHandOut, FinalHandOut, FinalLighting, GeometryHandOut, HandOut,
    HandOutCollector, HandOutStage, LoadCancel, ShManifestHandOut, ShManifestMetadata,
    SpatialHandOut, StagedParseOutcome, assemble,
};
#[cfg(feature = "load-prl")]
pub use prl_sky::{DecodedSkies, decode_skies};
#[cfg(feature = "load-prl")]
pub use prl_streaming::{
    StreamingModes, load_prl, load_prl_staged, load_prl_with_progress,
    load_prl_with_reflection_probe_streaming, load_prl_with_sh_streaming,
    load_prl_with_streaming_modes,
};
#[cfg(feature = "load-prl")]
pub use prl_world_face_bounds::reflection_world_face_bounds;
#[cfg(feature = "load-prl")]
pub use prl_world_probe_stream::{NO_WORLD_PROBE, build_vertex_world_probes};
#[cfg(feature = "load-prl")]
pub use reflection_probe_mode::{
    REFLECTION_PROBE_STREAMING_VAR, ReflectionProbeStreamingMode,
    reflection_probe_streaming_mode_from, requested_reflection_probe_streaming_mode,
};
#[cfg(feature = "load-prl")]
pub use reflection_probe_stream::{
    ReflectionProbeResidency, ReflectionProbeStreamSource, select_reflection_probe_residency,
};
#[cfg(feature = "load-prl")]
pub use sh_stream::{
    PreparedShCluster, SH_STREAMING_VAR, ShChunkChecker, ShChunkVerdict, ShDrainBatch,
    ShDrainOutcome, ShStorage, ShStreamBaseMetadata, ShStreamDirectMetadata, ShStreamManifest,
    ShStreamSeamPortal, ShStreamSourceMetadata, ShStreamSparseMetadata, ShStreamingMode,
    check_sh_chunk, explicit_streaming_mode, requested_streaming_mode,
};
