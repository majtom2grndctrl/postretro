// The windowed frame loop: one `RedrawRequested` frame from timing through present.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md §5

#[cfg(test)]
mod action_key_recipe_tests;
#[cfg(test)]
mod action_key_revive_tests;
#[cfg(test)]
#[path = "fixtures/action_key_scene.rs"]
mod action_key_scene;
#[cfg(test)]
mod action_prompt_hud_tests;
mod client_tick;
#[cfg(feature = "dev-tools")]
mod dev_panels;
pub(crate) mod event_moments;
mod eye;
mod fixed_ticks;
mod frame_end;
mod frame_tail;
mod held_steps;
mod host_settle;
mod host_tick;
mod input_stage;
#[cfg(all(test, feature = "dev-tools"))]
mod input_timeline_tests;
pub(crate) mod named_drains;
mod net_view;
#[cfg(test)]
#[path = "offscreen_frame_tests.rs"]
pub(crate) mod offscreen_frame;
mod posed_frame;
mod prologue;
mod render_prep;
mod script_drain;
mod sounds;
#[cfg(test)]
pub(crate) mod source;
mod streaming_step;
mod submit;
#[cfg(test)]
pub(crate) mod tapped_triggers_tests;
#[cfg(all(test, feature = "dev-tools"))]
mod trade_press_tests;
mod visibility;

use std::time::Instant;

use postretro_entities::ScriptCtx;
use postretro_stage_timing::{StageFrame, StageScope};
use winit::event_loop::ActiveEventLoop;

use crate::frame_eye::FrameEye;
use crate::netcode::frame_order;
use crate::render_preparation::VisibleRenderPreparation;
use crate::scene_presentation::FrameView;
use crate::startup::{BootState, LoopExit};
use crate::viewmodel::motion::FrameClock;
use crate::{App, cpu_timing};
use prologue::{BootDispatch, RedrawClock};

/// The frame's clocks, fixed before its Input stage reads them.
#[derive(Clone, Copy)]
struct FrameTimes {
    /// The frame's start.
    now: Instant,
    frame_dt: f32,
    tick_dt: f32,
    /// Fixed ticks this frame runs.
    ticks: u32,
    /// Render sub-tick: 0 is the previous tick's state, 1 the latest.
    alpha: f32,
    frame_anim_time: f64,
    frame_script_delta: f32,
    frame_script_time: f64,
    /// The dev-tools clock freeze is on.
    frozen: bool,
}

impl FrameTimes {
    /// Where the frame falls between ticks, for the weapon clips and the first-person
    /// weapon's motion.
    fn weapon_clock(&self) -> FrameClock {
        FrameClock {
            tick_dt: self.tick_dt,
            ticks: self.ticks,
            alpha: self.alpha,
            frame_dt: self.frame_dt,
        }
    }
}

/// What a Running frame's game half leaves for its render prep and its draw.
struct GameFrame {
    script_ctx: ScriptCtx,
    times: FrameTimes,
    outcome: fixed_ticks::TickOutcome,
    eye: FrameEye,
    visible: VisibleRenderPreparation,
}

