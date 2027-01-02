use glam::Vec3;
use postretro_entities::EntityId;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::data_descriptors::WhenFull;
use postretro_foundation::DroppedWieldables;

use super::dropped_scene::{Press, Scene};

const HERE: Vec3 = Vec3::new(0.0, 1.0, 0.5);

fn at_most(max: u16) -> DroppedWieldables {
    DroppedWieldables {
        max,
        ..DroppedWieldables::default()
    }
}

/// Hand the first player one weapon after another, each dropped in turn.
fn drop_in_turn<const N: usize>(scene: &mut Scene, names: [&str; N]) -> [EntityId; N] {
    let pawn = scene.pawns[0];
    names.map(|name| {
        scene.give(pawn, name);
        scene.drop_held(pawn)
    })
}

#[test]
fn fifo_eviction_prompt_clear_re_drop_order_spawn_immunity_default_64_and_p1_oldest_trade() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    scene.set_rule(at_most(2));
    let pawn = scene.pawns[0];
    let at_its_point = scene.place("rifle", HERE);

    let [first, second] = drop_in_turn(&mut scene, ["pistol", "shotgun"]);
    scene.tick(&[]);
    // The rifle lies where the pistol was put down, and is no nearer the sight.
    scene.move_to(at_its_point, Vec3::new(0.0, 1.0, 2.0));
    scene.tick(&[]);
    assert_eq!(scene.use_prompt(pawn), Some(first));

    let [third] = drop_in_turn(&mut scene, ["auto"]);
    assert!(scene.removed(first));
    assert_ne!(scene.use_prompt(pawn), Some(first));
    assert!(scene.on_floor(second) && scene.on_floor(third));
    assert!(scene.on_floor(at_its_point), "nobody dropped that one");
}

#[test]
fn a_weapon_taken_and_dropped_again_counts_from_the_later_drop() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    scene.set_rule(at_most(2));
    let pawn = scene.pawns[0];
    let [first] = drop_in_turn(&mut scene, ["pistol"]);
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.in_hand(pawn), Some(first));
    // Away from the rest, so that only the pistol is ever taken.
    scene.move_to(pawn, Vec3::new(20.0, 1.3, 0.0));
    let second = {
        scene.drop_held(pawn);
        scene.tick(&[(pawn, Press::Use)]);
        let second = scene.add_player(Vec3::new(-20.0, 1.3, 0.0), 1);
        scene.give(second, "shotgun");
        scene.drop_held(second)
    };
    scene.drop_held(pawn);
    let [third] = drop_in_turn(&mut scene, ["rifle"]);

    assert!(scene.removed(second), "the pistol was dropped after it");
    assert!(scene.on_floor(first) && scene.on_floor(third));
}

#[test]
fn a_trade_counts_as_a_drop() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    scene.set_rule(at_most(1));
    let pawn = scene.pawns[0];
    let [first] = drop_in_turn(&mut scene, ["pistol"]);
    scene.move_to(pawn, Vec3::new(20.0, 1.3, 0.0));
    let rifle = scene.give(pawn, "rifle");
    let shotgun = scene.place("shotgun", Vec3::new(20.0, 1.0, 0.5));

    scene.tick(&[(pawn, Press::Trade)]);

    assert_eq!(scene.in_hand(pawn), Some(shotgun));
    assert!(scene.on_floor(rifle));
    assert!(scene.removed(first));
}

#[test]
fn trading_for_the_oldest_on_a_full_floor_removes_nothing() {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    scene.set_rule(at_most(2));
    let pawn = scene.pawns[0];
    let [oldest] = drop_in_turn(&mut scene, ["pistol"]);
    // The later one lies where only its dropper reaches it.
    let other = scene.add_player(Vec3::new(20.0, 1.3, 0.0), 1);
    scene.give(other, "shotgun");
    let newer = scene.drop_held(other);
    let rifle = scene.give(pawn, "rifle");

    scene.tick(&[(pawn, Press::Use)]);

    assert_eq!(scene.in_hand(pawn), Some(oldest));
    assert!(scene.on_floor(newer) && scene.on_floor(rifle));
    assert!(!scene.removed(oldest));
    let order: Vec<_> = scene.system.dropped_weapons().map(|it| it.item).collect();
    assert_eq!(order, [newer, rifle], "oldest first");
}

#[test]
fn by_default_the_sixty_fifth_drop_removes_the_first() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let dropped = drop_in_turn(&mut scene, ["pistol"; 64]);
    assert!(dropped.iter().all(|&item| scene.on_floor(item)));
    let [last] = drop_in_turn(&mut scene, ["pistol"]);
    assert!(scene.removed(dropped[0]));
    assert!(dropped[1..].iter().all(|&item| scene.on_floor(item)));
    assert!(scene.on_floor(last));
}

#[test]
fn an_enemy_put_down_is_not_counted_and_never_removed() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    scene.set_rule(at_most(1));
    let pawn = scene.pawns[0];
    let enemy = scene.give(pawn, "pistol");
    scene
        .ctx
        .registry
        .borrow_mut()
        .set_component(enemy, AgentComponent::new(0.35, 1.8, 0.4, 4.0))
        .unwrap();
    scene.drop_held(pawn);
    let [gun] = drop_in_turn(&mut scene, ["shotgun"]);
    assert!(scene.on_floor(enemy) && scene.on_floor(gun));
    assert_eq!(scene.system.dropped_weapons().count(), 1);
}
