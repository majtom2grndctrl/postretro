// Posing the presented frame after its ticks: glides, body and riders, the
// presented aim, and a client's pose inputs.
// See: context/lib/entity_model.md §5 · context/lib/networking.md

use postretro_entities::ScriptCtx;

use super::FrameTimes;
use super::fixed_ticks::TickOutcome;
use crate::{App, PresentedAimPose};

pub(super) struct PosedFrame {
    /// The gameplay aim this frame presents, before render-only overrides.
    pub(super) presented_aim: PresentedAimPose,
    /// Connected-client sounds derived outside the event drains (reload edges).
    pub(super) client_sounds: Vec<postretro_audio::SoundRequest>,
}

/// Poses the frame at its render sub-tick. A client's post-loop shots append
/// their weapon events to `outcome`.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    outcome: &mut TickOutcome,
    times: &FrameTimes,
) -> PosedFrame {
    let FrameTimes {
        frame_dt,
        tick_dt,
        alpha,
        frame_anim_time,
        ..
    } = *times;
    let mut client_sounds: Vec<postretro_audio::SoundRequest> = Vec::new();
    // Before the first reader of a mover's presented pose: the aim's yaw
    // residual, remote riders, foot probes, audio and the render collectors.
    app.advance_mover_correction_glides(frame_dt);
    app.place_local_pawn_body(alpha, frame_dt);
    app.present_rider_feet(alpha, frame_anim_time);

    // Regression: a turntable's transform slerps through this tick while
    // carry_yaw previously held the local view until the next input seam.
    let presented_aim = app.presented_aim_pose(alpha);
    let render_camera_yaw = presented_aim.yaw;

    // Task 6 client remote interpolation: sample each remote entity's
    // buffer at `estimated_server_tick - interpolation_delay` and write the
    // interpolated pose through the registry's remote-presentation helper.
    // Runs AFTER the tick loop (so the stage-0 `snapshot_transforms` does
    // not clobber the previous/current pair this writes) and BEFORE the
    // render stage reads entities, so the renderer stays read-only.
    // No-op for single-player and the host.
    app.net_sample_remote_interpolation(frame_dt, frame_anim_time, alpha);
    app.release_observer_weapon_cues();
    app.present_body_weapons(alpha, tick_dt);
    app.update_repointed_weapon_attachments(script_ctx, &outcome.repointed_pawns);
    // Connected clients skip the authoritative `simulate_tick`, so
    // generate renderer-facing pose inputs here from the freshly
    // interpolated displayed transforms. These transient mesh fields
    // are client presentation only and never enter replication.
    app.update_client_presentation_pose_inputs(frame_anim_time, render_camera_yaw, alpha);
    app.update_client_overlay_anchors(script_ctx, frame_anim_time);
    app.update_client_revive_markers(frame_anim_time);
    app.run_client_fire_path_post_loop(
        frame_dt,
        frame_anim_time,
        presented_aim,
        &mut outcome.weapon_script_events,
    );
    if app.is_connected_client() {
        app.observe_client_weapon_edges(&mut client_sounds);
    }
    // Observed impact cues burst here, once, in the frame they present: the
    // cue list is cleared every frame in `net_poll_and_apply` and filled by
    // `release_observer_weapon_cues` after remote sampling. Only a connected
    // client receives cues, so other roles skip the registry borrow.
    if app.is_connected_client() {
        app.spawn_observer_impact_bursts(&mut script_ctx.registry.borrow_mut(), tick_dt);
        outcome.moments.observe(
            &script_ctx.registry.borrow(),
            app.remote_player_presentation.render_server_tick,
            tick_dt,
        );
    }

    // After the frame's ticks, and ahead of its sounds and the motion layer.
    app.present_weapon_view(times.weapon_clock());

    PosedFrame {
        presented_aim,
        client_sounds,
    }
}
