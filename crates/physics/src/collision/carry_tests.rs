// What stops a body carrying something to a spot beside it, and what does not.
// See: context/lib/entity_model.md §7

use glam::{Quat, Vec3};

use super::moving::CombinedCollisionWorld;
use super::test_drawn::drawn_boxes;
use super::test_movers::{DoorPoses, door_slab};
use super::test_volumes::volume_box;
use super::*;
use postretro_level_format::blocking_volumes::BlockedBodies;

const BODY: CollisionCapsule = CollisionCapsule {
    radius: 0.2,
    half_height: 0.8,
};
const STEP: f32 = 0.5;
/// Centre of [`BODY`] at rest on ground at y = 0.
const STANDING: Vec3 = Vec3::new(0.0, 1.0 + SKIN_DISTANCE, 0.0);

const GROUND: (Vec3, Vec3) = (Vec3::new(-9.0, -1.0, -9.0), Vec3::new(9.0, 0.0, 9.0));

/// A wall across the way at x = 0.5, from `bottom` up to `top`.
fn wall(bottom: f32, top: f32) -> (Vec3, Vec3) {
    (Vec3::new(0.5, bottom, -9.0), Vec3::new(0.525, top, 9.0))
}

fn carries(world: &CombinedCollisionWorld<'_>, from: Vec3, floor: Vec3) -> bool {
    world.body_carries_to(from, BODY, STEP, floor, Vec3::Y)
}

fn player_carries(world: &CollisionWorld, from: Vec3, floor: Vec3) -> bool {
    carries(
        &CombinedCollisionWorld::static_only(world, MovingBody::Player),
        from,
        floor,
    )
}

#[test]
fn only_what_a_step_cannot_clear_stops_the_carry() {
    for (barrier, passes, what) in [
        (None, true, "open floor"),
        (Some(wall(0.0, 4.0)), false, "a thin full wall"),
        (Some(wall(0.0, 1.0)), false, "a waist-high wall"),
        (Some(wall(0.0, 0.3)), true, "a curb"),
        (Some(wall(1.5, 4.0)), false, "a beam at head height"),
        (Some(wall(2.1, 4.0)), true, "a lintel just over the crown"),
    ] {
        let mut shapes = vec![GROUND];
        shapes.extend(barrier);
        assert_eq!(
            player_carries(&drawn_boxes(&shapes), STANDING, Vec3::X),
            passes,
            "{what}"
        );
    }
}

#[test]
fn a_carry_starting_against_a_wall_goes_along_it_and_away_but_not_through() {
    let world = drawn_boxes(&[GROUND, wall(0.0, 4.0)]);
    let pressed = STANDING + Vec3::X * (0.5 - BODY.radius - SKIN_DISTANCE);
    assert!(!player_carries(
        &world,
        pressed,
        pressed.with_y(0.0) + Vec3::X
    ));
    for open in [Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
        assert!(
            player_carries(&world, pressed, pressed.with_y(0.0) + open),
            "towards {open}"
        );
    }
}

/// Steps of 0.25 m rise and 0.3 m tread, climbing towards +X from x = 0.3.
fn stairs() -> Vec<(Vec3, Vec3)> {
    let mut shapes = vec![GROUND];
    shapes.extend((0..4).map(|step| {
        let step = step as f32;
        (
            Vec3::new(0.3 + step * 0.3, 0.0, -9.0),
            Vec3::new(9.0, (step + 1.0) * 0.25, 9.0),
        )
    }));
    shapes
}

#[test]
fn stairs_the_body_can_climb_do_not_stop_the_carry() {
    let up = Vec3::new(1.05, 0.75, 0.0);
    assert!(player_carries(&drawn_boxes(&stairs()), STANDING, up));

    // The same rise in one piece is a wall.
    let block = drawn_boxes(&[
        GROUND,
        (Vec3::new(0.5, 0.0, -9.0), Vec3::new(9.0, 0.75, 9.0)),
    ]);
    assert!(!player_carries(&block, STANDING, up));
}

#[test]
fn a_stairway_down_under_a_falling_ceiling_does_not_stop_the_carry() {
    // Down the same stairs, with a ceiling 2.65 m over each tread.
    let mut shapes = stairs();
    shapes.extend((0..4).map(|step| {
        let step = step as f32;
        (
            Vec3::new(step * 0.3, step * 0.25 + 2.65, -9.0),
            Vec3::new((step + 1.0) * 0.3, 6.0, 9.0),
        )
    }));
    let world = drawn_boxes(&shapes);
    let top = STANDING + Vec3::new(1.5, 1.0, 0.0);
    assert!(player_carries(&world, top, Vec3::new(0.75, 0.5, 0.0)));

    // The lowest of those ceilings over level ground stops it.
    let level = drawn_boxes(&[
        (Vec3::new(-9.0, -1.0, -9.0), Vec3::new(9.0, 1.0, 9.0)),
        (Vec3::new(-9.0, 2.9, -9.0), Vec3::new(0.6, 6.0, 9.0)),
    ]);
    assert!(!player_carries(&level, top, Vec3::new(0.75, 1.0, 0.0)));
}