/// Runs one windowed frame. `window_event` dispatches `RedrawRequested` here
/// and does nothing after it, so an early `return` ends the frame.
///
/// A free function, not an `App` method: rustc codegens every method in its
/// self type's module, which would put this body back in the crate-root CGU
/// and recompile it on every main.rs edit.
pub(crate) fn redraw(app: &mut App, event_loop: &ActiveEventLoop) {
    // Fixed timestep: accumulate time, tick at a constant rate, interpolate.
    // See: context/lib/rendering_pipeline.md §1
    let clock = prologue::begin_frame_clock(app);
    let cpu_stages = app.cpu_timer.stages();
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Housekeeping);
    let BootDispatch::Continue {
        clock,
        commit_frame,
    } = prologue::run_boot_dispatch(app, event_loop, clock)
    else {
        return;
    };
    let now = clock.now;
    let frame_dt = clock.frame_result.frame_dt;

    // Advance the timed-reaction scheduler's monotonic frame counter
    // after the boot/install boundary but before any same-frame UI
    // dispatch or gameplay ticks. A `levelLoad` wait this redraw's commit
    // enrolled advances on the level's first tick. A UI wait enrolled below
    // stamps the new counter and stays protected from this redraw's ticks.
    // Distinct from `frame_timing.begin_frame`.
    if let Some(session) = app.session.as_ref() {
        session.scripting.scheduler.begin_frame();
    }
    let options_menu_was_open = app.options_menu_is_top();

    if matches!(
        app.boot_state,
        BootState::Frontend | BootState::FirstLaunchHold
    ) {
        // Frontend has no world but is not a peerless state: keep an
        // installed endpoint alive before frontend-only game logic.
        // The first-launch hold runs the same world-less frame with
        // only the accessibility panel on the stack.
        let _ = app.poll_world_less_transport(frame_dt);
        if !app.run_frontend_ui_logic(event_loop, frame_dt, options_menu_was_open) {
            return;
        }
        app.render_frontend_frame(event_loop, now);
        app.finish_first_launch_hold_if_closed();
        return;
    }

    // A Running frame: the seam the last frame picked starts its load, and a
    // load beside this level is polled once, never waited on. Its stages draw
    // nothing here, a ready bundle is held for its caller, and a failure leaves
    // this level Running.
    app.dispatch_prefetch_target();
    app.poll_beside_level_load(event_loop);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Input);
    let Some(game) = run_game(
        app,
        event_loop,
        &clock,
        commit_frame,
        options_menu_was_open,
        &cpu_stages,
        stage_scope,
    ) else {
        return;
    };
    let visible_render = &game.visible;
    // Handed over to `Render` when a renderer draws the frame.
    let mut prep_scope = Some(cpu_stages.scope(cpu_timing::FrameStage::RenderPrep));
    app.count_what_a_swap_drew_missing(&visible_render.visible_cells);
    app.step_seams(visible_render.stats.camera_cell);
    if app.renderer.is_some() {
        let view = FrameView {
            eye: &game.eye,
            visible: visible_render,
        };
        #[cfg(feature = "dev-tools")]
        dev_panels::record_spatial_diagnostics(app, view);
        app.settle_held_prefetch();
        let prepared = render_prep::run(app, &game, &cpu_stages, &mut prep_scope);
        if let Err(err) = prepared {
            app.exit_result = Err(err);
            event_loop.exit();
            return;
        }
        #[cfg(feature = "dev-tools")]
        let debug_ui_frame = dev_panels::run(app, &game.script_ctx, view);
        submit::publish_ui(app, &game.script_ctx, &game.times);
        let inputs = submit::SubmitInputs {
            view,
            #[cfg(feature = "dev-tools")]
            debug_ui_frame,
        };
        if let Err(err) = submit::render_and_present(app, inputs, &cpu_stages, prep_scope) {
            app.exit_result = Err(err);
            event_loop.exit();
            return;
        }
    } else {
        drop(prep_scope);
    }

    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::FrameTail);
    let eye_position = game.eye.camera.eye_position;
    frame_tail::report(app, game.visible, eye_position, commit_frame, now);
    drop(stage_scope);
    drop(cpu_stages);
    frame_tail::close(app);
    // Camera-route playback records the frame it presented, advances, and
    // ends the run after its last pose.
    #[cfg(feature = "dev-tools")]
    app.playback_end_frame(event_loop);
}

/// A Running frame's game half: input and fixed ticks through what its eye
/// sees. `input_scope` is the frame's open Input stage. `None` when the frame
/// ends here: the session is exiting, or the level stopped under it.
fn run_game(
    app: &mut App,
    event_loop: &impl LoopExit,
    clock: &RedrawClock,
    commit_frame: bool,
    options_menu_was_open: bool,
    cpu_stages: &StageFrame<cpu_timing::FrameStage>,
    input_scope: StageScope<'_, cpu_timing::FrameStage>,
) -> Option<GameFrame> {
    // Registry, layer, or host-tuning changes from earlier frames
    // rebuild the binding table before this frame's input reads it.
    app.refresh_effective_bindings();

    let RedrawClock {
        now,
        frame_result,
        tick_dt,
    } = clock;
    let frame_dt = frame_result.frame_dt;
    let times = begin_frame_clocks(app, *now, frame_result, *tick_dt);

    let routing = input_stage::route_ui(app, frame_dt);
    if app.pending_exit_to_desktop {
        app.pending_exit_to_desktop = false;
        app.release_cursor_for_exit();
        log::info!("[Engine] Shutting down");
        event_loop.exit();
        return None;
    }

    let input_stage::GameplayInput {
        snapshot: gameplay_snapshot,
        look_turn,
    } = input_stage::gameplay_input(app, &times, routing, commit_frame);

    // The script tranche lives on `Session` (built post-first-pixel).
    // Clone the `ScriptCtx` handle once for this Game-logic phase (cheap
    // `Rc` bump) so the many `script_ctx.*` reads below borrow nothing of
    // `app`; the non-`Clone` session subsystems are reached through
    // disjoint scoped `app.session.as_mut()` borrows at each site.
    let script_ctx = app
        .session
        .as_ref()
        .expect("running session installed")
        .scripting
        .script_ctx
        .clone();

    // Bump the engine frame counter once per Game logic phase.
    // Reserved for primitives that need a per-frame ordering stamp.
    // See: context/lib/scripting.md
    script_ctx.frame.set(script_ctx.frame.get().wrapping_add(1));
    let engine_frame = script_ctx.frame.get();

    // Net poll (M15 Phase 1): non-blocking, once per frame, BEFORE
    // the catch-up tick loop. The client applies received
    // host-authoritative snapshots into the registry here so the
    // render below reflects this frame's replicated state. The host's
    // serialize + send runs AFTER the tick loop (post-loop, beside
    // the other drains). Single-player → inert no-op. See
    // `context/lib/entity_model.md` §6, development_guide §4.3.
    //
    // Driven through `netcode::frame_order` so the apply-before-detect
    // order is owned by one seam: the witness minted here is the only key
    // to the crossing stage below, so inverting the two is a type error.
    drop(input_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::SnapshotApply);
    let applied = frame_order::run_snapshot_apply_stage(app, engine_frame, frame_dt);
    drop(stage_scope);
    // A client whose session ended in this frame's Control drain, or earlier
    // in this frame, runs nothing more in the host's level: no tick, crossing
    // or command drain. The leave's queued unload drains next frame.
    if app.level_stopped_by_session_end() {
        return None;
    }
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::FixedStep);
    let mut outcome = fixed_ticks::run(
        app,
        &script_ctx,
        gameplay_snapshot.as_ref(),
        &times,
        cpu_stages,
    );
    outcome.seam_door_events = app.evaluate_seams(times.now);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Presentation);
    let posed_frame::PosedFrame {
        presented_aim,
        client_sounds,
    } = posed_frame::run(app, &script_ctx, &mut outcome, &times);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Audio);
    let mover_edges = sounds::run(app, &script_ctx, &outcome, client_sounds, &times);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::ScriptDrain);
    script_drain::drain_events(app, &script_ctx, &outcome, mover_edges);
    // A leave landed in that drain: the level stops before its crossings.
    if app.level_stopped_by_session_end() {
        return None;
    }

    let hud_sampled_weapon = script_drain::settle_slots(
        app,
        &script_ctx,
        engine_frame,
        applied,
        options_menu_was_open,
        frame_dt,
    );

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::FrameEndRemoval);
    frame_end::run_removals(app, &script_ctx, &times);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::HostSend);
    frame_end::send_and_present(app, &script_ctx, &outcome, hud_sampled_weapon, &times);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Eye);
    let eye = eye::assemble(app, &script_ctx, &outcome, presented_aim, look_turn, &times);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Audio);
    eye::step_audio(app, &eye.camera, &times);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Visibility);
    let visible_render = visibility::run(app, &script_ctx, &eye.camera, &times);
    drop(stage_scope);
    Some(GameFrame {
        script_ctx,
        times,
        outcome,
        eye,
        visible: visible_render,
    })
}

