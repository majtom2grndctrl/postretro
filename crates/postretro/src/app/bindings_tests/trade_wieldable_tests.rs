use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::TouchableDescriptor;
use postretro_scripting_core::runtime::{ModInputBinding, ModInputBlock, ModInputCommand};

use super::{entity, loaded, weapon_with};
use crate::input::{Command, DeviceClass};

/// A rifle that can lie in the world, or cannot.
fn rifle(touchable: bool) -> EntityTypeDescriptor {
    let mut rifle = weapon_with(Default::default());
    rifle.touchable = touchable.then(TouchableDescriptor::default);
    rifle
}

/// A block whose one entry binds the command on T.
fn on_t() -> ModInputBlock {
    ModInputBlock {
        commands: vec![ModInputCommand {
            id: Command::TradeWieldable.id().to_string(),
            position: 1,
            keyboard_mouse: Some(vec![ModInputBinding {
                input: "KeyT".to_string(),
                activator: None,
                threshold: None,
            }]),
            ..ModInputCommand::default()
        }],
        ..ModInputBlock::default()
    }
}

#[test]
fn trade_wieldable_is_bound_and_listed_only_in_a_game_with_a_weapon_to_pick_up() {
    let mut medkit = entity("medkit");
    medkit.touchable = Some(TouchableDescriptor::default());
    for (entities, relevant) in [
        (vec![rifle(true)], true),
        (vec![rifle(false), medkit], false),
    ] {
        let app = loaded(entities, Some(&on_t()));
        let bindings = &app.session.as_ref().unwrap().bindings;
        let bound = bindings
            .table()
            .inputs(Command::TradeWieldable, DeviceClass::KeyboardMouse);
        assert_eq!(!bound.is_empty(), relevant);
        let rows = crate::app::controls_panel::controls_rows(bindings.table(), bindings.author());
        let listed = rows
            .iter()
            .any(|row| row.command == Command::TradeWieldable);
        assert_eq!(listed, relevant);
    }
}

#[test]
fn the_engine_binds_trade_wieldable_to_nothing_by_itself() {
    let app = loaded(vec![rifle(true)], None);
    let bindings = &app.session.as_ref().unwrap().bindings;
    for class in [DeviceClass::KeyboardMouse, DeviceClass::Gamepad] {
        let bound = bindings.table().inputs(Command::TradeWieldable, class);
        assert!(bound.is_empty());
    }
}
