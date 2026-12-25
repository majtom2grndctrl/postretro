// How a tick's commands resolve: the entry in force, the aim that persists and
// the heading it gives, the fire edge, and the commands a run never reaches.
// See: context/lib/testing_guide.md

use super::*;

#[test]
fn yaw_from_negative_z_direction_is_zero() {
    let yaw = yaw_from_direction([0.0, 0.0, -1.0]).unwrap();
    assert!(yaw.abs() < 1e-6, "got {yaw}");
}

#[test]
fn yaw_from_negative_x_direction_is_quarter_turn() {
    // Camera forward at yaw = +pi/2 is (-1, 0, 0), so a -X aim yields +pi/2.
    let yaw = yaw_from_direction([-1.0, 0.0, 0.0]).unwrap();
    assert!(
        (yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6,
        "got {yaw}"
    );
}

#[test]
fn yaw_ignores_pitch_component() {
    // A steeply-pitched aim toward -Z keeps yaw 0 (horizontal projection only).
    let level = yaw_from_direction([0.0, 0.0, -1.0]).unwrap();
    let pitched = yaw_from_direction([0.0, -5.0, -1.0]).unwrap();
    assert!((level - pitched).abs() < 1e-6);
}

#[test]
fn yaw_from_direction_without_a_heading_is_none() {
    for direction in [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [-0.0, 1.0, -0.0],
        [f32::NAN, 0.0, -1.0],
        [f32::INFINITY, 0.0, -1.0],
    ] {
        assert_eq!(yaw_from_direction(direction), None, "{direction:?}");
    }
}

#[test]
fn pitch_from_direction_is_positive_up_and_ignores_heading_and_length() {
    let up = pitch_from_direction([-3.0, 3.0, 0.0]);
    assert!((up - std::f32::consts::FRAC_PI_4).abs() < 1e-6, "got {up}");
    let down = pitch_from_direction([0.0, -2.0, 2.0]);
    assert!(
        (down + std::f32::consts::FRAC_PI_4).abs() < 1e-6,
        "got {down}"
    );
    assert_eq!(pitch_from_direction([0.0, 0.0, 0.0]), 0.0);
    assert_eq!(pitch_from_direction([f32::NAN, 1.0, 0.0]), 0.0);
}

#[test]
fn neutral_movement_is_zeroed_but_carries_the_facing() {
    let movement = neutral_movement((0.5, 0.75));
    assert_eq!(movement.wish_dir, Vec2::ZERO);
    assert!(!movement.jump_pressed);
    assert!(!movement.running);
    assert_eq!(movement.facing_yaw, 0.75);
    assert_eq!(movement.facing_pitch, 0.5);
}

fn entry(tick: u32, fire: bool, aim: Option<AimCommand>) -> CommandEntry {
    CommandEntry {
        tick,
        movement: super::super::runspec::MovementCommand::default(),
        aim,
        fire,
        reload: false,
    }
}

#[test]
fn active_command_is_none_before_first_entry_then_sticks() {
    let commands = vec![entry(2, false, None), entry(5, true, None)];
    assert!(active_command_at(&commands, 0).is_none());
    assert!(active_command_at(&commands, 1).is_none());
    // Entry applies from its tick through to the next entry.
    assert_eq!(active_command_at(&commands, 2).unwrap().tick, 2);
    assert_eq!(active_command_at(&commands, 4).unwrap().tick, 2);
    assert_eq!(active_command_at(&commands, 5).unwrap().tick, 5);
    assert_eq!(active_command_at(&commands, 99).unwrap().tick, 5);
}

#[test]
fn effective_aim_persists_across_entries_that_omit_it() {
    let aim = AimCommand {
        origin: [0.0, 1.0, 0.0],
        direction: [0.0, 0.0, -1.0],
    };
    // Aim set at tick 0, a later entry at tick 10 omits aim: it must persist.
    let commands = vec![entry(0, false, Some(aim.clone())), entry(10, true, None)];
    assert!(effective_aim_at(&commands, 0).is_some());
    assert_eq!(
        effective_aim_at(&commands, 15).unwrap().direction,
        aim.direction
    );
}

#[test]
fn effective_aim_is_none_until_first_aim_arrives() {
    let commands = vec![entry(0, false, None)];
    assert!(effective_aim_at(&commands, 0).is_none());
}

// Regression: an aim straight up or down turned the player to yaw -π.
#[test]
fn camera_aim_keeps_the_heading_through_a_vertical_aim() {
    let aim = |direction| {
        Some(AimCommand {
            origin: [0.0; 3],
            direction,
        })
    };
    let commands = vec![
        entry(2, false, aim([0.0, 1.0, 0.0])),
        entry(4, false, aim([-1.0, 0.0, 0.0])),
        entry(6, false, aim([0.0, 1.0, 0.0])),
        entry(8, true, None),
        entry(10, false, aim([0.0, -1.0, 0.0])),
    ];
    let quarter = std::f32::consts::FRAC_PI_2;
    for (tick, pitch, yaw) in [
        (0, 0.0, 0.0),
        (2, quarter, 0.0),
        (4, 0.0, quarter),
        (6, quarter, quarter),
        (8, quarter, quarter),
        (10, -quarter, quarter),
    ] {
        let got = camera_aim_at(&commands, tick);
        assert!(
            (got.0 - pitch).abs() < 1e-6 && (got.1 - yaw).abs() < 1e-6,
            "tick {tick}: got {got:?}, want ({pitch}, {yaw})"
        );
    }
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
    let commands = vec![entry(0, false, None), entry(9, true, None)];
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
    let commands = vec![
        entry(0, false, None),
        entry(10, true, None),
        entry(15, false, None),
    ];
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
