// One world frame of a capture: its view, its inputs, and the SH drain it carries.
// See: context/lib/rendering_pipeline.md §4 (SH residency), §7.8

use anyhow::Result;
use glam::{Mat4, Vec3};
use postretro_level_loader::ShDrainBatch;

use crate::render::{
    CaptureGpuTimingWindow, CapturePromotionPin, ClearColor, FirstPersonPass, Renderer, ShLanding,
    ShSampleRegion,
};
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};
use crate::session::sh_residency::ShStreamingSession;

const CLEAR_COLOR: ClearColor = ClearColor {
    r: 0.05,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

/// The view a capture draws, as every world frame it submits reads it.
#[derive(Clone, Copy)]
pub(crate) struct CaptureView<'a> {
    pub(crate) visible: &'a VisibleRenderPreparation,
    pub(crate) planar: &'a PlanarRenderPreparation,
    pub(crate) mover_sample_regions: &'a [ShSampleRegion],
    pub(crate) view_proj: Mat4,
    pub(crate) eye: Vec3,
}

/// What a world frame draws beside its view and the renderer's draw lists.
#[derive(Clone, Copy, Default)]
pub(crate) struct CaptureFrameInputs<'a> {
    pub(crate) particle_collections: &'a [(&'a str, &'a [u8])],
    pub(crate) promotion_pins: &'a [CapturePromotionPin],
    pub(crate) time_seconds: f32,
}

/// Renders `view` and reads it back as tightly packed RGBA8. Its SH lands
/// whole.
pub(crate) fn render_readback(
    renderer: &mut Renderer,
    mut sh_streaming: Option<&mut ShStreamingSession>,
    view: CaptureView<'_>,
    inputs: CaptureFrameInputs<'_>,
    first_person: FirstPersonPass,
) -> Result<Vec<u8>> {
    let sh_drain_batch = take_sh_drain_batch(sh_streaming.as_deref_mut())?;
    read_back_frame(
        renderer,
        sh_streaming,
        sh_drain_batch,
        view,
        inputs,
        first_person,
        ShLanding::Whole,
    )
}

/// [`render_readback`] of a frame whose SH drain the caller has prepared.
pub(crate) fn read_back_frame(
    renderer: &mut Renderer,
    sh_streaming: Option<&mut ShStreamingSession>,
    sh_drain_batch: ShDrainBatch,
    view: CaptureView<'_>,
    inputs: CaptureFrameInputs<'_>,
    first_person: FirstPersonPass,
    sh_landing: ShLanding,
) -> Result<Vec<u8>> {
    set_mirror_light_reach(renderer, view);
    let result = renderer.capture_frame_indirect(
        view.visible.camera_cull(),
        &view.visible.light_reachable_cell_mask,
        &view.visible.reachable_cell_aabbs,
        &view.visible.fog_reachable,
        sample_region_sets(view),
        Some(view.visible.stats.camera_cell),
        view.view_proj,
        view.eye,
        inputs.particle_collections,
        inputs.promotion_pins,
        inputs.time_seconds,
        CLEAR_COLOR,
        true,
        first_person,
        sh_landing,
        sh_drain_batch,
    )?;
    if let Some(streaming) = sh_streaming {
        streaming.apply_outcome(result.outcome, renderer)?;
    }
    result.frame
}

/// Submits and completes `view`'s frame with no readback. Its SH lands whole.
pub(crate) fn submit_without_readback(
    renderer: &mut Renderer,
    mut sh_streaming: Option<&mut ShStreamingSession>,
    view: CaptureView<'_>,
    inputs: CaptureFrameInputs<'_>,
) -> Result<Option<CaptureGpuTimingWindow>> {
    let sh_drain_batch = take_sh_drain_batch(sh_streaming.as_deref_mut())?;
    submit_frame(
        renderer,
        sh_streaming,
        sh_drain_batch,
        view,
        inputs,
        ShLanding::Whole,
    )
}

