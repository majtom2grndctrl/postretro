// A swing beside moving geometry: each tick of its window reads the movers and the
// bodies they carry as that tick leaves them.

use super::*;
use std::f32::consts::FRAC_PI_2;

/// Open for ten ticks from its start.
fn long_blade() -> WeaponDescriptor {
    blade(json!([{
        "kind": "strike", "name": "slash", "arc": 90, "swingMs": 400,
        "window": { "startMs": 0, "endMs": 150 },
    }]))
}

/// The door across the wielder's front, its foot at `foot`.
fn across(foot: f32) -> DoorPoses {
    let turned = Quat::from_rotation_y(FRAC_PI_2);
    DoorPoses::default().place(DOOR, Vec3::new(0.0, foot, -0.9), turned)
}

#[test]
fn a_door_that_moves_during_a_swing_shields_only_while_it_stands_between() {
    const RAISED: f32 = 5.0;
    const SHUT: f32 = -1.5;
    let mut arena = Arena::new(&long_blade());
    arena.movers = vec![door_slab(DOOR, 0.05, 3.0, 2.0)];
    arena.poses = across(RAISED);
    let early = arena.body(AHEAD);
    arena.step(true);
    assert!(arena.hurt(early), "before it shuts");

    arena.poses = across(SHUT);
    let late = arena.body(AHEAD);
    for _ in 0..4 {
        arena.step(false);
        assert!(!arena.hurt(late), "behind it");
    }
    arena.poses = across(RAISED);
    arena.step(false);
    assert!(arena.hurt(late), "the window is open yet");
    assert_eq!(arena.health(early), HEALTH - DAMAGE, "once a swing");
}

#[test]
fn a_body_a_lift_carries_into_reach_is_hit_once_on_the_tick_it_arrives() {
    // The body stands on a slab that rises half a metre a tick.
    let flat = Quat::from_rotation_z(FRAC_PI_2);
    let mut arena = Arena::new(&long_blade());
    arena.movers = vec![door_slab(DOOR, 0.05, 2.0, 1.0)];
    let rider = arena.body(AHEAD);
    let mut hit_on = Vec::new();
    for tick in 0..10u32 {
        let height = -5.0 + 0.5 * tick as f32;
        let rides = AHEAD + Vec3::Y * height;
        let deck = rides - Vec3::Y * 0.31 + Vec3::X;
        arena.poses = DoorPoses::default().place(DOOR, deck, flat);
        arena.move_to(rider, rides);
        let before = arena.health(rider);
        arena.step(tick == 0);
        if arena.health(rider) < before {
            hit_on.push(tick);
        }
    }
    // Its top is 0.25 m up: 1.55 m below the feet at height -3, in reach with the
    // near face 1.25 m off, and 2.05 m below them the tick before.
    assert_eq!(hit_on, [4]);
    assert_eq!(arena.health(rider), HEALTH - DAMAGE);
}

// As a gun fired there: the shot meets the brush's far side from within.
#[test]
fn a_swing_with_the_eye_inside_a_mover_reaches_out_only_where_shots_pass() {
    for (door, reaches) in [
        (door_slab(DOOR, 0.4, 3.0, 2.0), false),
        (surfaced_door_slab(DOOR, 0.4, 3.0, 2.0, fence()), true),
    ] {
        let mut arena = Arena::new(&chop());
        arena.movers = vec![door];
        let turned = Quat::from_rotation_y(FRAC_PI_2);
        arena.poses = DoorPoses::default().place(DOOR, Vec3::new(0.0, -1.5, 0.0), turned);
        let target = arena.body(AHEAD);
        arena.step(true);
        assert_eq!(arena.hurt(target), reaches);
    }
}
