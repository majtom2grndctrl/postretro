//! Player movement, teleport execution, and mesh origin reseating for one fixed tick.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use postretro_collision::EnvironmentView;
use postretro_entities::{EntityId, EntityRegistry};

use super::super::hold::{HeldTick, TickStep};
use super::super::{
    RemotePawnCommand, TriggerTickContext, host_movement, run_movement_tick,
    sync_player_mesh_origin_offsets,
};
use crate::collision::moving::CombinedCollisionWorld;
use crate::movement::MovementInput;
use crate::trigger_system::PlayerId;

pub(super) struct MovementStageOutput {
    pub(super) emissions: Vec<crate::emission::MovementEmission>,
    pub(super) state_edges: Vec<crate::movement::MovementStateEdge>,
    pub(super) teleports: Vec<(EntityId, crate::movement::TeleportEvent)>,
    pub(super) teleport_residuals: Vec<crate::teleporter_system::TeleportResidual>,
    pub(super) remote_player_aims: HashMap<EntityId, (f32, f32)>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_player_movement_stage(
    registry: &Rc<RefCell<EntityRegistry>>,
    combined_collision: &CombinedCollisionWorld<'_>,
    environment: EnvironmentView<'_>,
    command_movement: &MovementInput,
    presentation_camera_aim: &mut (f32, f32),
    remote_pawn_commands: &mut Cow<'_, [RemotePawnCommand]>,
    trigger_context: Option<&TriggerTickContext<'_>>,
    hold: HeldTick,
    tick_dt: f32,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) -> MovementStageOutput {
    let remote_pawn_inputs: Vec<(EntityId, MovementInput)> = remote_pawn_commands
        .iter()
        .map(|remote| (remote.pawn, remote.command.movement.clone()))
        .collect();
    let mut remote_player_aims: HashMap<EntityId, (f32, f32)> = remote_pawn_commands
        .iter()
        .map(|remote| {
            (
                remote.pawn,
                (remote.aim_pitch, remote.command.movement.facing_yaw),
            )
        })
        .collect();

    let bodies = crate::body_spacing::BodySnapshot::take(&registry.borrow());
    let remote_movement = {
        let mut registry = registry.borrow_mut();
        host_movement::step_pawns(
            &mut registry,
            combined_collision,
            environment,
            &remote_pawn_inputs,
            &bodies,
            tick_dt,
        )
    };
    // Remote pawns are authoritatively simulated above, but their local-only
    // presentation/reaction events must never enter the host's script registry.
    let movement = run_movement_tick(
        registry,
        combined_collision,
        environment,
        command_movement,
        &bodies,
        tick_dt,
    );
    crate::life_state_commands::advance_unstepped_life_state_time(
        &mut registry.borrow_mut(),
        &remote_movement,
        movement.stepped_pawn,
    );
    let mut teleports: Vec<_> = remote_movement
        .into_iter()
        .filter_map(|(pawn, events)| {
            events.teleport.map(|event| {
                if let Some(aim) = remote_player_aims.get_mut(&pawn) {
                    aim.1 += event.yaw_delta;
                }
                if let Some(command) = remote_pawn_commands
                    .to_mut()
                    .iter_mut()
                    .find(|command| command.pawn == pawn)
                {
                    command.command.movement.facing_yaw += event.yaw_delta;
                    if let Some(aim) = &mut command.start_aim {
                        aim.yaw += event.yaw_delta;
                    }
                }
                (pawn, event)
            })
        })
        .collect();
    if let Some((pawn, event)) = movement.teleport {
        presentation_camera_aim.1 += event.yaw_delta;
        teleports.push((pawn, event));
    }
    let mut teleport_residuals = Vec::new();
    if hold.runs(TickStep::TeleportEvents)
        && let Some(context) = trigger_context
        && let (Some(bindings), Some(ctx)) = (context.teleporters, context.script_ctx.as_ref())
    {
        // Event order: remote pawns in command order, then the local pawn
        // (the order `teleports` was built in above); residuals keep it.
        for (pawn, event) in &teleports {
            let player = remote_pawn_commands
                .iter()
                .find(|remote| remote.pawn == *pawn)
                .map_or(PlayerId::Local(*pawn), |remote| {
                    PlayerId::Remote(remote.owner_client_id)
                });
            if let Some(residual) =
                bindings.execute_evaluating_impacts(ctx, event.teleporter, *pawn, player, on_impact)
            {
                teleport_residuals.push(residual);
            }
        }
    }
    // Movement may have resized a capsule (crouch, stand, slide, life posture)
    // with the feet planted; reseat the mesh before this tick's projectile and
    // weapon hit zones read the offset against the moved centre.
    sync_player_mesh_origin_offsets(&mut registry.borrow_mut());

    MovementStageOutput {
        emissions: movement.emissions,
        state_edges: movement.state_edges,
        teleports,
        teleport_residuals,
        remote_player_aims,
    }
}
