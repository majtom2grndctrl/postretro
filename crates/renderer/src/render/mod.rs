// Renderer: GPU init, texture upload, depth pre-pass + forward pipelines, and draw.
// See: context/lib/rendering_pipeline.md
mod animated_direct_sh_compose;
mod animated_lightmap;
mod billboard_direct_scatter;
mod billboard_direct_scatter_compose;
mod billboard_ghost;
mod bloom;
mod bloom_profile;
mod copy_encoders;
pub mod cpu_stages;
pub(crate) mod cutout_depth;
pub(crate) mod cutout_fill;
mod cutout_shadow_spike;
#[cfg(feature = "dev-tools")]
mod debug_lines;
#[cfg(feature = "dev-tools")]
mod debug_ui;
mod direct_sh_compose;
mod direct_sh_compose_carrier;
mod direct_sh_resources;
mod dynamic_depth_cache;
mod emissive_volumes;
mod fit_guard;
mod fluid_reflection_probes;
mod fluid_scene_inputs;
mod fluid_surface;
mod fog_pass;
mod forward_pipelines;
mod frame_timing;
mod ghost_depth;
mod ghost_order;
mod ghost_pipeline;
mod glossy_floor;
mod glossy_overlay;
mod gpu_callbacks;
mod gpu_calls;
pub(crate) mod gpu_create;
pub(crate) mod gpu_device;
pub(crate) mod gpu_tracked;
mod gpu_wait;
pub(crate) mod growth_lane;
pub(crate) mod install_pipelines;
mod install_prep;
#[cfg(test)]
mod install_prep_tests;
mod kinematic_brush;
mod kinematic_ghost;
mod kinematic_ghost_shape;
mod lightmap_residency;
mod lightmap_streaming;
mod load_error_capture;
mod loaded_texture;
mod mapped_staging;
mod memory_snapshot;
#[cfg(test)]
mod memory_snapshot_tests;
mod mesh_depth;
mod mesh_ghost;
mod mesh_pass;
mod mover_channel;
mod mover_depth_tiles;
mod mover_travel;
mod planar_reflection;
mod promoted_depth_cache;
mod promotion_lifecycle;
mod promotion_pick;
#[cfg(test)]
mod promotion_pick_generated_tests;
#[cfg(test)]
mod promotion_pick_test_fixtures;
#[cfg(test)]
mod promotion_pick_test_frame;
#[cfg(test)]
mod promotion_pick_tests;
mod promotion_prediction;
pub(crate) mod queue_writes;
mod reflection_probe_residency;
mod reflection_probe_resources;
mod reflection_probe_streaming;
mod reflection_probe_sums;
pub(crate) mod residency;
mod rigid_occluder_depth;
mod screen_effects;
mod sdf_atlas;
mod sdf_shadow;
mod sh_allocation;
mod sh_atlas;
mod sh_compose;
mod sh_compose_dispatch;
mod sh_depth_tile_rewrite;
mod sh_depth_tiles;
#[cfg(feature = "dev-tools")]
mod sh_diagnostics;
#[cfg(feature = "dev-tools")]
mod sh_diagnostics_grid;
#[cfg(all(test, feature = "dev-tools"))]
mod sh_diagnostics_perf;
#[cfg(feature = "dev-tools")]
mod sh_diagnostics_residency;
mod sh_indirection;
mod sh_residency;
mod sh_sample_regions;
mod sh_streaming;
mod sh_volume;
mod shader_edits;
mod shadow_tier;
mod shadowmask;
#[cfg(test)]
mod shared_device_cost_tests;
mod sky;
mod smoke;
pub(crate) mod sorted_stage;
mod splash_pass;
pub(crate) mod stream_thread;
mod streamed_pool_restore;
mod streaming_spend;
pub(crate) mod texture_bytes;
mod ui;
mod upload_thread;
mod upload_writes;
pub(crate) mod uploads;
mod window_pools;

