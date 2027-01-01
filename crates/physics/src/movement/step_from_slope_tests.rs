// Players climbing a step from a slope, and the steps they still refuse there.
// See: context/lib/movement.md §1, §2

use glam::{Quat, Vec3};

use postretro_foundation::{PlayerMovementComponent, PlayerMovementDescriptor};

use super::overlap_tests::{Geometry, step_clear};
use super::slope_tests::{push, rest_over, runner, speed, standing, uphill};
use crate::collision::CollisionWorld;

/// Rise over run.
pub(super) const GRADES: [f32; 5] = [0.0, 0.02, 0.05, 0.1, 0.5];
pub(super) const CURBS: [f32; 4] = [0.05, 0.1, 0.2, 0.4];
/// Degrees off straight uphill.
pub(super) const SLANTS_DEG: [f32; 3] = [0.0, 30.0, -50.0];

pub(super) fn degrees(grade: f32) -> f32 {
    grade.atan().to_degrees()
}

/// Ground of grade `before` rising to the origin, a riser of `height` there, and
/// ground of grade `after` beyond it.
pub(super) fn step_between(before: f32, after: f32, height: f32) -> Geometry {
    Geometry::default()
        .slope((-40.0, 0.0), (-40.0 * before, 0.0))
        .wall_x(0.0, (0.0, height), Vec3::NEG_X)
        .slope((0.0, 40.0), (height, height + 40.0 * after))
}

/// A run or walk from ground of grade `before` into whatever is at the origin.
struct Crossing {
    /// Horizontal speed of the slowest tick once up to speed.
    slowest: f32,
    /// Whether any tick left the ground.
    left_ground: bool,
    end: Vec3,
}

/// Push along `dir` from `back` metres short of the riser for a second and a
/// half. Every tick must end clear of the geometry.
fn cross(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    before: f32,
    (dir, back): (Vec3, f32),
    running: bool,
    label: &str,
) -> Crossing {
    let from = dir * (-back / dir.x);
    let start = from + Vec3::Y * rest_over(desc, degrees(before), from.x * before);
    let (mut component, mut position) = standing(desc, world, start);
    let mut crossing = Crossing {
        slowest: f32::MAX,
        left_ground: false,
        end: position,
    };
    for tick in 0..90 {
        let from = position;
        position = step_clear(&mut component, world, &push(dir, running), from, label);
        crossing.left_ground |= !component.is_grounded();
        if tick >= 20 {
            crossing.slowest = crossing.slowest.min(speed(from, position));
        }
    }
    crossing.end = position;
    crossing
}

/// What is wrong with a crossing onto ground of grade `after` from `height` up,
/// if anything.
fn fault(
    desc: &PlayerMovementDescriptor,
    crossing: &Crossing,
    (after, height): (f32, f32),
    running: bool,
) -> Option<String> {
    let Crossing {
        slowest,
        left_ground,
        end,
    } = *crossing;
    if end.x < 1.0 {
        return Some(format!("stopped at {end}"));
    }
    let gait = &desc.ground.speed;
    let target = if running { gait.run } else { gait.walk };
    if slowest < target * 0.98 {
        return Some(format!("slowed to {slowest} of {target} m/s"));
    }
    let rests_at = rest_over(desc, degrees(after), height + end.x * after);
    if (end.y - rests_at).abs() > 0.01 {
        return Some(format!("ends at {end}, not at height {rests_at}"));
    }
    left_ground.then(|| "left the ground".to_owned())
}

fn assert_all_cross(desc: &PlayerMovementDescriptor, steps: &[(f32, f32, f32)], what: &str) {
    let mut faults = Vec::new();
    let mut cases = 0;
    for &(before, after, height) in steps {
        let world = step_between(before, after, height).build();
        for slant in SLANTS_DEG {
            for running in [false, true] {
                // Starts apart, so the riser falls at different points of a tick.
                for back in [3.0, 3.06, 3.13] {
                    cases += 1;
                    let label = format!(
                        "{height} m from grade {before} to {after}, {slant} degrees off, \
                         running {running}, from {back} m"
                    );
                    let heading = (uphill(slant), back);
                    let crossing = cross(desc, &world, before, heading, running, &label);
                    if let Some(fault) = fault(desc, &crossing, (after, height), running) {
                        faults.push(format!("{label}: {fault}"));
                    }
                }
            }
        }
    }
    assert!(
        faults.is_empty(),
        "{what}: {} of {cases} fail\n{}",
        faults.len(),
        faults.join("\n")
    );
}

