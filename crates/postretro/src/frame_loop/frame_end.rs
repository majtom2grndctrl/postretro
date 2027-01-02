// Frame end: the removal pass and overlays, then the host send and the host's
// presented pawns, emergence and ghost membership.
// See: context/lib/entity_model.md §5 · context/lib/networking.md

use postretro_entities::{EntityId, ScriptCtx};

use super::FrameTimes;
use super::fixed_ticks::TickOutcome;
use crate::{App, impact_effects, netcode, sim};

/// Reaps the frame's removals, then selects the overlays and revive markers
/// that read what is left.
pub(super) fn run_removals(app: &mut App, script_ctx: &ScriptCtx, times: &FrameTimes) {
    let FrameTimes {
        frame_anim_time,
        frame_script_time,
        ..
    } = *times;
    // Terminal impact effects stay live through every post-catch-up
    // presentation/reaction drain. Reap them exactly once per
    // rendered frame, before replication and render observe state.
    impact_effects::run_end_of_frame_removal_pass(
        &mut script_ctx.registry.borrow_mut(),
        |removal| {
            let session = app.session.as_mut().expect("running session installed");
            let fired = removal.report_to_progress(&mut session.progress_tracker);
            session.pending_death_events.extend(fired);
        },
    );

    // Select/read shared facts after every frame-end consequence, including
    // zero-tick frames, and before either snapshots or rendering observe them.
    if !app.is_connected_client() {
        let session = app.session.as_mut().expect("running session installed");
        let registry = script_ctx.registry.borrow();
        if let Some(netcode::NetEndpoint::Host {
            server,
            allocator,
            replicable,
            ..
        }) = session.net_endpoint.as_mut()
        {
            netcode::update_host_overlay_roster(
                &mut session.host_overlay_fact_tracker,
                &mut session.scripting.impact_policy_runtime,
                &registry,
                allocator,
                replicable,
                &mut session.presentation_pool,
                &session.hit_zone_store,
                server,
                frame_script_time,
                frame_anim_time,
            );
        } else {
            session.host_overlay_fact_tracker.clear();
            let _ = session
                .scripting
                .impact_policy_runtime
                .update_damaged_enemy_overlays(
                    &mut session.presentation_pool,
                    &registry,
                    &session.hit_zone_store,
                    frame_anim_time,
                    [],
                    |_| false,
                );
        }
    }
    // Revive-marker range reads the authoritative pose the assist pass read;
    // anchors follow the presented pose below.
    app.select_host_revive_markers();
}

/// Sends the host snapshot, writes every presented pose, and clears the reload
/// feedback this frame's consumers sampled.
pub(super) fn send_and_present(
    app: &mut App,
    script_ctx: &ScriptCtx,
    outcome: &TickOutcome,
    hud_sampled_weapon: Option<EntityId>,
    times: &FrameTimes,
) {
    let FrameTimes {
        now,
        alpha,
        frame_anim_time,
        frame_script_time,
        ..
    } = *times;
    // Host serialize + send after terminal removals, so the
    // authoritative snapshot cannot carry an entity already reaped
    // this frame. No-op for the client and single-player.
    // Serialization precedes the clock advance; carry the script clock the
    // presentation bridges will sample later in this frame.
    let owner_projected_weapons =
        app.net_serialize_and_send(outcome.host_snapshot_due, frame_script_time);

    // Fix B: present connected-client pawns from the delay buffer at a delayed
    // fractional target, AFTER serialization read the authoritative poses and
    // BEFORE the render collectors read entities. Clocked off the host's own
    // authoritative tick plus the render sub-tick `alpha`, so the presented
    // pose varies smoothly per render frame instead of stepping at 60 Hz.
    app.host_present_client_pawns(alpha, frame_anim_time);
    app.anchor_host_revive_markers(frame_anim_time);
    // Every avatar is drawn where it stands this frame: a player's projectile
    // observed from another seat seeds its launch point from it, ahead of ghost
    // membership and every collector.
    app.seed_emergence_offsets(alpha);
    // What is not here for this machine's own player has no ghost for them either.
    app.withhold_hidden_items();
    // Every presented pose is written: ghost membership reads them, ahead of the
    // render collectors.
    app.update_ghost_links(alpha, now);

    // Advance each reload-endpoint consumer only after it sampled
    // this frame. Catch-up endpoints remain queued in tick order.
    if let Some(weapon) = hud_sampled_weapon {
        sim::clear_reload_feedback_for_weapon(&mut script_ctx.registry.borrow_mut(), weapon);
    }
    sim::clear_owner_reload_feedback_for_weapons(
        &mut script_ctx.registry.borrow_mut(),
        &owner_projected_weapons,
    );
}
