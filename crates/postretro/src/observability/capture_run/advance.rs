// The per-tick step of a capture run: presentation moves on by the tick just
// simulated, whether or not a capture draws it.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md

use postretro_ai::AiWeaponControllers;
use postretro_entities::{
    DataRegistry, EntityRegistry, MovementEmission, ScriptCtx, WeaponEmission,
};

use super::super::tick_loop::TICK_DT;
use super::CaptureRun;
use super::render_options::collision_budget;
use super::settle::SimulatedTick;
use crate::followed_player_pawn;
use crate::life_state_eye::LookTurn;
use crate::model_glow::FrameShots;
use crate::scene_presentation::{
    FrameStep, GlowInputs, PresentationState, PresentationWorld, StepSpan, advance,
};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::viewmodel::motion::{FrameClock, FrameInputs};
use crate::weapon_actions::TickOutcome;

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

    /// Moves presentation on by `elapsed` seconds, `span` of a tick, over the
    /// clocks the driver has set. Reads no wall clock.
    pub(super) fn advance_presentation(
        &mut self,
        span: StepSpan,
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
            span,
            frame_dt: elapsed,
            alpha: TICK_END,
            presentation_tick: PRESENTATION_TICK,
            mover_poses: &self.presented_mover_poses,
            collision_budget: collision_budget(),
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
pub(super) fn glow_inputs<'a>(
    npc_weapons: &'a AiWeaponControllers,
    shots: FrameShots<'a>,
) -> GlowInputs<'a> {
    GlowInputs {
        npc_weapons,
        suppressed: None,
        shots,
    }
}

/// What the player's weapon moves by over one step; the default is the installed
/// level's, over which nothing has happened.
#[derive(Clone, Copy)]
pub(super) struct WeaponStep<'a> {
    pub(super) ticks: u32,
    /// [`FrameClock::alpha`].
    pub(super) alpha: f32,
    /// Seconds.
    pub(super) dt: f32,
    pub(super) weapon_events: &'a [WeaponEmission],
    pub(super) movement_events: &'a [MovementEmission],
    /// What the tick did to the weapon; `None` where none ran.
    pub(super) outcome: Option<TickOutcome<'a>>,
}

impl Default for WeaponStep<'_> {
    fn default() -> Self {
        Self {
            ticks: 0,
            alpha: TICK_END,
            dt: 0.0,
            weapon_events: &[],
            movement_events: &[],
            outcome: None,
        }
    }
}

impl<'a> WeaponStep<'a> {
    /// `fraction` of the way from the last tick to one that has yet to tell of
    /// itself, `dt` seconds on.
    pub(super) fn between_ticks(dt: f32, fraction: f32) -> Self {
        Self {
            alpha: TICK_END + fraction,
            dt,
            ..Self::default()
        }
    }

    pub(super) fn of(simulated: SimulatedTick<'a>) -> Self {
        Self {
            ticks: 1,
            alpha: TICK_END,
            dt: simulated.dt,
            weapon_events: simulated.weapon_events,
            movement_events: simulated.movement_events,
            outcome: Some(simulated.weapon),
        }
    }

    fn clock(&self) -> FrameClock {
        FrameClock {
            tick_dt: TICK_DT,
            ticks: self.ticks,
            alpha: self.alpha,
            frame_dt: self.dt,
        }
    }
}

/// Moves the player's weapon on, drawn or not: its clips in the first-person view and
/// on the drawn body, and between them the motion that stands in for what no clip shows.
///
/// The sounds and reactions of the clip events passed go nowhere, as every other sound
/// and every reaction named for a gameplay event do in a headless run.
pub(super) fn step_weapon(
    step: WeaponStep<'_>,
    presentation: &mut PresentationState,
    script_ctx: &ScriptCtx,
    hit_zone_store: &HitZoneStore,
) {
    let content = script_ctx.data_registry.borrow();
    let clock = step.clock();
    let actions = &mut presentation.weapon_actions;
    let pawn = {
        let registry = script_ctx.registry.borrow();
        let pawn = followed_player_pawn(&registry);
        if let Some(outcome) = step.outcome {
            actions.observe_tick(
                &registry,
                &content,
                hit_zone_store,
                pawn,
                clock.tick_dt,
                outcome,
            );
        }
        actions.present_view(&registry, &content, hit_zone_store, pawn, None, clock);
        step_viewmodel_motion(step, presentation, &registry, &content);
        pawn
    };
    presentation.weapon_actions.present(
        &mut script_ctx.registry.borrow_mut(),
        &content,
        hit_zone_store,
        pawn,
        false,
        clock,
    );
}

/// Weapon actions show in full. The rest is view feel, which no capture shows, so its
/// scale is 0.
fn step_viewmodel_motion(
    step: WeaponStep<'_>,
    presentation: &mut PresentationState,
    registry: &EntityRegistry,
    content: &DataRegistry,
) {
    let actions = &presentation.weapon_actions;
    presentation.viewmodel_motion.advance(
        registry,
        content,
        FrameInputs {
            pawn: followed_player_pawn(registry),
            host_reload: actions.host_reload(),
            look: LookTurn::default(),
            weapon_events: step.weapon_events,
            movement_events: step.movement_events,
            resolved_clips: actions.view_clips(),
            swing: actions.swing_in_view(),
            view_feel_scale: 0.0,
            clock: step.clock(),
        },
    );
}

#[cfg(test)]
#[path = "advance_tests.rs"]
mod tests;
