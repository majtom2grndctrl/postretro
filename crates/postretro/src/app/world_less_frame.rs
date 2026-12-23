// The world-less frame: no level geometry, one published UI snapshot, a clear
// color. Frontend, first-launch-hold, and Loading frames all present through it,
// and so do Settling frames, which hold an installed level behind it.
// See: context/lib/boot_sequence.md §1, §4 · context/lib/ui.md §5

use std::time::Instant;

use anyhow::Context;
use glam::Mat4;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::planar_reflection::PlanarPreset;
use postretro_visibility::{PortalWalkScratch, TimingGate, VisibleCells};

use crate::camera::RenderCamera;
use crate::frame_loop::planar::prepare_mirror;
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};
use crate::session::level_streaming::{LevelFrame, StreamingFrame, StreamingView};
use crate::startup::LoopExit;
use crate::{App, cpu_timing, render};

#[cfg(test)]
#[path = "world_less_frame_tests.rs"]
mod tests;

/// The view a held level streams toward while a world-less frame covers it:
/// the reveal frame's camera, so the planar mirror builds from it too.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeldLevelView {
    pub(crate) camera: RenderCamera,
}

/// A held level's prepared frame, its streamed resources drained: its
/// visibility from the held view, waiting to be presented.
pub(crate) struct HeldLevelFrame {
    view: HeldLevelView,
    visible_render: VisibleRenderPreparation,
}

impl HeldLevelFrame {
    /// The visibility path the held view's walk took.
    pub(crate) fn path(&self) -> postretro_visibility::VisibilityPath {
        self.visible_render.stats.path
    }

    /// The main view's visible cells from the held pose, without the mirror's.
    pub(crate) fn visible_cells(&self) -> &VisibleCells {
        &self.visible_render.visible_cells
    }

    /// Test seam: the prepared frame's view and visibility, for a test that
    /// presents it offscreen.
    #[cfg(test)]
    pub(crate) fn into_parts(self) -> (HeldLevelView, VisibleRenderPreparation) {
        (self.view, self.visible_render)
    }
}

/// One level's held walk: the installed level's, over the App's own state, or
/// a ready bundle's, over the bundle's.
pub(super) struct HeldWalk<'a> {
    pub(super) world: &'a LevelWorld,
    pub(super) blocked_portals: &'a [bool],
    pub(super) scratch: &'a mut PortalWalkScratch,
    pub(super) planar: &'a mut PlanarRenderPreparation,
    pub(super) renderer: Option<&'a render::Renderer>,
    pub(super) gate: TimingGate,
}