impl App {
    /// The dev-tools clock freeze is on.
    fn clocks_frozen(&self) -> bool {
        #[cfg(feature = "dev-tools")]
        {
            self.renderer
                .as_ref()
                .is_some_and(|renderer| renderer.freeze_time())
        }
        #[cfg(not(feature = "dev-tools"))]
        {
            false
        }
    }

    /// How far a frame of `frame_dt` moves the script clock, and what it then
    /// reads.
    fn frame_script_clock(&self, frame_dt: f32) -> (f32, f64) {
        let delta = if self.clocks_frozen() { 0.0 } else { frame_dt };
        (delta, self.presentation.script_time + f64::from(delta))
    }

    /// Scripts read the frame begun last, before its ticks set their clock. For
    /// a swap's commit: what it starts starts on the clock this frame ticks and
    /// draws by.
    pub(crate) fn bring_script_time_to_frame(&self) {
        if let Some(session) = self.session.as_ref() {
            let (_, script_time) = self.frame_script_clock(self.frame_timing.frame_dt());
            let ctx = &session.scripting.script_ctx;
            ctx.presentation_script_time.set(script_time);
        }
    }
}

/// Reads the freeze switch, computes the clocks this frame shares, and opens
/// the frame's presentation overrides on them.
fn begin_frame_clocks(
    app: &App,
    now: Instant,
    frame_result: &crate::frame_timing::FrameTickResult,
    tick_dt: f32,
) -> FrameTimes {
    let frame_dt = frame_result.frame_dt;
    // The frame's animation sample clock is a single value shared by
    // game-side hit-zone pose resolution and render collection. It is
    // computed before game logic so same-tick animation switches hit
    // with the exact stamp the visible frame will resolve.
    let frozen = app.clocks_frozen();
    let frame_anim_time = App::frame_anim_time(
        app.presentation.anim_time,
        frame_dt as f64,
        app.anim_time_scale,
        frozen,
    );
    // Clear the dispatch baseline before Input can fire a UI reaction. Capture,
    // serialization and bridge sampling share this advanced, unclamped clock.
    let (frame_script_delta, frame_script_time) = app.frame_script_clock(frame_dt);
    if let Some(session) = app.session.as_ref() {
        let ctx = &session.scripting.script_ctx;
        ctx.presentation_overrides.borrow_mut().begin_frame();
        ctx.presentation_script_time.set(frame_script_time);
    }
    FrameTimes {
        now,
        frame_dt,
        tick_dt,
        ticks: frame_result.ticks,
        alpha: frame_result.alpha,
        frame_anim_time,
        frame_script_delta,
        frame_script_time,
        frozen,
    }
}
