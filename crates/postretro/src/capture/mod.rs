// Static scene-spec capture: parse tool-facing JSON and drive one
// renderer-owned offscreen scene/capture frame. See: context/lib/rendering_pipeline.md §7.8

mod cpu_windows;
mod driver;
mod forced_movers;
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
mod sky;
#[cfg(test)]
mod specular_frame_tests;

pub(crate) use driver::run_capture;