#[cfg(test)]
mod animated_atlas_parity_test;
#[cfg(test)]
pub(crate) mod composed_tiles;
#[cfg(test)]
mod curve_eval_test;
#[cfg(test)]
mod cutout_fill_frame_test;
#[cfg(test)]
mod cutout_frame_test;
#[cfg(test)]
mod cutout_frame_test_fixtures;
#[cfg(test)]
mod cutout_sprite_blend_frame_test;
#[cfg(test)]
mod cutout_sprite_frame_test;
#[cfg(test)]
mod cutout_sprite_mip_frame_test;
#[cfg(test)]
mod cutout_sprite_reflection_frame_test;
#[cfg(all(test, feature = "dev-tools"))]
mod debug_ui_gpu_test;
#[cfg(test)]
mod direct_sh_promotion_split_test;
#[cfg(all(test, windows))]
mod dx12_fxc_test;
/// Shared headless GPU harness for offscreen readback tests: the `pollster`
/// device init (self-skip on no adapter) and texture readback. See
/// `testing_guide.md` §3/§4.
#[cfg(test)]
pub(crate) mod gpu_test_harness;
#[cfg(test)]
pub(crate) mod install_cost_model;
#[cfg(test)]
mod kinematic_register_screen_capture;
#[cfg(test)]
mod kinematic_specular_harness;
#[cfg(test)]
mod kinematic_specular_test;
#[cfg(test)]
mod lightmap_residency_test;
#[cfg(test)]
mod render_extent_gpu_test;
#[cfg(test)]
mod resolve_composite_gpu_test;
#[cfg(test)]
mod sdf_light_select_test;
#[cfg(test)]
mod shadowmask_sample_harness;
#[cfg(test)]
mod shadowmask_sample_test;
#[cfg(test)]
mod shadowmask_union_fixtures;
#[cfg(test)]
mod shadowmask_union_harness;
#[cfg(test)]
mod shadowmask_union_test;
#[cfg(test)]
mod skinned_material_frame_test;
#[cfg(test)]
mod sky_frame_test_fixtures;
#[cfg(test)]
mod specular_slot_fixtures;
#[cfg(test)]
mod specular_style_frame_tests;
#[cfg(test)]
mod sprite_light_frame_test;
#[cfg(test)]
mod sprite_light_frame_test_fixtures;
#[cfg(test)]
mod sprite_look_frame_test;
#[cfg(test)]
mod sprite_pixel_look_frame_test;
#[cfg(test)]
mod surface_depth_range_tests;
#[cfg(test)]
mod world_specular_harness;
#[cfg(test)]
mod world_specular_test;