// Regression: the riser probe swept level, so from any uphill slope it met the
// slope itself and no riser was ever found.
#[test]
fn a_curb_on_a_ramp_costs_a_walk_or_a_run_no_speed() {
    let steps: Vec<_> = GRADES
        .into_iter()
        .flat_map(|grade| CURBS.map(|height| (grade, grade, height)))
        .collect();
    assert_all_cross(&runner(), &steps, "curbs on a ramp");
}

#[test]
fn a_step_joining_two_grades_is_climbed_uphill() {
    let joins = [
        (0.0, 0.5),
        (0.05, 0.3),
        (0.1, 0.5),
        (0.5, 0.0),
        (0.5, 0.1),
        (0.3, -0.3),
    ];
    let steps: Vec<_> = joins
        .into_iter()
        .flat_map(|(before, after)| CURBS.map(|height| (before, after, height)))
        .collect();
    assert_all_cross(&runner(), &steps, "steps joining two grades");
}

// The body lies against two or three facets at once when it meets the riser.
#[test]
fn a_curb_at_the_end_of_a_curved_ramp_is_climbed() {
    let desc = runner();
    for facet in [0.05_f32, 0.12, 0.3] {
        let (mut ramp, mut x, mut y) = (Geometry::default(), 0.0_f32, 0.0_f32);
        for grade in [0.45, 0.3, 0.15] {
            ramp = ramp.slope((x - facet, x), (y - facet * grade, y));
            (x, y) = (x - facet, y - facet * grade);
        }
        let world = ramp
            .floor((-40.0, x), y)
            .wall_x(0.0, (0.0, 0.3), Vec3::NEG_X)
            .floor((0.0, 40.0), 0.3)
            .build();
        for slant in SLANTS_DEG {
            for running in [false, true] {
                let label = format!("{facet} m facets, {slant} degrees off, running {running}");
                let dir = uphill(slant);
                let start = dir * (-3.0 / dir.x) + Vec3::Y * rest_over(&desc, 0.0, y);
                let (mut component, mut position) = standing(&desc, &world, start);
                for _ in 0..90 {
                    let input = push(dir, running);
                    position = step_clear(&mut component, &world, &input, position, &label);
                }
                assert!(position.x > 1.0, "{label}: stopped at {position}");
            }
        }
    }
}

/// Whether a walk or a run uphill gets past the origin.
fn gets_past(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    before: f32,
    label: &str,
) -> bool {
    SLANTS_DEG.into_iter().any(|slant| {
        [false, true].into_iter().any(|running| {
            let heading = (uphill(slant), 2.0);
            cross(desc, world, before, heading, running, label).end.x > 0.2
        })
    })
}

// A slope makes no step taller: the height counts from the riser's foot.
#[test]
fn step_height_is_the_tallest_riser_climbed_from_any_slope() {
    let desc = runner();
    for grade in GRADES {
        for (height, climbed) in [(0.5, true), (0.55, false), (4.0, false)] {
            let label = format!("{height} m on grade {grade}");
            let world = step_between(grade, grade, height).build();
            assert_eq!(gets_past(&desc, &world, grade, &label), climbed, "{label}");
        }
    }
}

// The foot is where the floor is, not where the ramp would have gone on to.
#[test]
fn a_riser_just_past_a_crest_is_measured_from_the_floor_before_it() {
    let desc = runner();
    for grade in [0.1, 0.5, 1.0] {
        for landing in [0.05_f32, 0.15, 0.3, 0.6] {
            for (height, climbed) in [(0.5, true), (0.55, false)] {
                let label = format!("{height} m, {landing} m past a crest of grade {grade}");
                let world = Geometry::default()
                    .slope((-40.0, -landing), (-(40.0 - landing) * grade, 0.0))
                    .floor((-landing, 0.0), 0.0)
                    .wall_x(0.0, (0.0, height), Vec3::NEG_X)
                    .floor((0.0, 40.0), height)
                    .build();
                let dir = Vec3::X;
                let past = [false, true].into_iter().any(|running| {
                    let x = -landing - 2.0;
                    let surface = (x + landing) * grade;
                    let start = Vec3::new(x, rest_over(&desc, degrees(grade), surface), 0.0);
                    let (mut component, mut position) = standing(&desc, &world, start);
                    for _ in 0..90 {
                        let input = push(dir, running);
                        position = step_clear(&mut component, &world, &input, position, &label);
                    }
                    position.x > 0.2
                });
                assert_eq!(past, climbed, "{label}");
            }
        }
    }
}

#[test]
fn a_step_on_a_slope_needs_headroom() {
    let desc = runner();
    let height = 0.4;
    let stands = 2.0 * (desc.capsule.half_height + desc.capsule.radius);
    for grade in GRADES {
        for (room, climbed) in [(stands + 0.1, true), (stands - 0.05, false)] {
            let label = format!("{room} m of room on grade {grade}");
            let world = step_between(grade, 0.0, height)
                .ceiling((0.0, 40.0), height + room)
                .build();
            assert_eq!(gets_past(&desc, &world, grade, &label), climbed, "{label}");
        }
    }
}