impl HeldWalk<'_> {
    /// The camera walk, then the planar mirror at `preset` (`None` below very
    /// high), left in `planar`.
    pub(super) fn walk(
        self,
        view: &HeldLevelView,
        preset: Option<PlanarPreset>,
    ) -> VisibleRenderPreparation {
        let main = VisibleRenderPreparation::for_level(
            self.world,
            view.camera.eye_position,
            view.camera.view_projection,
            self.blocked_portals,
            false,
            self.scratch,
            self.gate,
        );
        prepare_mirror(
            self.planar,
            self.renderer,
            self.world,
            &view.camera,
            &main,
            preset,
            self.blocked_portals,
        );
        main
    }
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
        self.present_world_less_scene(
            event_loop,
            frame_start,
            ui_snapshot,
            clear_color,
            export_focus_rects,
            None,
        )
    }

    /// The held level's half of a Settling frame, before its paint: the
    /// level's visibility, streaming step and SH drain from `view`. Returns
    /// `None`, having done nothing, without a level, session or full-ready
    /// renderer.
    /// The frame that presents the result composes the SH it made resident.
    ///
    /// Visibility runs the play frame's order from the held pose at the tier
    /// the renderer draws with, the planar mirror included, and its drawn
    /// cells (main and mirror) are what Settling demands on any path, a main
    /// fallback included: the lightmap settles every block the pose draws.
    /// SH visible targeting takes the play frame's gate, and SH settles its
    /// mandatory tier only. From reveal the play frame's path rules apply.
    pub(crate) fn prepare_held_level_frame(
        &mut self,
        view: HeldLevelView,
    ) -> anyhow::Result<Option<HeldLevelFrame>> {
        let Some(renderer) = self.renderer.as_ref() else {
            return Ok(None);
        };
        if !renderer.is_full_ready() {
            return Ok(None);
        }
        let preset = renderer.planar_reflection_preset();
        let Some(visible_render) = self.held_level_visibility(&view, preset) else {
            return Ok(None);
        };
        let (Some(world), Some(session), Some(renderer)) = (
            self.level.as_ref(),
            self.session.as_mut(),
            self.renderer.as_mut(),
        ) else {
            return Ok(None);
        };
        let streaming_cpu = postretro_stage_timing::StageFrame::<cpu_timing::StreamingStage>::new(
            self.cpu_timer.gate(),
        );
        let held = LevelFrame {
            set: renderer
                .active_level_set()
                .context("[Streaming] no level set holds the held level")?,
            level: world,
            view: StreamingView {
                visible_cells: self
                    .planar_render
                    .drawn_cells(&visible_render.visible_cells),
                main_visible_cells: &visible_render.visible_cells,
                sh_visible_cells: self
                    .planar_render
                    .sh_visible_cells(&visible_render.visible_cells),
                camera_cell: Some(visible_render.stats.camera_cell as usize),
                path: visible_render.stats.path,
            },
            settling: true,
        };
        let frame = StreamingFrame {
            scene_time: self.script_time,
            cpu: &streaming_cpu,
        };
        let step = session.run_level_streaming_step(renderer, frame, &[held])?;
        session.drain_sh_streaming(renderer, step.sh)?;
        session.run_beside_streaming_step(renderer, frame, step.beside)?;
        Ok(Some(HeldLevelFrame {
            view,
            visible_render,
        }))
    }

    /// The held pose's visibility in the play frame's order: the camera
    /// walk, then the planar mirror at `preset` (`None` below very high),
    /// which selects, crops and walks from the held pose and tags its
    /// mirror-only light reach. The mirror's state stays in `planar_render`,
    /// whose selection history carries into the reveal frame, so at the same
    /// pose the reveal selects the plane the held frames did. `None` without
    /// a level or session.
    pub(crate) fn held_level_visibility(
        &mut self,
        view: &HeldLevelView,
        preset: Option<PlanarPreset>,
    ) -> Option<VisibleRenderPreparation> {
        let (Some(world), Some(session)) = (self.level.as_ref(), self.session.as_ref()) else {
            return None;
        };
        {
            let registry = session.scripting.script_ctx.registry.borrow();
            crate::rebuild_blocked_portals(&mut self.blocked_portals, Some(world), &registry);
            // Mover travel reads the same final post-tick phase, so a
            // held level composes its seeded state before reveal.
            self.kinematic_mover_render.hand_over_mover_travel(
                &registry,
                Some(world),
                self.renderer.as_mut(),
            );
        }
        Some(
            HeldWalk {
                world,
                blocked_portals: &self.blocked_portals,
                scratch: &mut self.portal_walk_scratch,
                planar: &mut self.planar_render,
                renderer: self.renderer.as_ref(),
                gate: self.cpu_timer.gate(),
            }
            .walk(view, preset),
        )
    }

    /// Present a world-less frame over the held level `held` prepared:
    /// composes the SH its drain made resident and draws none of the world.
    /// Same return and error contract as [`Self::present_world_less_frame`].
    pub(crate) fn present_held_level_frame(
        &mut self,
        event_loop: &impl LoopExit,
        frame_start: Instant,
        ui_snapshot: postretro_ui::UiReadSnapshot,
        clear_color: render::ClearColor,
        held: HeldLevelFrame,
    ) -> bool {
        self.present_world_less_scene(
            event_loop,
            frame_start,
            ui_snapshot,
            clear_color,
            false,
            Some(held),
        )
    }

    fn present_world_less_scene(
        &mut self,
        event_loop: &impl LoopExit,
        frame_start: Instant,
        ui_snapshot: postretro_ui::UiReadSnapshot,
        clear_color: render::ClearColor,
        export_focus_rects: bool,
        held: Option<HeldLevelFrame>,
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

        let (visible_render, camera_cell, view_proj, scene) = match held {
            Some(held) => {
                // The mirror the held pose walked: compose covers its cells,
                // as the reveal frame's will. A compose-only frame records no
                // planar pass.
                renderer.set_planar_reflection_view(
                    self.planar_render.camera(),
                    self.planar_render.visible(),
                );
                // Set for symmetry with the play frame, and harmless: a
                // compose-only frame ranks no light, and the next world frame
                // sets its own reach before it ranks.
                renderer
                    .set_planar_mirror_light_reach(self.planar_render.mirror_light_cell_aabbs());
                renderer.update_per_frame_uniforms(
                    held.view.camera.view_projection,
                    held.view.camera.eye_position,
                    self.script_time as f32,
                );
                let camera_cell = Some(held.visible_render.stats.camera_cell);
                (
                    held.visible_render,
                    camera_cell,
                    held.view.camera.view_projection,
                    render::FrameScene::ComposeOnly,
                )
            }
            None => {
                // Nothing streamed this frame. A load's state ends with its
                // load, never with a frame that draws no world.
                session.streaming.clear_admission();
                // No world is drawn, but the hand-over still runs: a Loading
                // or Frontend frame leaves the renderer this frame's states
                // (none without a level), never a stale frame's.
                {
                    let registry = session.scripting.script_ctx.registry.borrow();
                    self.kinematic_mover_render.hand_over_mover_travel(
                        &registry,
                        self.level.as_ref(),
                        Some(&mut *renderer),
                    );
                }
                renderer.set_planar_mirror_light_reach(&[]);
                (
                    VisibleRenderPreparation::empty_world(),
                    None,
                    Mat4::IDENTITY,
                    render::FrameScene::Empty,
                )
            }
        };
        let rendered = renderer.render_frame_indirect(
            &mut session.font_system,
            visible_render.camera_cull(),
            &visible_render.light_reachable_cell_mask,
            &visible_render.reachable_cell_aabbs,
            &visible_render.fog_reachable,
            // A held level samples main and mirror, as the play frame does.
            if scene == render::FrameScene::ComposeOnly {
                render::ShSampleRegionSets {
                    visible_cells: self
                        .planar_render
                        .drawn_cells(&visible_render.visible_cells),
                    fog_cells: self
                        .planar_render
                        .sample_fog_cells(&visible_render.fog_reachable),
                    movers: &[],
                }
            } else {
                render::ShSampleRegionSets {
                    visible_cells: &visible_render.visible_cells,
                    fog_cells: &visible_render.fog_reachable,
                    movers: &[],
                }
            },
            camera_cell,
            view_proj,
            &[],
            self.script_time,
            clear_color,
            scene,
        );
        let withdrawn = session.withdraw_sampled_sh(&rendered.sh_withdrawn);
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
        if let VisibleCells::Culled(cells) = visible_render.visible_cells {
            self.portal_walk_scratch.recycle_cells(cells);
        }

        let frame_cpu = Instant::now().duration_since(frame_start);
        self.frame_rate_meter.record(frame_cpu);
        true
    }
}