// --- Extracted submodules (module root is slim; impls split by concern) ---
#[cfg(test)]
mod area_glow_gpu_test;
#[cfg(test)]
mod first_person_frame_test;
#[cfg(test)]
mod fluid_baked_frame_test;
#[cfg(test)]
mod fluid_baked_frame_test_fixtures;
#[cfg(test)]
mod fluid_reflection_frame_test;
#[cfg(test)]
mod fluid_reflection_frame_test_fixtures;
#[cfg(test)]
mod fluid_reflection_sums_frame_test;
#[cfg(test)]
mod fluid_reflection_sums_frame_test_fixtures;
#[cfg(test)]
mod fluid_surface_frame_test;
mod geometry_install_marks;
mod geometry_ranges;
#[cfg(all(test, debug_assertions))]
mod geometry_ranges_gpu_test;
#[cfg(test)]
mod ghost_depth_frame_test;
#[cfg(test)]
mod glossy_floor_frame_test;
#[cfg(test)]
mod glossy_floor_frame_test_fixtures;
#[cfg(test)]
mod glossy_floor_grazing_frame_test;
#[cfg(test)]
mod glossy_floor_layer_frame_test;
#[cfg(test)]
mod glossy_overlay_frame_test;
#[cfg(test)]
mod glossy_overlay_frame_test_fixtures;
#[cfg(test)]
mod glossy_overlay_gate_frame_fixtures;
#[cfg(test)]
mod glossy_overlay_guard_frame_test;
#[cfg(test)]
mod glossy_overlay_lifecycle_frame_test;
#[cfg(test)]
mod glossy_overlay_mirror_frame_test;
#[cfg(test)]
mod glossy_overlay_room_frame_test;
#[cfg(test)]
mod glossy_overlay_room_frame_test_fixtures;
#[cfg(test)]
mod glossy_overlay_style_frame_test;
#[cfg(test)]
mod glossy_overlay_two_height_frame_test;
#[cfg(test)]
mod glossy_overlay_water_frame_test;
#[cfg(test)]
mod glossy_overlay_weights_frame_test;
#[cfg(test)]
mod glossy_probe_mips_gpu_test;
mod level_build;
#[cfg(test)]
pub(crate) mod level_load_price_tests;
#[cfg(test)]
pub(crate) mod level_pool_zeroing_tests;
mod level_resource_set;
#[cfg(test)]
mod level_resource_set_tests;
pub(crate) mod level_work;
#[cfg(test)]
mod level_work_tests;
mod material_plan;
mod model_cache;
#[cfg(test)]
mod near_dissolve_frame_test;
mod pipeline_layout;
#[cfg(test)]
mod reflection_probe_drain_frame_test;
#[cfg(test)]
mod reflection_probe_fade_frame_test;
#[cfg(test)]
mod reflection_probe_pool_frame_test;
#[cfg(test)]
mod reflection_probe_slot_tests;
#[cfg(test)]
mod reflection_probe_stream_parity_frame_test;
#[cfg(test)]
mod reflection_probe_weights_tests;
mod renderer_capture;
mod renderer_debug_ui;
mod renderer_diagnostics;
mod renderer_dynamic_frame;
mod renderer_dynamic_shadow_passes;
mod renderer_extent;
#[cfg(any(test, feature = "test-seams"))]
mod renderer_first_use;
mod renderer_fluid_frame;
mod renderer_forward_frame;
mod renderer_frame;
#[cfg(feature = "dev-tools")]
mod renderer_frame_record;
mod renderer_full_init;
mod renderer_geometry;
mod renderer_glossy_floor_frame;
mod renderer_glossy_frame;
mod renderer_held_compose;
mod renderer_init;
mod renderer_init_pipelines;
mod renderer_init_resources;
mod renderer_light_slots;
mod renderer_light_terms;
mod renderer_lighting;
mod renderer_mirror_lights;
mod renderer_models;
#[cfg(feature = "dev-tools")]
mod renderer_playback;
mod renderer_pre_scene;
mod renderer_probe_sums_frame;
mod renderer_render_frame;
mod renderer_resources;
mod renderer_shadow_passes;
mod renderer_sky_frame;
#[cfg(any(test, feature = "dev-tools"))]
mod renderer_sky_preview;
mod renderer_splash;
mod renderer_sprite_frame;
mod renderer_state;
mod renderer_textures;
#[cfg(any(test, feature = "test-seams"))]
mod renderer_timed_frame;
mod renderer_types;
mod renderer_ui_layer;
mod renderer_view_history;
mod renderer_viewmodel_frame;
mod renderer_world_less_capture;
#[cfg(test)]
mod see_through_frame_test;
#[cfg(test)]
mod see_through_frame_test_fixtures;
#[cfg(test)]
mod see_through_mover_frame_test;
#[cfg(test)]
mod see_through_mover_frame_test_fixtures;
#[cfg(test)]
mod see_through_mover_ghost_frame_test;
#[cfg(test)]
mod see_through_mover_order_frame_test;
#[cfg(test)]
mod see_through_order_frame_test;
#[cfg(test)]
mod shadow_reach_probes;
mod shadow_world_draws;
#[cfg(test)]
mod shadow_world_frame_tests;
#[cfg(test)]
mod visible_span_frame_tests;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use winit::window::Window;

/// Linear HDR target shared by every gameplay scene pass.
pub(super) const SCENE_COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Game UI's native-res layer. sRGB so UI blends in linear space as it did into
/// scene colour, at a quarter of the bytes of an HDR target; the resolve's load
/// decodes it. It holds premultiplied colour: colour blends
/// SrcAlpha/OneMinusSrcAlpha and alpha One/OneMinusSrcAlpha (wgpu
/// ALPHA_BLENDING, also glyphon's), so over a transparent clear the layer holds
/// premultiplied colour with coverage alpha.
pub(super) const UI_LAYER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

