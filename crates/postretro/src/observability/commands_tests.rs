// How a tick's commands resolve: the entry in force, the entry that arrives,
// the fire edge, and the commands a run never reaches.
// See: context/lib/testing_guide.md

use super::*;

#[test]
fn neutral_movement_is_zeroed_but_carries_the_facing() {
    let movement = neutral_movement((0.5, 0.75));
    assert_eq!(movement.wish_dir, Vec2::ZERO);
    assert!(!movement.jump_pressed);
    assert!(!movement.running);
    assert_eq!(movement.facing_yaw, 0.75);
    assert_eq!(movement.facing_pitch, 0.5);
}

fn entry(tick: u32, fire: bool) -> CommandEntry {
    CommandEntry {
        tick,
        movement: super::super::runspec::MovementCommand::default(),
        aim: None,
        fire,
        alt_fire: false,
        reload: false,
        select_slot: None,
        quick_melee: false,
    }
}

#[test]
fn active_command_is_none_before_first_entry_then_sticks() {
    let commands = vec![entry(2, false), entry(5, true)];
    assert!(active_command_at(&commands, 0).is_none());
    assert!(active_command_at(&commands, 1).is_none());
    // Entry applies from its tick through to the next entry.
    assert_eq!(active_command_at(&commands, 2).unwrap().tick, 2);
    assert_eq!(active_command_at(&commands, 4).unwrap().tick, 2);
    assert_eq!(active_command_at(&commands, 5).unwrap().tick, 5);
    assert_eq!(active_command_at(&commands, 99).unwrap().tick, 5);
}

#[test]
fn a_command_arrives_on_its_own_tick_alone() {
    let commands = vec![entry(2, false), entry(5, true)];
    let arrivals = (0..8).map(|tick| arriving_command_at(&commands, tick).map(|entry| entry.tick));
    let expected = (0..8).map(|tick| matches!(tick, 2 | 5).then_some(tick));
    assert!(arrivals.eq(expected));
}

#[test]
fn fire_button_rising_edge_only_on_first_active_tick() {
    // Held across three ticks: pressed only on the rising edge.
    let t0 = fire_button_state(true, false);
    assert!(t0.active && t0.pressed, "rising edge sets pressed");
    let t1 = fire_button_state(true, true);
    assert!(t1.active && !t1.pressed, "held is active but not pressed");
    let released = fire_button_state(false, true);
    assert!(!released.active && !released.pressed);
    // A fresh press after release is a rising edge again.
    let repressed = fire_button_state(true, false);
    assert!(repressed.active && repressed.pressed);
}

#[test]
fn warn_unreachable_commands_is_silent_when_all_ticks_in_range() {
    let commands = vec![entry(0, false), entry(9, true)];
    let captured = crate::scripting::reactions::log_capture::capture(|| {
        warn_unreachable_commands(&commands, 10);
    });
    assert!(
        captured.is_empty(),
        "expected no log output, got: {captured:?}"
    );
}

#[test]
fn warn_unreachable_commands_flags_ticks_at_or_past_the_run_length() {
    let commands = vec![entry(0, false), entry(10, true), entry(15, false)];
    let captured = crate::scripting::reactions::log_capture::capture(|| {
        warn_unreachable_commands(&commands, 10);
    });
    assert!(
        captured.iter().any(|(lvl, msg)| *lvl == log::Level::Warn
            && msg.contains("[Headless]")
            && msg.contains("10")
            && msg.contains("15")),
        "expected a warn-level log naming the unreachable ticks, got: {captured:?}"
    );
}
