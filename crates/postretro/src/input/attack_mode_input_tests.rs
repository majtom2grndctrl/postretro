// Attack-mode commands: relevance from mode counts and routes, and authored
// bindings for the selector commands.
// See: context/lib/input.md §2 (Relevance)
use postretro_test_log_capture::LogCapture;
use winit::keyboard::KeyCode;

use super::author_layer_from_block;
use super::author_layer_tests::{drained, warnings};
use super::binding_table::{EffectiveTable, PlayerLayer};
use super::commands::Command;
use super::input_names::DeviceClass;
use super::relevance::{Relevance, RelevanceFacts, derived_relevance, relevance};
use super::types::PhysicalInput;

const KBM: DeviceClass = DeviceClass::KeyboardMouse;
const PAD: DeviceClass = DeviceClass::Gamepad;

const INDEX_COMMANDS: [Command; 10] = [
    Command::SelectAttackMode1,
    Command::SelectAttackMode2,
    Command::SelectAttackMode3,
    Command::SelectAttackMode4,
    Command::SelectAttackMode5,
    Command::SelectAttackMode6,
    Command::SelectAttackMode7,
    Command::SelectAttackMode8,
    Command::SelectAttackMode9,
    Command::SelectAttackMode10,
];

#[test]
fn mode_command_relevance_follows_mode_counts() {
    for modes in 0..=10u8 {
        let facts = RelevanceFacts {
            attack_modes: modes,
            ..RelevanceFacts::default()
        };
        for command in [
            Command::CycleAttackModeNext,
            Command::CycleAttackModePrevious,
        ] {
            assert_eq!(
                derived_relevance(command, facts) == Relevance::Relevant,
                modes >= 2,
                "{} with {modes} modes",
                command.id()
            );
        }
        for (position, command) in INDEX_COMMANDS.into_iter().enumerate() {
            assert_eq!(
                derived_relevance(command, facts) == Relevance::Relevant,
                usize::from(modes) > position,
                "{} with {modes} modes",
                command.id()
            );
        }
    }
    // The author hides them for a game whose only modal weapons are NPCs'.
    let facts = RelevanceFacts {
        attack_modes: 4,
        ..RelevanceFacts::default()
    };
    assert_eq!(
        relevance(Command::CycleAttackModeNext, facts, Some(false)),
        Relevance::Irrelevant
    );
    // A union takes the larger count: co-op merges local and host facts.
    let union = RelevanceFacts {
        attack_modes: 2,
        ..RelevanceFacts::default()
    }
    .union(facts);
    assert_eq!(union.attack_modes, 4);
}

#[test]
fn mode_cycle_commands_are_digital_presses_with_no_wheel_default() {
    use super::commands::CommandKind;
    use super::defaults::engine_default_inputs;
    for command in [
        Command::CycleAttackModeNext,
        Command::CycleAttackModePrevious,
    ] {
        assert_eq!(command.kind(), CommandKind::Digital, "{}", command.id());
        for class in [KBM, PAD] {
            assert!(
                engine_default_inputs(command, class)
                    .iter()
                    .all(|input| !matches!(
                        input,
                        PhysicalInput::MouseWheelUp | PhysicalInput::MouseWheelDown
                    )),
                "{}",
                command.id()
            );
        }
    }
}

/// The brief's Scripting surface `configureCommand` entries, in both runtimes.
#[test]
fn attack_mode_example_bindings_resolve_as_commented() {
    let capture = LogCapture::start();
    for (runtime, block) in drained(
        "[{ command: 'cycle_attack_mode_next', keyboardMouse: [{ input: 'KeyT' }] }, \
          { command: 'cycle_wieldable_previous', gamepad: [] }, \
          { command: 'select_attack_mode_1', keyboardMouse: [{ input: 'KeyV' }], gamepad: [{ input: 'dpad_left' }] }, \
          { command: 'select_attack_mode_2', keyboardMouse: [{ input: 'KeyB' }], gamepad: [{ input: 'dpad_down' }] }]",
    ) {
        capture.clear();
        let table = EffectiveTable::build(
            &author_layer_from_block(Some(&block)),
            &PlayerLayer::default(),
            RelevanceFacts::EVERY,
            false,
        );
        let pad = PhysicalInput::GamepadButton;
        let key = PhysicalInput::Key;
        // KeyT cycles on keyboard and mouse; the gamepad keeps the default.
        assert_eq!(
            table.inputs(Command::CycleAttackModeNext, KBM),
            vec![key(KeyCode::KeyT)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::CycleAttackModeNext, PAD),
            vec![pad(gilrs::Button::RightTrigger)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::SelectAttackMode1, KBM),
            vec![key(KeyCode::KeyV)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::SelectAttackMode1, PAD),
            vec![pad(gilrs::Button::DPadLeft)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::SelectAttackMode2, KBM),
            vec![key(KeyCode::KeyB)],
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::SelectAttackMode2, PAD),
            vec![pad(gilrs::Button::DPadDown)],
            "{runtime}"
        );
        assert!(
            table
                .inputs(Command::CycleWieldablePrevious, PAD)
                .is_empty(),
            "{runtime}"
        );
        assert_eq!(
            table.inputs(Command::CycleWieldableNext, PAD),
            vec![pad(gilrs::Button::DPadRight)],
            "{runtime}: dpad_right still cycles weapons"
        );
        assert!(
            warnings(&capture).is_empty(),
            "{runtime}: no conflict: {:?}",
            warnings(&capture)
        );
    }
}