/// [`submit_without_readback`] of a frame whose SH drain the caller has
/// prepared.
pub(crate) fn submit_frame(
    renderer: &mut Renderer,
    sh_streaming: Option<&mut ShStreamingSession>,
    sh_drain_batch: ShDrainBatch,
    view: CaptureView<'_>,
    inputs: CaptureFrameInputs<'_>,
    sh_landing: ShLanding,
) -> Result<Option<CaptureGpuTimingWindow>> {
    set_mirror_light_reach(renderer, view);
    let result = renderer.capture_measurement_frame_indirect(
        view.visible.camera_cull(),
        &view.visible.light_reachable_cell_mask,
        &view.visible.reachable_cell_aabbs,
        &view.visible.fog_reachable,
        sample_region_sets(view),
        Some(view.visible.stats.camera_cell),
        view.view_proj,
        view.eye,
        inputs.particle_collections,
        inputs.promotion_pins,
        inputs.time_seconds,
        CLEAR_COLOR,
        true,
        sh_landing,
        sh_drain_batch,
    )?;
    if let Some(streaming) = sh_streaming {
        streaming.apply_outcome(result.outcome, renderer)?;
    }
    result.frame
}

/// `sh_streaming`'s drain for the next world frame; empty where SH does not
/// stream.
pub(crate) fn take_sh_drain_batch(
    sh_streaming: Option<&mut ShStreamingSession>,
) -> Result<ShDrainBatch> {
    sh_streaming
        .map(ShStreamingSession::prepare_batch)
        .transpose()
        .map(|batch| batch.unwrap_or_default())
}

/// Hand the renderer the planar mirror's light reach for the next world
/// frame. Each frame's light-slot update consumes it, so every frame a
/// capture renders (SH preload, warmup, samples, the PNG) sets it again, as
/// play does; set once, every frame after the first would rank no
/// mirror-only light.
fn set_mirror_light_reach(renderer: &mut Renderer, view: CaptureView<'_>) {
    renderer.set_planar_mirror_light_reach(view.planar.mirror_light_cell_aabbs());
}

fn sample_region_sets(view: CaptureView<'_>) -> postretro_renderer::ShSampleRegionSets<'_> {
    postretro_renderer::ShSampleRegionSets {
        visible_cells: view.planar.drawn_cells(&view.visible.visible_cells),
        fog_cells: view.planar.sample_fog_cells(&view.visible.fog_reachable),
        movers: view.mover_sample_regions,
    }
}

#[cfg(test)]
mod tests {
    // Regression: capture set the planar mirror's light reach once, and the
    // first world frame's light-slot update consumed it, so every later
    // frame (SH preload, warmup, samples, the PNG) ranked no mirror-only
    // light. Every world-frame entry sets it again before rendering, and no
    // other capture file renders a world frame of its own.
    #[test]
    fn capture_world_frames_each_set_the_mirror_light_reach_before_rendering() {
        let production = |source: &'static str| {
            source
                .split("#[cfg(test)]\nmod ")
                .next()
                .expect("production code precedes the test modules")
        };
        let source = production(include_str!("frame.rs"));
        for (entry, render) in [
            ("fn read_back_frame(", ".capture_frame_indirect("),
            ("fn submit_frame(", ".capture_measurement_frame_indirect("),
        ] {
            assert_eq!(source.matches(render).count(), 1, "{render}");
            let body = source
                .split(entry)
                .nth(1)
                .and_then(|rest| rest.split("\n}\n").next())
                .unwrap_or_else(|| panic!("{entry} exists"));
            let set = body
                .find("set_mirror_light_reach(renderer, view);")
                .unwrap_or_else(|| panic!("{entry} sets the mirror light reach"));
            let rendered = body
                .find(render)
                .unwrap_or_else(|| panic!("{entry} renders through {render}"));
            assert!(set < rendered, "{entry} sets the reach before it renders");
            for other in [
                production(include_str!("prepared.rs")),
                production(include_str!("sh.rs")),
            ] {
                assert!(!other.contains(render), "{render} has one caller");
            }
        }
    }
}
