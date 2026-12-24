// Players past their climb angle: slowing, standing, slipping and footing.
// See: context/lib/movement.md §2

use glam::Vec3;

use postretro_collision::{EnvironmentView, EnvironmentVolumes};
use postretro_foundation::{
    PlayerMovementComponent, PlayerMovementDescriptor, SlopeFalloffPoint, SlopeParams,
};

use super::MovementInput;
use super::environment_tests::{idle_input, push_box};
use super::overlap_tests::step_clear;
use super::slope_tests::{
    DT, HEADINGS_DEG, crouching, push, ramp, ramp_between_floors, rest_over, runner, speed,
    standing, uphill,
};
use super::tick_with_immersion;
use crate::collision::CollisionWorld;

fn curve(climb_angle: f32, points: &[(f32, f32)]) -> SlopeParams {
    SlopeParams {
        climb_angle,
        falloff: points
            .iter()
            .map(|&(degrees_past, speed_scale)| SlopeFalloffPoint {
                degrees_past,
                speed_scale,
            })
            .collect(),
    }
}

fn with_slopes(slopes: SlopeParams) -> PlayerMovementDescriptor {
    let mut desc = runner();
    desc.shared.slopes = slopes;
    desc
}

/// Input over an endless ramp of `deg` until the pawn settles, on its feet all
/// the way. Returns the horizontal velocity it moved at over the last tick.
fn settled(
    desc: &PlayerMovementDescriptor,
    deg: f32,
    yaw: f32,
    input: MovementInput,
    edit: impl Fn(&mut PlayerMovementComponent),
) -> Vec3 {
    let label = format!("{deg} degrees, heading {yaw}");
    let world = ramp(deg, yaw);
    let start = Vec3::Y * rest_over(desc, deg, 0.0);
    let mut component = PlayerMovementComponent::from_descriptor(desc);
    component.set_grounded(true);
    edit(&mut component);
    let mut position = start;
    let mut moved = Vec3::ZERO;
    for tick in 0..150 {
        let from = position;
        position = step_clear(&mut component, &world, &input, from, &label);
        assert!(component.is_grounded(), "{label}: airborne at tick {tick}");
        moved = (position - from) / DT;
    }
    Vec3::new(moved.x, 0.0, moved.z)
}

fn untouched(_: &mut PlayerMovementComponent) {}

#[test]
fn a_climb_past_the_climb_angle_settles_at_its_scale() {
    let desc = runner();
    let run = desc.ground.speed.run;
    for yaw in HEADINGS_DEG {
        let up = uphill(yaw);
        let across = up.cross(Vec3::Y);
        let climb = settled(&desc, 60.0, yaw, push(up, true), untouched).dot(up);
        let target = run * 9.0 / 19.0;
        assert!(
            climb <= target + 1.0e-3 && climb > target * 0.97,
            "heading {yaw}: climbs at {climb} m/s, wanted {target}"
        );
        // A diagonal run loses only its uphill part.
        let diagonal = (up + across).normalize();
        let moving = settled(&desc, 60.0, yaw, push(diagonal, true), untouched);
        let each = run * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (moving.dot(across) - each).abs() < each * 0.03,
            "heading {yaw}: crosses at {} m/s, wanted {each}",
            moving.dot(across)
        );
        assert!(
            (moving.dot(up) - each * 9.0 / 19.0).abs() < each * 0.03,
            "heading {yaw}: climbs at {} m/s on the diagonal",
            moving.dot(up)
        );
        for way in [across, -up] {
            let free = settled(&desc, 60.0, yaw, push(way, true), untouched).dot(way);
            assert!((free - run).abs() < 0.06, "heading {yaw}: {free} m/s");
        }
    }
}

#[test]
fn a_pawn_stands_wherever_its_scale_is_zero_or_more() {
    let desc = runner();
    for yaw in HEADINGS_DEG {
        for deg in [60.0, 69.0] {
            let idle = settled(&desc, deg, yaw, idle_input(), untouched);
            assert!(idle.length() < 1.0e-3, "{deg} degrees: drifts at {idle}");
        }
        let held = settled(&desc, 69.0, yaw, push(uphill(yaw), true), untouched);
        assert!(held.length() < 1.0e-3, "heading {yaw}: climbs at {held}");
    }
}

