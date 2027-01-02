//! Which of the items in reach a press is for.

use glam::Vec3;
use postretro_entities::TouchMode;
use postretro_entities::data_descriptors::WhenFull;

use super::dropped_scene::{Press, REACH, Scene};
use super::{health_give, non_weapon_descriptor, spawn_give_item};
use crate::scripting::builtins::wieldable_inventory::acquire_wieldable;

/// Level with the eye of the scene's player, who looks along -Z.
const EYE_Y: f32 = 1.8;

#[test]
fn nearest_line_of_sight_wins_over_distance_and_skips_useless_items() {
    let mut scene = Scene::new(WhenFull::Leave, 3);
    let pawn = scene.pawns[0];
    let underfoot = scene.place("pistol", Vec3::new(0.6, 1.0, 0.3));
    let in_sight = scene.place("rifle", Vec3::new(0.2, EYE_Y, -2.0));
    // A medkit dead ahead heals nobody here: the player has no health to gain.
    let medkit = non_weapon_descriptor("medkit", TouchMode::Press, REACH, vec![health_give(25.0)]);
    let useless = spawn_give_item(
        &mut scene.ctx.registry.borrow_mut(),
        &medkit,
        Vec3::new(0.0, EYE_Y, -1.0),
    );
    scene.descriptors.push(medkit);

    scene.tick(&[]);
    assert_eq!(scene.use_prompt(pawn), Some(in_sight));
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.carried(pawn), [in_sight]);
    assert!(scene.on_floor(underfoot) && scene.on_floor(useless));
    assert_eq!(scene.use_prompt(pawn), Some(underfoot), "the next one");

    // The same items, looked at the other way round.
    let mut scene = Scene::new(WhenFull::Leave, 3);
    let pawn = scene.pawns[0];
    let ahead = scene.place("rifle", Vec3::new(0.0, EYE_Y, -0.5));
    let behind = scene.place("pistol", Vec3::new(0.0, EYE_Y, 2.0));
    scene.tick(&[]);
    assert_eq!(scene.use_prompt(pawn), Some(ahead));
    scene.looks.insert(pawn, (0.0, std::f32::consts::PI));
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.carried(pawn), [behind]);
}

#[test]
fn the_pitch_of_the_view_chooses_between_what_lies_low_and_high() {
    for (pitch, low) in [(-0.9, true), (0.0, false)] {
        let mut scene = Scene::new(WhenFull::Leave, 1);
        let pawn = scene.pawns[0];
        let on_floor = scene.place("pistol", Vec3::new(0.0, 0.3, -1.0));
        let on_shelf = scene.place("rifle", Vec3::new(0.0, EYE_Y, -1.0));
        scene.looks.insert(pawn, (pitch, 0.0));
        scene.tick(&[]);
        let expected = if low { on_floor } else { on_shelf };
        assert_eq!(scene.use_prompt(pawn), Some(expected), "pitch {pitch}");
    }
}

#[test]
fn trade_wieldable_takes_the_weapon_nearest_the_line_of_sight() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let pawn = scene.pawns[0];
    scene.give(pawn, "pistol");
    let underfoot = scene.place("rifle", Vec3::new(0.0, 1.0, 0.3));
    let in_sight = scene.place("shotgun", Vec3::new(0.0, EYE_Y, -2.0));
    scene.place_supplies(Vec3::new(0.0, EYE_Y, -1.0));
    scene.tick(&[]);
    assert_eq!(scene.trade_prompt(pawn), Some(in_sight));
    scene.tick(&[(pawn, Press::Trade)]);
    assert_eq!(scene.in_hand(pawn), Some(in_sight));
    assert!(scene.on_floor(underfoot));
}

#[test]
fn nobody_reaches_for_an_item_before_their_view_is_known() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let pawn = scene.pawns[0];
    let rifle = scene.place("rifle", Vec3::new(0.0, 1.0, 0.5));
    scene.looks.clear();
    scene.tick(&[(pawn, Press::Use)]);
    assert!(scene.on_floor(rifle) && scene.use_prompt(pawn).is_none());
}

#[test]
fn an_item_a_trigger_made_useless_since_it_was_chosen_stays() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let pawn = scene.pawns[0];
    let chosen = scene.place("rifle", Vec3::new(0.0, EYE_Y, -1.0));
    let given = scene.place("pistol", Vec3::new(40.0, 1.0, 40.0));
    scene.tick_through(&[(pawn, Press::Use)], |registry| {
        acquire_wieldable(registry, pawn, given).expect("a free slot");
    });
    assert_eq!(scene.carried(pawn), [given]);
    assert!(scene.on_floor(chosen));
}

#[test]
fn behind_the_menu_nothing_is_offered_or_taken() {
    let mut scene = Scene::new(WhenFull::Leave, 3);
    let pawn = scene.pawns[0];
    let pressed = scene.place("rifle", Vec3::new(0.0, EYE_Y, -0.5));
    let walked_over = scene.place("auto", Vec3::new(0.0, 1.0, 0.0));
    scene.ctx.registry.borrow_mut().set_backdrop(true);
    for _ in 0..2 {
        scene.tick(&[(pawn, Press::Use)]);
        assert_eq!(scene.use_prompt(pawn), None);
    }
    assert!(scene.carried(pawn).is_empty());

    scene.ctx.registry.borrow_mut().set_backdrop(false);
    scene.tick(&[(pawn, Press::Use)]);
    let mut carried = scene.carried(pawn);
    carried.sort_unstable();
    assert_eq!(carried, [pressed, walked_over]);
}
