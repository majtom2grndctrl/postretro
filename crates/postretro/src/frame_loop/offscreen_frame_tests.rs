// One Running frame with no window, for measurement: `redraw`'s own stages from
// its clock to its draw, which an offscreen renderer records, submits and waits
// for.
// See: context/lib/rendering_pipeline.md §1, §12

use std::rc::Rc;
use std::time::{Duration, Instant};

use glam::Vec3;
use postretro_renderer::TimedFrame;
use postretro_stage_timing::{StageFrame, StageSet};
use postretro_visibility::{CameraCullVisibility, VisibleCells};

#[cfg(feature = "dev-tools")]
use super::dev_panels;
use super::prologue::{RedrawClock, begin_frame_clock, commit_frame_clock};
use super::render_prep::HeldWalk;
use super::{FrameView, GameFrame, frame_tail, render_prep, run_game, submit};
use crate::App;
use crate::cpu_timing::FrameStage;
use crate::render::{ClearColor, ShSampleRegionSets};
use crate::render_preparation::VisibleRenderPreparation;
use crate::scene_presentation::finish_presentation;
use crate::startup::LoopExit;

/// The clear colour `redraw` draws over.
pub(crate) const CLEAR: ClearColor = ClearColor {
    r: 0.05,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

/// What a draw reads in place of the frame's own.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DrawInstead<'a> {
    /// The bounds a light must reach to cast a shadow.
    pub(crate) shadow_reach: Option<&'a [(Vec3, Vec3)]>,
    /// The cells whose stale SH rows compose. Never empty: that names them all.
    pub(crate) composed_cells: Option<&'a [u32]>,
}

/// One frame, run by its methods in the order they stand. The caller polls the
/// load beside the level between [`Self::open`] and [`Self::play`].
pub(crate) struct OffscreenFrame {
    clock: RedrawClock,
    commit_frame: bool,
    options_menu_was_open: bool,
    stages: Rc<StageFrame<FrameStage>>,
    game: Option<GameFrame>,
}

impl OffscreenFrame {
    /// The clock, and what a Running redraw does with no window ahead of its
    /// beside poll: the retirement poll, streaming's clock, the request drain,
    /// the stepper.
    pub(crate) fn open(app: &mut App) -> Self {
        let clock = begin_frame_clock(app);
        Self::open_on(app, clock)
    }

    /// [`Self::open`] on a clock one fixed tick past the last frame's, however
    /// long that one took: a slow frame owes the next no second tick.
    pub(crate) fn next_tick(app: &mut App) -> Self {
        let started = Instant::now();
        app.cpu_timer.begin_frame(started);
        let tick = app.frame_timing.tick_duration;
        let frame_result = app
            .frame_timing
            .begin_frame(app.frame_timing.last_frame + tick);
        assert_eq!(frame_result.ticks, 1);
        let clock = RedrawClock {
            now: started,
            frame_result,
            tick_dt: app.frame_timing.tick_dt(),
        };
        Self::open_on(app, clock)
    }

    /// [`Self::open`] on a clock that owes `ticks` fixed ticks, whatever the time.
    pub(crate) fn owing(app: &mut App, ticks: u32) -> Self {
        let last = Instant::now();
        app.frame_timing.rearm(last);
        let tick_dt = app.frame_timing.tick_dt();
        let now = last + Duration::from_secs_f32((ticks as f32 + 0.5) * tick_dt);
        app.cpu_timer.begin_frame(now);
        let frame_result = app.frame_timing.begin_frame(now);
        assert_eq!(frame_result.ticks, ticks);
        let clock = RedrawClock {
            now,
            frame_result,
            tick_dt,
        };
        Self::open_on(app, clock)
    }

    fn open_on(app: &mut App, clock: RedrawClock) -> Self {
        let stages = app.cpu_timer.stages();
        {
            let _scope = stages.scope(FrameStage::Housekeeping);
            app.poll_stage_retirements();
            if let Some(session) = app.session.as_mut() {
                let frame_dt = clock.frame_result.frame_dt;
                session.streaming.advance_clock(frame_dt);
            }
            app.bring_script_time_to_frame(clock.frame_result.frame_dt);
            let swap_under_way = app.swap_under_way();
            app.drain_level_requests();
            app.step_level_swap(swap_under_way);
            if let Some(session) = app.session.as_ref() {
                session.scripting.scheduler.begin_frame();
            }
        }
        Self {
            clock,
            commit_frame: false,
            options_menu_was_open: app.options_menu_is_top(),
            stages,
            game: None,
        }
    }

    /// A level committed since the frame opened: this is its first frame, on
    /// the clock its commit restarted.
    pub(crate) fn follow_commit(&mut self, app: &mut App) {
        self.clock = commit_frame_clock(app);
        self.commit_frame = true;
    }

    /// Input and fixed ticks through visibility.
    pub(crate) fn play(&mut self, app: &mut App, exit: &impl LoopExit) {
        let input_scope = self.stages.scope(FrameStage::Input);
        self.game = run_game(
            app,
            exit,
            &self.clock,
            self.commit_frame,
            self.options_menu_was_open,
            &self.stages,
            input_scope,
        );
        assert!(self.game.is_some(), "the frame ended before its draw");
    }

