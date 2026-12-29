// The catch-up tick loop: one fixed tick per accumulated step, on the client
// or the host path, and what the ticks leave for the later stages.
// See: context/lib/entity_model.md §5

use std::collections::HashMap;

use glam::Vec3;
use postretro_entities::{EntityId, ScriptCtx};
use postretro_sim::sim::hold::HeldTick;
use postretro_sim::trigger_bindings::TriggerResidualHandle;
use postretro_sim::trigger_system::PlayerId;
use postretro_stage_timing::StageFrame;

use super::event_moments::{EventCounts, EventMoments};
use super::held_steps::HostStep;
use super::{FrameTimes, client_tick, host_tick};
use crate::input::{Action, ActionSnapshot, ButtonState, TickSnapshots};
use crate::sim_intents::SimIntents;
use crate::{
    App, apply_mover_yaw_carry, build_sim_command, camera, cpu_timing, followed_player_pawn,
    has_player_pawn, local_player_ground, local_wieldable_occupancy, netcode,
    resolve_crouch_intent, resolve_sprint_intent, sim, trigger_system, view_feel,
};

/// App-side residual and post-tick events accumulated across all ticks;
/// drained after the loop against fully-settled world state. Direct trigger
/// consequential work instead executes and rechecks inside each fixed tick.
/// Weapon and reload events share one stream so catch-up ticks stay ordered.
/// See: context/lib/entity_model.md §5
#[derive(Default)]
pub(super) struct TickOutcome {
    pub(super) movement_events: Vec<postretro_sim::emission::MovementEmission>,
    pub(super) movement_edges: Vec<view_feel::TimedMovementEdge>,
    pub(super) ai_events: Vec<postretro_sim::emission::AiEmission>,
    pub(super) weapon_script_events: Vec<postretro_sim::emission::WeaponEmission>,
    /// These edges are populated only by the authoritative host
    /// tick. Connected clients run the shared mover driver but
    /// never enqueue host-local mover audio.
    pub(super) mover_events: Vec<(crate::kinematic_mover::MoverEventKind, u32)>,
    pub(super) trigger_residuals: Vec<(TriggerResidualHandle, EntityId, PlayerId, Vec<PlayerId>)>,
    pub(super) teleport_residuals: Vec<postretro_sim::teleporter_system::TeleportResidual>,
    pub(super) seam_residuals: Vec<postretro_sim::seam_system::SeamArriveResidual>,
    /// What the seams' doors told, asked once after the frame's last tick.
    pub(super) seam_door_events: Vec<postretro_sim::seam_system::SeamDoorEvent>,
    pub(super) player_event_residuals: Vec<postretro_sim::player_events::PlayerEventResidual>,
    pub(super) repointed_pawns: Vec<EntityId>,
    /// Death-event names accumulate here and join the sequence-aware
    /// post-tick batch in the script drain, so a `progress` reaction naming a sequence
    /// resolves.
    pub(super) death_events: Vec<String>,
    /// When each event above that has an emitter happened.
    pub(super) moments: EventMoments,
    pub(super) host_snapshot_due: bool,
}

impl TickOutcome {
    /// Date what the tick just run raised.
    fn end_tick(&mut self, script_ctx: &ScriptCtx) {
        let raised = EventCounts {
            movement: self.movement_events.len(),
            ai: self.ai_events.len(),
            weapon: self.weapon_script_events.len(),
            movers: self.mover_events.len(),
        };
        self.moments.end_tick(&script_ctx.registry.borrow(), raised);
    }
}

/// One fixed tick's command, before the client or host path runs it.
pub(super) struct TickCommand {
    pub(super) index: u32,
    pub(super) command: sim::SimCommand,
    pub(super) has_player_pawn: bool,
    pub(super) trigger_use_edges: HashMap<PlayerId, bool>,
    pub(super) touch_drop_edges: HashMap<PlayerId, bool>,
}

