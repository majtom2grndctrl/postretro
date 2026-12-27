// The frame's eye: UI focus, the presented aim, view feel and viewmodel motion,
// then the fluid eye and the audio step that read it.
// See: context/lib/movement.md · context/lib/audio.md §3

use postretro_entities::ScriptCtx;

use super::FrameTimes;
use super::fixed_ticks::TickOutcome;
use crate::camera::RenderCamera;
use crate::frame_eye::FrameEye;
use crate::life_state_eye::LookTurn;
use crate::viewmodel::motion::FrameInputs;
use crate::{App, PresentedAimPose, followed_player_pawn, frame_eye, sound_events};

/// Assembles the one eye render and audio share, and advances the viewmodel's
/// motion beside it.
pub(super) fn assemble(
    app: &mut App,
    script_ctx: &ScriptCtx,
    outcome: &TickOutcome,
    presented_aim: PresentedAimPose,
    look_turn: LookTurn,
    times: &FrameTimes,
) -> FrameEye {
    #[cfg(feature = "dev-tools")]
    let now = times.now;
    let FrameTimes {
        frame_dt,
        tick_dt,
        alpha,
        ..
    } = *times;
    // Reconcile the input seam + focus with the modal stack's top
    // capture mode, now that every command drain this frame has
    // settled the stack. A capturing top tree gates player controls,
    // freezes lower UI layers, and releases the cursor (`InputFocus::Menu`);
    // an empty/passthrough top hands input back to gameplay.
    app.reconcile_ui_focus();
    app.apply_frontend_menu_camera_pose_if_present();

    // Camera-route playback picks this world frame's pose and frame mark
    // before the streaming step drains.
    #[cfg(feature = "dev-tools")]
    app.playback_begin_world_frame(now);
    // Gameplay rendering shares the pose used by post-loop shots.
    // A frontend menu opened by this frame's reactions has its own
    // camera hold, applied above after the command drains settle.
    let mut presented_aim = app.render_aim_pose(presented_aim);
    if app.is_connected_client() && !app.frontend_menu_is_present() {
        presented_aim.position = app.life_state_eye.render(
            &script_ctx.registry.borrow(),
            presented_aim.position,
            alpha,
            frame_dt,
        );
    }

    // M15 Phase 3 Task 5: the connected client's local-pawn presentation
    // offset is already baked into the camera pose `frame_timing` carries
    // (folded in at the tick-rate camera-follow seam, where the offset
    // also decays once per tick). So the interpolated eye IS the presented
    // eye — re-adding the offset here would double-count it and re-introduce
    // the ∝-velocity oscillation it was moved to fix. `frame_timing`
    // interpolates between consecutive PRESENTED poses, so the smoothed
    // correction reaches the view matrix, camera uniforms, cell locator,
    // and portal apex continuously across each reconcile snap.
    // Single-player and the host carry a ZERO offset, so this is the bare
    // interpolated eye for them, unchanged.
    let presented_eye = presented_aim.position;

    // View-feel assembly (movement.md D1/D5/D6) runs once per frame,
    // here, ahead of the audio step: render and the audio listener
    // read this one evaluated eye (`audio.md` §3). View feel only runs
    // when the camera-following pawn carries `view_feel`; another
    // pawn's preset must not leak onto the selected camera.
    // A camera route draws its pose at its own FOV with no view feel, so the
    // render eye is the pose's eye.
    let playing_route_hfov = route_hfov(app);
    let view_feel_driver = match playing_route_hfov {
        Some(_) => None,
        None => frame_eye::view_feel_driver(
            &script_ctx.registry.borrow(),
            presented_eye.y,
            app.camera.position.y,
            tick_dt,
            alpha,
        ),
    };
    let view_feel_scale = app
        .session
        .as_ref()
        .and_then(|session| session.options_bridge.resolved())
        .map(|resolved| resolved.presented_view_feel_scale())
        .unwrap_or(1.0);
    let eye_inputs = presented_aim.frame_eye_inputs(
        app.camera.aspect(),
        playing_route_hfov.unwrap_or(crate::camera::HFOV),
        view_feel_driver,
        &outcome.movement_edges,
        frame_dt,
        view_feel_scale,
    );
    // A camera-route recording holds this frame's view before view feel,
    // stamped with the frame's start; its present decides whether it records.
    #[cfg(feature = "dev-tools")]
    app.playback_record_eye(now, &eye_inputs);
    let eye = frame_eye::assemble_frame_eye(
        eye_inputs,
        frame_eye::ViewFeelTracking {
            state: &mut app.view_feel_state,
            followed_pawn: &mut app.view_feel_followed_pawn,
            descriptor: &mut app.view_feel_descriptor,
        },
    );
    // Beside the eye, so every frame that ticked advances it exactly once,
    // whether or not it goes on to draw a weapon.
    {
        let registry = script_ctx.registry.borrow();
        app.presentation.viewmodel_motion.advance(
            &registry,
            &script_ctx.data_registry.borrow(),
            FrameInputs {
                pawn: followed_player_pawn(&registry),
                host_reload: app.presentation.weapon_actions.host_reload(),
                look: look_turn,
                weapon_events: &outcome.weapon_script_events,
                movement_events: &outcome.movement_events,
                resolved_clips: app.presentation.weapon_actions.view_clips(),
                swing: app.presentation.weapon_actions.swing_in_view(),
                // A camera route shows no view feel, the weapon's included, so
                // every run of it draws the weapon alike.
                view_feel_scale: match playing_route_hfov {
                    Some(_) => 0.0,
                    None => view_feel_scale,
                },
                clock: times.weapon_clock(),
            },
        );
    }
    // After every presented pose and ahead of whatever samples a drawn body.
    app.present_weapon_bodies(times.weapon_clock());

    eye
}

