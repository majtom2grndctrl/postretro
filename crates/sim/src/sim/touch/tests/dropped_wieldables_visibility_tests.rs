use glam::Vec3;
use postretro_entities::EntityId;
use postretro_entities::data_descriptors::WhenFull;
use postretro_foundation::{DroppedRule, DroppedVisibility, DroppedWieldables};

use super::dropped_scene::{Press, Scene};

const ELSEWHERE: Vec3 = Vec3::new(30.0, 1.3, 0.0);

/// A player's `name` on the floor for them alone, and another beside it.
fn private(name: &str) -> (Scene, EntityId, EntityId) {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    scene.set_rule(DroppedWieldables {
        rule: DroppedRule {
            visible_to: DroppedVisibility::Dropper,
            ..DroppedRule::default()
        },
        ..DroppedWieldables::default()
    });
    let dropper = scene.pawns[0];
    let other = scene.add_player(ELSEWHERE, 1);
    scene.give(dropper, name);
    let item = scene.drop_held(dropper);
    scene.move_to(dropper, Vec3::new(-30.0, 1.3, 0.0));
    scene.move_to(other, Vec3::new(0.0, 1.3, 0.0));
    scene.tick(&[]);
    (scene, other, item)
}

#[test]
fn dropper_only_hides_prompts_and_takes() {
    for name in ["shotgun", "auto"] {
        let (mut scene, other, item) = private(name);
        let dropper = scene.pawns[0];
        for press in [Press::Use, Press::Trade] {
            scene.tick(&[(other, press)]);
            assert!(scene.on_floor(item) && scene.carried(other).is_empty());
        }
        scene.give(other, "pistol");
        for press in [Press::Use, Press::Trade] {
            scene.tick(&[(other, press)]);
            assert!(scene.on_floor(item));
            assert!(scene.use_prompts(other).is_empty());
            assert!(scene.trade_prompts(other).is_empty());
        }

        scene.move_to(dropper, Vec3::new(0.0, 1.3, 0.0));
        scene.tick(&[(dropper, Press::Use)]);
        assert_eq!(scene.in_hand(dropper), Some(item));
    }
}

#[test]
fn what_a_player_cannot_see_never_keeps_them_from_an_item_beside_it() {
    for press in [Press::Use, Press::Trade] {
        let (mut scene, other, hidden) = private("shotgun");
        let beside = scene.place("rifle", Vec3::new(0.0, 1.0, 2.0));
        scene.tick(&[(other, press)]);
        assert_eq!(scene.in_hand(other), Some(beside));
        assert!(scene.on_floor(hidden));
    }
}