#[test]
fn a_pawn_slips_below_zero_scale_whatever_it_does() {
    let mut desc = runner();
    crouching(&mut desc);
    let slip = desc.ground.speed.walk * 0.05;
    for yaw in HEADINGS_DEG {
        let up = uphill(yaw);
        let stopped = |component: &mut PlayerMovementComponent| component.life_speed_scale = 0.0;
        let crouch = MovementInput {
            crouch_intent: true,
            ..idle_input()
        };
        for (what, moving) in [
            ("idle", settled(&desc, 69.5, yaw, idle_input(), untouched)),
            (
                "climbing",
                settled(&desc, 69.5, yaw, push(up, true), untouched),
            ),
            ("downed", settled(&desc, 69.5, yaw, idle_input(), stopped)),
            ("crouched", settled(&desc, 69.5, yaw, crouch, untouched)),
        ] {
            let down = moving.dot(-up);
            assert!(
                (down - slip).abs() < slip * 0.1,
                "heading {yaw}, {what}: slips at {down} m/s, wanted {slip}"
            );
        }
        let down = settled(&desc, 69.5, yaw, push(-up, true), untouched).dot(-up);
        assert!(
            (down - desc.ground.speed.run).abs() < 0.06,
            "heading {yaw}: runs down at {down} m/s"
        );
    }
}

// O5: the measured angle rounds to either side of the edge.
#[test]
fn a_face_at_exactly_the_last_point_is_still_floor() {
    let desc = runner();
    let slip = desc.ground.speed.walk * 0.1;
    for yaw in (0..360).step_by(15).map(|yaw| yaw as f32) {
        let down = settled(&desc, 70.0, yaw, idle_input(), untouched).dot(-uphill(yaw));
        assert!(
            (down - slip).abs() < slip * 0.1,
            "heading {yaw}: slips at {down} m/s, wanted {slip}"
        );
    }
}

// Regression: past the foot the floor under the centre was out of reach, so no
// face carried the body and it came to rest with its feet 0.4 m up.
#[test]
fn a_slip_ends_on_the_floor_at_the_foot() {
    let desc = runner();
    for yaw in HEADINGS_DEG {
        for deg in [69.5, 70.0] {
            let world = ramp_between_floors(deg, 40.0, yaw);
            let start =
                uphill(yaw) * 0.5 + Vec3::Y * rest_over(&desc, deg, 0.5 * deg.to_radians().tan());
            let (mut component, mut position) = standing(&desc, &world, start);
            for _ in 0..240 {
                position = step_clear(&mut component, &world, &idle_input(), position, "slipping");
            }
            let hang = position.y - rest_over(&desc, 0.0, 0.0);
            assert!(
                hang < 0.02,
                "{deg} degrees, heading {yaw}: feet {hang} m up"
            );
        }
    }
}

#[test]
fn a_run_up_carries_a_little_way_up_a_face_that_cannot_be_climbed() {
    let desc = runner();
    for yaw in HEADINGS_DEG {
        let label = format!("heading {yaw}");
        let up = uphill(yaw);
        let world = ramp_between_floors(69.0, 40.0, yaw);
        let start = -up * 8.0 + Vec3::Y * rest_over(&desc, 0.0, 0.0);
        let (mut component, mut position) = standing(&desc, &world, start);
        let mut still_since = None;
        for tick in 0..240 {
            let from = position;
            position = step_clear(&mut component, &world, &push(up, true), from, &label);
            assert!(component.is_grounded(), "{label}: airborne at tick {tick}");
            // Clear of the foot, where the pawn turns within the tick.
            if from.dot(up) > desc.capsule.radius {
                let stored = Vec3::new(component.velocity.x, 0.0, component.velocity.z).length();
                let moved = speed(from, position);
                assert!(
                    (stored - moved).abs() < 0.02,
                    "{label}: stores {stored} m/s and moves {moved} at tick {tick}"
                );
                if moved > 1.0e-3 {
                    still_since = None;
                } else {
                    still_since.get_or_insert(tick);
                }
            }
        }
        let rise = position.y - start.y;
        assert!((2.0..4.5).contains(&rise), "{label}: carried up {rise} m");
        assert!(
            still_since.is_some_and(|tick| tick < 180),
            "{label}: holds where the run-up ended"
        );
    }
}

#[test]
fn a_face_past_footing_slides_and_hopping_gains_little() {
    let desc = runner();
    let deg = 71.0;
    for yaw in HEADINGS_DEG {
        let world = ramp(deg, yaw);
        let up = uphill(yaw);
        let start = Vec3::Y * rest_over(&desc, deg, 0.0);
        for (what, moving) in [("idle", idle_input()), ("running", push(up, true))] {
            let label = format!("heading {yaw}, {what}");
            let mut component = PlayerMovementComponent::from_descriptor(&desc);
            let mut position = start;
            for _ in 0..60 {
                position = step_clear(&mut component, &world, &moving, position, &label);
                assert!(!component.is_grounded(), "{label}: found footing");
            }
            assert!(position.y < start.y - 3.0, "{label}: slides to {position}");
        }
        let mut component = PlayerMovementComponent::from_descriptor(&desc);
        component.set_grounded(true);
        let mut position = start;
        let mut highest = start.y;
        for tick in 0..180 {
            let hop = MovementInput {
                jump_pressed: tick % 2 == 0,
                ..push(up, true)
            };
            position = step_clear(&mut component, &world, &hop, position, "hopping");
            highest = highest.max(position.y);
        }
        assert!(
            highest - start.y < 1.5,
            "heading {yaw}: hopping gains {} m",
            highest - start.y
        );
    }
}

