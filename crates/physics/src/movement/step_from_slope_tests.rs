// Players climbing a step from a slope, and the steps they still refuse there.
// See: context/lib/movement.md §1, §2

use glam::{Quat, Vec3};

use postretro_foundation::{PlayerMovementComponent, PlayerMovementDescriptor};

use super::MovementInput;
use super::overlap_tests::{Geometry, step_clear};
use super::slope_tests::{crouching, push, rest_over, runner, speed, standing, uphill};
use super::substrate::player_step_params;
use super::swept::ground_stick_reach;
use crate::collision::{CollisionWorld, SKIN_DISTANCE};

/// Rise over run.
pub(super) const GRADES: [f32; 6] = [0.0, 0.02, 0.05, 0.1, 0.5, 1.0];
pub(super) const CURBS: [f32; 4] = [0.05, 0.1, 0.2, 0.4];
/// Just under the players' 0.5 m step height.
const TALLEST_CURB: f32 = 0.49;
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

impl Crossing {
    /// Whether it lost no speed anywhere.
    fn at_full_speed(&self, desc: &PlayerMovementDescriptor, running: bool) -> bool {
        self.slowest >= gait(desc, running) * 0.98
    }
}

fn gait(desc: &PlayerMovementDescriptor, running: bool) -> f32 {
    let speed = &desc.ground.speed;
    if running { speed.run } else { speed.walk }
}

/// Push along `dir` from `back` metres short of the riser.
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
    cross_from(desc, world, start, dir, running, label)
}

/// Push along `dir` from `start` for a second and a half. Every tick must end
/// clear of the geometry.
fn cross_from(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    start: Vec3,
    dir: Vec3,
    running: bool,
    label: &str,
) -> Crossing {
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
    let end = crossing.end;
    if end.x < 1.0 {
        return Some(format!("stopped at {end}"));
    }
    if !crossing.at_full_speed(desc, running) {
        let target = gait(desc, running);
        return Some(format!("slowed to {} of {target} m/s", crossing.slowest));
    }
    let rests_at = rest_over(desc, degrees(after), height + end.x * after);
    if (end.y - rests_at).abs() > 0.01 {
        return Some(format!("ends at {end}, not at height {rests_at}"));
    }
    crossing.left_ground.then(|| "left the ground".to_owned())
}

/// Every curb a player climbs, between each pair of grades.
fn curbs_between(grades: impl IntoIterator<Item = (f32, f32)>) -> Vec<(f32, f32, f32)> {
    let heights = || CURBS.into_iter().chain([TALLEST_CURB]);
    grades
        .into_iter()
        .flat_map(|(before, after)| heights().map(move |height| (before, after, height)))
        .collect()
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
    let steps = curbs_between(GRADES.map(|grade| (grade, grade)));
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
    assert_all_cross(&runner(), &curbs_between(joins), "steps joining two grades");
}

// The body lies against two or three facets at once when it meets the riser.
#[test]
fn a_curb_at_the_end_of_a_curved_ramp_costs_no_speed() {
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
                let crossing = cross_from(&desc, &world, start, dir, running, &label);
                assert!(crossing.end.x > 1.0, "{label}: stopped at {}", crossing.end);
                let slowest = crossing.slowest;
                assert!(
                    crossing.at_full_speed(&desc, running),
                    "{label}: slowed to {slowest} m/s"
                );
            }
        }
    }
}

/// Walk and run uphill at the origin on each slant; every one gets past it, or
/// none does.
fn assert_gets_past(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    before: f32,
    climbed: bool,
    label: &str,
) {
    for slant in SLANTS_DEG {
        for running in [false, true] {
            let heading = (uphill(slant), 2.0);
            let end = cross(desc, world, before, heading, running, label).end;
            assert_eq!(
                end.x > 0.2,
                climbed,
                "{label}, {slant} degrees off, running {running}: at {end}"
            );
        }
    }
}

// A slope makes no step taller: the height counts from the riser's foot.
#[test]
fn step_height_is_the_tallest_riser_climbed_from_any_slope() {
    let desc = runner();
    for grade in GRADES {
        for (height, climbed) in [(0.5, true), (0.55, false), (4.0, false)] {
            let label = format!("{height} m on grade {grade}");
            let world = step_between(grade, grade, height).build();
            assert_gets_past(&desc, &world, grade, climbed, &label);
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
                let x = -landing - 2.0;
                let surface = (x + landing) * grade;
                let start = Vec3::new(x, rest_over(&desc, degrees(grade), surface), 0.0);
                for running in [false, true] {
                    let crossing = cross_from(&desc, &world, start, Vec3::X, running, &label);
                    let (end, slowest) = (crossing.end, crossing.slowest);
                    assert_eq!(end.x > 0.2, climbed, "{label}, running {running}: at {end}");
                    assert!(
                        !climbed || crossing.at_full_speed(&desc, running),
                        "{label}, running {running}: slowed to {slowest} m/s"
                    );
                }
            }
        }
    }
}

