// Bodies on a slope's side edge, against a wall skewed across it, and bursting
// over a curb or a crest: no way up a face that a run into it lacks.
// See: context/lib/movement.md §2

use glam::{Quat, Vec2, Vec3};

use postretro_foundation::{NumberOrIr, PlayerMovementComponent, PlayerMovementDescriptor};

use super::MovementInput;
use super::overlap_tests::{Geometry, step_clear};
use super::slope_tests::{
    DT, HEADINGS_DEG, dashing, push, ramp, rest_over, runner, speed, standing, uphill,
};
use crate::collision::CollisionWorld;

/// Half the width of the free-standing ramp.
const HALF_WIDTH: f32 = 1.0;

/// A free-standing ramp up +X with open sides, over a floor far below, turned.
fn open_sided_ramp(deg: f32, yaw: f32) -> CollisionWorld {
    let rise = 40.0;
    let run = rise / deg.to_radians().tan();
    // Each side reaches below the floor, which keeps it a quad.
    let side = |geometry: Geometry, z: f32, facing: Vec3| {
        let corners = [
            Vec3::new(0.0, -1.0, z),
            Vec3::new(run, -1.0, z),
            Vec3::new(run, rise, z),
            Vec3::new(0.0, 0.0, z),
        ];
        geometry.quad(corners, facing)
    };
    let ramp = Geometry::default().floor((-60.0, 60.0), 0.0).quad(
        [
            Vec3::new(0.0, 0.0, -HALF_WIDTH),
            Vec3::new(run, rise, -HALF_WIDTH),
            Vec3::new(run, rise, HALF_WIDTH),
            Vec3::new(0.0, 0.0, HALF_WIDTH),
        ],
        Vec3::new(-rise, run, 0.0).normalize(),
    );
    let ramp = side(ramp, -HALF_WIDTH, Vec3::NEG_Z);
    side(ramp, HALF_WIDTH, Vec3::Z)
        .turned(yaw.to_radians())
        .build()
}

/// Metres a second climbed over the last half second of holding `dir`.
fn climb_rate(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    start: Vec3,
    dir: Vec3,
    label: &str,
) -> f32 {
    let mut component = PlayerMovementComponent::from_descriptor(desc);
    component.set_grounded(true);
    let mut position = start;
    let mut heights = Vec::new();
    for _ in 0..60 {
        position = step_clear(&mut component, world, &push(dir, true), position, label);
        heights.push(position.y);
    }
    (heights[59] - heights[29]) / (30.0 * DT)
}

#[test]
fn a_ramps_open_side_edge_is_climbed_no_faster_than_its_face() {
    let desc = runner();
    for deg in [55.0_f32, 60.0, 65.0, 69.0] {
        let slope = deg.to_radians().tan();
        for yaw in [0.0, 27.0] {
            let world = open_sided_ramp(deg, yaw);
            let turn = Quat::from_rotation_y(f32::to_radians(yaw));
            let at = |out: f32| {
                turn * Vec3::new(1.5, 0.0, HALF_WIDTH + out)
                    + Vec3::Y * rest_over(&desc, deg, 1.5 * slope)
            };
            let up = turn * Vec3::X;
            let face = climb_rate(&desc, &world, at(-0.6), up, "on the face");
            for out in [0.005, 0.02, 0.04, 0.06, 0.09, 0.12, 0.15] {
                let label = format!("{deg} degrees, heading {yaw}, {out} m past the edge");
                let edge = climb_rate(&desc, &world, at(out), up, &label);
                assert!(
                    edge <= face + 0.3,
                    "{label}: {edge} m/s up, {face} on the face"
                );
            }
        }
    }
}

