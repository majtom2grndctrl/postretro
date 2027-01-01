// Movers at their spawn state, resolved from level data alone: the components a spawn installs and the pose each stands at before its first tick.
// See: context/lib/boot_sequence.md §3 (Level Install Order)

use glam::{Quat, Vec3};
use postretro_entities::{
    BlockPolicy, EntityId, KinematicMoverComponent, KinematicMoverMode, Transform,
};
use postretro_level_format::kinematic_geometry::holds_shut_from_start;
use postretro_level_loader::{KinematicGeometry, LevelWorld, LoadedKinematicMover};

use super::{ENGINE_AUTO_CLOSE_MS, RuntimeMoverLoadError};
use crate::collision::moving::{MoverPose, MoverPoseSource};
use crate::kinematic_mover::{MoverTickState, MoverTickStateTable, mover_pose_for_current_phase};

/// A level's movers as they spawn. All or nothing, like the spawn: a level one
/// of whose movers is refused spawns none.
#[derive(Debug, Default)]
pub(crate) struct SpawnStateMovers {
    movers: Vec<SpawnStateMover>,
}

#[derive(Debug)]
struct SpawnStateMover {
    component: KinematicMoverComponent,
    pose: MoverPose,
}

impl SpawnStateMovers {
    /// Every mover of `world`, or none when the spawn would refuse the level.
    /// Logs nothing: the spawn reports the refusal.
    pub(crate) fn of_level(world: &LevelWorld) -> Self {
        Self::resolve(&world.kinematic_geometry, ENGINE_AUTO_CLOSE_MS).unwrap_or_default()
    }

    pub(crate) fn resolve(
        geometry: &KinematicGeometry,
        mod_auto_close_ms: f32,
    ) -> Result<Self, RuntimeMoverLoadError> {
        let movers = geometry
            .movers
            .iter()
            .map(|mover| {
                let component = component_from_loaded(mover, mod_auto_close_ms)?;
                let pose = mover_pose_for_current_phase(spawn_transform(mover), &component, 0.0);
                Ok(SpawnStateMover {
                    component,
                    pose: pose.at_rest(),
                })
            })
            .collect::<Result<_, RuntimeMoverLoadError>>()?;
        Ok(Self { movers })
    }

    /// Each mover's component, in level order.
    pub(crate) fn components(&self) -> impl ExactSizeIterator<Item = &KinematicMoverComponent> {
        self.movers.iter().map(|mover| &mover.component)
    }

    /// Per portal of `portal_count`, whether a mover here seals it and holds it
    /// shut until something starts that mover.
    ///
    /// Stricter than what the level's first frame draws by
    /// ([`crate::scene_presentation::seal_blocked_portals`]): there a mover that
    /// sets off by itself still stands shut. A player who arrives stays to see
    /// it open.
    pub(crate) fn portals_held_shut(&self, portal_count: usize) -> Vec<bool> {
        let mut shut = vec![false; portal_count];
        for mover in self.components() {
            if !holds_shut_from_start(mover.waypoints.len(), mover.started) {
                continue;
            }
            for &portal in &mover.sealed_portal_ids {
                if let Some(shut) = shut.get_mut(portal as usize) {
                    *shut = true;
                }
            }
        }
        shut
    }

    /// Publish each pose as its entity's tick state, so every reader of the
    /// table meets the movers where they spawned until the first mover tick
    /// replaces them. `spawned` is the spawn's entities, in level order.
    pub(crate) fn publish(&self, spawned: &[EntityId], states: &mut MoverTickStateTable) {
        for (mover, &entity) in self.movers.iter().zip(spawned) {
            let pose = mover.pose;
            states.publish(
                mover.component.mover_id,
                MoverTickState {
                    entity,
                    transform: pose.transform,
                    linear_velocity: pose.linear_velocity,
                    tick_delta: pose.tick_delta,
                    angular_velocity: pose.angular_velocity,
                    tick_rotation_delta: pose.tick_rotation_delta,
                    carry_yaw: pose.carry_yaw,
                    tick_dt: pose.tick_dt,
                },
            );
        }
    }
}

impl MoverPoseSource for SpawnStateMovers {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        self.movers
            .iter()
            .find(|mover| mover.component.mover_id == mover_id)
            .map(|mover| mover.pose)
    }
}

