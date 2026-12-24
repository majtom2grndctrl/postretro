// The capture half of a headless run: its renderer, the captures still to
// draw, and the clocks the run presents on.
// See: context/lib/rendering_pipeline.md §1, §7.8

use std::path::PathBuf;

use anyhow::Result;
use postretro_entities::ScriptCtx;

use super::advance::{ViewmodelStep, step_viewmodel_motion};
use super::residency::ViewResidency;
use super::section::CaptureFrame;
use super::settle::SimulatedTick;
use crate::render::Renderer;
use crate::scene_presentation::{
    PresentationCpu, PresentationState, PresentationWorld, finish_presentation,
};
use crate::sim::PresentedMoverPoses;

/// Ticks in one second of the script clock. A whole number, so tick `n` reads
/// `n / 60` exactly as rounded once, however long the run.
const TICKS_PER_SECOND: f64 = 60.0;

/// Draws a headless run's captures. The driver owns the simulated world and
/// the [`PresentationState`], as it does in a run that draws nothing, and
/// lends both.
pub(crate) struct CaptureRun {
    pub(super) renderer: Renderer,
    pub(super) prm_cache_root: PathBuf,
    pub(super) residency: ViewResidency,
    pub(super) cpu: PresentationCpu,
    /// Where the tick being presented draws each mover, for its riders' feet.
    pub(super) presented_mover_poses: PresentedMoverPoses,
    /// The pitch of the last aim a tick applied; 0 before any.
    pub(super) aim_pitch: f32,
    /// In tick order.
    pub(super) frames: Vec<CaptureFrame>,
    /// The first of `frames` not drawn yet.
    pub(super) next_frame: usize,
}

impl CaptureRun {
    /// Presents the installed level once at zero duration, whether or not a
    /// capture asks for tick 0, so asking changes nothing later.
    pub(crate) fn present_installed_level(
        &mut self,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        step_viewmodel_motion(ViewmodelStep::default(), presentation, world.script_ctx);
        self.present(0, 0.0, presentation, world)
    }

    /// Puts the script clock where `tick`'s frame reads it, before the tick
    /// simulates: at the tick's end, as play sets it before the ticks it runs.
    /// Then applies the ghost-link steps scripts queued before the tick.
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
        presentation.ghost_links.apply_pending_commands(script_ctx);
    }

    /// Presents the state `simulated` ended in, once its removals have run,
    /// and draws the captures that want it.
    pub(crate) fn end_tick(
        &mut self,
        simulated: SimulatedTick<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        self.aim_pitch = simulated.aim_pitch;
        self.settle_tick(simulated, presentation, world);
        let step = ViewmodelStep {
            ticks: 1,
            dt: simulated.dt,
            weapon_events: simulated.weapon_events,
            movement_events: simulated.movement_events,
        };
        step_viewmodel_motion(step, presentation, world.script_ctx);
        self.present(simulated.tick + 1, simulated.dt, presentation, world)
    }

    fn present(
        &mut self,
        completed_ticks: u32,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        self.advance_presentation(elapsed, presentation, world);
        self.draw_captures_at(completed_ticks, presentation, world)?;
        finish_presentation(presentation, true);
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
