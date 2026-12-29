// How a tick's commands resolve: the entry in force, the entry that arrives,
// the fire edge, and the commands a run never reaches.
// See: context/lib/testing_guide.md

use glam::Vec2;

use super::*;

#[test]
fn a_tick_before_the_first_entry_is_neutral_but_carries_the_facing() {
    let tick = CommandTick::at(&[entry(2, true)], 1, &mut HeldTriggers::default());
    let command = tick.sim_command((0.5, 0.75), 1, &mut ActivationInputCapture::default());
    let movement = command.movement;
    assert!(!command.fire_button.active);
    assert_eq!(movement.wish_dir, Vec2::ZERO);
    assert!(!movement.jump_pressed);
    assert!(!movement.running);
    assert_eq!(movement.facing_yaw, 0.75);
    assert_eq!(movement.facing_pitch, 0.5);
}

fn entry(tick: u32, fire: bool) -> CommandEntry {
    CommandEntry {
        tick,
        movement: MovementCommand::default(),
        aim: None,
        fire,
        alt_fire: false,
        reload: false,
        select_slot: None,
        quick_melee: false,
        use_press: false,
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
fn an_aim_and_the_presses_come_on_their_entrys_own_tick_alone() {
    let mut commands = vec![entry(2, false), entry(5, true)];
    commands[0].select_slot = Some(3);
    commands[1].use_press = true;
    commands[1].aim = Some(AimCommand {
        yaw_deg: 90.0,
        pitch_deg: 0.0,
    });
    let mut triggers = HeldTriggers::default();
    let ticks = (0..8).map(|tick| CommandTick::at(&commands, tick, &mut triggers));
    let once: Vec<_> = ticks
        .map(|tick| (tick.select_slot, tick.aim.is_some(), tick.use_press))
        .collect();
    let mut expected = vec![(None, false, false); 8];
    expected[2].0 = Some(2);
    (expected[5].1, expected[5].2) = (true, true);
    assert_eq!(once, expected);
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
        warn_unreachable_commands("Headless", &commands, 10);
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
        warn_unreachable_commands("Headless", &commands, 10);
    });
    assert!(
        captured.iter().any(|(lvl, msg)| *lvl == log::Level::Warn
            && msg.contains("[Headless]")
            && msg.contains("10")
            && msg.contains("15")),
        "expected a warn-level log naming the unreachable ticks, got: {captured:?}"
    );
}
