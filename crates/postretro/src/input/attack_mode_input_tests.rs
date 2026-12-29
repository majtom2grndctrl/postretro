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

// B2: selector presses on frames that run no fixed tick change no simulation
// state. The frame loop's own gate hands a frame's presses to the weapon only
// on its first real tick; until then they wait in the latch and the weapon
// keeps its mode and holds no switch delay. A frame the UI captures drops
// them. Mirrors the frame loop as `conditioned_tests/zero_tick_cancel.rs` does.
#[test]
fn render_only_frames_advance_no_selection() {
    use super::{Action, ActionSnapshot, ButtonState, GameplayInputLatch};
    use postretro_entities::components::weapon::WeaponComponent;
    use postretro_foundation::WeaponDescriptor;
    use postretro_sim::weapon::FireButtonState;
    use postretro_sim::weapon::execution::ActivationCommand;
    use postretro_sim::weapon::mode_selection::apply_attack_mode_selection;
    use serde_json::json;

    let shot = json!({"trigger":"press","recoveryMs":100.0,"steps":[{"kind":"shot"}]});
    let descriptor: WeaponDescriptor = serde_json::from_value(json!({
        "damage": 10.0, "range": 20.0, "resolution": "hitscan", "primary": shot,
        "modeSwitchMs": 250,
        "modes": [{"name":"semi"}, {"name":"burst"}, {"name":"auto"}],
    }))
    .unwrap();
    let mut weapon = WeaponComponent::from_descriptor_with_canonical(
        &descriptor.validate().unwrap(),
        Some("selector"),
    );
    let mut latch = GameplayInputLatch::new();
    let mut next_tick = 500u32;
    let released = FireButtonState {
        pressed: false,
        active: false,
    };
    // One render frame: the frame loop's gate, then each fixed tick it runs,
    // with the selection taken on the first. Returns the applied changes.
    let mut frame = |weapon: &mut WeaponComponent,
                     latch: &mut GameplayInputLatch,
                     actions: &[Action],
                     ticks: u32,
                     ui_captures: bool| {
        let mut buttons = ActionSnapshot::neutral();
        for action in actions {
            buttons.button_states.insert(*action, ButtonState::Pressed);
        }
        let mut applied = Vec::new();
        if crate::gameplay_snapshot_for_capture_state(latch, &buttons, ticks, ui_captures).is_none()
        {
            assert_eq!(ticks, 0, "only a render-only frame skips the tick body");
            return applied;
        }
        for tick_index in 0..ticks {
            let input = if tick_index == 0 {
                latch.take_attack_mode_selection()
            } else {
                Default::default()
            };
            let mut command = ActivationCommand {
                quick: Default::default(),
                tick: next_tick,
                pawn: 1,
                real_command: true,
                input: Default::default(),
                controller_starts: true,
                primary: released,
                secondary: released,
            };
            next_tick += 1;
            if let Some(mode) =
                apply_attack_mode_selection(weapon, &mut command, input, true, 1.0 / 60.0)
            {
                applied.push(mode);
            }
        }
        applied
    };

    // Three render-only frames of presses: nothing reaches the weapon.
    for actions in [
        &[Action::CycleAttackModeNext][..],
        &[Action::CycleAttackModeNext],
        &[Action::SelectAttackMode1, Action::CycleAttackModePrevious],
    ] {
        assert!(frame(&mut weapon, &mut latch, actions, 0, false).is_empty());
        assert_eq!(weapon.applied_mode, Some(0));
        assert_eq!(weapon.mode_switch_hold_until, None);
    }
    // The next ticked frame applies them once, on its first tick: index 1
    // (semi), two next, one previous: burst.
    assert_eq!(frame(&mut weapon, &mut latch, &[], 2, false), vec![1]);
    assert_eq!(weapon.applied_mode, Some(1));
    let hold = weapon.mode_switch_hold_until;
    assert!(hold.is_some());
    assert!(frame(&mut weapon, &mut latch, &[], 1, false).is_empty());
    assert_eq!(weapon.mode_switch_hold_until, hold);

    // A press the UI captures before any tick never applies.
    assert!(
        frame(
            &mut weapon,
            &mut latch,
            &[Action::CycleAttackModeNext],
            0,
            false
        )
        .is_empty()
    );
    assert!(frame(&mut weapon, &mut latch, &[], 0, true).is_empty());
    assert!(frame(&mut weapon, &mut latch, &[], 1, false).is_empty());
    assert_eq!(weapon.applied_mode, Some(1));
}