// With a riser under it, the face is a step with no footing on top.
#[test]
fn a_face_past_footing_at_the_end_of_a_ramp_is_not_climbed() {
    let desc = runner();
    let faces = [(0.0, 72.0_f32), (0.0, 82.0), (0.3, 72.0), (0.3, 82.0)];
    for grade in GRADES {
        for (riser, deg) in faces {
            let label = format!("{deg} degrees over a {riser} m riser after grade {grade}");
            let run = 20.0 / deg.to_radians().tan();
            let mut world = Geometry::default()
                .slope((-40.0, 0.0), (-40.0 * grade, 0.0))
                .slope((0.0, run), (riser, riser + 20.0));
            if riser > 0.0 {
                world = world.wall_x(0.0, (0.0, riser), Vec3::NEG_X);
            }
            let world = world.build();
            let start = Vec3::new(-2.0, rest_over(&desc, degrees(grade), -2.0 * grade), 0.0);
            let (mut component, mut position) = standing(&desc, &world, start);
            let foot = rest_over(&desc, degrees(grade), 0.0);
            for _ in 0..240 {
                let input = push(Vec3::X, true);
                position = step_clear(&mut component, &world, &input, position, &label);
                // A run carries a little way up by its own momentum.
                assert!(
                    position.y - foot < 1.0 + riser,
                    "{label}: climbed to {position}"
                );
            }
        }
    }
}

#[test]
fn neither_an_airborne_pawn_nor_one_with_no_step_height_climbs_from_a_slope() {
    let desc = runner();
    let mut flat_footed = runner();
    flat_footed.ground.step_height = 0.0;
    let height = 0.4;
    for grade in GRADES {
        let world = step_between(grade, grade, height).build();
        let label = format!("no step height on grade {grade}");
        let start = Vec3::new(-1.0, rest_over(&desc, degrees(grade), -grade), 0.0);
        let mut component = PlayerMovementComponent::from_descriptor(&flat_footed);
        component.set_grounded(true);
        let mut position = start;
        for _ in 0..60 {
            let input = push(Vec3::X, true);
            position = step_clear(&mut component, &world, &input, position, &label);
        }
        assert!(position.x < 0.0, "{label}: at {position}");

        // Falling beside the riser, a hair off the ramp.
        let label = format!("airborne on grade {grade}");
        let x = -desc.capsule.radius - 0.05;
        let start = Vec3::new(x, rest_over(&desc, degrees(grade), x * grade) + 0.01, 0.0);
        let mut component = PlayerMovementComponent::from_descriptor(&desc);
        component.velocity = Vec3::new(4.0, -1.0, 0.0);
        let next = step_clear(&mut component, &world, &push(Vec3::X, true), start, &label);
        assert!(
            next.x < 0.0 && next.y < start.y + 0.05,
            "{label}: {start} to {next}"
        );
    }
}

// Downhill the level sweep clears the slope and always found the riser.
#[test]
fn a_curb_at_the_foot_of_a_slope_is_climbed_walking_downhill() {
    let steps = [
        (-0.05, 0.0, 0.2),
        (-0.05, 0.0, 0.4),
        (-0.1, -0.1, 0.2),
        (-0.1, -0.1, 0.4),
        (-0.5, 0.0, 0.2),
        (-0.5, 0.5, 0.2),
    ];
    assert_all_cross(&runner(), &steps, "curbs met downhill");
}

// Off the axes, where contact normals round.
#[test]
fn a_curb_on_a_ramp_is_climbed_whichever_way_the_ramp_faces() {
    let desc = runner();
    for yaw in [27.0_f32, 90.0, 211.0] {
        for (grade, height) in [(0.02, 0.4), (0.1, 0.2), (0.5, 0.4)] {
            let label = format!("{height} m on grade {grade}, heading {yaw}");
            let world = step_between(grade, grade, height)
                .turned(yaw.to_radians())
                .build();
            let up = Quat::from_rotation_y(yaw.to_radians()) * Vec3::X;
            let start = up * -3.0 + Vec3::Y * rest_over(&desc, degrees(grade), -3.0 * grade);
            let (mut component, mut position) = standing(&desc, &world, start);
            for _ in 0..90 {
                let input = push(up, true);
                position = step_clear(&mut component, &world, &input, position, &label);
            }
            assert!(position.dot(up) > 1.0, "{label}: stopped at {position}");
        }
    }
}