pub(super) fn spawn_transform(mover: &LoadedKinematicMover) -> Transform {
    Transform {
        position: mover.origin,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

/// An auto-close time, the mover's own or the mod's, that a path of fewer than
/// two waypoints leaves nothing to close.
pub(super) fn ignores_auto_close(
    mover: &LoadedKinematicMover,
    component: &KinematicMoverComponent,
    mod_auto_close_ms: f32,
) -> bool {
    mover.auto_close_ms.unwrap_or(mod_auto_close_ms) > 0.0 && component.waypoints.len() < 2
}

fn component_from_loaded(
    mover: &LoadedKinematicMover,
    mod_auto_close_ms: f32,
) -> Result<KinematicMoverComponent, RuntimeMoverLoadError> {
    let spin_axis = mover.spin_axis.normalize_or_zero();
    let initial_spin_rate_rad_s = mover.spin_speed_deg_s.to_radians();
    let spin_accel_rad_s2 = mover.spin_accel_deg_s2.to_radians();
    if mover.spin_speed_deg_s != 0.0 && initial_spin_rate_rad_s == 0.0 {
        return Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) has nonzero spin_speed_deg_s that becomes zero after conversion to radians/sec",
            mover.mover_id, mover.name
        )));
    }
    if mover.spin_accel_deg_s2 > 0.0 && spin_accel_rad_s2 == 0.0 {
        return Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) has positive spin_accel_deg_s2 that becomes zero after conversion to radians/sec²",
            mover.mover_id, mover.name
        )));
    }
    if initial_spin_rate_rad_s != 0.0 && spin_axis == Vec3::ZERO {
        return Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) has nonzero spin_speed_deg_s but a zero spin_axis",
            mover.mover_id, mover.name
        )));
    }
    let mode = mover_mode(mover)?;
    let mut component = KinematicMoverComponent::new(
        mover.mover_id,
        postretro_entities::KinematicMoverConfig {
            waypoints: mover.nodes.iter().map(|node| node.origin).collect(),
            waypoint_names: mover.nodes.iter().map(|node| node.name.clone()).collect(),
            speed_mps: mover.speed_mps,
            wait_ms: mover.wait_ms,
            mode,
            started: mover.start_on_spawn,
            spin_axis,
            initial_spin_rate_rad_s,
            spin_accel_rad_s2,
            carry_yaw: mover.carry_yaw,
        },
    );
    component.block_policy = block_policy_from_loaded(mover)?;
    component.crush_damage = mover.crush_damage;
    component.crush_damage_type = mover.crush_damage_type.clone();
    component.crush_interval_ms = mover.crush_interval_ms;
    component.auto_close_ms = if ignores_auto_close(mover, &component, mod_auto_close_ms) {
        ENGINE_AUTO_CLOSE_MS
    } else {
        mover.auto_close_ms.unwrap_or(mod_auto_close_ms)
    };
    component.open_event = mover.open_event.clone();
    component.close_event = mover.close_event.clone();
    component.blocked_event = mover.blocked_event.clone();
    component.crush_event = mover.crush_event.clone();
    component.open_sound = mover.open_sound.clone();
    component.close_sound = mover.close_sound.clone();
    component.blocked_sound = mover.blocked_sound.clone();
    component.crush_sound = mover.crush_sound.clone();
    component.sealed_portal_ids = mover.sealed_portal_ids.clone();
    Ok(component)
}

fn block_policy_from_loaded(
    mover: &LoadedKinematicMover,
) -> Result<BlockPolicy, RuntimeMoverLoadError> {
    match mover.block_policy.as_str() {
        "displace" => Ok(BlockPolicy::Displace),
        "reverse" => Ok(BlockPolicy::Reverse),
        "stop" => Ok(BlockPolicy::Stop),
        "crush" => Ok(BlockPolicy::Crush),
        policy => Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) has unsupported block_policy `{policy}`",
            mover.mover_id, mover.name
        ))),
    }
}

fn mover_mode(mover: &LoadedKinematicMover) -> Result<KinematicMoverMode, RuntimeMoverLoadError> {
    match mover.move_mode {
        0 => Ok(KinematicMoverMode::Once),
        1 => Ok(KinematicMoverMode::PingPong),
        other => Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) has invalid move_mode {other}",
            mover.mover_id, mover.name
        ))),
    }
}