/// A body on a climbing or falling flight of `steps`, asked to carry to the
/// tread a metre ahead, from each of ten places along the flight.
fn places_carried_along(
    (body, step_height): (CollisionCapsule, f32),
    (rise, tread): (f32, f32),
    climbing: bool,
    headroom: Option<f32>,
) -> usize {
    const TREADS: i32 = 24;
    let slope = if climbing { rise } else { -rise };
    let top = |step: i32| step as f32 * slope;
    let shapes: Vec<_> = (-TREADS..TREADS)
        .flat_map(|step| {
            let (near, far) = (step as f32 * tread, (step + 1) as f32 * tread);
            let ground = (Vec3::new(near, -30.0, -9.0), Vec3::new(far, top(step), 9.0));
            let ceiling = headroom.map(|headroom| {
                (
                    Vec3::new(near, top(step) + headroom, -9.0),
                    Vec3::new(far, 30.0, 9.0),
                )
            });
            [Some(ground), ceiling].into_iter().flatten()
        })
        .collect();
    let world = drawn_boxes(&shapes);
    let combined = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
    let ground_at = |x: f32| top((x / tread).floor() as i32);
    (0..10)
        .filter(|place| {
            let x = (*place as f32 + 0.5) * tread / 10.0;
            // At rest: as low as the treads under the whole capsule let it.
            let high = Vec3::new(x, ground_at(x) + 1.4, 0.0);
            let fall = combined
                .cast_capsule(high, &body.parry(), Vec3::NEG_Y, 4.0)
                .expect("a tread is below")
                .time_of_impact;
            let standing = high - Vec3::Y * fall;
            [1.0, 0.75, 1.25, 0.5].into_iter().any(|ahead| {
                let spot = Vec3::new(x + ahead, ground_at(x + ahead), 0.0);
                spot.y < standing.y
                    && combined.body_carries_to(standing, body, step_height, spot, Vec3::Y)
            })
        })
        .count()
}

// Regression: the next tread's edge under the capsule counted as ground hiding
// the floor, and an edge met first on the way down stopped the descent. A body
// resting on that edge, wide or on steep stairs, was not raised over the next.
#[test]
fn a_flight_of_stairs_carries_from_every_place_on_a_tread() {
    for (rise, tread) in [(0.203, 0.305), (0.254, 0.305), (0.305, 0.305)] {
        for (climbing, headroom, what) in [
            (true, None, "up in the open"),
            (false, None, "down in the open"),
            (false, Some(2.8), "down under a stepped ceiling"),
        ] {
            assert_eq!(
                places_carried_along((BODY, STEP), (rise, tread), climbing, headroom),
                10,
                "{rise} by {tread} m stairs, {what}"
            );
        }
    }
    let wide = |radius: f32| (CollisionCapsule::new(radius, 0.9 - radius), radius);
    for (body, flight) in [
        ((BODY, STEP), (0.203, 0.152)),
        ((BODY, STEP), (0.254, 0.152)),
        (wide(0.3), (0.203, 0.203)),
        (wide(0.3), (0.203, 0.254)),
        (wide(0.35), (0.203, 0.305)),
        (wide(0.35), (0.254, 0.305)),
    ] {
        for climbing in [true, false] {
            assert_eq!(
                places_carried_along(body, flight, climbing, None),
                10,
                "{body:?} on {flight:?} m stairs, climbing: {climbing}"
            );
        }
    }
}

// Regression: a ceiling falling by more than the headroom in one stride stopped
// the carry on ground too smooth to come down on first.
#[test]
fn a_sloping_tunnel_the_body_fits_carries_down_it() {
    for (degrees, headroom) in [(30.0_f32, 0.1), (45.0, 0.15)] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let normal = Vec3::new(sin, cos, 0.0);
        // Two sheets sloping down towards +X, wound to face each other.
        let sheet = |y: f32| {
            [(-9.0, -9.0), (9.0, -9.0), (9.0, 9.0), (-9.0, 9.0)]
                .map(|(x, z)| Vec3::new(x, y - x * sin / cos, z))
        };
        let standing = Vec3::Y * (BODY.half_height + (BODY.radius + SKIN_DISTANCE) / cos);
        let crown = standing.y + BODY.half_height + BODY.radius;
        // `headroom` over the crown, measured straight up to the slope.
        let points = [sheet(0.0), sheet(crown + headroom)].concat();
        let world = CollisionWorld::from_triangles_for_test(
            points,
            vec![[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]],
        );
        let combined = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
        let floor = Vec3::new(1.0, -sin / cos, 0.0);
        assert!(
            combined.body_carries_to(standing, BODY, STEP, floor, normal),
            "{degrees} degrees with {headroom} m over the crown"
        );
    }
}

