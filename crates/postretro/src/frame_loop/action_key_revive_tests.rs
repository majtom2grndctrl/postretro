//! Whether a press of the key `assist` shares revives a teammate or does the
//! rest of what is bound there.

use glam::Vec3;
use postretro_entities::data_descriptors::WhenFull;

use super::action_key_scene::{KEY_E, KEY_V, Scene, TAP_S, WEST};
use crate::input::{Action, Activator, AuthorBinding, ButtonState, Command};

const AHEAD: Vec3 = Vec3::new(0.0, 0.0, -1.0);

#[test]
fn keydown_revive_priority_p12_latch_separate_assist_key_and_shared_reload_west() {
    for key in [KEY_E, WEST] {
        // On an item and in a switch, beside a downed teammate: it revives.
        let mut scene = Scene::new(WhenFull::Leave, 1);
        let medkit = scene.place("medkit", AHEAD);
        let switch = scene.place_switch();
        scene.teammate_is("down");
        scene.set(key, true);
        scene.frames(1);
        assert!(scene.reviving(), "{key:?} revives from key-down");
        scene.wait(1.0);
        scene.set(key, false);
        scene.frames(2);
        assert!(!scene.reviving());
        assert!(scene.lies(medkit) && !scene.worked(switch), "{key:?}");

        // Nobody to revive: it takes the item as it goes down, then works the
        // switch.
        scene.teammate_is("alive");
        scene.set(key, true);
        scene.frames(1);
        assert!(!scene.lies(medkit), "{key:?} takes it at once");
        scene.set(key, false);
        scene.frames(1);
        assert!(!scene.worked(switch));
        scene.tap(key, TAP_S);
        assert!(scene.worked(switch));
    }
}

#[test]
fn a_press_keeps_what_it_chose_until_the_key_is_let_go_of() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let switch = scene.place_switch();

    // A teammate goes down while the key that took something is held.
    let medkit = scene.place("medkit", AHEAD);
    scene.frames(1);
    scene.set(KEY_E, true);
    scene.frames(1);
    assert!(!scene.lies(medkit));
    scene.teammate_is("down");
    scene.wait(0.5);
    assert!(!scene.reviving());
    scene.set(KEY_E, false);
    scene.frames(1);

    // The next press revives. The teammate is up while it is held.
    let medkit = scene.place("medkit", AHEAD);
    scene.set(KEY_E, true);
    scene.frames(2);
    assert!(scene.reviving());
    scene.teammate_is("alive");
    scene.wait(0.5);
    scene.set(KEY_E, false);
    scene.frames(2);
    assert!(scene.lies(medkit) && !scene.worked(switch));

    scene.tap(KEY_E, TAP_S);
    assert!(!scene.lies(medkit), "the next press is for the item");
}

#[test]
fn revive_on_a_key_of_its_own_is_a_level_and_leaves_use_alone() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    scene.player_binds(Command::Assist, KEY_V);
    let medkit = scene.place("medkit", AHEAD);
    scene.teammate_is("down");
    assert!(scene.flag("player.assistAvailable"));
    assert_eq!(
        scene.text("player.action.kind"),
        "item",
        "both prompts show"
    );

    scene.tap(KEY_E, TAP_S);
    assert!(!scene.lies(medkit) && !scene.reviving());

    // Held from before the teammate was down, it starts when they are.
    scene.teammate_is("alive");
    scene.set(KEY_V, true);
    scene.wait(0.5);
    assert!(!scene.reviving());
    scene.teammate_is("down");
    assert!(scene.reviving());
}

#[test]
fn reload_may_share_the_revive_key() {
    for state in ["down", "alive"] {
        let mut scene = Scene::new(WhenFull::Leave, 1);
        // The button is only bound to `reload` where a weapon has a magazine.
        let mut entities = scene.ctx.data_registry.borrow().entities.clone();
        let weapon = entities[1].weapon.as_mut().unwrap();
        weapon.ammo = serde_json::from_value(serde_json::json!({
            "resource": { "kind": "resource", "name": "rounds" }, "magazine": 4, "reserve": 0,
            "costPerShot": 1,
        }))
        .unwrap();
        scene
            .ctx
            .data_registry
            .borrow_mut()
            .replace_entity_types(entities);
        let press = AuthorBinding {
            input: WEST,
            activator: Activator::PRESS,
        };
        scene.author_binds(&[(Command::Reload, press)]);
        scene.teammate_is(state);

        scene.set(WEST, true);
        let session = scene.app.session.as_mut().unwrap();
        let snapshot = session.input_system.snapshot();
        let is = |action| snapshot.button(action) == ButtonState::Pressed;
        let down = state == "down";
        assert_eq!((is(Action::Assist), is(Action::Reload)), (down, !down));
    }
}
