// What a sparse command timeline asks of one tick, and the sim command that
// makes it: the one mapping from the JSON to the player's per-tick input.
// See: context/lib/boot_sequence.md §3

use postretro_foundation::ActivationLane;

use super::{AimCommand, CommandEntry, MovementCommand};
use crate::input::{ActivationInputCapture, ButtonState};
use crate::sim::SimCommand;
use crate::weapon::FireButtonState;

/// The trigger levels the last tick held, by lane: a press or a release is told
/// from them.
#[derive(Debug, Default)]
pub(crate) struct HeldTriggers([bool; ActivationLane::COUNT]);

/// One tick of a timeline. The entry in force holds its movement, triggers and
/// reload; an aim, a slot press and a use press come on the entry's own tick alone.
#[derive(Debug, Default)]
pub(crate) struct CommandTick {
    pub(crate) aim: Option<AimCommand>,
    movement: MovementCommand,
    held: [bool; ActivationLane::COUNT],
    was_held: [bool; ActivationLane::COUNT],
    reload: bool,
    select_slot: Option<usize>,
    use_press: bool,
}

impl CommandTick {
    /// `tick` of `commands`, after the tick that left `triggers`.
    pub(crate) fn at(commands: &[CommandEntry], tick: u32, triggers: &mut HeldTriggers) -> Self {
        let active = active_command_at(commands, tick);
        let arriving = active.filter(|entry| entry.tick == tick);
        let held = active.map_or([false; ActivationLane::COUNT], CommandEntry::held_triggers);
        Self {
            aim: arriving.and_then(|entry| entry.aim.clone()),
            movement: active.map_or_else(Default::default, |entry| entry.movement.clone()),
            held,
            was_held: std::mem::replace(&mut triggers.0, held),
            reload: active.is_some_and(|entry| entry.reload),
            select_slot: arriving.and_then(CommandEntry::selected_slot_index),
            use_press: arriving.is_some_and(|entry| entry.use_press),
        }
    }

    /// The tick's sim command, for a player who looks along `look`, a
    /// `(pitch, yaw)`. `activation` already knows the live activation, and takes
    /// the triggers' edges here.
    pub(crate) fn sim_command(
        &self,
        look: (f32, f32),
        input_tick: u32,
        activation: &mut ActivationInputCapture,
    ) -> SimCommand {
        for lane in ActivationLane::ALL {
            let edge = trigger_edge(self.held[lane.index()], self.was_held[lane.index()]);
            activation.observe_lane(lane, edge);
        }
        let [fire_button, secondary_button, quick_button] =
            std::array::from_fn(|lane| fire_button_state(self.held[lane], self.was_held[lane]));
        SimCommand {
            input_tick,
            secondary_button,
            quick_button,
            activation: activation.command(input_tick),
            movement: self.movement.input(look, self.use_press),
            fire_button,
            reload: self.reload,
            firing_slot: 0,
            // Past the number key's own policy, which may only move the selection.
            select_slot: self.select_slot,
            use_pressed: self.use_press,
            // The vocabulary has no drop, trade or assist verb.
            drop_pressed: false,
            trade_pressed: false,
            assist_held: false,
            // Nor an attack-mode one: only an alt-fire route changes a mode.
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
        }
    }
}

/// The active command for `tick`: the last entry whose tick has arrived. `None`
/// for ticks before the first entry (neutral input). Commands are authored in
/// ascending tick order and apply from their tick until the next entry.
fn active_command_at(commands: &[CommandEntry], tick: u32) -> Option<&CommandEntry> {
    commands.iter().rev().find(|entry| entry.tick <= tick)
}

/// Derive a trigger's button from its held/level signal: `active` is this
/// tick's level, `pressed` is the rising edge relative to the prior tick.
fn fire_button_state(held: bool, was_held: bool) -> FireButtonState {
    FireButtonState {
        pressed: held && !was_held,
        active: held,
    }
}

/// The edge a trigger makes as its level goes from `was_held` to `held`.
fn trigger_edge(held: bool, was_held: bool) -> ButtonState {
    match (was_held, held) {
        (false, true) => ButtonState::Pressed,
        (true, true) => ButtonState::Held,
        (true, false) => ButtonState::Released,
        (false, false) => ButtonState::Inactive,
    }
}

/// Warn, under `tag`, about any command authored at a tick the run never
/// reaches: `tick >= ticks` is a silent no-op the sim never observes. Does not
/// reject.
pub(crate) fn warn_unreachable_commands(tag: &str, commands: &[CommandEntry], ticks: u32) {
    let unreachable: Vec<u32> = commands
        .iter()
        .map(|entry| entry.tick)
        .filter(|&tick| tick >= ticks)
        .collect();
    if !unreachable.is_empty() {
        log::warn!(
            "[{tag}] command tick(s) {unreachable:?} are >= ticks ({ticks}); these commands never activate"
        );
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