#[test]
fn a_wall_skewed_across_a_face_turns_no_run_uphill() {
    let desc = runner();
    for deg in [60.0_f32, 65.0, 69.0, 69.9] {
        let slope = deg.to_radians().tan();
        for skew in [5.0_f32, 10.0, 25.0, 45.0, 70.0] {
            for yaw in HEADINGS_DEG {
                let label = format!("{deg} degrees, wall {skew} off the fall line, heading {yaw}");
                let (sin, cos) = skew.to_radians().sin_cos();
                // Leads uphill (+X) as it leads across (+Z).
                let along = Vec2::new(cos, sin) * 60.0;
                let world = Geometry::default()
                    .slope((-60.0, 60.0), (-60.0 * slope, 60.0 * slope))
                    .wall(-along, along, (-200.0, 200.0), Vec3::new(sin, 0.0, -cos))
                    .turned(yaw.to_radians())
                    .build();
                let turn = Quat::from_rotation_y(yaw.to_radians());
                let start = turn * Vec3::NEG_Z * 1.0 + Vec3::Y * rest_over(&desc, deg, 0.0);
                let climbed = climb_rate(&desc, &world, start, turn * Vec3::Z, &label);
                // What a run straight along the wall would climb here.
                let scale = desc.shared.slopes.speed_scale(deg).max(0.0);
                let honest = desc.ground.speed.run * scale * slope;
                assert!(
                    climbed <= honest + 0.3,
                    "{label}: {climbed} m/s up, {honest} by running"
                );
            }
        }
    }
}

// A parapet along a roof's edge: across a slope nothing is lost, so a wall that
// hardly climbs costs hardly anything.
#[test]
fn a_nearly_level_wall_across_a_face_does_not_brake_a_run_along_it() {
    let desc = runner();
    for deg in [55.0_f32, 60.0, 65.0, 69.0] {
        let slope = deg.to_radians().tan();
        for off_level in [0.0_f32, 1.0, 1.9] {
            for press in [5.0_f32, 20.0] {
                for yaw in HEADINGS_DEG {
                    let label = format!(
                        "{deg} degrees, wall {off_level} off level, pressed {press}, heading {yaw}"
                    );
                    let (sin, cos) = off_level.to_radians().sin_cos();
                    let along = Vec2::new(sin, cos) * 60.0;
                    let world = Geometry::default()
                        .slope((-60.0, 60.0), (-60.0 * slope, 60.0 * slope))
                        .wall(-along, along, (-200.0, 200.0), Vec3::new(cos, 0.0, -sin))
                        .turned(yaw.to_radians())
                        .build();
                    let turn = Quat::from_rotation_y(yaw.to_radians());
                    let rest = rest_over(&desc, deg, 0.5 * slope);
                    let start = turn * Vec3::X * 0.5 + Vec3::Y * rest;
                    let (sin, cos) = press.to_radians().sin_cos();
                    let dir = turn * Vec3::new(-sin, 0.0, cos);
                    let (mut component, mut position) = standing(&desc, &world, start);
                    let mut from = position;
                    for _ in 0..90 {
                        from = position;
                        position =
                            step_clear(&mut component, &world, &push(dir, true), from, &label);
                    }
                    let held = speed(from, position);
                    assert!(held > 0.85 * desc.ground.speed.run, "{label}: {held} m/s");
                }
            }
        }
    }
}

// The limit follows from how fast the pawn moves itself, never from what the
// last tick's limit left it, so the wall holds it to one speed.
#[test]
fn a_wall_across_a_face_leaves_the_climb_the_slope_allows() {
    let desc = runner();
    for (deg, off_level) in [
        (60.0_f32, 20.0_f32),
        (66.0, 12.0),
        (66.0, 20.0),
        (68.0, 6.0),
    ] {
        for yaw in HEADINGS_DEG {
            let label = format!("{deg} degrees, wall {off_level} off level, heading {yaw}");
            let (world, start, along) = wall_across(&desc, deg, off_level, yaw);
            let (mut component, mut position) = standing(&desc, &world, start);
            let mut from = position;
            for _ in 0..90 {
                from = position;
                let input = push(along, true);
                position = step_clear(&mut component, &world, &input, from, &label);
            }
            let held = speed(from, position);
            let run = desc.ground.speed.run;
            let allowed = run * desc.shared.slopes.speed_scale(deg);
            let expected = run.min(allowed / off_level.to_radians().sin());
            assert!(
                (0.85..1.02).contains(&(held / expected)),
                "{label}: {held} m/s of {expected}"
            );
        }
    }
}