/// Runs the frame's fixed ticks on `gameplay_snapshot` and sums their CPU
/// stages under the fixed step.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    gameplay_snapshot: Option<&TickSnapshots>,
    times: &FrameTimes,
    cpu_stages: &StageFrame<cpu_timing::FrameStage>,
) -> TickOutcome {
    let FrameTimes {
        tick_dt,
        ticks,
        frame_dt,
        ..
    } = *times;
    // Per-tick stage values, summed over this frame's ticks.
    let sim_cpu =
        postretro_stage_timing::StageFrame::<postretro_sim::sim::cpu_stages::SimStage>::new(
            app.cpu_timer.gate(),
        );
    let prediction_cpu = postretro_stage_timing::StageFrame::<cpu_timing::PredictionStage>::new(
        app.cpu_timer.gate(),
    );
    // Frame-end removals append to the session buffer after this frame's
    // death-event drain, so take that carryover now rather than running game
    // logic during render.
    let mut outcome = TickOutcome {
        death_events: std::mem::take(
            &mut app
                .session
                .as_mut()
                .expect("running session installed")
                .pending_death_events,
        ),
        ..TickOutcome::default()
    };

    // Fix B: restore connected-client pawns to their authoritative poses
    // before any fixed tick and before snapshot serialization (`net_serialize_and_send`,
    // at frame end) read them, undoing the previous frame's delayed presentation write.
    // Unconditional so it runs even on zero-tick / no-gameplay-snapshot frames —
    // serialization never ingests a delayed pose. A no-op off the host path.
    app.host_restore_client_pawn_authoritative_poses();
    if let Some(session) = app.session.as_ref()
        && HeldTick::of(&script_ctx.registry.borrow()).runs(HostStep::NpcLifeStates)
    {
        session.scripting.dispatch_npc_life_state_entries();
    }

    if let Some(snapshots) = gameplay_snapshot {
        let held = held_intents(app, snapshots.for_tick(0));

        for tick_index in 0..ticks {
            // Where this tick's eye push presents within the frame: a detach
            // hands off the glide the deck draws there (`local_eye`).
            app.frame_timing.enter_tick(tick_index);
            let snapshot = snapshots.for_tick(tick_index);
            // A hit of this tick is drawn from that same instant.
            let boundary_secs = app.frame_timing.running_tick_boundary_secs();
            script_ctx
                .registry
                .borrow_mut()
                .set_hit_age_secs(-boundary_secs.unwrap_or(frame_dt));
            let tick = build_tick_command(app, script_ctx, snapshot, held, tick_index, tick_dt);

            // Connected-client prediction (M15 Phase 3 Task 3): send one
            // Input command and advance ONLY the local pawn's movement
            // through the movement-only replay helper — never the full
            // `simulate_tick` (AI / weapons / death stay host-authoritative
            // and arrive via snapshots). The camera follows the predicted
            // pawn; frame timing pushes the predicted camera pose. Task 5
            // adds reconciliation/smoothing on top of this seam.
            if app.is_connected_client() {
                client_tick::run(app, script_ctx, tick, &prediction_cpu, times, &mut outcome);
            } else {
                host_tick::run(app, script_ctx, tick, &sim_cpu, times, &mut outcome);
            }
            outcome.end_tick(script_ctx);
            #[cfg(feature = "dev-tools")]
            app.play_input_tick_ran(&script_ctx.registry.borrow());
        }
    }
    app.frame_timing.leave_ticks();
    // What lands after the ticks lands as this frame is drawn.
    script_ctx.registry.borrow_mut().set_hit_age_secs(-frame_dt);
    // After the frame's ticks, before any mover presents: the end of an
    // unacked participation entry's first frame rebases the client's
    // predicted-tick clock past the frame's own commands and lands movers
    // whole there. A no-op on every other frame and role.
    app.client_end_frame(tick_dt);
    // Fixed ticks run this frame. A UI-captured frame still ticks
    // (on a neutral snapshot), so this is the accumulator's count.
    let ticks_run = ticks;
    cpu_stages.add_count(cpu_timing::FrameStage::Ticks, u64::from(ticks_run));
    let fixed_step_label = Some(postretro_stage_timing::StageSet::label(
        cpu_timing::FrameStage::FixedStep,
    ));
    let nested_cpu = app.cpu_timer.nested_mut();
    nested_cpu.extend_from(&sim_cpu, fixed_step_label);
    nested_cpu.extend_from(&prediction_cpu, fixed_step_label);
    outcome
}

