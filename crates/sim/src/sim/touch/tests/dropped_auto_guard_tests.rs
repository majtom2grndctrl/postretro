use glam::Vec3;
use postretro_entities::data_descriptors::WhenFull;
use postretro_foundation::{DroppedRule, Seat};

use super::super::Dropper;
use super::dropped_scene::Scene;

const AWAY: Vec3 = Vec3::new(30.0, 1.3, 0.0);
const HERE: Vec3 = Vec3::new(0.0, 1.3, 0.0);

/// `pawn` stands on the `auto` weapon and gets it only by coming back to it.
fn must_leave_first(scene: &mut Scene, standing: usize, item: postretro_entities::EntityId) {
    let pawn = scene.pawns[standing];
    for _ in 0..3 {
        scene.tick(&[]);
        assert!(scene.on_floor(item), "whoever was there keeps off it");
    }
    for &pawn in &scene.pawns.clone() {
        scene.move_to(pawn, AWAY);
    }
    scene.tick(&[]);
    scene.move_to(pawn, HERE);
    scene.tick(&[]);
    assert_eq!(scene.in_hand(pawn), Some(item));
}

#[test]
fn overlapping_pawns_at_drop_or_level_load_must_exit_before_auto_retakes() {
    // The dropper, and then whoever stands there as it is dropped.
    for standing in [0, 1] {
        let mut scene = Scene::new(WhenFull::Leave, 1);
        let dropper = scene.pawns[0];
        scene.add_player(HERE, 1);
        scene.give(dropper, "auto");
        let item = scene.drop_held(dropper);
        must_leave_first(&mut scene, standing, item);
    }

    // A level that starts with one lying where the player arrives.
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let item = scene.place("auto", Vec3::new(0.0, 1.0, 0.5));
    let descriptor = scene.descriptor_mut("auto").clone();
    let pawn = scene.pawns[0];
    scene.system.restore_dropped(
        &mut scene.ctx.registry.borrow_mut(),
        item,
        &descriptor,
        Dropper::Seat(Seat(0)),
        DroppedRule::default(),
    );
    must_leave_first(&mut scene, 0, item);
    assert_eq!(scene.carried(pawn), [item]);
}

/// A level may be held still for a while after its players are in it.
#[test]
fn a_weapon_in_a_held_level_neither_ages_nor_forgets_who_arrived_on_it() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let leaves = scene.pawns.pop().unwrap();
    scene.move_to(leaves, AWAY);
    let item = scene.place("auto", Vec3::new(0.0, 1.0, 0.5));
    let descriptor = scene.descriptor_mut("auto").clone();
    let rule = DroppedRule {
        despawn_ms: 100.0,
        ..DroppedRule::default()
    };
    scene.system.restore_dropped(
        &mut scene.ctx.registry.borrow_mut(),
        item,
        &descriptor,
        Dropper::Seat(Seat(0)),
        rule,
    );
    scene.ctx.registry.borrow_mut().hold_level();
    scene.ctx.registry.borrow_mut().set_players_spawn(true);
    let pawn = scene.add_player(HERE, 1);
    for _ in 0..10 {
        scene.tick(&[]);
    }
    scene.ctx.registry.borrow_mut().release_level_hold();
    for _ in 0..5 {
        scene.tick(&[]);
        assert!(scene.on_floor(item) && scene.carried(pawn).is_empty());
    }
    scene.tick(&[]);
    assert!(scene.removed(item), "its 100 ms began as the level did");
}

#[test]
fn a_player_who_joins_on_one_must_leave_it_first() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let dropper = scene.pawns[0];
    scene.give(dropper, "auto");
    let item = scene.drop_held(dropper);
    scene.move_to(dropper, AWAY);
    scene.tick(&[]);
    scene.add_player(HERE, 1);
    must_leave_first(&mut scene, 1, item);
}