/// Advances the fluid eye, then steps audio from the same rendered eye.
pub(super) fn step_audio(app: &mut App, render_camera: &RenderCamera, times: &FrameTimes) {
    let FrameTimes {
        frame_dt, alpha, ..
    } = *times;
    // Camera-eye fluid tint and muffle key on this same effective render eye,
    // advanced once per presented frame, ahead of the audio step.
    app.update_fluid_eye(render_camera.eye_position, frame_dt);

    // Audio step — third in frame order (Input → Game logic →
    // Audio → Render → Present, development_guide.md §4.3). Runs after
    // game logic settles every entity and before render. The listener
    // is the rendered eye this frame assembled, converted to the primitive
    // `ListenerState` at this call site (the boundary carries no glam).
    // Guarded for the silent (init-failed) case. The anchor resolver
    // places each positional voice at its emitter's
    // render-interpolated pose this frame.
    let listener_registry = app
        .session
        .as_ref()
        .map(|session| session.scripting.script_ctx.registry.clone());
    if let (Some(registry), Some(audio)) = (
        listener_registry,
        app.session
            .as_mut()
            .and_then(|session| session.audio.as_mut()),
    ) {
        let registry = registry.borrow();
        let listener = frame_eye::listener_for(
            render_camera,
            sound_events::listener_attached_key(&registry),
        );
        let mut scene = sound_events::AnchorScene {
            registry: &registry,
            world: app.level.as_ref(),
            movers: &mut app.presentation.kinematic_mover_render,
        };
        if let Some(muffle) = app.presentation.fluid_eye.take_muffle_change() {
            audio.set_world_muffle(muffle);
        }
        audio.update(listener, frame_dt, |key| scene.presented_point(key, alpha));
    }
}

/// The playing camera route's horizontal FOV this frame: none without a route,
/// and always in a build without playback.
fn route_hfov(app: &App) -> Option<f32> {
    #[cfg(feature = "dev-tools")]
    return app.playback.route_view().map(|view| view.hfov);
    #[cfg(not(feature = "dev-tools"))]
    {
        let _ = app;
        None
    }
}