#[test]
fn a_dash_along_a_wall_across_a_face_climbs_no_faster_than_a_run() {
    let mut desc = runner();
    dashing(&mut desc);
    for deg in [60.0_f32, 66.0, 69.0] {
        for off_level in [10.0_f32, 20.0, 45.0] {
            let label = format!("{deg} degrees, wall {off_level} off level");
            let (world, start, along) = wall_across(&desc, deg, off_level, 0.0);
            let (mut component, mut position) = standing(&desc, &world, start);
            let honest = desc.ground.speed.run
                * desc.shared.slopes.speed_scale(deg)
                * deg.to_radians().tan();
            let from = position;
            for tick in 0..30 {
                let mut input = push(along, true);
                input.dash_pressed = tick == 0;
                position = step_clear(&mut component, &world, &input, position, &label);
            }
            let climbed = position.y - from.y;
            assert!(
                climbed <= 0.5 * honest + 0.4,
                "{label}: climbed {climbed} m, {} by running",
                0.5 * honest
            );
        }
    }
}

/// A face with a wall across it, a start beside the wall, and the way along the
/// face's level that runs into it.
fn wall_across(
    desc: &PlayerMovementDescriptor,
    deg: f32,
    off_level: f32,
    yaw: f32,
) -> (CollisionWorld, Vec3, Vec3) {
    let slope = deg.to_radians().tan();
    let (sin, cos) = off_level.to_radians().sin_cos();
    let along = Vec2::new(sin, cos) * 60.0;
    let world = Geometry::default()
        .slope((-60.0, 60.0), (-60.0 * slope, 60.0 * slope))
        .wall(-along, along, (-200.0, 200.0), Vec3::new(cos, 0.0, -sin))
        .turned(yaw.to_radians())
        .build();
    let turn = Quat::from_rotation_y(yaw.to_radians());
    let start = turn * Vec3::X * 0.5 + Vec3::Y * rest_over(desc, deg, 0.5 * slope);
    (world, start, turn * Vec3::Z)
}

#[test]
fn a_dash_over_a_curb_or_a_crest_stays_on_the_ground() {
    let mut desc = runner();
    dashing(&mut desc);
    let curbs = [0.05, 0.08, 0.10, 0.14, 0.17, 0.25, 0.40, 0.49].map(|height| {
        let world = Geometry::default()
            .floor((-60.0, 0.0), 0.0)
            .wall_x(0.0, (0.0, height), Vec3::NEG_X)
            .floor((0.0, 60.0), height);
        (format!("curb {height}"), world, height)
    });
    let crests = [(30.0, 1.0), (50.0, 1.0), (60.0, 0.3), (60.0, 0.5)].map(|(deg, rise)| {
        let run = rise / f32::to_radians(deg).tan();
        let world = Geometry::default()
            .floor((-60.0, 0.0), 0.0)
            .slope((0.0, run), (0.0, rise))
            .floor((run, 60.0), rise);
        (format!("{deg} degrees up {rise}"), world, rise)
    });
    for (what, world, top) in curbs.into_iter().chain(crests) {
        let world = world.build();
        for offset in 0..12 {
            let label = format!("{what}, offset {offset}");
            let back = 1.0 + offset as f32 * 0.07;
            let start = Vec3::new(-back, rest_over(&desc, 0.0, 0.0), 0.0);
            let (mut component, mut position) = standing(&desc, &world, start);
            for tick in 0..20 {
                let input = MovementInput {
                    dash_pressed: tick == 0,
                    ..push(Vec3::X, true)
                };
                position = step_clear(&mut component, &world, &input, position, &label);
                let over = position.y - rest_over(&desc, 0.0, top);
                assert!(over < 0.05, "{label}: {over} m over the top at tick {tick}");
                assert!(component.is_grounded(), "{label}: airborne at tick {tick}");
            }
        }
    }
}

