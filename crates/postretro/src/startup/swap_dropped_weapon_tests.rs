//! A weapon that a player drops while the level past a seam is still stepping in:
//! what the run remembers of it, beside what it remembered before.
//! See: context/lib/items.md §6 · context/lib/testing_guide.md §4

use postretro_foundation::{DroppedKeep, TouchableDescriptor};
use postretro_level_loader::LevelWorld;
use serde_json::json;
use winit::keyboard::KeyCode;

use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_keep_fixtures::*;
use super::lifecycle_swap_test_fixtures::run_source;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_party_test_fixtures::floored;
use super::seam_test_fixtures::*;
use super::*;
use crate::input::PhysicalInput;

/// On the floor past the door, clear of it.
const AWAY: Vec3 = Vec3::new(62.5, 1.2, -6.0);

/// The level past the door, with a floor to drop things on.
fn beyond_with_a_floor() -> LevelWorld {
    floored(beyond(), 0.0)
}

/// [`arm`], with guns a player can put down and a run never forgets.
fn arm_with_droppable_guns(app: &App) {
    arm(app);
    let touchable = json!({ "mode": "press", "radius": 0.25 });
    let touchable: TouchableDescriptor = serde_json::from_value(touchable).unwrap();
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    data.dropped_wieldables.rule.keep = DroppedKeep::Run;
    for gun in &mut data.entities {
        let name = gun.canonical_name.as_deref();
        if name.is_some_and(|name| [RIFLE, BLASTER, CELLS].contains(&name)) {
            gun.touchable = Some(touchable.clone());
        }
    }
}

/// One frame on which the player presses `drop`.
fn drop_what_is_held(hold: &mut Hold) {
    let drop = PhysicalInput::Key(KeyCode::KeyG);
    press(hold, drop, true);
    hold.play(1);
    press(hold, drop, false);
}

/// The weapons the run remembers on the floor past the door, oldest drop first.
fn remembered(app: &App) -> Vec<String> {
    let saves = &app.session.as_ref().unwrap().saves;
    let weapons = saves
        .live_run()
        .map(DESTINATION)
        .map(|map| map.dropped_weapons.iter());
    let names = weapons.into_iter().flatten();
    names.map(|weapon| weapon.item.clone()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LeftAs {
    SteppingIn,
    Whole,
}

// Until the level is whole the run keeps its record of it, which knows nothing of
// a drop made meanwhile.
#[test]
fn a_weapon_dropped_while_a_swapped_level_steps_in_is_remembered_once() {
    for left_as in [LeftAs::SteppingIn, LeftAs::Whole] {
        // An earlier visit leaves a weapon there.
        let mut hold = Hold::in_source(ModSet::default(), arm_with_droppable_guns);
        hold.load(beyond_with_a_floor());
        place(&hold.app, local_pawn(&hold.app), AWAY, 0.0, Vec3::ZERO);
        drop_what_is_held(&mut hold);
        hold.app.unload_level();
        let before = remembered(&hold.app);
        assert_eq!(before.len(), 1, "fixture: a weapon lies past the door");

        run_source(&mut hold.app);
        let mut hold = hold.with_beyond(beyond_with_a_floor());
        hold.swap(0);
        let in_hand = inventory(&hold.app).active_wieldable();
        drop_what_is_held(&mut hold);
        assert_ne!(inventory(&hold.app).active_wieldable(), in_hand);
        assert!(hold.held(), "fixture: the level is not whole yet");

        // As two checkpoints, or two `saveRun`s, would read it.
        hold.app.harvest_level_for_save();
        let both = remembered(&hold.app);
        assert_eq!(both.len(), 2, "{both:?}");
        assert_eq!(both[0], before[0]);
        hold.app.harvest_level_for_save();
        assert_eq!(remembered(&hold.app), both);

        if left_as == LeftAs::Whole {
            hold.finish(1);
        }
        hold.app.unload_level();
        assert_eq!(remembered(&hold.app), both, "{left_as:?}");
    }
}
