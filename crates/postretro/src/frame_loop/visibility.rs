// The frame's visibility: presentation clocks, then what the frame's eye sees.
// See: context/lib/rendering_pipeline.md §1, §7.3a

use postretro_entities::ScriptCtx;

use super::FrameTimes;
use crate::camera::RenderCamera;
use crate::render_preparation::VisibleRenderPreparation;
use crate::{App, cpu_timing, scene_presentation};

/// Advances the clocks render reads, then walks what the frame's eye sees.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    render_camera: &RenderCamera,
    times: &FrameTimes,
) -> VisibleRenderPreparation {
    let FrameTimes {
        frame_anim_time,
        frame_script_time,
        frozen,
        ..
    } = *times;
    // Level-relative monotonic clock consumed by light_bridge.update,
    // the emitter sim, and the map-light collector.
    // Widen to f64 at the accumulation boundary so summing across
    // long sessions (30+ min at 144 Hz) doesn't quantize the
    // millisecond-precision clock the fog volume bridge consumes.
    //
    // Dev-tools freeze must stop BOTH clocks together. The GPU `time`
    // uniform is fed `script_time`, and the CPU light bridge computes
    // `effective_brightness` (which gates shadow-pool eligibility)
    // from the same clock. Freezing only the GPU uniform would let
    // the CPU clock advance, re-creating the CPU/GPU animation-phase
    // desync this branch fixed. Read the freeze flag from the
    // renderer — it owns the toggle (driven by the debug panel) — and
    // skip the increment while frozen so both sides hold one phase.
    app.presentation.script_time = frame_script_time;
    if !frozen {
        // Animation clock accumulates scaled dt at the same site,
        // under the same freeze gate. Accumulation (not absolute-time
        // scaling) keeps a mid-fade scale change from jumping poses;
        // scale 0 holds every clip and fade. See scripting.md §10.3.
        app.presentation.anim_time = frame_anim_time;
    }

    let capture_portal_walk = std::mem::take(&mut app.capture_portal_walk_next_frame);

    // The render eye and matrix are assembled together.
    // Portal traversal, camera uniforms, and every render-stage
    // distance/cell query must use the same point. Using the
    // unbobbed interpolated position here can put the visibility
    // apex in a different cell or on the opposite side of a
    // portal plane, causing one-frame clear-color holes.
    let visible_render = scene_presentation::prepare_view(
        &mut app.presentation,
        app.renderer.as_mut(),
        script_ctx,
        app.level.as_ref(),
        render_camera,
        capture_portal_walk,
        app.cpu_timer.gate(),
    );
    // Walk time and counters (or the fallback marker) sit under the
    // binary's visibility stage; staged until the frame commits.
    app.cpu_timer.nested_mut().extend_from(
        &visible_render.stats.cpu,
        Some(postretro_stage_timing::StageSet::label(
            cpu_timing::FrameStage::Visibility,
        )),
    );

    visible_render
}