#[test]
fn each_class_climbs_by_its_own_slopes_on_one_course() {
    let brute = with_slopes(SlopeParams {
        climb_angle: 35.0,
        ..SlopeParams::default()
    });
    let scout = with_slopes(curve(60.0, &[(0.0, 1.0), (10.0, 0.5)]));
    let climb = |desc: &PlayerMovementDescriptor, deg: f32| {
        settled(desc, deg, 0.0, push(Vec3::X, true), untouched).x / desc.ground.speed.run
    };
    for (desc, deg, share) in [
        (&brute, 35.0, 1.0),
        (&brute, 54.0, 0.0),
        (&scout, 54.0, 1.0),
        (&scout, 60.0, 1.0),
        (&scout, 65.0, 0.75),
        (&scout, 70.0, 0.5),
    ] {
        let held = climb(desc, deg);
        assert!(
            (held - share).abs() < 0.03,
            "climb angle {}: {held} of a run up {deg} degrees, wanted {share}",
            desc.shared.slopes.climb_angle
        );
    }
    loses_footing(&brute, 56.0);
    loses_footing(&scout, 71.0);
}

fn loses_footing(desc: &PlayerMovementDescriptor, deg: f32) {
    let world = ramp(deg, 0.0);
    let start = Vec3::Y * rest_over(desc, deg, 0.0);
    let mut component = PlayerMovementComponent::from_descriptor(desc);
    let mut position = start;
    for _ in 0..60 {
        position = step_clear(&mut component, &world, &push(Vec3::X, true), position, "");
    }
    assert!(!component.is_grounded(), "{deg} degrees is no floor");
    assert!(position.y < start.y - 2.0, "{deg} degrees: slides off");
}

#[test]
fn one_point_authors_a_single_limit() {
    let desc = with_slopes(curve(45.0, &[(0.0, 1.0)]));
    let run = desc.ground.speed.run;
    for yaw in HEADINGS_DEG {
        for deg in [44.0, 45.0] {
            let climb = settled(&desc, deg, yaw, push(uphill(yaw), true), untouched).length();
            assert!((climb - run).abs() < 0.06, "{deg} degrees: {climb} m/s");
        }
    }
    loses_footing(&desc, 46.0);
}

#[test]
fn a_curve_can_start_from_level_ground() {
    let slopes = curve(0.0, &[(0.0, 1.0), (45.0, 0.6), (69.0, 0.0), (70.0, -0.1)]);
    let desc = with_slopes(slopes);
    let share = settled(&desc, 22.5, 27.0, push(uphill(27.0), true), untouched).length()
        / desc.ground.speed.run;
    assert!(
        (share - 0.8).abs() < 0.02,
        "{share} of a run at 22.5 degrees"
    );
}

// Scale and slip are about grip on a climb. What shoves the body is no climb.
#[test]
fn a_shove_and_a_wind_carry_a_pawn_up_a_face_it_cannot_climb() {
    let desc = runner();
    let volumes = EnvironmentVolumes::build(vec![push_box(
        Vec3::splat(-90.0),
        Vec3::splat(90.0),
        Vec3::X * 40.0,
    )]);
    let calm = EnvironmentView::level_only(-20.0);
    let wind = EnvironmentView::new(-20.0, &volumes, &[]);
    let reach = |world: &CollisionWorld, deg: f32, view: EnvironmentView<'_>, shove: Vec3| {
        let start = Vec3::Y * rest_over(&desc, deg, 0.0);
        let (mut component, start) = standing(&desc, world, start);
        component.knockback_velocity = shove;
        component.velocity += shove;
        let mut position = start;
        for _ in 0..60 {
            position =
                tick_with_immersion(&mut component, &idle_input(), world, view, DT, position).0;
        }
        position.x - start.x
    };
    let (flat, steep) = (ramp(0.0, 0.0), ramp(69.0, 0.0));
    for (what, view, shove) in [("shove", calm, Vec3::X * 12.0), ("wind", wind, Vec3::ZERO)] {
        let level = reach(&flat, 0.0, view, shove);
        let up = reach(&steep, 69.0, view, shove);
        assert!(level > 1.0, "{what}: {level} m on the flat");
        assert!((up - level).abs() < 0.05, "{what}: {up} m up, {level} flat");
    }
}
