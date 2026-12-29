// Quick melee's bindings: none from the engine, press only, and the dev mod's.
// See: context/lib/input.md §2

use gilrs::Button;
use postretro_test_log_capture::LogCapture;
use winit::keyboard::KeyCode;

use super::author_layer_from_block;
use super::author_layer_tests::{bind, bind_with, block, command, dev_mod_input, warnings};
use super::binding_table::{EffectiveTable, PlayerLayer};
use super::commands::Command;
use super::input_names::DeviceClass;
use super::relevance::RelevanceFacts;
use super::types::{Action, ButtonState, PhysicalInput};
use super::{InputSystem, warn_unbound_quick_melee};
use postretro_scripting_core::runtime::ModInputBlock;

const KBM: DeviceClass = DeviceClass::KeyboardMouse;
const PAD: DeviceClass = DeviceClass::Gamepad;

/// The table of a mod whose content makes every command relevant.
fn table(block: Option<&ModInputBlock>) -> EffectiveTable {
    EffectiveTable::build(
        &author_layer_from_block(block),
        &PlayerLayer::default(),
        RelevanceFacts::EVERY,
        false,
    )
}

#[test]
fn a_mod_that_names_no_input_leaves_quick_melee_unbound_on_both_classes() {
    let table = table(None);
    for class in DeviceClass::ALL {
        assert!(table.inputs(Command::QuickMelee, class).is_empty());
    }
}

#[test]
fn a_hold_binding_is_refused_and_every_press_swings() {
    let capture = LogCapture::start();
    let authored = block(vec![command(
        "quick_melee",
        Some(vec![bind_with("KeyV", "hold", None)]),
        Some(vec![bind("right_stick_press")]),
    )]);
    let table = table(Some(&authored));
    assert!(table.inputs(Command::QuickMelee, KBM).is_empty());
    let refused = warnings(&capture);
    assert!(
        refused
            .iter()
            .any(|warning| warning.contains("`quick_melee`") && warning.contains("hold")),
        "{refused:?}"
    );
    assert_eq!(
        table.inputs(Command::QuickMelee, PAD),
        [PhysicalInput::GamepadButton(Button::RightThumb)]
    );
}

#[test]
fn an_unnamed_class_warns_once_and_an_empty_list_is_an_answer() {
    let named = || Some(vec![bind("KeyV")]);
    let pad = || Some(vec![bind("right_shoulder")]);
    let quick = |keyboard, gamepad| block(vec![command("quick_melee", keyboard, gamepad)]);
    for (authored, unnamed) in [
        (block(vec![command("jump", None, None)]), 2),
        (quick(None, None), 2),
        (quick(named(), None), 1),
        (quick(None, Some(vec![])), 1),
        (quick(Some(vec![]), Some(vec![])), 0),
        (quick(named(), pad()), 0),
    ] {
        let capture = LogCapture::start();
        warn_unbound_quick_melee(Some(&authored));
        assert_eq!(warnings(&capture).len(), unnamed, "{authored:?}");
    }
}

#[test]
fn the_dev_mod_swings_on_v_and_the_right_shoulder_which_cycles_no_mode() {
    let capture = LogCapture::start();
    let table = table(Some(&dev_mod_input()));
    assert_eq!(table.conflicting_pairs(), []);
    let of_input = |warning: &String| warning.contains("[Input]");
    assert!(!warnings(&capture).iter().any(of_input));
    let shoulder = PhysicalInput::GamepadButton(Button::RightTrigger);
    assert_eq!(
        table.inputs(Command::QuickMelee, KBM),
        [PhysicalInput::Key(KeyCode::KeyV)]
    );
    assert_eq!(table.inputs(Command::QuickMelee, PAD), [shoulder]);
    assert!(table.inputs(Command::CycleAttackModeNext, PAD).is_empty());
    assert_eq!(
        table.inputs(Command::CycleAttackModeNext, KBM),
        [PhysicalInput::Key(KeyCode::KeyN)],
        "the keyboard keeps the engine's"
    );

    let mut input = InputSystem::new(table.gameplay_bindings());
    input.handle_gamepad_button_event(Button::RightTrigger, true, 0.0);
    let snapshot = input.snapshot();
    assert_eq!(snapshot.button(Action::QuickMelee), ButtonState::Pressed);
    assert!(!snapshot.button(Action::CycleAttackModeNext).is_active());
}