use crate::compute_cull::ComputeCullPipeline;
use crate::lighting::lightmap::LightmapResources;
use crate::lighting::spot_shadow::SpotShadowPool;
use crate::render::loaded_texture::{
    LoadedTexture, TextureLoadTiming, load_textures, placeholder_loaded_texture,
    upload_prepared_texture,
};
pub use gpu_create::{GpuCreationCounts, gpu_creation_counts};
pub(crate) use gpu_device::GpuDevice;
pub(crate) use gpu_tracked::{GpuBuffer, GpuQuerySet, GpuTexture};
#[cfg(feature = "test-seams")]
pub use install_pipelines::PipelineBuildRelease;
use postretro_level_format::alpha_lights::ALPHA_LIGHT_LEAF_UNASSIGNED;
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
use postretro_level_loader::MapLight;
use postretro_lighting::influence;
use postretro_lighting::spec_buffer::{SPEC_LIGHT_SIZE, pack_spec_lights};
use postretro_lighting::{GPU_LIGHT_SIZE, pack_lights, pack_lights_with_slots_into};
use postretro_render_cpu::chunk_list::ChunkGrid;
use postretro_render_data::geometry::BvhTree;
use postretro_render_data::influence::LightInfluence;
#[cfg(test)]
use postretro_render_data::material::Material;
use postretro_render_data::material::TextureMaterial;
use postretro_visibility::{CameraCullVisibility, VisibleCells};
pub use renderer_resources::{LevelInstallError, RetiredLevelSet, lightmap_family_inputs};
pub(crate) use upload_thread::{UploadContext, UploadSubmitter, UploadThread};
pub use upload_thread::{UploadError, UploadRetirement};
pub(crate) use upload_writes::STAGING_BLOCK_BYTES as UPLOAD_STAGING_BLOCK_BYTES;
pub use upload_writes::UPLOAD_SUBMIT_CHUNK_BYTES;
#[cfg(feature = "test-seams")]
pub use upload_writes::UploadWrites;

