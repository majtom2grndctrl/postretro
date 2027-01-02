//! The sound an item is taken with: where it lay, once for each take, for
//! everyone.

use glam::Vec3;
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::reactions::system_commands::Recipients;
use postretro_entities::{Emitter, EntityId, SystemReactionCommand, TouchMode};

use super::dropped_scene::{Press, REACH, Scene};
use super::item_point_tests::hurt;
use super::{health_give, non_weapon_descriptor, spawn_give_item};

const HERE: Vec3 = Vec3::new(0.0, 1.0, 1.0);

/// Every sound since the last call: who is to hear it, its name, and what it
/// comes from and where.
fn sounds(scene: &Scene) -> Vec<(Recipients, String, EntityId, Vec3)> {
    let queued = scene.ctx.system_commands.take_ordered();
    queued
        .into_iter()
        .map(|(to, command)| match command {
            SystemReactionCommand::PlaySound {
                sound,
                at: Some(Emitter::Entity { id, origin }),
                ..
            } => (to, sound, id, origin),
            other => panic!("only the sound of a take, not {other:?}"),
        })
        .collect()
}

#[test]
fn a_take_sounds_once_for_everyone_from_where_the_item_lay() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    scene
        .descriptor_mut("shotgun")
        .touchable
        .as_mut()
        .unwrap()
        .sound = Some("rack".into());
    let gun = scene.place("shotgun", HERE);
    let quiet = scene.place("rifle", HERE + Vec3::X);
    scene.tick(&[]);
    assert!(sounds(&scene).is_empty(), "nothing is taken yet");

    while !scene.carried(pawn).contains(&gun) {
        scene.tick(&[(pawn, Press::Use)]);
    }
    assert_eq!(
        sounds(&scene),
        [(Recipients::Everyone, "rack".to_string(), gun, HERE)]
    );
    while !scene.carried(pawn).contains(&quiet) {
        scene.tick(&[(pawn, Press::Use)]);
    }
    assert!(sounds(&scene).is_empty(), "it has no sound of its own");
}

#[test]
fn an_item_that_is_used_up_sounds_and_one_of_no_use_does_not() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    let mut medkit =
        non_weapon_descriptor("medkit", TouchMode::Auto, REACH, vec![health_give(10.0)]);
    medkit.touchable.as_mut().unwrap().sound = Some("heal".into());
    scene.descriptors.push(medkit.clone());
    let place = |scene: &Scene| {
        let mut registry = scene.ctx.registry.borrow_mut();
        spawn_give_item(&mut registry, &medkit, HERE)
    };
    let item = place(&scene);
    hurt(&scene, pawn);
    scene.tick(&[]);
    assert!(scene.removed(item));
    assert_eq!(
        sounds(&scene),
        [(Recipients::Everyone, "heal".to_string(), item, HERE)]
    );

    let mut health = scene
        .ctx
        .registry
        .borrow()
        .get_component::<postretro_entities::components::health::HealthComponent>(pawn)
        .unwrap()
        .clone();
    health.current = health.max;
    let _ = scene.ctx.registry.borrow_mut().set_component(pawn, health);
    let item = place(&scene);
    scene.tick(&[]);
    assert!(!scene.removed(item));
    assert!(sounds(&scene).is_empty());
}
