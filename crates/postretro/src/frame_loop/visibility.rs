// The frame's visibility: presentation clocks, blocked portals, mover travel,
// the camera's portal walk and the planar mirror's.
// See: context/lib/rendering_pipeline.md §1, §7.3a

use postretro_entities::ScriptCtx;

use super::{FrameTimes, planar};
use crate::camera::RenderCamera;
use crate::{App, cpu_timing, rebuild_blocked_portals, render_preparation};

/// Advances the clocks render reads, then walks what the frame's eye sees.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    render_camera: &RenderCamera,
    times: &FrameTimes,
) -> render_preparation::VisibleRenderPreparation {
    let FrameTimes {
        frame_anim_time,
        frame_script_time,
        frozen,
        ..
    } = *times;
    let view_proj = render_camera.view_projection;
    // The render eye and matrix are assembled together.
    // Portal traversal, camera uniforms, and every render-stage
    // distance/cell query must use the same point. Using the
    // unbobbed interpolated position here can put the visibility
    // apex in a different cell or on the opposite side of a
    // portal plane, causing one-frame clear-color holes.
    let render_eye_position = render_camera.eye_position;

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
    app.script_time = frame_script_time;
    if !frozen {
        // Animation clock accumulates scaled dt at the same site,
        // under the same freeze gate. Accumulation (not absolute-time
        // scaling) keeps a mid-fade scale change from jumping poses;
        // scale 0 holds every clip and fade. See scripting.md §10.3.
        app.anim_time = frame_anim_time;
    }

    let capture_portal_walk = std::mem::take(&mut app.capture_portal_walk_next_frame);

    {
        let registry = script_ctx.registry.borrow();
        rebuild_blocked_portals(&mut app.blocked_portals, app.level.as_ref(), &registry);
        // Mover travel reads the same final post-tick phase.
        app.kinematic_mover_render.hand_over_mover_travel(
            &registry,
            app.level.as_ref(),
            app.renderer.as_mut(),
        );
    }

    // Portal walk → cell IDs → renderer inputs. This stays after
    // game and audio work; the shared preparation seam also feeds
    // VM-free capture without changing frame order.
    let visible_render = match app.level.as_ref() {
        Some(world) => render_preparation::VisibleRenderPreparation::for_level(
            world,
            render_eye_position,
            view_proj,
            &app.blocked_portals,
            capture_portal_walk,
            &mut app.portal_walk_scratch,
            app.cpu_timer.gate(),
        ),
        None => render_preparation::VisibleRenderPreparation::empty_world(),
    };
    planar::prepare_planar_mirror(app, render_camera, &visible_render);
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
