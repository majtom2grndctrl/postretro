// The windowed frame loop: one `RedrawRequested` frame from timing through present.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md §5

mod client_tick;
#[cfg(feature = "dev-tools")]
mod dev_panels;
mod eye;
mod fixed_ticks;
mod frame_end;
mod frame_tail;
mod host_settle;
mod host_tick;
mod input_stage;
mod mirror_content;
pub(crate) mod named_drains;
mod net_view;
mod particles;
mod planar;
mod posed_frame;
mod render_prep;
mod scene_draws;
mod script_drain;
mod sounds;
#[cfg(test)]
pub(crate) mod source;
mod submit;
mod visibility;

use std::time::Instant;

use winit::event_loop::ActiveEventLoop;

use crate::netcode::frame_order;
use crate::startup::BootState;
use crate::{App, cpu_timing, netcode};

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

/// Runs one windowed frame. `window_event` dispatches `RedrawRequested` here
/// and does nothing after it, so an early `return` ends the frame.
///
/// A free function, not an `App` method: rustc codegens every method in its
/// self type's module, which would put this body back in the crate-root CGU
/// and recompile it on every main.rs edit.
pub(crate) fn redraw(app: &mut App, event_loop: &ActiveEventLoop) {
    // Fixed-timestep loop: accumulate wall-clock time, tick at
    // constant rate, interpolate for rendering.
    // See: context/lib/rendering_pipeline.md §1
    let now = Instant::now();
    // Lead control: a client's tick rate follows the host's input-playout
    // record within ±5%; single player and the host seat stay at exactly 1.
    // A reveal frame restarts it at 1. See: context/lib/networking.md
    // §Host input command queue (Lead control).
    let time_scale = netcode::client_time_scale(
        app.session.as_mut().and_then(|s| s.net_endpoint.as_mut()),
        app.boot_state == BootState::Settling,
    );
    app.frame_timing.set_time_scale(time_scale);
    let frame_result = app.frame_timing.begin_frame(now);
    let tick_dt = app.frame_timing.tick_dt();
    let frame_dt = frame_result.frame_dt;

    // CPU stage timing: frontend and early-returned frames never
    // commit. See: context/lib/rendering_pipeline.md §12
    app.cpu_timer.begin_frame(now);
    let cpu_stages = app.cpu_timer.stages();
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Housekeeping);
    // OS preference replies land ahead of the Input stage, so a
    // player write later this frame wins over them.
    app.poll_os_preferences();
    app.poll_window_mode_readback();
    // Every boot state, Booting and Splash included: retired stages (level
    // loads, and the upload threads of suspended renderers) join here once
    // finished, never on suspend or on any other frame path.
    app.poll_stage_retirements();

    #[cfg(feature = "observe-live")]
    app.drain_observe_live_requests();

    // Seat holds measure elapsed rendered time rather than fixed
    // simulation time: Frontend, Loading and Settling keep polling a
    // host even though none runs the simulation loop. Advance exactly
    // here, once per frame, because a Splash/install frame can drain the
    // transport more than once.
    app.advance_seat_hold_clock(frame_dt);
    // An ended host delivers its closing causes in every boot state.
    app.pump_closing_host_transport(std::time::Duration::from_secs_f32(frame_dt.max(0.0)));

    // Drain changed paths every frame so the watcher channel does
    // not back up even when the summary is empty. ScriptRuntime
    // checks them against the active dependency set before queuing
    // the serialized staged build.
    //
    // Guarded behind the per-boot signal "the splash logo frame has
    // presented this boot cycle" (`splash_frame >= 2`: frame 0 = black,
    // frame 1 = logo) — so reload draining never runs before the splash
    // logo paints, and a suspend→resume re-blocks it until the resumed
    // logo repaints (suspend resets `splash_frame` to 0). Past the logo
    // also guarantees the script runtime exists: the watcher starts in
    // the deferred mod init on the logo frame, and the runtime is
    // session-lifetime. See: context/lib/boot_sequence.md §1.
    if crate::startup::boot_allows_reload_drain(app.splash_frame >= 2) {
        app.drain_script_reload_requests();
    }

    // A Settling redraw that reaches the Running path below is the reveal
    // frame: its release was decided on the previous frame.
    let reveal_frame = app.boot_state == BootState::Settling;
    if !app.drive_boot_state_for_redraw(event_loop, frame_dt) {
        app.service_window_modes();
        return;
    }

    // Advance the timed-reaction scheduler's monotonic frame counter
    // after the boot/install boundary but before any same-frame UI
    // dispatch or gameplay ticks. A `levelLoad` wait enrolled at install,
    // held through Settling, therefore advances on the reveal redraw's
    // first tick. A UI wait enrolled below stamps the new counter and
    // remains protected from this redraw's ticks.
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

    // A Running frame: a load beside this level is polled once, never
    // waited on. Its stages draw nothing here, a ready bundle is held for
    // its caller, and a failure leaves this level Running.
    app.poll_beside_level_load(event_loop);

    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::Input);
    // Registry, layer, or host-tuning changes from earlier frames
    // rebuild the binding table before this frame's input reads it.
    app.refresh_effective_bindings();

    let times = begin_frame_clocks(app, now, &frame_result, tick_dt);

    let routing = input_stage::route_ui(app, frame_dt);
    if app.pending_exit_to_desktop {
        app.pending_exit_to_desktop = false;
        app.release_cursor_for_exit();
        log::info!("[Engine] Shutting down");
        event_loop.exit();
        return;
    }

    let input_stage::GameplayInput {
        snapshot: gameplay_snapshot,
        look_turn,
    } = input_stage::gameplay_input(app, &times, routing, reveal_frame);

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
    drop(stage_scope);
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::SnapshotApply);
    let applied = frame_order::run_snapshot_apply_stage(app, engine_frame, frame_dt);
    drop(stage_scope);
    // A client whose session ended in this frame's Control drain, or earlier
    // in this frame, runs nothing more in the host's level: no tick, crossing
    // or command drain. The leave's queued unload drains next frame.
    if app.level_stopped_by_session_end() {
        return;
    }
    let stage_scope = cpu_stages.scope(cpu_timing::FrameStage::FixedStep);
    let mut outcome = fixed_ticks::run(
        app,
        &script_ctx,
        gameplay_snapshot.as_ref(),
        &times,
        &cpu_stages,
    );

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
        return;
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
    // Handed over to `Render` when a renderer draws the frame.
    let prep_scope = cpu_stages.scope(cpu_timing::FrameStage::RenderPrep);
    if app.renderer.is_some() {
        let view = render_prep::FrameView {
            eye: &eye,
            visible: &visible_render,
        };
        #[cfg(feature = "dev-tools")]
        dev_panels::record_spatial_diagnostics(app, view);
        render_prep::run_bridges(app, &script_ctx, view, &times);
        let sh_drain_batch = match render_prep::stream_level(app, &visible_render) {
            Ok(batch) => batch,
            Err(err) => {
                app.exit_result = Err(err);
                event_loop.exit();
                return;
            }
        };
        scene_draws::collect(app, &script_ctx, view, times.alpha);
        #[cfg(feature = "dev-tools")]
        let debug_ui_frame = dev_panels::run(app, &script_ctx, view);
        submit::publish_ui(app, &script_ctx, &times);
        let inputs = submit::SubmitInputs {
            view,
            sh_drain_batch,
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
    frame_tail::report(
        app,
        visible_render,
        eye.camera.eye_position,
        reveal_frame,
        now,
    );
    drop(stage_scope);
    drop(cpu_stages);
    frame_tail::close(app);
    // Camera-route playback records the frame it presented, advances, and
    // ends the run after its last pose.
    #[cfg(feature = "dev-tools")]
    app.playback_end_frame(event_loop);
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
    #[cfg(feature = "dev-tools")]
    let frozen = app
        .renderer
        .as_ref()
        .is_some_and(|renderer| renderer.freeze_time());
    #[cfg(not(feature = "dev-tools"))]
    let frozen = false;
    let frame_anim_time =
        App::frame_anim_time(app.anim_time, frame_dt as f64, app.anim_time_scale, frozen);
    // Clear the dispatch baseline before Input can fire a UI reaction. Capture,
    // serialization and bridge sampling share this advanced, unclamped clock.
    let frame_script_delta = if frozen { 0.0 } else { frame_dt };
    let frame_script_time = app.script_time + f64::from(frame_script_delta);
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
