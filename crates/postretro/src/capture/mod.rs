// Static scene-spec capture: parse tool-facing JSON and drive one
// renderer-owned offscreen scene/capture frame. See: context/lib/rendering_pipeline.md §7.8

mod cpu_windows;
mod driver;
mod forced_movers;
mod frame;
mod ghosts;
mod lightmap;
#[cfg(all(test, feature = "observe-live", feature = "dev-tools"))]
mod memory_readers_tests;
mod model_glow;
#[cfg(test)]
mod mover_frame_tests;
mod planar;
mod prepared;
#[cfg(test)]
mod probe_report_tests;
#[cfg(test)]
mod probe_stream_heavy_tests;
mod probes;
mod publish;
mod receivers;
mod report;
mod report_memory;
mod report_residency;
mod scene;
#[cfg(test)]
mod see_through_frame_tests;
mod setup;
mod sh;
mod sky;
#[cfg(test)]
mod specular_frame_tests;
mod view;

pub(crate) use driver::run_capture;

// What a scripted capture run (`observability/capture_run`) shares with static
// capture.
#[cfg(feature = "observability")]
pub(crate) use frame::{
    CaptureFrameInputs, CaptureView, drain_capture_sh, read_back_frame, submit_frame,
};
#[cfg(feature = "observability")]
pub(crate) use lightmap::preload_view_lightmap;
#[cfg(feature = "observability")]
pub(crate) use probes::preload_capture_probes;
#[cfg(feature = "observability")]
pub(crate) use publish::{
    CaptureTempFile, note_software_adapter, path_alias_key, preflight_output_path, publish_capture,
    reject_path_alias, require_whole_level, stage_capture_png,
};
#[cfg(feature = "observability")]
pub(crate) use setup::{capture_camera, capture_camera_at};
#[cfg(feature = "observability")]
pub(crate) use sh::{open_capture_sh, preload_capture_sh};
#[cfg(feature = "observability")]
pub(crate) use view::{
    CameraPose, CaptureReflectionQuality, ViewError, default_fov_deg, fov_deg, pitch_deg, position,
    validate_camera, validate_resolution, yaw_deg,
};