pub use crate::lighting::lightmap::{
    LIGHTMAP_DRAIN_TIME_BUDGET, LightmapDrainPhase, LightmapPoolResize, LightmapPoolResizeEnd,
    LightmapPoolStep, LightmapPoolStepCause, LightmapResidencyDrainError, LightmapStreamCounters,
};
use animated_direct_sh_compose::AnimatedDirectShDebugOverride;
use billboard_direct_scatter_compose::BillboardDirectScatterComposeResources;
use bloom::BloomPass;
pub use bloom_profile::{BloomRenderProfile, BloomResolution};
use direct_sh_compose::{
    DirectShComposeDebugOverrides, DirectShComposeFrameInputs, DirectShComposeResources,
    DirectShComposeTimestampWrites, DirectShDebugOverride,
};
use dynamic_depth_cache::{DynamicDepthCacheGpu, DynamicDepthCachePlan};
pub use fit_guard::{
    BesideRelease, GuardedChange, GuardedPools, LoadBytes, LoadPrice, WeighedChange,
};
use fog_pass::FogPass;
use frame_timing::FrameTiming;
pub use geometry_install_marks::GeometryInstallTiming;
pub use glossy_floor::{
    GLOSSY_FLOOR_LAYER, GLOSSY_FLOOR_LAYER_DEPTH, GLOSSY_HIGHLIGHT_FREE, GLOSSY_SCENE_COLOUR_CHAIN,
};
pub use glossy_overlay::GLOSSY_STATIC_DIFFUSE;
#[cfg(feature = "dev-tools")]
pub use gpu_calls::{CallMark, TimedCall, TimedCalls};
pub use level_build::{
    LevelBuildError, LevelBuildEvent, LevelBuildPart, LevelBuildSnapshotInputs, LevelGeometryParts,
    LevelSetBuilder, LevelSetBuilderProbe, PendingLevelSet, SmokeCollectionRequest,
};
use level_resource_set::{LevelLightGroups, LevelResourceSet, LevelTextures, SamplerMaps};
pub use level_resource_set::{LevelSetId, LevelSetMiss, PreviousLevelSet};
pub use lightmap_residency::{
    LIGHTMAP_ANIMATED_DIRECTION, LIGHTMAP_ANIMATED_IRRADIANCE, LIGHTMAP_SHADOWMASK,
    LIGHTMAP_STATIC_DIRECTION, LIGHTMAP_STATIC_IRRADIANCE, LightmapResidencyReport,
};
pub use lightmap_streaming::{
    LightmapMissBuckets, LightmapStreamingLiveDiagnostics, StreamingReachLever,
};
pub use memory_snapshot::{MemoryReads, OFFSCREEN_SWAPCHAIN_ABSENT};
#[cfg(feature = "test-seams")]
pub use mesh_pass::sample_palette_for_test;
pub use model_cache::{
    CachedModel, ModelCacheCommit, ModelCacheHandle, ModelCacheOffer, ModelContentKey,
    ModelEntryIdentity,
};
use promoted_depth_cache::{PromotedDepthCache, PromotedDepthCacheFramePlan};
pub use reflection_probe_residency::{
    REFLECTION_PROBE_COLOUR, REFLECTION_PROBE_DISTANCE, REFLECTION_PROBE_FLUID_INDEX,
    REFLECTION_PROBE_SHARE_TABLE, REFLECTION_PROBE_SLOT_MAP, REFLECTION_PROBE_SUMS,
    REFLECTION_PROBE_WORLD_COLOUR, REFLECTION_PROBE_WORLD_DISTANCE, REFLECTION_PROBE_WORLD_INDEX,
    REFLECTION_PROBE_WORLD_SHARE_TABLE, REFLECTION_PROBE_WORLD_SLOT_MAP,
    REFLECTION_PROBE_WORLD_SUMS, ReflectionProbePoolOccupancy, ReflectionProbeResidencyReport,
    pool_label as reflection_probe_pool_label,
};
pub use reflection_probe_resources::ProbeDrainCounters;
pub use reflection_probe_streaming::{
    ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainError,
    ReflectionProbeDrainOutcome, ReflectionProbeDrainReport, ReflectionProbeInstall,
    ReflectionProbeLanded, ReflectionProbeStreamFailed,
};
#[cfg(feature = "test-seams")]
pub use renderer_first_use::ShadowWork;
#[cfg(feature = "dev-tools")]
pub use renderer_frame_record::{FrameCounts, FrameGpuClock, FrameGpuTime};
#[cfg(feature = "dev-tools")]
pub use renderer_playback::{
    PlaybackDrainCounters, PlaybackPoolCounters, PlaybackStepCounters, PlaybackStreamWait,
};
pub use renderer_render_frame::{FrameResult, FrameScene};
pub use renderer_splash::PresentationDrawInput;
#[cfg(feature = "test-seams")]
pub use renderer_timed_frame::TimedFrame;
pub use renderer_viewmodel_frame::FirstPersonPass;
pub use residency::{
    ResidencyAllocation, ResidencyAllocationShape, ResidencyAllocationState, ResidencySource,
};
use screen_effects::ScreenEffectsPass;
use sdf_atlas::SdfAtlasResources;
use sdf_shadow::{SdfShadowFrameInputs, SdfShadowPass, SdfShadowShGrid};
use sh_compose::ShComposeResources;
pub use sh_depth_tile_rewrite::ProbeDepthTileRewriteError;
pub use sh_residency::{
    ShHostAllocation, ShResidencyReport, ShStreamingAllocationSummary, ShStreamingLifecycleSummary,
};
pub use sh_sample_regions::{ShSampleRegion, ShSampleRegionSets};
pub use sh_streaming::{
    HELD_ROW_PASSES_BESIDE, HELD_ROW_PASSES_LOADING, ShBudgetInForce, ShComposePassDiagnostics,
    ShDrainCounters, ShDrainPhase, ShLimitedStep, ShMissBuckets, ShPoolResize, ShPoolResizeEnd,
    ShPoolStep, ShPoolStepKind, ShPoolStepStage, ShResidencyDrainError, ShResidencySnapshot,
    ShSetDrainError, ShStreamingLiveDiagnostics,
};
use sh_volume::{ShVolumeResources, ShVolumeSections};
use smoke::SmokePass;
pub use smoke::{
    LoadedSpriteArt, SpriteCollectionDraw, SpriteCollectionLoad, SpriteCollectionRegistration,
    sprite_specular_exponent_is_valid,
};
#[cfg(feature = "dev-tools")]
pub use uploads::ClockDoubt;
#[cfg(feature = "dev-tools")]
pub use uploads::{PlaybackGpuSample, PlaybackGpuSpan};
pub(crate) use uploads::{StagedUploads, StagingPool, UploadQueue};

// Cross-crate re-export: these items now live in `postretro_render_cpu`, kept
// reachable here at their original `render::*` paths.
pub(crate) use postretro_render_cpu::fog_mask::*;
pub(crate) use postretro_render_cpu::frame_uniforms::{
    BillboardScatterMode, FrameUniforms, SDF_SHADOW_FLAG_ATLAS_PRESENT, UNIFORM_SIZE,
    build_uniform_data,
};
pub use postretro_render_cpu::frame_uniforms::{LightTermMask, SdfShadowMode};
pub(crate) use postretro_render_cpu::material_plan::resolve_model_open_path_and_handle;
pub(crate) use postretro_render_cpu::mesh_instances;

