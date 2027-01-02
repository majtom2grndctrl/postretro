use postretro_entities::data_descriptors::WhenFull;
use postretro_foundation::{DroppedRule, DroppedWieldables};

use super::dropped_scene::{Press, Scene};

/// 30 seconds of 60 Hz ticks.
const LAST_TICK: u32 = 1800;

fn scene() -> Scene {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    scene.set_rule(DroppedWieldables {
        rule: DroppedRule {
            despawn_ms: 30_000.0,
            ..DroppedRule::default()
        },
        ..DroppedWieldables::default()
    });
    let pawn = scene.pawns[0];
    scene.give(pawn, "pistol");
    scene
}

fn wait(scene: &mut Scene, ticks: u32) {
    for _ in 0..ticks {
        scene.tick(&[]);
    }
}

#[test]
fn timer_boundary_reset_on_retake_and_p44_take_wins_tie_tick() {
    let mut scene = scene();
    let pawn = scene.pawns[0];
    let pistol = scene.drop_held(pawn);

    // Taken on the very tick it would go.
    wait(&mut scene, LAST_TICK - 1);
    assert!(scene.on_floor(pistol));
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.in_hand(pawn), Some(pistol));
    assert!(!scene.removed(pistol));

    // Dropped again, it waits the whole time again.
    scene.drop_held(pawn);
    wait(&mut scene, LAST_TICK - 1);
    assert!(scene.on_floor(pistol), "one tick before");
    assert_eq!(scene.use_prompt(pawn), Some(pistol));
    wait(&mut scene, 1);
    assert!(scene.removed(pistol), "at its time");
    assert!(scene.use_prompt(pawn).is_none());
    assert_eq!(scene.system.dropped_weapons().count(), 0);
}

#[test]
fn a_weapon_never_goes_by_itself_unless_the_author_says_so() {
    let mut scene = scene();
    scene.set_rule(DroppedWieldables::default());
    let pawn = scene.pawns[0];
    let pistol = scene.drop_held(pawn);
    wait(&mut scene, LAST_TICK * 2);
    assert!(scene.on_floor(pistol));
}