/// The dev player's course bevels: `rise` tall, at `deg`.
/// The slab beyond and the ground before it tilt up by `tilt` too.
fn slab_with_bevel(deg: f32, rise: f32, tilt: f32) -> CollisionWorld {
    let run = rise / deg.to_radians().tan();
    let away = 60.0 * tilt.to_radians().tan();
    Geometry::default()
        .slope((-60.0, 0.0), (-away, 0.0))
        .slope((0.0, run), (0.0, rise))
        .slope((run, run + 60.0), (rise, rise + away))
        .build()
}

#[test]
fn a_jump_off_a_curbs_bevel_launches_as_off_the_ground_round_it() {
    let desc = runner();
    let curbs = [
        (60.0, 0.49),
        (60.0, 0.4),
        (45.0, 0.3),
        (45.0, 0.05),
        (30.0, 0.4),
    ];
    for (deg, rise) in curbs {
        for tilt in [0.0_f32, 2.0] {
            let world = slab_with_bevel(deg, rise, tilt);
            // The tilted ground is itself taller than a step.
            let climb = desc.ground.speed.run * tilt.to_radians().tan();
            for jump_tick in 0..40 {
                let label = format!("{deg} degrees, {rise} m, tilt {tilt}, tick {jump_tick}");
                let below = -3.0 * tilt.to_radians().tan();
                let start = Vec3::new(-3.0, rest_over(&desc, tilt, below), 0.0);
                let (mut component, mut position) = standing(&desc, &world, start);
                for tick in 0..=jump_tick {
                    let input = MovementInput {
                        jump_pressed: tick == jump_tick,
                        ..push(Vec3::X, true)
                    };
                    position = step_clear(&mut component, &world, &input, position, &label);
                }
                let launched = component.velocity.y;
                assert!(
                    launched <= desc.air.jump_velocity + climb + 0.01,
                    "{label}: launched at {launched}"
                );
            }
        }
    }
}

// A cliff of facets each no taller than a step, turned well apart.
#[test]
fn a_cliff_of_small_facets_slows_a_run() {
    let desc = runner();
    let mut cliff = Geometry::default().floor((-60.0, 0.0), 0.0);
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    for facet in 0..60 {
        let deg: f32 = if facet % 2 == 0 { 55.0 } else { 68.0 };
        let run = 0.35 / deg.to_radians().tan();
        cliff = cliff.slope((x, x + run), (y, y + 0.35));
        (x, y) = (x + run, y + 0.35);
    }
    let world = cliff.build();
    let start = Vec3::new(-3.0, rest_over(&desc, 0.0, 0.0), 0.0);
    let (mut component, mut position) = standing(&desc, &world, start);
    let mut heights = Vec::new();
    for _ in 0..70 {
        let input = push(Vec3::X, true);
        position = step_clear(&mut component, &world, &input, position, "facets");
        heights.push(position.y);
    }
    assert!(position.y < y, "still on the cliff at {position}");
    let rate = (heights[69] - heights[39]) / (30.0 * DT);
    // A tick at this speed crosses a facet, so a run is held to the gentlest
    // facet's share at least, not to each in turn.
    let share = desc.shared.slopes.speed_scale(55.0);
    let most = desc.ground.speed.run * share * y / x;
    assert!(rate <= most + 0.3, "{rate} m/s up, not {most} or less");
}

#[test]
fn steering_a_burst_uphill_gains_nothing_a_run_would_not() {
    let mut desc = runner();
    dashing(&mut desc);
    // The dev player's: a dash it steers fully before it ends.
    if let Some(dash) = desc.dash.as_mut() {
        dash.steer_control = NumberOrIr::Literal(1.0);
    }
    for deg in [65.0_f32, 69.0] {
        for yaw in HEADINGS_DEG {
            let label = format!("{deg} degrees, heading {yaw}");
            let world = ramp(deg, yaw);
            let up = uphill(yaw);
            let start = Vec3::Y * rest_over(&desc, deg, 0.0);
            let rise = |dashes: bool| {
                let (mut component, start) = standing(&desc, &world, start);
                let mut position = start;
                // Banked: the run the dash is compared with starts at speed.
                if !dashes {
                    component.velocity = up * desc.ground.speed.run;
                }
                for tick in 0..60 {
                    let across = dashes && tick < 2;
                    let input = MovementInput {
                        dash_pressed: dashes && tick == 0,
                        ..push(if across { up.cross(Vec3::Y) } else { up }, true)
                    };
                    position = step_clear(&mut component, &world, &input, position, &label);
                }
                position.y - start.y
            };
            let (dash, run) = (rise(true), rise(false));
            assert!(
                dash <= run + 0.1,
                "{label}: dash rose {dash} m, a run {run}"
            );
        }
    }
}