// Re-export the moved free items so they stay reachable at their original
// `render::*` paths (external callers and sibling render modules depend on these).
pub use geometry_ranges::{LevelGeometryRangeError, validate_level_geometry_ranges};
pub use kinematic_brush::KinematicMoverInstance;
pub(crate) use kinematic_brush::MoverView;
pub(crate) use material_plan::*;
pub use mover_travel::MoverTravel;
pub(crate) use pipeline_layout::*;
pub use postretro_render_cpu::fluid_surface::FluidSurfaceDraw;
/// Time the baked-light promotion ramp takes to reach full runtime shadow
/// contribution. The game-side light bridge uses the same duration as its
/// animated-light brightness lookahead window, so a candidate starts ramping
/// before its next bright interval.
pub use promotion_lifecycle::PROMOTE_SECONDS;
pub use promotion_prediction::HeldPromotionFacts;
pub use renderer_geometry::level_world_to_geometry;
pub(crate) use renderer_geometry::{
    SPEC_OWNER_MASK_OFFSET_AT, SPEC_OWNER_STRIDE, build_default_view_projection,
    build_line_indices_from_triangles, bytemuck_cast_slice_u32, cast_spec_owners_to_bytes,
    cast_world_vertices_to_bytes,
};
pub(crate) use renderer_lighting::*;
pub use renderer_mirror_lights::{AdmissionOccupancy, ShadowPoolOccupancy};
#[cfg(feature = "dev-tools")]
pub use renderer_types::AgentOverlayState;
pub use renderer_types::{
    BvhOverlayBudget, BvhOverlayColorMode, BvhOverlayDepthMode, BvhOverlayState,
    CameraCullDiagnostics, CameraCullPath, CaptureAdapterIdentity, CaptureGpuTimingPass,
    CaptureGpuTimingState, CaptureGpuTimingWindow, CapturePromotionPin, CapturePromotionRow,
    CellOverlayState, ClearColor, DEFAULT_AMBIENT_FLOOR, DEFAULT_DYNAMIC_DIRECT_SCALE,
    DEFAULT_INDIRECT_SCALE, GpuTimingSupport, LevelGeometry, LevelGeometryLightmapStreaming,
    LevelGeometryShStorage, LevelReflectionProbes, LocatorDiagnostics, PortalOverlayState,
    PresentChoice, PresentHandle, RUNTIME_DYNAMIC_LIGHT_RESERVE, Renderer, SPLASH_CLEAR_COLOR,
    SpatialCellSetDiagnostics, SpatialDiagnostics, SurfaceWait, WorldWireframeMode,
};
pub(crate) use renderer_types::{GpuMaterial, POST_RETRO_ANISO_CLAMP};
pub use rigid_occluder_depth::MoverOccluderAabb;
pub use window_pools::windowed_level_pools;

#[cfg(feature = "dev-tools")]
pub use debug_ui::{
    AgentDiagnosticsRow, BLOCKS_EVERYONE_COLOR, BLOCKS_NPCS_COLOR, BLOCKS_PLAYERS_COLOR,
    CpuTimingPanel, DebugUi, DoorOccluderDiagnosticsRow, LightmapStreamingTab,
    MEMORY_REFRESH_INTERVAL, MemoryFeed, MemoryPanel, MemorySection, NetworkLagLever,
    NetworkSessionRole, StreamingDrainCapLever, TriggerDiagnosticsRow, draw_diagnostics_panel,
    memory_sections,
};
// Every build: telemetry emits each closed window (`take_gpu_timing_window`).
pub use frame_timing::{FrameTimingSnapshot, PassTiming};
#[cfg(feature = "dev-tools")]
pub use sh_diagnostics::{MarkerMode, ShDiagnosticsState};
#[cfg(feature = "dev-tools")]
pub use sh_volume::DeltaVolumeMeta;

// Internal init/render helpers used by the `impl Renderer` files via `use super::*`.
use forward_pipelines::*;
use renderer_full_init::*;
use renderer_init_pipelines::*;
use renderer_init_resources::*;

#[cfg(test)]
pub(crate) use sh_streaming::UploadOrderSh;