    fn game(&self) -> &GameFrame {
        self.game.as_ref().expect("the frame has played")
    }

    /// The seam policy and the fit guard's weighing; how long they took.
    pub(crate) fn size_pools(&self, app: &mut App) -> Duration {
        let _scope = self.stages.scope(FrameStage::RenderPrep);
        app.count_what_a_swap_drew_missing(&self.game().visible.visible_cells);
        let started = Instant::now();
        app.step_seam_pools(self.game().visible.stats.camera_cell);
        started.elapsed()
    }

    /// Render prep, the level streaming in it for `held` too, then the debug
    /// panels and the UI snapshot.
    pub(crate) fn prepare(&self, app: &mut App, held: Option<HeldWalk<'_>>) {
        let game = self.game();
        let mut prep_scope = Some(self.stages.scope(FrameStage::RenderPrep));
        #[cfg(feature = "dev-tools")]
        let view = FrameView {
            eye: &game.eye,
            visible: &game.visible,
        };
        #[cfg(feature = "dev-tools")]
        dev_panels::record_spatial_diagnostics(app, view);
        render_prep::run(app, game, held, &self.stages, &mut prep_scope)
            .expect("the frame streams and collects");
        #[cfg(feature = "dev-tools")]
        let _ = dev_panels::run(app, &game.script_ctx, view);
        submit::publish_ui(app, &game.script_ctx, &game.times);
    }

    /// Record, submit and wait for the frame's draw.
    pub(crate) fn draw(&self, app: &mut App, instead: DrawInstead<'_>) -> TimedFrame {
        let game = self.game();
        let VisibleRenderPreparation {
            visible_cells,
            fog_reachable,
            light_reachable_cell_mask,
            reachable_cell_aabbs,
            stats,
        } = &game.visible;
        let planar = &app.presentation.planar_render;
        let composed = instead
            .composed_cells
            .map(|cells| VisibleCells::Culled(cells.to_vec()));
        let renderer = app.renderer.as_mut().expect("the frame has a renderer");
        let started = Instant::now();
        let drawn = renderer.timed_frame_indirect(
            CameraCullVisibility {
                cells: visible_cells,
                path: stats.path,
            },
            light_reachable_cell_mask,
            instead.shadow_reach.unwrap_or(reachable_cell_aabbs),
            fog_reachable,
            ShSampleRegionSets {
                visible_cells: composed
                    .as_ref()
                    .unwrap_or_else(|| planar.drawn_cells(visible_cells)),
                fog_cells: instead
                    .composed_cells
                    .unwrap_or_else(|| planar.sample_fog_cells(fog_reachable)),
                movers: app.presentation.kinematic_mover_render.sh_sample_regions(),
            },
            Some(stats.camera_cell),
            game.eye.camera.view_projection,
            game.eye.camera.eye_position,
            app.presentation.script_time,
            CLEAR,
        );
        let session = app.session.as_mut().expect("the frame has a session");
        session
            .streaming
            .withdraw_sampled_sh(&drawn.sh_withdrawn)
            .expect("the controller takes back what the frame withdrew");
        let drawn = drawn.frame.expect("the frame records");
        let recorded = drawn.submitted - started;
        let nanos = u64::try_from(recorded.as_nanos()).unwrap_or(u64::MAX);
        self.stages.add_nanos(FrameStage::Render, nanos);
        finish_presentation(&mut app.presentation, true);
        if std::mem::take(&mut app.pending_level_log) {
            app.level_timings.log_level_line();
        }
        drawn
    }

    /// Draw nothing, as a windowed frame with no surface to draw to: its stale
    /// SH rows stay stale.
    pub(crate) fn skip_draw(&self, app: &mut App) {
        let game = self.game();
        let renderer = app.renderer.as_mut().expect("the frame has a renderer");
        renderer.skip_next_surface_acquire();
        let inputs = submit::SubmitInputs {
            view: FrameView {
                eye: &game.eye,
                visible: &game.visible,
            },
            #[cfg(feature = "dev-tools")]
            debug_ui_frame: None,
        };
        submit::render_and_present(app, inputs, &self.stages, None).expect("the frame is skipped");
    }

    /// A stage's time in this frame so far, in nanoseconds.
    pub(crate) fn stage(&self, stage: FrameStage) -> u64 {
        self.stages.value(stage).unwrap_or(0)
    }

    /// The frame's tail, and the end of its CPU timing. Every stage's value, in
    /// `FrameStage::ALL`'s order.
    pub(crate) fn close(self, app: &mut App) -> Vec<u64> {
        let Self {
            clock,
            commit_frame,
            stages,
            game,
            ..
        } = self;
        let game = game.expect("the frame has played");
        {
            let _scope = stages.scope(FrameStage::FrameTail);
            let eye_position = game.eye.camera.eye_position;
            frame_tail::report(app, game.visible, eye_position, commit_frame, clock.now);
        }
        let every = <FrameStage as StageSet>::ALL.iter();
        let values = every.map(|&stage| stages.value(stage).unwrap_or(0));
        let values = values.collect();
        drop(stages);
        frame_tail::close(app);
        values
    }
}
