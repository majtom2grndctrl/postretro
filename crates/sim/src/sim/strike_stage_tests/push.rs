// Which way a strike's knockback, and a gun's, sends the body it hits.

use super::*;
use postretro_foundation::{KnockbackDescriptor, knockback_impulse};

/// The velocity a strike with `knockback` gives a body standing at `offset`
/// from the wielder's centre, swung at `yaw` and `pitch` degrees.
fn pushed(knockback: serde_json::Value, offset: Vec3, yaw: f32, pitch: f32) -> Vec3 {
    let mut arena = Arena::new(&blade(json!([{
        "kind": "strike", "name": "shove", "arc": 360, "knockback": knockback,
    }])));
    (arena.yaw, arena.pitch) = (yaw.to_radians(), pitch.to_radians());
    let target = arena.body(offset);
    arena.step(true);
    assert!(arena.hurt(target), "the strike lands");
    arena.velocity(target)
}

fn near(actual: Vec3, expected: Vec3, what: &str) {
    assert!(
        actual.distance(expected) < 1.0e-3,
        "{what}: {actual} against {expected}"
    );
}

/// Off to the wielder's side, so no authored push happens to point at it.
const ASIDE: Vec3 = Vec3::new(0.9, 0.0, 0.9);

#[test]
fn an_authored_push_follows_the_wielders_yaw_whatever_the_pitch() {
    let lift = json!({ "speed": 5.0, "direction": { "up": 3.0, "forward": 4.0 } });
    let right = json!({ "speed": 5.0, "direction": { "right": 1.0 } });
    for pitch in [0.0, 80.0, -89.0] {
        // Yaw turns left from -Z.
        for (yaw, forward, rightward) in [
            (0.0, Vec3::NEG_Z, Vec3::X),
            (90.0, Vec3::NEG_X, Vec3::NEG_Z),
        ] {
            let what = format!("yaw {yaw}, pitch {pitch}");
            near(
                pushed(lift.clone(), ASIDE, yaw, pitch),
                forward * 4.0 + Vec3::Y * 3.0,
                &what,
            );
            near(
                pushed(right.clone(), ASIDE, yaw, pitch),
                rightward * 5.0,
                &what,
            );
        }
    }
}

#[test]
fn a_push_with_no_direction_runs_from_the_wielders_centre_to_the_victims() {
    let plain = json!({ "speed": 5.0, "upwardBias": 0.0 });
    for offset in [AHEAD, ASIDE, Vec3::new(0.6, 0.9, -0.6)] {
        near(
            pushed(plain.clone(), offset, 0.0, -40.0),
            offset.normalize() * 5.0,
            "away from the wielder",
        );
    }
}

#[test]
fn a_hitscan_push_with_no_direction_is_bit_equal_to_its_travel_push() {
    let knockback = KnockbackDescriptor {
        speed: 7.3,
        upward_bias: 0.37,
        direction: None,
    };
    let travel = Vec3::new(0.31, -0.22, -0.7).normalize();
    let velocity = shot_push(knockback, travel);
    let expected = knockback_impulse(7.3, 0.37, travel);
    assert_eq!(
        velocity.to_array().map(f32::to_bits),
        expected.to_array().map(f32::to_bits)
    );
}

#[test]
fn a_hitscan_push_with_a_direction_leaves_its_travel_for_the_shooters_yaw() {
    let knockback: KnockbackDescriptor =
        serde_json::from_value(json!({ "speed": 5.0, "direction": { "right": 1.0 } })).unwrap();
    let velocity = shot_push(knockback, Vec3::new(0.0, -0.6, -0.8));
    near(velocity, Vec3::X * 5.0, "to the shooter's right");
}

/// The impulse one hitscan along `travel` hands the body it strikes.
fn shot_push(knockback: KnockbackDescriptor, travel: Vec3) -> Vec3 {
    let mut registry = EntityRegistry::new();
    let mut weapon = crate::sim::tests::weapon_component("weapon.test.push");
    weapon.knockback = Some(knockback);
    let target = spawn_cube(&mut registry, travel * 5.0, 0.5);
    let world = CollisionWorld::new();
    let events = crate::weapon::tick_resolved_component(
        &registry,
        None,
        &mut weapon,
        "weapon.test.push",
        0,
        &WeaponFireCommand {
            button: RELEASED,
            aim_origin: Vec3::ZERO,
            aim_direction: travel,
            can_fire: true,
        },
        &Default::default(),
        &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
        EnvironmentView::level_only(0.0),
        &HitZoneStore::new(),
        LiveFriendlyFire::engine_defaults(),
        0.0,
        crate::weapon::WeaponFireAuthorization::Accepted,
    );
    let [impact] = events.impacts.as_slice() else {
        panic!("one impact: {:?}", events.impacts);
    };
    assert_eq!(impact.target, Some(target));
    let crate::weapon::ActivationOutcome::Hit(payload) = &impact.outcome else {
        panic!("a hit: {:?}", impact.outcome);
    };
    payload.impulse
}