/// Ground up to a line across x = 0 at `degrees`, then `curb` straight up to
/// level ground.
fn ramp_to_a_curb(degrees: f32, curb: f32) -> CollisionWorld {
    let foot = -9.0 * degrees.to_radians().tan();
    let across = |x: f32, y: f32| [Vec3::new(x, y, -9.0), Vec3::new(x, y, 9.0)];
    let points = [
        across(-9.0, foot),
        across(0.0, 0.0),
        across(0.0, curb),
        across(9.0, curb),
    ]
    .concat();
    let strip = |near: u32| [[near, near + 1, near + 2], [near + 1, near + 3, near + 2]];
    CollisionWorld::from_triangles_for_test(points, (0..3).flat_map(|i| strip(i * 2)).collect())
}

// Regression: a curb met while the ramp under the body still rose passed for the
// top of a wall too high to step on.
#[test]
fn a_ramp_and_a_curb_at_its_top_do_not_stop_the_carry() {
    for degrees in [15.0_f32, 30.0, 35.0, 40.0, 45.0] {
        let slope = degrees.to_radians();
        let standing_at = |x: f32| {
            let rest = BODY.half_height + (BODY.radius + SKIN_DISTANCE) / slope.cos();
            Vec3::new(x, x * slope.tan() + rest, 0.0)
        };
        for back in (0..36).map(|step| 0.25 + step as f32 * 0.01) {
            let carries = |curb: f32, step_height: f32| {
                CombinedCollisionWorld::static_only(
                    &ramp_to_a_curb(degrees, curb),
                    MovingBody::Player,
                )
                .body_carries_to(
                    standing_at(-back),
                    BODY,
                    step_height,
                    Vec3::new(0.3, curb, 0.0),
                    Vec3::Y,
                )
            };
            let what = format!("{degrees} degrees, {back} m before the top");
            assert!(carries(0.406, STEP), "a 16 unit curb, {what}");
            assert!(!carries(0.7, STEP), "a wall, {what}");
            for step_height in [0.0, 0.03] {
                assert!(carries(0.0, step_height), "step {step_height}, {what}");
            }
        }
    }
}

// Regression: strides short enough to bring the foot over a wall's top edge took
// that edge for ground, and the body rose over the wall.
#[test]
fn a_wall_just_too_high_to_step_over_stops_the_carry_at_every_gap() {
    // A resting body's foot, a step and its margin up, less the skin.
    let highest = STEP + STEP_UP_LIFT_MARGIN;
    for (top, passes) in [
        (0.4, true),
        (highest - 0.01, true),
        (highest + 0.01, false),
        (0.58, false),
        (0.6096, false),
        (0.62, false),
        (0.7, false),
    ] {
        for gap in (0..56).map(|step| 0.23 + step as f32 * 0.01) {
            let world = drawn_boxes(&[
                GROUND,
                (Vec3::new(gap, 0.0, -9.0), Vec3::new(gap + 0.025, top, 9.0)),
            ]);
            assert_eq!(
                player_carries(&world, STANDING, Vec3::X * 1.1),
                passes,
                "a {top} m wall {gap} m ahead"
            );
        }
    }
}

#[test]
fn a_body_in_the_air_has_no_step_to_carry_over_a_wall_with() {
    let reaches = |feet: f32, top: f32, gap: f32| {
        let world = drawn_boxes(&[
            GROUND,
            (Vec3::new(gap, 0.0, -9.0), Vec3::new(gap + 0.025, top, 9.0)),
        ]);
        player_carries(&world, STANDING + Vec3::Y * feet, Vec3::X * 1.1)
    };
    for gap in (0..14).map(|step| 0.23 + step as f32 * 0.04) {
        for feet in (6..12).map(|tenth| tenth as f32 * 0.1) {
            assert!(
                reaches(feet, feet - 0.02, gap),
                "feet {feet} m up, over a wall 2 cm lower, {gap} m ahead"
            );
            for over in [0.01, 0.03, 0.05, 0.07, 0.1, 0.4] {
                assert!(
                    !reaches(feet, feet + over, gap),
                    "feet {feet} m up, past a wall {over} m higher, {gap} m ahead"
                );
            }
        }
        assert!(reaches(0.3, 0.4, gap), "a curb it could land and step over");
    }
}