// Across a slope the round bottom rests above the ground beside it.
#[test]
fn a_block_beside_the_path_on_a_slope_is_no_easier_to_climb() {
    let desc = runner();
    for grade in [0.1_f32, 0.5, 1.0] {
        // A body rests this much higher over a top tilted across its path, which
        // comes off the tallest climb, from level ground too.
        let tilt = rest_over(&desc, degrees(grade), 0.0) - rest_over(&desc, 0.0, 0.0);
        for (height, climbed) in [(0.5 - tilt, true), (0.55, false), (0.6, false)] {
            let at = |x: f32, lift: f32, z: f32| Vec3::new(x, x * grade + lift, z);
            let world = Geometry::default()
                .slope((-40.0, 40.0), (-40.0 * grade, 40.0 * grade))
                .quad(
                    [
                        at(-40.0, 0.0, 0.0),
                        at(40.0, 0.0, 0.0),
                        at(40.0, height, 0.0),
                        at(-40.0, height, 0.0),
                    ],
                    Vec3::NEG_Z,
                )
                .quad(
                    [
                        at(-40.0, height, 0.0),
                        at(40.0, height, 0.0),
                        at(40.0, height, 40.0),
                        at(-40.0, height, 40.0),
                    ],
                    Vec3::Y,
                )
                .build();
            // Mostly into the block, and a little uphill.
            for uphill_deg in [2.0_f32, 10.0, 30.0] {
                for running in [false, true] {
                    let label = format!(
                        "{height} m beside grade {grade}, {uphill_deg} degrees uphill, \
                         running {running}"
                    );
                    let (sin, cos) = uphill_deg.to_radians().sin_cos();
                    let start = Vec3::new(0.0, rest_over(&desc, degrees(grade), 0.0), -2.0);
                    let dir = Vec3::new(sin, 0.0, cos);
                    let end = cross_from(&desc, &world, start, dir, running, &label).end;
                    assert_eq!(end.z > 0.2, climbed, "{label}: at {end}");
                }
            }
        }
    }
}

// The riser's own face then covers the ground at its foot. Level ground is left
// out: there a run carries a body some way up such a face before it steps.
#[test]
fn a_leaning_riser_on_a_slope_is_measured_from_its_foot() {
    let desc = runner();
    for grade in GRADES.into_iter().filter(|grade| *grade > 0.0) {
        for lean_deg in [75.0_f32, 80.0, 86.0] {
            for (height, climbed) in [(0.2, true), (0.5, true), (0.55, false)] {
                let label = format!("{height} m leaning at {lean_deg} degrees on grade {grade}");
                let depth = height / lean_deg.to_radians().tan();
                let world = Geometry::default()
                    .slope((-40.0, 0.0), (-40.0 * grade, 0.0))
                    .slope((0.0, depth), (0.0, height))
                    .slope((depth, 40.0), (height, height + (40.0 - depth) * grade))
                    .build();
                assert_gets_past(&desc, &world, grade, climbed, &label);
            }
        }
    }
}

// There the capsule meets the riser before the slope it stands on.
#[test]
fn a_body_resting_against_a_riser_on_a_slope_climbs_as_high() {
    let desc = runner();
    for grade in GRADES {
        for (height, climbed) in [(0.2, true), (0.5, true), (0.55, false)] {
            let world = step_between(grade, grade, height).build();
            for slant in SLANTS_DEG {
                for running in [false, true] {
                    let label = format!(
                        "{height} m on grade {grade}, {slant} degrees off, running {running}"
                    );
                    let x = -desc.capsule.radius - SKIN_DISTANCE;
                    let start = Vec3::new(x, rest_over(&desc, degrees(grade), x * grade), 0.0);
                    let dir = uphill(slant);
                    let end = cross_from(&desc, &world, start, dir, running, &label).end;
                    assert_eq!(end.x > 0.2, climbed, "{label}: at {end}");
                }
            }
        }
    }
}

// Regression: a body that came down just past the riser, its centre still over a
// steep ramp, found no floor: it rests higher over a slope than over level
// ground, and the centre ray's reach left that out.
#[test]
fn a_slow_body_keeps_its_footing_while_it_steps_up_from_a_steep_ramp() {
    let mut desc = runner();
    crouching(&mut desc);
    let mut faults = Vec::new();
    let mut cases = 0;
    for deg in [26.6_f32, 35.0, 45.0, 50.0] {
        let grade = deg.to_radians().tan();
        for height in [0.1, 0.2, 0.4, TALLEST_CURB] {
            let world = step_between(grade, grade, height).build();
            for crouch_intent in [false, true] {
                // From rest against the riser, and a little short of it.
                for back in [0.0_f32, 0.01, 0.023, 0.05, 0.11] {
                    cases += 1;
                    let label = format!(
                        "{height} m on {deg} degrees, crouching {crouch_intent}, from {back} m"
                    );
                    let x = -desc.capsule.radius - SKIN_DISTANCE - back;
                    let start = Vec3::new(x, rest_over(&desc, deg, x * grade), 0.0);
                    let (mut component, mut position) = standing(&desc, &world, start);
                    let input = MovementInput {
                        crouch_intent,
                        ..push(Vec3::X, false)
                    };
                    let mut airborne = Vec::new();
                    for tick in 0..60 {
                        position = step_clear(&mut component, &world, &input, position, &label);
                        if !component.is_grounded() {
                            airborne.push(tick);
                        }
                    }
                    if position.x < 0.2 || !airborne.is_empty() {
                        faults.push(format!("{label}: at {position}, airborne on {airborne:?}"));
                    }
                }
            }
        }
    }
    assert!(
        faults.is_empty(),
        "{} of {cases} fail\n{}",
        faults.len(),
        faults.join("\n")
    );
}

