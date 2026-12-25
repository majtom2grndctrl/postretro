// Movers at their spawn state, resolved from level data alone: the components a spawn installs and the pose each stands at before its first tick.
// See: context/lib/boot_sequence.md §3 (Level Install Order)

use std::collections::{HashMap, HashSet};

use glam::{Quat, Vec3};
use postretro_entities::{
    BlockPolicy, EntityId, KinematicMoverComponent, KinematicMoverMode, Transform,
};
use postretro_level_loader::{
    KinematicGeometry, LevelWorld, LoadedKinematicMover, LoadedKinematicWaypoint,
};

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
        let waypoint_indices = waypoint_index_map(&geometry.waypoints)?;
        let movers = geometry
            .movers
            .iter()
            .map(|mover| {
                let component = component_from_loaded(
                    mover,
                    &geometry.waypoints,
                    &waypoint_indices,
                    mod_auto_close_ms,
                )?;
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
    waypoints: &[LoadedKinematicWaypoint],
    waypoint_indices: &HashMap<&str, usize>,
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
    let has_initial_spin = initial_spin_rate_rad_s != 0.0;
    if has_initial_spin && spin_axis == Vec3::ZERO {
        return Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) has nonzero spin_speed_deg_s but a zero spin_axis",
            mover.mover_id, mover.name
        )));
    }
    let allow_single_waypoint = has_initial_spin;
    let (path, waypoint_names) =
        resolve_waypoint_chain(mover, waypoints, waypoint_indices, allow_single_waypoint)?;
    let mode = mover_mode(mover)?;
    let mut component = KinematicMoverComponent::new(
        mover.mover_id,
        postretro_entities::KinematicMoverConfig {
            waypoints: path,
            waypoint_names,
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

fn waypoint_index_map(
    waypoints: &[LoadedKinematicWaypoint],
) -> Result<HashMap<&str, usize>, RuntimeMoverLoadError> {
    let mut indices = HashMap::with_capacity(waypoints.len());
    for (index, waypoint) in waypoints.iter().enumerate() {
        if indices.insert(waypoint.name.as_str(), index).is_some() {
            return Err(RuntimeMoverLoadError::new(format!(
                "duplicate waypoint name `{}`",
                waypoint.name
            )));
        }
    }
    Ok(indices)
}

fn resolve_waypoint_chain(
    mover: &LoadedKinematicMover,
    waypoints: &[LoadedKinematicWaypoint],
    waypoint_indices: &HashMap<&str, usize>,
    allow_single_waypoint: bool,
) -> Result<(Vec<Vec3>, Vec<String>), RuntimeMoverLoadError> {
    if mover.path.is_empty() {
        return Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) has an empty path",
            mover.mover_id, mover.name
        )));
    }

    let mut resolved = Vec::new();
    let mut resolved_names = Vec::new();
    let mut seen = HashSet::new();
    let mut current = mover.path.as_str();
    loop {
        if !seen.insert(current.to_string()) {
            return Err(RuntimeMoverLoadError::new(format!(
                "mover {} (`{}`) waypoint chain cycles at `{current}`",
                mover.mover_id, mover.name
            )));
        }
        let Some(&index) = waypoint_indices.get(current) else {
            return Err(RuntimeMoverLoadError::new(format!(
                "mover {} (`{}`) references unknown waypoint `{current}`",
                mover.mover_id, mover.name
            )));
        };
        let waypoint = &waypoints[index];
        resolved.push(waypoint.origin);
        resolved_names.push(waypoint.name.clone());
        if waypoint.next.is_empty() {
            break;
        }
        current = waypoint.next.as_str();
    }

    if resolved.len() < 2 && !allow_single_waypoint {
        return Err(RuntimeMoverLoadError::new(format!(
            "mover {} (`{}`) path `{}` resolves to {} waypoint(s); at least 2 required",
            mover.mover_id,
            mover.name,
            mover.path,
            resolved.len()
        )));
    }

    Ok((resolved, resolved_names))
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
