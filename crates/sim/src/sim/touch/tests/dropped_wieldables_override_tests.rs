use postretro_entities::data_descriptors::WhenFull;
use postretro_foundation::{
    DroppedKeep, DroppedOverrides, DroppedRule, DroppedVisibility, DroppedWieldables,
};

use super::dropped_scene::Scene;

#[test]
fn per_weapon_dropped_overrides_only_named_keys() {
    let game = DroppedRule {
        visible_to: DroppedVisibility::Dropper,
        despawn_ms: 50.0,
        keep: DroppedKeep::Run,
    };
    let mut scene = Scene::new(WhenFull::Leave, 2);
    scene.set_rule(DroppedWieldables {
        rule: game,
        ..DroppedWieldables::default()
    });
    let overrides = DroppedOverrides {
        despawn_ms: Some(1000.0),
        ..DroppedOverrides::default()
    };
    let pistol = scene.descriptor_mut("pistol");
    pistol.touchable.as_mut().unwrap().dropped = Some(overrides);

    let pawn = scene.pawns[0];
    let pistol = scene.give(pawn, "pistol");
    let rifle = scene.give(pawn, "rifle");
    scene.drop_held(pawn);
    scene.drop_held(pawn);

    let rules: Vec<_> = scene
        .system
        .dropped_weapons()
        .map(|weapon| (weapon.item, weapon.rule))
        .collect();
    let of_pistol = DroppedRule {
        despawn_ms: 1000.0,
        ..game
    };
    assert_eq!(rules, [(pistol, of_pistol), (rifle, game)]);

    for _ in 0..4 {
        scene.tick(&[]);
    }
    assert!(scene.removed(rifle), "the game's 50 ms are up");
    assert!(scene.on_floor(pistol), "the pistol has a second");
}