/// The crouch, sprint and assist levels every tick of the frame shares.
fn held_intents(app: &mut App, snapshot: &ActionSnapshot) -> SimIntents {
    // `player_options` is session-owned; copy the crouch mode out
    // before the `&mut app.crouch_toggle_active` borrow.
    let crouch_mode = app
        .session
        .as_ref()
        .map(|session| session.player_options.crouch_mode)
        .unwrap_or_default();
    let crouch_intent = resolve_crouch_intent(
        crouch_mode,
        snapshot.button(Action::Crouch),
        &mut app.crouch_toggle_active,
    );
    let sprint_mode = app
        .session
        .as_ref()
        .map(|session| session.player_options.sprint_mode)
        .unwrap_or_default();
    let sprint_intent = resolve_sprint_intent(
        sprint_mode,
        snapshot.button(Action::Sprint),
        &mut app.sprint_toggle_active,
    );
    let assist_held = snapshot.button(Action::Assist).is_active();
    SimIntents {
        crouch: crouch_intent,
        sprint: sprint_intent,
        assist: assist_held,
        ..Default::default()
    }
}

/// Builds one tick's command from its snapshot, claims its input tick
/// and stages its weapon activation.
pub(super) fn build_tick_command(
    app: &mut App,
    script_ctx: &ScriptCtx,
    snapshot: &ActionSnapshot,
    held: SimIntents,
    tick_index: u32,
    tick_dt: f32,
) -> TickCommand {
    let forward_axis = snapshot.axis_value(Action::MoveForward);
    let right_axis = snapshot.axis_value(Action::MoveRight);
    let up_axis = snapshot.axis_value(Action::MoveUp);
    let sprint = held.sprint;

    let speed = if sprint {
        camera::MOVE_SPEED * camera::SPRINT_MULTIPLIER
    } else {
        camera::MOVE_SPEED
    };

    // Camera-vs-pawn split (entity_model.md §5/§7):
    //   - If a PlayerMovementComponent entity exists, its
    //     position drives `camera.position` (yaw/pitch stay
    //     mouse-driven).
    //   - Otherwise, fly-cam moves the camera directly so the
    //     engine is navigable without a player spawn (dev maps,
    //     levels without a player descriptor).
    let has_player_pawn = {
        let registry = script_ctx.registry.borrow();
        has_player_pawn(&registry)
    };

    // A connected client owns ZERO PlayerMovement pawns until the
    // host's `local_player` baseline arms one (M15 Phase 3). During
    // that pre-arm window it must NOT fly-cam: it holds the map's
    // first-spawn pose (seeded at install) so the view is steady
    // until its net pawn arrives. Without this guard the pawnless
    // branch below would drift the camera with movement input.
    let pre_arm_client = app.is_connected_client();

    if !has_player_pawn && !pre_arm_client {
        let forward = app.camera.forward();
        let right = app.camera.right();
        let mut move_dir = forward * forward_axis + right * right_axis + Vec3::Y * up_axis;

        // Normalize to prevent faster diagonal movement, but only
        // if there's actual movement input.
        if move_dir.length_squared() > 0.0 {
            move_dir = move_dir.normalize();
        }

        app.camera.position += move_dir * speed * tick_dt;
    }

    let dash_pressed =
        tick_index == 0 && matches!(snapshot.button(Action::Dash), ButtonState::Pressed);
    let shoot_pressed =
        tick_index == 0 && matches!(snapshot.button(Action::Shoot), ButtonState::Pressed);
    let use_pressed =
        tick_index == 0 && matches!(snapshot.button(Action::Use), ButtonState::Pressed);
    let drop_pressed =
        tick_index == 0 && matches!(snapshot.button(Action::Drop), ButtonState::Pressed);
    let mut trigger_use_edges = HashMap::new();
    if use_pressed {
        let registry = script_ctx.registry.borrow();
        if let Some(pawn) = followed_player_pawn(&registry) {
            trigger_use_edges.insert(trigger_system::PlayerId::Local(pawn), true);
        }
    }
    let mut touch_drop_edges = HashMap::new();
    if drop_pressed {
        let registry = script_ctx.registry.borrow();
        if let Some(pawn) = followed_player_pawn(&registry) {
            touch_drop_edges.insert(trigger_system::PlayerId::Local(pawn), true);
        }
    }
    {
        let registry = script_ctx.registry.borrow();
        apply_mover_yaw_carry(
            &mut app.camera,
            app.mover_yaw_carry_ground,
            &app.kinematic_mover_tick_states,
        );
        app.mover_yaw_carry_ground = local_player_ground(&registry);
    }
    #[cfg(feature = "dev-tools")]
    let scripted = app.play_input_next_tick(&script_ctx.registry.borrow());
    let select_slot = if tick_index == 0 {
        let (occupied, active_slot) = {
            let registry = script_ctx.registry.borrow();
            local_wieldable_occupancy(&registry)
        };
        app.session
            .as_mut()
            .expect("running session installed")
            .gameplay_input_latch
            .wieldable_selection_mut()
            .take_pending_commit(&occupied, active_slot)
    } else {
        None
    };
    let mut command = build_sim_command(
        snapshot,
        &app.camera,
        SimIntents {
            dash: dash_pressed,
            shoot: shoot_pressed,
            use_: use_pressed,
            drop: drop_pressed,
            ..held
        },
    );
    command.select_slot = select_slot;
    // Selector presses ride the first real tick a frame runs, as a
    // number-row selection does.
    if tick_index == 0 {
        command.attack_mode_selector = app
            .session
            .as_mut()
            .expect("running session installed")
            .gameplay_input_latch
            .take_attack_mode_selection();
    }
    let input_tick = netcode::client_peek_next_command_tick(
        app.session.as_ref().and_then(|s| s.net_endpoint.as_ref()),
    );
    let active_token = {
        let registry = script_ctx.registry.borrow();
        crate::client_weapon::local_live_execution(&registry).map(|(_, token)| token)
    };
    let capture = &mut app
        .session
        .as_mut()
        .expect("running session installed")
        .gameplay_input_latch
        .activation;
    capture.set_active(active_token);
    let input_tick = input_tick.unwrap_or_else(|| capture.next_local_tick());
    #[cfg(feature = "dev-tools")]
    if let Some(scripted) = scripted {
        let look = (app.camera.pitch, app.camera.yaw);
        let command = scripted.sim_command(look, input_tick, capture);
        if command.use_pressed
            && let Some(pawn) = followed_player_pawn(&script_ctx.registry.borrow())
        {
            trigger_use_edges.insert(trigger_system::PlayerId::Local(pawn), true);
        }
        return TickCommand {
            index: tick_index,
            command,
            has_player_pawn,
            trigger_use_edges,
            touch_drop_edges,
        };
    }
    command.input_tick = input_tick;
    // A suspension cancel latched on a zero-tick frame rides this
    // command: a cancel never takes a client tick of its own, so host
    // and client simulate the same ticks (networking.md §Combat authority).
    command.activation = capture.command(input_tick);

    TickCommand {
        index: tick_index,
        command,
        has_player_pawn,
        trigger_use_edges,
        touch_drop_edges,
    }
}
