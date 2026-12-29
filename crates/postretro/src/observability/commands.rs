// How a runspec's sparse command timeline resolves at one tick: the entry in
// force, the entry that arrives on it, and the triggers' edges.
// See: context/lib/boot_sequence.md §3

use glam::Vec2;

use super::CommandEntry;
use crate::input::ButtonState;
use crate::movement::MovementInput;
use crate::weapon::FireButtonState;

/// The active command for `tick`: the last entry whose tick has arrived. `None`
/// for ticks before the first entry (neutral input). Commands are authored in
/// ascending tick order and apply from their tick until the next entry.
pub(super) fn active_command_at(commands: &[CommandEntry], tick: u32) -> Option<&CommandEntry> {
    commands.iter().rev().find(|entry| entry.tick <= tick)
}

/// The command that arrives on `tick` itself. What it sets once, it sets here.
pub(super) fn arriving_command_at(commands: &[CommandEntry], tick: u32) -> Option<&CommandEntry> {
    active_command_at(commands, tick).filter(|entry| entry.tick == tick)
}

/// Derive the weapon fire button from the held/level `fire` signal: `active` is
/// this tick's level, `pressed` is the rising edge relative to the prior tick.
pub(super) fn fire_button_state(fire_active: bool, prev_fire_active: bool) -> FireButtonState {
    FireButtonState {
        pressed: fire_active && !prev_fire_active,
        active: fire_active,
    }
}

/// The edge a trigger makes as its level goes from `was_held` to `held`.
pub(super) fn trigger_edge(held: bool, was_held: bool) -> ButtonState {
    match (was_held, held) {
        (false, true) => ButtonState::Pressed,
        (true, true) => ButtonState::Held,
        (true, false) => ButtonState::Released,
        (false, false) => ButtonState::Inactive,
    }
}

/// Neutral movement intent for ticks before the first command (or gaps the
/// vocabulary treats as neutral), carrying where the player looks.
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
