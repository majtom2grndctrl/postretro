//! `trade_wieldable` authored as a hold on the key of `use` and `assist`: one
//! key that takes, trades and revives.

use glam::Vec3;
use postretro_entities::data_descriptors::WhenFull;

use super::action_key_scene::{KEY_E, Scene, TAP_S, WEST};
use crate::input::{Activator, ActivatorKind, AuthorBinding, Command, PhysicalInput};

const AHEAD: Vec3 = Vec3::new(0.0, 0.0, -1.0);
const HOLD_S: f64 = 1.0;

fn recipe(slots: u8) -> Scene {
    let mut scene = Scene::new(WhenFull::Leave, slots);
    let hold = |input: PhysicalInput| AuthorBinding {
        input,
        activator: Activator {
            kind: ActivatorKind::Hold,
            threshold: HOLD_S as f32,
        },
    };
    scene.author_binds(&[
        (Command::TradeWieldable, hold(KEY_E)),
        (Command::TradeWieldable, hold(WEST)),
    ]);
    scene
}

#[test]
fn tap_pickup_one_second_hold_trade_sub_threshold_tap_and_immediate_revive() {
    for key in [KEY_E, WEST] {
        // A tap, and a hold let go of too soon, each take what fits.
        for held_s in [TAP_S, HOLD_S - 0.1] {
            let mut scene = recipe(1);
            let held = scene.carried();
            let axe = scene.place("axe", AHEAD);
            let medkit = scene.place("medkit", AHEAD);
            scene.frames(1);
            scene.tap(key, held_s);
            assert!(!scene.lies(medkit), "{key:?} for {held_s} s");
            assert!(scene.lies(axe), "no slot is free");
            assert_eq!(scene.carried(), held);
        }

        // A hold trades, once, and does not tap as well.
        let mut scene = recipe(1);
        let held = scene.carried();
        let axe = scene.place("axe", AHEAD);
        let medkit = scene.place("medkit", AHEAD);
        scene.frames(1);
        assert!(scene.flag("player.trade.available"));
        scene.tap(key, HOLD_S + 0.2);
        assert_eq!(scene.carried(), [axe]);
        scene.frames(5);
        assert!(scene.lies(held[0]) && scene.lies(medkit), "{key:?}");

        // Beside a downed teammate it revives, however long it is held.
        let mut scene = recipe(1);
        let held = scene.carried();
        let axe = scene.place("axe", AHEAD);
        let medkit = scene.place("medkit", AHEAD);
        scene.teammate_is("down");
        scene.set(key, true);
        scene.frames(1);
        assert!(scene.reviving(), "{key:?} revives from key-down");
        scene.wait(HOLD_S + 0.5);
        assert!(scene.reviving());
        scene.set(key, false);
        scene.frames(2);
        assert_eq!(scene.carried(), held);
        assert!(scene.lies(axe) && scene.lies(medkit));
    }
}

#[test]
fn a_tap_takes_a_weapon_that_fits() {
    for key in [KEY_E, WEST] {
        let mut scene = recipe(1);
        {
            let mut registry = scene.ctx.registry.borrow_mut();
            let mut inventory = registry
                .get_component::<postretro_entities::components::inventory::Inventory>(scene.player)
                .unwrap()
                .clone();
            inventory.max_slots = 2;
            registry.set_component(scene.player, inventory).unwrap();
        }
        let axe = scene.place("axe", AHEAD);
        scene.frames(1);
        scene.tap(key, TAP_S);
        assert_eq!(scene.carried().len(), 2, "{key:?}");
        assert!(scene.carried().contains(&axe));
    }
}
