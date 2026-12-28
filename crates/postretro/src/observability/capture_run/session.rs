// The capture half of a headless run: its renderer, the captures still to
// draw, and the clocks the run presents on.
// See: context/lib/rendering_pipeline.md §1, §7.8

use std::path::PathBuf;

use anyhow::{Context, Result};
use postretro_ai::AiRuntime;
use postretro_entities::ScriptCtx;

use super::advance::{TICK_END, WeaponStep, glow_inputs, step_weapon};
use super::between_ticks::SlowTick;
use super::list::CaptureList;
use super::residency::RunResidency;
use super::section::CaptureMode;
use super::settle::SimulatedTick;
use super::video::VideoTake;
use crate::kinematic_mover::MoverTickStateTable;
use crate::model_glow::FrameShots;
use crate::render::Renderer;
use crate::scene_presentation::{
    GlowInputs, PresentationCpu, PresentationState, PresentationWorld, StepSpan, end_collection,
    finish_presentation,
};
use crate::sim::PresentedMoverPoses;

/// Ticks in one second of the script clock. A whole number, so tick `n` reads
/// `n / 60` exactly as rounded once, however long the run.
const TICKS_PER_SECOND: f64 = 60.0;

/// Draws a headless run's captures. The driver owns the simulated world and
/// the [`PresentationState`], as it does in a run that draws nothing, and
/// lends both.
pub(crate) struct CaptureRun {
    pub(super) mode: CaptureMode,
    pub(super) renderer: Renderer,
    pub(super) prm_cache_root: PathBuf,
    pub(super) residency: RunResidency,
    pub(super) cpu: PresentationCpu,
    /// Where the tick being presented draws each mover, for its riders' feet
    /// and the particles that meet it.
    pub(super) presented_mover_poses: PresentedMoverPoses,
    /// The pitch of the last aim a tick applied; 0 before any.
    pub(super) aim_pitch: f32,
    /// Empty in a run that records a video.
    pub(super) captures: CaptureList,
    pub(super) video: Option<VideoTake>,
    /// The last tick, where the video slows the next.
    pub(super) slow_tick: Option<SlowTick>,
    /// The first capture's resolution or the video's, which a continuous run
    /// draws every tick at. An isolated run draws each capture at its own.
    pub(super) resolution: [u32; 2],
}

impl CaptureRun {
    /// Presents the installed level once at zero duration, whether or not a
    /// capture asks for tick 0, so asking changes nothing later.
    pub(crate) fn present_installed_level(
        &mut self,
        ai_runtime: &AiRuntime,
        mover_tick_states: &MoverTickStateTable,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        self.or_raised(Ok(()))
            .context("the capture run's renderer refused the level's models or sprites")?;
        self.presented_mover_poses.refresh(
            mover_tick_states,
            &world.script_ctx.registry.borrow(),
            TICK_END,
        );
        Self::present_statuses(0.0, presentation, world.script_ctx);
        step_weapon(
            WeaponStep::default(),
            presentation,
            world.script_ctx,
            world.hit_zone_store,
        );
        let glow = glow_inputs(ai_runtime.weapons(), FrameShots::default());
        self.present(0, 0.0, glow, presentation, world)
    }

    /// Puts the script clock where `tick`'s frame reads it, before the tick
    /// simulates: at the tick's end, as play sets it before the ticks it runs.
    pub(crate) fn begin_tick(
        tick: u32,
        presentation: &mut PresentationState,
        script_ctx: &ScriptCtx,
    ) {
        presentation.script_time = script_time_after(tick + 1);
        script_ctx.presentation_overrides.borrow_mut().begin_frame();
        script_ctx
            .presentation_script_time
            .set(presentation.script_time);
    }

    /// Presents the state `simulated` ended in, once its removals have run,
    /// and draws the captures that want it. A video's frames between the last
    /// tick and this one go first, so time on the renderer only runs forward.
    pub(crate) fn end_tick(
        &mut self,
        simulated: SimulatedTick<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        self.aim_pitch = simulated.aim_pitch;
        self.settle_tick(simulated, presentation, world);
        self.draw_between_ticks(simulated, presentation, world)?;
        let step = WeaponStep::of(simulated);
        step_weapon(step, presentation, world.script_ctx, world.hit_zone_store);
        let shots = FrameShots {
            weapon: simulated.weapon_events,
            ai: simulated.ai_events,
            observed: &[],
        };
        let glow = glow_inputs(simulated.ai_runtime.weapons(), shots);
        self.present(simulated.tick + 1, simulated.dt, glow, presentation, world)
    }

    /// Ends the run once nothing else can fail: a video and its contact sheet
    /// take their names here.
    pub(crate) fn finish(self) -> Result<()> {
        match self.video {
            Some(video) => video.finish(self.renderer.capture_adapter_identity()),
            None => Ok(()),
        }
    }

    fn present(
        &mut self,
        completed_ticks: u32,
        elapsed: f32,
        glow: GlowInputs<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        if self.mode == CaptureMode::Isolated {
            // A pose that an earlier capture stored must not show.
            presentation.forget_fades();
        }
        self.advance_presentation(StepSpan::Whole, elapsed, glow, presentation, world);
        self.residency.advance_clock(elapsed);
        self.or_raised(Ok(()))
            .with_context(|| format!("presenting the state at tick {completed_ticks} failed"))?;
        match self.mode {
            CaptureMode::Isolated => self.draw_isolated(completed_ticks, presentation, world)?,
            CaptureMode::Continuous { .. } => match self.video.take() {
                Some(mut video) => {
                    self.record_tick(&mut video, completed_ticks, elapsed, presentation, world)
                        .with_context(|| {
                            format!("capture.video failed at tick {completed_ticks}")
                        })?;
                    self.video = Some(video);
                }
                None => self.draw_continuous(completed_ticks, elapsed, presentation, world)?,
            },
        }
        end_collection(presentation);
        finish_presentation(presentation, true);
        self.keep_for_slow_tick(completed_ticks, presentation, world, glow.npc_weapons);
        Ok(())
    }
}

/// The script clock once `completed_ticks` have run.
fn script_time_after(completed_ticks: u32) -> f64 {
    f64::from(completed_ticks) / TICKS_PER_SECOND
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