// The floor check looks further over a slope than over level ground, but just
// past a crest the body would come to rest on the crest, no higher than on a
// level floor there.
#[test]
fn a_body_is_not_pulled_down_to_a_steep_ramps_crest_past_its_reach() {
    let desc = runner();
    let drop = 0.8;
    let mut cases = 0;
    for deg in [45.0_f32, 60.0, 69.0] {
        for strip in [0.05_f32, 0.15, 0.25] {
            let far = strip + 20.0 / deg.to_radians().tan();
            let world = Geometry::default()
                .floor((-40.0, 0.0), 0.0)
                .wall_x(0.0, (-drop, 0.0), Vec3::X)
                .floor((0.0, strip), -drop)
                .slope((strip, far), (-drop, -drop - 20.0))
                .build();
            for running in [false, true] {
                for start in 0..24 {
                    cases += 1;
                    let back = 2.0 + start as f32 * 0.005;
                    let label =
                        format!("{deg} degrees past {strip} m, running {running}, from {back} m");
                    let from = Vec3::new(-back, rest_over(&desc, 0.0, 0.0), 0.0);
                    let (mut component, mut position) = standing(&desc, &world, from);
                    let reach = ground_stick_reach(player_step_params(&component));
                    let mut left_ground = false;
                    while position.x < 0.5 {
                        let from = position;
                        let input = push(Vec3::X, running);
                        position = step_clear(&mut component, &world, &input, from, &label);
                        left_ground |= !component.is_grounded();
                        let fell = from.y - position.y;
                        assert!(
                            !component.is_grounded() || fell <= reach,
                            "{label}: snapped {fell} m down, past its {reach} m, to {position}"
                        );
                    }
                    assert!(left_ground, "{label}: never fell");
                }
            }
        }
    }
    assert_eq!(cases, 432);
}

// The trim fits under the round bottom, so it is no footing to measure from. On
// a steeper ramp the body touches it, and climbs it as a step of its own.
#[test]
fn a_trim_at_the_foot_of_a_riser_makes_it_no_shorter() {
    let desc = runner();
    for grade in GRADES.into_iter().filter(|grade| *grade <= 0.1) {
        for (depth, trim) in [(0.02_f32, 0.05), (0.02, 0.09), (0.04, 0.06)] {
            for (height, climbed) in [(0.45, true), (0.56, false), (0.6, false)] {
                let label = format!("{height} m behind a {trim} m trim on grade {grade}");
                let world = Geometry::default()
                    .slope((-40.0, 0.0), (-40.0 * grade, 0.0))
                    .wall_x(-depth, (-1.0, trim), Vec3::NEG_X)
                    .floor((-depth, 0.0), trim)
                    .wall_x(0.0, (trim, height), Vec3::NEG_X)
                    .slope((0.0, 40.0), (height, height + 40.0 * grade))
                    .build();
                assert_gets_past(&desc, &world, grade, climbed, &label);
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
            assert_gets_past(&desc, &world, grade, climbed, &label);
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
fn a_curb_on_a_ramp_costs_no_speed_whichever_way_the_ramp_faces() {
    let desc = runner();
    for yaw in [27.0_f32, 90.0, 211.0] {
        for (grade, height) in [(0.02, 0.4), (0.1, 0.2), (0.5, 0.4)] {
            let label = format!("{height} m on grade {grade}, heading {yaw}");
            let world = step_between(grade, grade, height)
                .turned(yaw.to_radians())
                .build();
            let up = Quat::from_rotation_y(yaw.to_radians()) * Vec3::X;
            let start = up * -3.0 + Vec3::Y * rest_over(&desc, degrees(grade), -3.0 * grade);
            let crossing = cross_from(&desc, &world, start, up, true, &label);
            let (end, slowest) = (crossing.end, crossing.slowest);
            assert!(end.dot(up) > 1.0, "{label}: stopped at {end}");
            assert!(
                crossing.at_full_speed(&desc, true),
                "{label}: slowed to {slowest} m/s"
            );
        }
    }
}
