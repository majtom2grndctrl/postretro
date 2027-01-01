// Where a headless run's player looks and shoots from: the camera play would
// give them, turned by the runspec's aims and by teleporters.
// See: context/lib/development_guide.md (Scripted aim) · context/lib/movement.md §6

use glam::Vec3;
use postretro_entities::{EntityRegistry, Transform};

use crate::camera::Camera;
use crate::life_state_eye::look_allowed;
use crate::runtime_teleporters::{
    TeleportIdentity, apply_local_camera_turn, local_teleport_identity,
};
use crate::scripted_input::AimCommand;
use crate::sim::PostMovementCommand;
use crate::{build_post_movement_command, follow_camera_to_local_pawn, followed_player_pawn};

/// The player's look, stepped once per tick: [`Self::begin_tick`] before the
/// tick simulates, [`Self::follow_movement`] once its movement has run.
///
/// Play also turns its camera with a rotating mover the player rides. A
/// headless run does not.
pub(super) struct PlayerLook {
    camera: Camera,
    /// The player's teleport state as the tick began.
    teleport_before: Option<TeleportIdentity>,
}

impl PlayerLook {
    /// Level, along the facing the local pawn spawned with. A run with no pawn
    /// looks along yaw 0, which nothing reads.
    pub(super) fn at_spawn(registry: &EntityRegistry) -> Self {
        let yaw = followed_player_pawn(registry)
            .and_then(|pawn| registry.get_component::<Transform>(pawn).ok())
            .map_or(0.0, |transform| {
                transform.rotation.to_euler(glam::EulerRot::YXZ).0
            });
        Self {
            camera: Camera::new(Vec3::ZERO, yaw, 0.0),
            teleport_before: None,
        }
    }

    /// Starts a tick with the aim the runspec sets on it, if any. An aim is
    /// absolute, and later ticks do not apply it again: a teleporter's turn
    /// since then stands. As in play, a player whose life state forbids looking
    /// does not turn, and the aim is lost.
    pub(super) fn begin_tick(&mut self, aim: Option<&AimCommand>, registry: &EntityRegistry) {
        if let Some(aim) = aim.filter(|_| look_allowed(registry)) {
            self.camera = Camera::new(
                self.camera.position,
                aim.yaw_deg.to_radians(),
                aim.pitch_deg.to_radians(),
            );
        }
        self.teleport_before = local_teleport_identity(registry);
    }

    /// The camera's `(pitch, yaw)`, in radians.
    pub(super) fn pitch_yaw(&self) -> (f32, f32) {
        (self.camera.pitch, self.camera.yaw)
    }

    /// Takes the camera where the tick's movement left the player, as play does
    /// before a weapon fires, and answers with the ray a shot of the tick
    /// follows.
    pub(super) fn follow_movement(&mut self, registry: &EntityRegistry) -> PostMovementCommand {
        apply_local_camera_turn(&mut self.camera, registry, self.teleport_before);
        follow_camera_to_local_pawn(&mut self.camera, registry, Vec3::ZERO);
        build_post_movement_command(&self.camera)
    }
}

#[cfg(test)]
#[path = "player_look_tests.rs"]
mod tests;
