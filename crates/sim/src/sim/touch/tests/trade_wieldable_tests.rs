use glam::Vec3;
use postretro_entities::data_descriptors::WhenFull;

use super::super::drop::PLACES_SOUGHT;
use super::dropped_scene::{Press, Scene};

const NEAR: Vec3 = Vec3::new(0.0, 1.0, 0.5);
const FARTHER: Vec3 = Vec3::new(0.0, 1.0, 1.5);

fn full(when_full: WhenFull) -> Scene {
    let mut scene = Scene::new(when_full, 1);
    let pawn = scene.pawns[0];
    scene.give(pawn, "pistol");
    scene
}

#[test]
fn trades_under_both_rules_acquires_into_free_slot_ignores_non_weapons_and_triggers_and_hides_when_irrelevant()
 {
    for when_full in [WhenFull::Leave, WhenFull::Trade] {
        let mut scene = full(when_full);
        let pawn = scene.pawns[0];
        let pistol = scene.in_hand(pawn).unwrap();
        let supplies = scene.place_supplies(NEAR);
        let shotgun = scene.place("shotgun", FARTHER);

        scene.tick(&[(pawn, Press::Trade)]);
        assert_eq!(scene.in_hand(pawn), Some(shotgun));
        assert!(scene.on_floor(pistol));
        assert!(scene.on_floor(supplies), "the nearer item is no weapon");
    }

    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    let pistol = scene.give(pawn, "pistol");
    let shotgun = scene.place("shotgun", NEAR);
    scene.tick(&[(pawn, Press::Trade)]);
    assert_eq!(scene.carried(pawn), [pistol, shotgun]);
    assert_eq!(scene.in_hand(pawn), Some(pistol), "it gives nothing up");
}

#[test]
fn simultaneous_use_and_trade_press_makes_single_exchange() {
    // The nearest weapon is the same for both presses, and then not.
    for second in [None, Some("auto")] {
        let mut scene = full(WhenFull::Trade);
        let pawn = scene.pawns[0];
        let pistol = scene.in_hand(pawn).unwrap();
        let shotgun = scene.place("shotgun", FARTHER);
        let other = second.map(|name| scene.place(name, NEAR));

        scene.tick(&[(pawn, Press::Use), (pawn, Press::Trade)]);

        let held = scene.in_hand(pawn).unwrap();
        assert_ne!(held, pistol);
        assert_eq!(scene.carried(pawn), [held]);
        assert!(scene.on_floor(pistol), "it is not taken back on its tick");
        let left = [Some(shotgun), other].into_iter().flatten();
        assert!(
            left.filter(|&item| item != held)
                .all(|item| scene.on_floor(item))
        );
    }
}

#[test]
fn a_weapon_dropped_on_a_tick_is_not_traded_back_on_it() {
    let mut scene = full(WhenFull::Trade);
    let pawn = scene.pawns[0];
    let pistol = scene.in_hand(pawn).unwrap();
    scene.tick(&[
        (pawn, Press::Drop),
        (pawn, Press::Use),
        (pawn, Press::Trade),
    ]);
    assert!(scene.carried(pawn).is_empty());
    assert!(scene.on_floor(pistol));
}

#[test]
fn of_two_players_after_one_weapon_the_nearer_trades_and_the_other_keeps_theirs() {
    let mut scene = full(WhenFull::Leave);
    let near = scene.pawns[0];
    let far = scene.add_player(Vec3::new(1.5, 1.3, 0.5), 1);
    let rifle = scene.give(far, "rifle");
    let shotgun = scene.place("shotgun", NEAR);

    scene.tick(&[(near, Press::Trade), (far, Press::Trade)]);

    assert_eq!(scene.in_hand(near), Some(shotgun));
    assert_eq!(scene.in_hand(far), Some(rifle));
}

// A full player's weapon had a place looked for, a query of the level, every
// tick they stood on anything.
#[test]
fn a_place_for_the_weapon_in_hand_is_sought_once_and_only_over_one_to_trade_for() {
    for when_full in [WhenFull::Leave, WhenFull::Trade] {
        let sought = |lying: &[&str]| {
            let mut scene = full(when_full);
            scene.place_supplies(NEAR);
            for name in lying {
                scene.place(name, FARTHER);
            }
            let before = PLACES_SOUGHT.get();
            scene.tick(&[]);
            PLACES_SOUGHT.get() - before
        };
        assert_eq!(sought(&[]), 0, "{when_full:?}: nothing but supplies");
        assert_eq!(sought(&["pistol"]), 0, "{when_full:?}: one like their own");
        assert_eq!(sought(&["shotgun", "rifle"]), 1, "{when_full:?}");
    }
}
