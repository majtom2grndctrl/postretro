use glam::Vec3;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::WhenFull;

use super::dropped_scene::{Press, Scene};

const HERE: Vec3 = Vec3::new(0.0, 1.0, 0.5);

/// A player whose two slots are full, a pistol in hand.
fn full(when_full: WhenFull) -> Scene {
    let mut scene = Scene::new(when_full, 2);
    let pawn = scene.pawns[0];
    scene.give(pawn, "pistol");
    scene.give(pawn, "rifle");
    scene
}

#[test]
fn trade_vs_leave_preserves_magazine_and_mode_auto_stays_and_untouchable_held_never_trades() {
    let mut scene = full(WhenFull::Trade);
    let pawn = scene.pawns[0];
    let pistol = scene.in_hand(pawn).unwrap();
    {
        let mut registry = scene.ctx.registry.borrow_mut();
        let mut weapon = registry
            .get_component::<WeaponComponent>(pistol)
            .unwrap()
            .clone();
        weapon.magazine = 3;
        weapon.applied_mode = Some(1);
        registry.set_component(pistol, weapon).unwrap();
    }
    let shotgun = scene.place("shotgun", HERE);

    scene.tick(&[]);
    assert_eq!(scene.use_prompt(pawn), Some(shotgun));
    assert_eq!(scene.trade_prompt(pawn), Some(shotgun));

    let events = scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.in_hand(pawn), Some(shotgun));
    assert_eq!(scene.carried(pawn).len(), 2);
    assert!(scene.on_floor(pistol), "the pistol is left in the world");
    assert_eq!(events.repointed_pawns, [pawn]);
    assert_eq!(events.dropped_item_meshes, [pistol]);
    {
        let registry = scene.ctx.registry.borrow();
        let weapon = registry.get_component::<WeaponComponent>(pistol).unwrap();
        assert_eq!((weapon.magazine, weapon.applied_mode), (3, Some(1)));
    }

    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(
        scene.in_hand(pawn),
        Some(pistol),
        "a second press trades back"
    );
    assert!(scene.on_floor(shotgun));
}

#[test]
fn a_press_leaves_the_weapon_and_only_the_trade_prompt_shows_unless_the_author_says_trade() {
    let mut scene = full(WhenFull::default());
    let pawn = scene.pawns[0];
    let pistol = scene.in_hand(pawn);
    let shotgun = scene.place("shotgun", HERE);

    scene.tick(&[(pawn, Press::Use)]);

    assert_eq!(scene.in_hand(pawn), pistol);
    assert!(scene.on_floor(shotgun));
    assert!(scene.use_prompt(pawn).is_none());
    assert_eq!(scene.trade_prompt(pawn), Some(shotgun));
}

#[test]
fn with_a_slot_free_no_trade_prompt_shows() {
    for when_full in [WhenFull::Leave, WhenFull::Trade] {
        let mut scene = Scene::new(when_full, 2);
        let pawn = scene.pawns[0];
        scene.give(pawn, "pistol");
        let shotgun = scene.place("shotgun", HERE);
        scene.tick(&[]);
        assert_eq!(scene.use_prompt(pawn), Some(shotgun));
        assert!(scene.trade_prompt(pawn).is_none());
    }
}

#[test]
fn an_auto_weapon_stays_under_both_rules_until_the_player_trades_for_it() {
    for when_full in [WhenFull::Leave, WhenFull::Trade] {
        let mut scene = full(when_full);
        let pawn = scene.pawns[0];
        let pistol = scene.in_hand(pawn).unwrap();
        let auto = scene.place("auto", HERE);

        scene.tick(&[(pawn, Press::Use)]);
        assert_eq!(scene.in_hand(pawn), Some(pistol));
        assert!(scene.on_floor(auto));
        assert!(scene.use_prompt(pawn).is_none());
        assert_eq!(scene.trade_prompt(pawn), Some(auto));

        scene.tick(&[(pawn, Press::Trade)]);
        assert_eq!(scene.in_hand(pawn), Some(auto));
        assert!(scene.on_floor(pistol));
    }
}

#[test]
fn a_held_weapon_without_touchable_is_not_traded_and_prompts_nothing() {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    let pawn = scene.pawns[0];
    let held = scene.give(pawn, "untouchable");
    let shotgun = scene.place("shotgun", HERE);

    scene.tick(&[(pawn, Press::Use)]);
    scene.tick(&[(pawn, Press::Trade)]);

    assert_eq!(scene.in_hand(pawn), Some(held));
    assert!(scene.on_floor(shotgun));
    assert!(scene.use_prompt(pawn).is_none());
    assert!(scene.trade_prompt(pawn).is_none());
}
