// How a runspec's sparse command timeline resolves at one tick: the entry in
// force, the aim it left the player with, and the fire button's edge.
// See: context/lib/boot_sequence.md §3

use glam::{Vec2, Vec3};

use super::{AimCommand, CommandEntry};
use crate::movement::MovementInput;
use crate::weapon::FireButtonState;

/// The active command for `tick`: the last entry whose tick has arrived. `None`
/// for ticks before the first entry (neutral input). Commands are authored in
/// ascending tick order and apply from their tick until the next entry.
pub(super) fn active_command_at(commands: &[CommandEntry], tick: u32) -> Option<&CommandEntry> {
    commands.iter().rev().find(|entry| entry.tick <= tick)
}

/// The effective aim for `tick`: the most recent aim among arrived entries. Aim
/// carries no neutral, so it persists across later entries that omit `aim`.
pub(super) fn effective_aim_at(commands: &[CommandEntry], tick: u32) -> Option<&AimCommand> {
    commands
        .iter()
        .filter(|entry| entry.tick <= tick)
        .rev()
        .find_map(|entry| entry.aim.as_ref())
}

/// Derive the weapon fire button from the held/level `fire` signal: `active` is
/// this tick's level, `pressed` is the rising edge relative to the prior tick.
pub(super) fn fire_button_state(fire_active: bool, prev_fire_active: bool) -> FireButtonState {
    FireButtonState {
        pressed: fire_active && !prev_fire_active,
        active: fire_active,
    }
}

/// Neutral movement intent for ticks before the first command (or gaps the
/// vocabulary treats as neutral), carrying the driver-derived facing.
pub(super) fn neutral_movement((facing_pitch, facing_yaw): (f32, f32)) -> MovementInput {
    MovementInput {
        wish_dir: Vec2::ZERO,
        jump_pressed: false,
        dash_pressed: false,
        running: false,
        crouch_intent: false,
        use_pressed: false,
        drop_pressed: false,
        facing_yaw,
        facing_pitch,
    }
}

/// The player's view at `tick`, as the camera's `(pitch, yaw)`. An aim with no
/// heading of its own keeps the heading before it, `0.0` when there is none.
pub(super) fn camera_aim_at(commands: &[CommandEntry], tick: u32) -> (f32, f32) {
    let pitch =
        effective_aim_at(commands, tick).map_or(0.0, |aim| pitch_from_direction(aim.direction));
    let yaw = commands
        .iter()
        .filter(|entry| entry.tick <= tick)
        .rev()
        .find_map(|entry| yaw_from_direction(entry.aim.as_ref()?.direction))
        .unwrap_or(0.0);
    (pitch, yaw)
}

/// Derive the engine facing yaw from an aim direction's horizontal projection.
/// Inverts the camera's `forward = (-sin(yaw), 0, -cos(yaw))` mapping, so a
/// direction of `-Z` yields yaw `0`. Purely horizontal — pitch is ignored.
/// `None` for a direction that carries no heading: straight up or down,
/// zero-length, or non-finite. `atan2` would call the first two an arbitrary `-π`.
fn yaw_from_direction(direction: [f32; 3]) -> Option<f32> {
    let dir = Vec3::from_array(direction);
    let vertical = dir.x == 0.0 && dir.z == 0.0;
    (dir.is_finite() && !vertical).then(|| (-dir.x).atan2(-dir.z))
}

/// The pitch of an aim direction, positive looking up, as the camera's. Neutral
/// for a zero-length or non-finite direction, which carries no aim.
fn pitch_from_direction(direction: [f32; 3]) -> f32 {
    let dir = Vec3::from_array(direction);
    if dir == Vec3::ZERO || !dir.is_finite() {
        return 0.0;
    }
    dir.y.atan2(dir.x.hypot(dir.z))
}

/// Warn (stderr) about any command authored at a tick the run never reaches —
/// `tick >= ticks` is a silent no-op the sim never observes. Does not reject:
/// that's the runspec validator's call, out of scope here.
pub(super) fn warn_unreachable_commands(commands: &[CommandEntry], ticks: u32) {
    let unreachable: Vec<u32> = commands
        .iter()
        .map(|entry| entry.tick)
        .filter(|&tick| tick >= ticks)
        .collect();
    if !unreachable.is_empty() {
        log::warn!(
            "[Headless] command tick(s) {unreachable:?} are >= ticks ({ticks}); these commands never activate"
        );
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
