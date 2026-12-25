// The per-tick step of a capture run: presentation moves on by the tick just
// simulated, whether or not a capture draws it.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md

use postretro_ai::AiRuntime;
use postretro_entities::{MovementEmission, ScriptCtx, WeaponEmission};

use super::CaptureRun;
use crate::followed_player_pawn;
use crate::life_state_eye::LookTurn;
use crate::model_glow::FrameShots;
use crate::scene_presentation::{
    FrameStep, GlowInputs, PresentationState, PresentationWorld, advance,
};
use crate::sound_events::ReloadReading;
use crate::viewmodel::motion::{FrameClock, FrameInputs};

/// A tick presents its end state, never a blend with the one before it.
pub(super) const TICK_END: f32 = 1.0;

/// No net endpoint, so no replicated timing to present against.
pub(super) const PRESENTATION_TICK: f64 = 0.0;

impl CaptureRun {
    /// Attaches status effects' emitters to the entities that hold the statuses
    /// now; the next [`Self::advance_presentation`] emits from them. Their
    /// sounds go nowhere: the run plays none.
    pub(crate) fn present_statuses(
        elapsed: f32,
        presentation: &mut PresentationState,
        script_ctx: &ScriptCtx,
    ) {
        let registry = script_ctx.registry.borrow();
        presentation.status_presentation.update(
            &registry,
            registry.local_player_movement_pawn(),
            elapsed * 1000.0,
            &mut Vec::new(),
        );
    }

    /// Moves presentation on by `elapsed` seconds over the clocks the driver
    /// has set. Reads no wall clock.
    pub(super) fn advance_presentation(
        &mut self,
        elapsed: f32,
        glow: GlowInputs<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) {
        presentation.ghost_links.step_elapsed(elapsed);
        let sources = presentation.ghost_links.single_player_sources();
        presentation
            .ghost_links
            .present_frame(world.script_ctx, sources, TICK_END);
        let step = FrameStep {
            frame_dt: elapsed,
            script_delta: elapsed,
            alpha: TICK_END,
            presentation_tick: PRESENTATION_TICK,
        };
        advance(
            presentation,
            &mut self.renderer,
            world,
            step,
            glow,
            &self.cpu,
        );
    }
}

/// What `shots` and their holders glow by. Nothing predicts a charge here, so
/// none is suppressed.
pub(super) fn glow_inputs<'a>(ai: &'a AiRuntime, shots: FrameShots<'a>) -> GlowInputs<'a> {
    GlowInputs {
        ai,
        suppressed: None,
        shots,
    }
}

/// What the first-person weapon moves by over one step; the default is the
/// installed level's, over which nothing has happened.
#[derive(Clone, Copy, Default)]
pub(super) struct ViewmodelStep<'a> {
    pub(super) ticks: u32,
    /// Seconds.
    pub(super) dt: f32,
    pub(super) weapon_events: &'a [WeaponEmission],
    pub(super) movement_events: &'a [MovementEmission],
}

/// Moves the first-person weapon on, drawn or not. Weapon actions show in
/// full. The rest is view feel, which no capture shows, so its scale is 0.
pub(super) fn step_viewmodel_motion(
    step: ViewmodelStep<'_>,
    presentation: &mut PresentationState,
    script_ctx: &ScriptCtx,
) {
    let registry = script_ctx.registry.borrow();
    presentation.viewmodel_motion.advance(
        &registry,
        &script_ctx.data_registry.borrow(),
        FrameInputs {
            pawn: followed_player_pawn(&registry),
            host_reload: ReloadReading::Absent,
            look: LookTurn::default(),
            weapon_events: step.weapon_events,
            movement_events: step.movement_events,
            view_feel_scale: 0.0,
            clock: FrameClock {
                tick_dt: step.dt,
                ticks: step.ticks,
                alpha: TICK_END,
                frame_dt: step.dt,
            },
        },
    );
}

#[cfg(test)]
#[path = "advance_tests.rs"]
mod tests;
