// Players on stairs, curbs and ledges at and around step height.
// See: context/lib/movement.md §1

use glam::Vec3;

use postretro_foundation::PlayerMovementDescriptor;

use super::overlap_tests::{Geometry, rest_y, step_clear};
use super::slope_tests::{
    HEADINGS_DEG, push, ramp_between_floors, rest_over, runner, speed, standing, uphill,
};
use crate::collision::CollisionWorld;

/// Metres to a map unit.
const UNIT: f32 = 0.0254;

/// Floor, `steps` risers and treads from the origin up +X, and a flat top.
pub(super) fn flight(rise: f32, tread: f32, steps: u32, yaw_deg: f32) -> CollisionWorld {
    let mut geometry = Geometry::default().floor((-60.0, 0.0), 0.0);
    for step in 0..steps {
        let (x, y) = (step as f32 * tread, step as f32 * rise);
        let end = if step + 1 == steps {
            x + 60.0
        } else {
            x + tread
        };
        geometry = geometry
            .wall_x(x, (y, y + rise), Vec3::NEG_X)
            .floor((x, end), y + rise);
    }
    geometry.turned(yaw_deg.to_radians()).build()
}

/// Run or walk a pawn along `dir` from `start` for `ticks`, once it is at speed
/// handing each tick's horizontal speed to `each`. Returns where it ends.
fn cross(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    dir: Vec3,
    start: Vec3,
    (running, ticks): (bool, u32),
    label: &str,
    mut each: impl FnMut(u32, f32),
) -> Vec3 {
    let (mut component, mut position) = standing(desc, world, start);
    for tick in 0..ticks {
        let from = position;
        position = step_clear(&mut component, world, &push(dir, running), from, label);
        if tick >= 30 {
            each(tick, speed(from, position));
        }
    }
    position
}

#[test]
fn flights_up_to_fifty_degrees_climb_at_full_walk_and_run_speed() {
    let desc = runner();
    for (rise, tread) in [
        (8.0, 16.0),
        (12.0, 16.0),
        (16.0, 16.0),
        (16.0, 24.0),
        (16.0, 32.0),
        (18.0, 16.0),
    ] {
        for yaw in HEADINGS_DEG {
            let world = flight(rise * UNIT, tread * UNIT, 30, yaw);
            let up = uphill(yaw);
            for (running, target) in [
                (false, desc.ground.speed.walk),
                (true, desc.ground.speed.run),
            ] {
                for offset in [0.0, 0.07, 0.13] {
                    let label = format!("{rise}/{tread} at {target} m/s, heading {yaw}");
                    let start = up * -(6.0 + offset) + Vec3::Y * rest_y(&desc, 0.0);
                    let end = cross(
                        &desc,
                        &world,
                        up,
                        start,
                        (running, 360),
                        &label,
                        |tick, held| {
                            assert!(held > target * 0.99, "{label}: {held} at tick {tick}");
                        },
                    );
                    let top = 30.0 * rise * UNIT;
                    assert!(
                        (end.y - rest_y(&desc, top)).abs() < 0.01,
                        "{label}: ends at {end}"
                    );
                }
            }
        }
    }
}

// Treads narrower than the capsule may cost speed, never progress. The measured
// speeds are printed for the plan of record.
#[test]
fn narrow_treads_never_stop_a_climb() {
    let desc = runner();
    for (rise, tread) in [(8.0, 8.0), (8.0, 12.0), (12.0, 12.0)] {
        for yaw in [0.0, 27.0] {
            let world = flight(rise * UNIT, tread * UNIT, 400, yaw);
            let up = uphill(yaw);
            for (running, target) in [
                (false, desc.ground.speed.walk),
                (true, desc.ground.speed.run),
            ] {
                let label = format!("{rise}/{tread} at {target} m/s, heading {yaw}");
                let start = up * -4.0 + Vec3::Y * rest_y(&desc, 0.0);
                let (mut slowest, mut covered, mut ticks) = (f32::MAX, 0.0, 0.0);
                cross(
                    &desc,
                    &world,
                    up,
                    start,
                    (running, 300),
                    &label,
                    |tick, held| {
                        if tick >= 60 {
                            slowest = slowest.min(held);
                            covered += held;
                            ticks += 1.0;
                        }
                    },
                );
                let average = covered / ticks;
                println!("[stairs] {label}: average {average:.2} m/s, slowest tick {slowest:.2}");
                assert!(average > target * 0.25, "{label}: {average} m/s on average");
            }
        }
    }
}