#[test]
fn a_crouched_body_carries_a_step_above_its_feet_only_where_there_is_headroom() {
    let crouched = CollisionCapsule::new(0.2, 0.2);
    let from = Vec3::Y * (0.4 + SKIN_DISTANCE);
    let curb = wall(0.0, 0.5);
    let carries = |shapes: &[(Vec3, Vec3)]| {
        CombinedCollisionWorld::static_only(&drawn_boxes(shapes), MovingBody::Player)
            .body_carries_to(from, crouched, STEP, Vec3::X, Vec3::Y)
    };
    assert!(carries(&[GROUND, curb]));
    let duct = (Vec3::new(-9.0, 0.85, -9.0), Vec3::new(9.0, 2.0, 9.0));
    assert!(carries(&[GROUND, duct]), "a clear duct");
    assert!(!carries(&[GROUND, duct, curb]), "a curb filling the duct");
}

#[test]
fn a_volume_stops_the_setting_down_only_for_the_bodies_it_names() {
    // A pit 0.8 m deep ahead, its mouth covered by a volume level with the rim.
    let pit = |blocks: Option<BlockedBodies>| {
        let world = drawn_boxes(&[
            (Vec3::new(-9.0, -2.0, -9.0), Vec3::new(0.4, 0.0, 9.0)),
            (Vec3::new(0.4, -2.0, -9.0), Vec3::new(9.0, -0.8, 9.0)),
        ]);
        let lid = blocks
            .map(|blocks| volume_box(blocks, Vec3::new(0.4, -0.1, -9.0), Vec3::new(9.0, 0.0, 9.0)));
        world.with_blocking_volumes_for_test(lid.as_slice())
    };
    let bottom = Vec3::new(1.0, -0.8, 0.0);
    assert!(player_carries(&pit(None), STANDING, bottom));
    assert!(player_carries(
        &pit(Some(BlockedBodies::NPCS)),
        STANDING,
        bottom
    ));
    for blocks in [BlockedBodies::PLAYERS, BlockedBodies::EVERYONE] {
        assert!(!player_carries(&pit(Some(blocks)), STANDING, bottom));
    }
}

#[test]
fn a_volume_flush_with_the_floor_lets_the_body_set_down_on_it() {
    let world = drawn_boxes(&[GROUND]).with_blocking_volumes_for_test(&[volume_box(
        BlockedBodies::EVERYONE,
        Vec3::new(-9.0, -1.0, -9.0),
        Vec3::new(9.0, 0.0, 9.0),
    )]);
    assert!(player_carries(&world, STANDING, Vec3::X));
}

#[test]
fn ground_that_climbs_past_the_carriers_centre_hides_the_floor_below_it() {
    // A 45° ramp up from x = 0.2; a caller looking down from the carrier's
    // centre at x = 1.5 starts beneath it and finds the floor it stands on.
    let world = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-9.0, 0.0, -9.0),
            Vec3::new(9.0, 0.0, -9.0),
            Vec3::new(9.0, 0.0, 9.0),
            Vec3::new(-9.0, 0.0, 9.0),
            Vec3::new(0.2, 0.0, -9.0),
            Vec3::new(9.2, 9.0, -9.0),
            Vec3::new(9.2, 9.0, 9.0),
            Vec3::new(0.2, 0.0, 9.0),
        ],
        vec![[0, 2, 1], [0, 3, 2], [4, 6, 5], [4, 7, 6]],
    );
    assert!(!player_carries(&world, STANDING, Vec3::X * 1.8));
    let combined = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
    let ramp_up = Vec3::new(-1.0, 1.0, 0.0).normalize();
    assert!(
        combined.body_carries_to(STANDING, BODY, STEP, Vec3::new(0.9, 0.7, 0.0), ramp_up),
        "the ramp itself is no barrier"
    );
}

#[test]
fn a_closed_door_stops_the_carry_and_the_deck_underfoot_does_not() {
    let world = drawn_boxes(&[GROUND]);
    let slab = [door_slab(7, 0.05, 3.0, 4.0)];
    let closed = DoorPoses::default().place(7, Vec3::X * 0.5, Quat::IDENTITY);
    let open = DoorPoses::default().place(7, Vec3::new(0.5, 3.0, 0.0), Quat::IDENTITY);
    for (poses, passes) in [(&closed, false), (&open, true)] {
        let combined = CombinedCollisionWorld::new(&world, &slab, poses, MovingBody::Player);
        assert_eq!(carries(&combined, STANDING, Vec3::X), passes);
    }

    // A lift deck 0.6 m up, its body reaching past the spot.
    let deck = [door_slab(8, 4.0, 0.2, 4.0)];
    let raised = DoorPoses::default().place(8, Vec3::Y * 0.4, Quat::IDENTITY);
    let combined = CombinedCollisionWorld::new(&world, &deck, &raised, MovingBody::Player);
    assert!(carries(&combined, STANDING + Vec3::Y * 0.6, Vec3::X));
}
