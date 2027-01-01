//! Agent steering, pose updates, auto-close timers, and mover blocking pass.

use std::collections::HashMap;

use postretro_collision::EnvironmentView;
use postretro_entities::{EntityId, EntityRegistry};

use super::super::cpu_stages::SimStage;
use super::super::hold::{HeldTick, TickStep};
use super::super::{
    PresentationPoseInputs, RiderFeet, update_brain_animation_playback_rates,
    update_npc_rate_scales, update_player_animation_locomotion, update_presentation_pose_inputs,
};
use crate::agent_steering;
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider};
use crate::collision::{CollisionWorld, MovingBody};
use crate::kinematic_mover::{self, MoverTickStateTable};
use crate::nav::NavGraph;
use crate::scripting_systems::hit_zones::HitZoneStore;

pub(super) struct SteeringStageInputs<'a> {
    pub(super) collision_world: &'a CollisionWorld,
    pub(super) hit_zone_store: &'a HitZoneStore,
    pub(super) nav_graph: Option<&'a NavGraph>,
    pub(super) environment: EnvironmentView<'a>,
    pub(super) anim_time: f64,
    pub(super) presentation_camera_aim: (f32, f32),
    pub(super) remote_player_aims: &'a HashMap<EntityId, (f32, f32)>,
    pub(super) mover_colliders: &'a [MoverCollider],
    pub(super) mover_tick_states: &'a mut MoverTickStateTable,
    pub(super) auto_close_timers: Option<&'a kinematic_mover::MoverAutoCloseTimers>,
    pub(super) hold: HeldTick,
    pub(super) tick_dt: f32,
    pub(super) mover_events: &'a mut Vec<(kinematic_mover::MoverEventKind, u32)>,
}

pub(super) fn run_steering_stage(
    registry: &mut EntityRegistry,
    cpu: &postretro_stage_timing::StageFrame<SimStage>,
    inputs: SteeringStageInputs<'_>,
    agent_step: &impl Fn(EntityId) -> agent_steering::AgentStep,
    replan_rank: &impl Fn(EntityId) -> u8,
    may_be_seen: &impl Fn(EntityId) -> bool,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) {
    let SteeringStageInputs {
        collision_world,
        hit_zone_store,
        nav_graph,
        environment,
        anim_time,
        presentation_camera_aim,
        remote_player_aims,
        mover_colliders,
        mover_tick_states,
        auto_close_timers,
        hold,
        tick_dt,
        mover_events,
    } = inputs;

    let substage = cpu.scope(SimStage::SteerAgents);
    if hold.runs(TickStep::Agents) {
        // AgentTickResult only carries a diagnostic `replans` counter, not observable sim state, so the return value is intentionally discarded.
        let mut corpse_yields = Vec::new();
        let agent_collision = CombinedCollisionWorld::new(
            collision_world,
            mover_colliders,
            &*mover_tick_states,
            MovingBody::Npc,
        );
        let _ = agent_steering::tick_with_mover_pins(
            registry,
            &agent_collision,
            nav_graph,
            agent_steering::MoverPins {
                yields: mover_tick_states.agent_yields(),
                gate: crate::nav::NavGate::new(mover_tick_states.docks()),
            },
            agent_steering::AgentSteps::ranked(agent_step, replan_rank),
            &mut corpse_yields,
            environment,
            tick_dt,
        );
        for (agent, mover_id) in corpse_yields {
            mover_tick_states.yield_agent_as_corpse(agent, mover_id);
        }
    }
    drop(substage);

    let substage = cpu.scope(SimStage::SteerPose);
    update_player_animation_locomotion(registry, hit_zone_store, anim_time);
    if hold.runs(TickStep::NpcPose) {
        update_brain_animation_playback_rates(registry, hit_zone_store, anim_time);
        update_npc_rate_scales(registry, anim_time);
    }
    update_presentation_pose_inputs(
        registry,
        collision_world,
        mover_colliders,
        &*mover_tick_states,
        hit_zone_store,
        anim_time,
        PresentationPoseInputs {
            camera_aim: presentation_camera_aim,
            remote_player_aims,
            remote_aim_pitches: &HashMap::new(),
            remote_heading_yaws: &HashMap::new(),
            remote_network_ids: &HashMap::new(),
            local_pawn_owns_direction: false,
            riders: RiderFeet::Skip,
            plants_feet: may_be_seen,
        },
    );
    drop(substage);

    let substage = cpu.scope(SimStage::SteerMovers);
    if hold.runs(TickStep::Movers) {
        if let Some(auto_close_timers) = auto_close_timers {
            auto_close_timers.tick(registry, tick_dt);
        }
        let (mover_poses, blocking_state) = mover_tick_states.split_for_blocking();
        kinematic_mover::run_mover_blocking_pass(
            registry,
            collision_world,
            mover_colliders,
            &mover_poses,
            blocking_state,
            tick_dt,
            mover_events,
            on_impact,
        );
    }
    drop(substage);
}
