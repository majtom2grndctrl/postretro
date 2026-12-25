// The world-less frame: no level geometry, one published UI snapshot, a clear
// color. Frontend, first-launch-hold, and Loading frames all present through it,
// a held level's included.
// See: context/lib/boot_sequence.md §1, §4 · context/lib/ui.md §5

use std::time::Instant;

use glam::Mat4;

use crate::camera::RenderCamera;
use crate::render_preparation::VisibleRenderPreparation;
use crate::startup::LoopExit;
use crate::{App, render};

#[cfg(test)]
#[path = "world_less_frame_tests.rs"]
mod tests;

/// The view a held level streams toward while a world-less frame covers it:
/// its first frame's camera, so the planar mirror builds from it too.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeldLevelView {
    pub(crate) camera: RenderCamera,
}

impl App {
    /// Render and present one world-less frame showing `ui_snapshot` over
    /// `clear_color`. Steps no level's streaming and releases none of it:
    /// whatever ends a level does. Returns false without drawing when the
    /// session or a full-ready renderer is missing, so a caller can fall back.
    /// A render error stores the exit result and stops the event loop.
    ///
    /// `export_focus_rects` publishes the frame's focus and hit-test rects for
    /// the next frame's input. Display-only frames (Loading) pass false, so
    /// their trees never become reachable.
    pub(crate) fn present_world_less_frame(
        &mut self,
        event_loop: &impl LoopExit,
        frame_start: Instant,
        ui_snapshot: postretro_ui::UiReadSnapshot,
        clear_color: render::ClearColor,
        export_focus_rects: bool,
    ) -> bool {
        let (Some(session), Some(renderer)) = (self.session.as_mut(), self.renderer.as_mut())
        else {
            return false;
        };
        // The world-less frame renders through the full UI/scene path.
        if !renderer.is_full_ready() {
            return false;
        }

        #[cfg(feature = "dev-tools")]
        renderer.clear_debug_lines();

        renderer.set_ui_snapshot(ui_snapshot);
        let limiter_frame = Self::next_limiter_frame(&mut self.last_resolve_at, frame_start);
        renderer.set_limiter_frame(limiter_frame);
        let recycled_inputs = renderer.set_presentation_draw_inputs(Vec::new());
        session
            .presentation_pool
            .recycle_draw_inputs(recycled_inputs);

        // The previous drain's list must not read as this frame's. What streams
        // ends with its load, never with a frame that draws no world.
        session.streaming.clear_admission();
        // No world is drawn, but the hand-over still runs: a Loading or
        // Frontend frame leaves the renderer this frame's states (none without
        // a level), never a stale frame's.
        {
            let registry = session.scripting.script_ctx.registry.borrow();
            self.presentation
                .kinematic_mover_render
                .hand_over_mover_travel(&registry, self.level.as_ref(), Some(&mut *renderer));
        }
        renderer.set_planar_mirror_light_reach(&[]);
        let visible_render = VisibleRenderPreparation::empty_world();
        let rendered = renderer.render_frame_indirect(
            &mut session.font_system,
            visible_render.camera_cull(),
            &visible_render.light_reachable_cell_mask,
            &visible_render.reachable_cell_aabbs,
            &visible_render.fog_reachable,
            render::ShSampleRegionSets {
                visible_cells: &visible_render.visible_cells,
                fog_cells: &visible_render.fog_reachable,
                movers: &[],
            },
            None,
            Mat4::IDENTITY,
            &[],
            self.presentation.script_time,
            clear_color,
            render::FrameScene::Empty,
        );
        let withdrawn = session
            .streaming
            .withdraw_sampled_sh(&rendered.sh_withdrawn);
        let present_handle = match rendered.frame.and_then(|frame| withdrawn.map(|()| frame)) {
            Ok(present_handle) => present_handle,
            Err(err) => {
                self.exit_result = Err(err);
                event_loop.exit();
                return true;
            }
        };
        if export_focus_rects {
            session.ui_focus_rects = Some(renderer.export_ui_focus_rects());
        }
        if let Some(present_handle) = present_handle {
            renderer.present(present_handle);
            #[cfg(feature = "dev-tools")]
            self.playback.note_any_present();
        }
        let frame_cpu = Instant::now().duration_since(frame_start);
        self.frame_rate_meter.record(frame_cpu);
        true
    }
}