#[test]
fn curbs_and_bevels_up_to_step_height_cost_a_run_no_speed() {
    let desc = runner();
    for yaw in HEADINGS_DEG {
        let up = uphill(yaw);
        for height in [0.05, 0.15, 0.4, 0.49] {
            let courses = [
                ("curb", flight(height, 10.0, 1, yaw)),
                ("bevel", ramp_between_floors(60.0, height, yaw)),
            ];
            for (shape, world) in &courses {
                for offset in [0.0, 0.05, 0.1, 0.15] {
                    let label = format!("{height} m {shape}, heading {yaw}, offset {offset}");
                    let start = up * -(8.0 + offset) + Vec3::Y * rest_y(&desc, 0.0);
                    let run = desc.ground.speed.run;
                    let end = cross(&desc, world, up, start, (true, 90), &label, |tick, held| {
                        assert!(held > run * 0.99, "{label}: {held} at tick {tick}");
                    });
                    assert!(
                        (end.y - rest_y(&desc, height)).abs() < 0.01,
                        "{label}: ends at {end}"
                    );
                }
            }
        }
    }
}

/// Whether a run from flat ground ends up on a ledge of `height`.
fn climbs(desc: &PlayerMovementDescriptor, world: &CollisionWorld, height: f32) -> bool {
    [false, true].into_iter().any(|running| {
        let start = Vec3::new(-2.0, rest_y(desc, 0.0), 0.0);
        let label = format!("a {height} m ledge");
        let end = cross(
            desc,
            world,
            Vec3::X,
            start,
            (running, 90),
            &label,
            |_, _| {},
        );
        end.x > 0.5
    })
}

#[test]
fn step_height_is_the_tallest_ledge_a_pawn_climbs() {
    let desc = runner();
    for (height, climbed) in [(0.5, true), (0.505, true), (0.55, false), (4.0, false)] {
        let world = flight(height, 10.0, 1, 0.0);
        assert_eq!(climbs(&desc, &world, height), climbed, "{height} m");
    }
}

#[test]
fn a_step_under_a_ceiling_too_low_to_stand_is_refused() {
    let desc = runner();
    let height = 0.4;
    let stands = 2.0 * (desc.capsule.half_height + desc.capsule.radius);
    for (room, climbed) in [(stands + 0.1, true), (stands - 0.05, false)] {
        let world = Geometry::default()
            .floor((-60.0, 0.0), 0.0)
            .wall_x(0.0, (0.0, height), Vec3::NEG_X)
            .floor((0.0, 60.0), height)
            .ceiling((0.0, 60.0), height + room)
            .build();
        assert_eq!(climbs(&desc, &world, height), climbed, "{room} m of room");
    }
}

// A steep face is no stair: a contact low on it has no top behind it. A run
// carries a little way up one by its own momentum.
#[test]
fn step_up_never_climbs_a_face_past_footing() {
    let desc = runner();
    for deg in [72.0, 75.0, 82.0] {
        let world = ramp_between_floors(deg, 20.0, 0.0);
        let start = Vec3::new(-4.0, rest_over(&desc, 0.0, 0.0), 0.0);
        let (mut component, mut position) = standing(&desc, &world, start);
        let mut highest = position.y;
        for _ in 0..300 {
            position = step_clear(
                &mut component,
                &world,
                &push(Vec3::X, true),
                position,
                "steep",
            );
            highest = highest.max(position.y);
        }
        assert!(
            highest - start.y < 1.0,
            "{deg} degrees: climbed {} m",
            highest - start.y
        );
    }
}