#[test]
fn a_pawn_wedged_under_a_ceiling_stores_no_speed() {
    let desc = runner();
    for deg in [20.0_f32, 30.0, 45.0] {
        for dir in [Vec3::X, Vec3::new(1.0, 0.0, 0.5).normalize()] {
            let label = format!("{deg} degrees heading {dir}");
            let world = Geometry::default()
                .floor((-60.0, 0.0), 0.0)
                .slope((0.0, 20.0), (0.0, 20.0 * deg.to_radians().tan()))
                .ceiling((-60.0, 60.0), 4.0)
                .build();
            let start = Vec3::new(-2.0, rest_over(&desc, 0.0, 0.0), 0.0);
            let (mut component, mut position) = standing(&desc, &world, start);
            let mut from = position;
            for _ in 0..180 {
                from = position;
                position = step_clear(&mut component, &world, &push(dir, true), from, &label);
            }
            assert!(position.x > 1.0, "{label}: reached the ceiling");
            let stored = Vec3::new(component.velocity.x, 0.0, component.velocity.z);
            let moved = (position - from) / DT;
            let gap = (stored - Vec3::new(moved.x, 0.0, moved.z)).length();
            assert!(gap < 0.5, "{label}: stores {stored}, moves {moved}");
            // And can leave the way it came.
            for _ in 0..30 {
                position = step_clear(&mut component, &world, &push(-dir, true), position, &label);
            }
            assert!((from.x - position.x) > 2.0, "{label}: backs out");
        }
    }
}

// A foot that grazes a ledge's edge on the way up used to end the jump there
// from starts over 10 cm or more. One almost over the top still lands on it.
#[test]
fn a_rising_jump_seldom_ends_against_a_ledges_edge() {
    let desc = runner();
    for height in [0.3_f32, 0.5, 0.8] {
        let world = Geometry::default()
            .floor((-60.0, 0.0), 0.0)
            .wall_x(0.0, (0.0, height), Vec3::NEG_X)
            .floor((0.0, 60.0), height)
            .build();
        // Starts a centimetre apart.
        let lost = (0..100)
            .filter(|&start| {
                let back = 0.3 + start as f32 * 0.01;
                let label = format!("{height} m ledge from {back} m");
                let begin = Vec3::new(-back, rest_over(&desc, 0.0, 0.0), 0.0);
                let (mut component, mut position) = standing(&desc, &world, begin);
                component.velocity = Vec3::X * desc.ground.speed.run;
                let mut left_ground = false;
                for tick in 0..6 {
                    let input = MovementInput {
                        jump_pressed: tick == 0,
                        ..push(Vec3::X, true)
                    };
                    position = step_clear(&mut component, &world, &input, position, &label);
                    if component.is_grounded() {
                        return left_ground;
                    }
                    left_ground = true;
                }
                false
            })
            .count();
        assert!(
            lost <= 4,
            "{height} m ledge: {lost} cm of starts lose the jump"
        );
    }
}

#[test]
fn a_class_that_walks_faster_than_it_runs_keeps_its_share_uphill() {
    let mut desc = runner();
    desc.ground.speed.run = 0.0;
    let world = ramp(55.0, 0.0);
    let start = Vec3::Y * rest_over(&desc, 55.0, 0.0);
    let (mut component, mut position) = standing(&desc, &world, start);
    let mut from = position;
    for _ in 0..90 {
        from = position;
        position = step_clear(&mut component, &world, &push(Vec3::X, false), from, "walk");
    }
    let expected = desc.ground.speed.walk * desc.shared.slopes.speed_scale(55.0);
    let held = speed(from, position);
    assert!((held - expected).abs() < 0.1, "{held} m/s, not {expected}");
}
