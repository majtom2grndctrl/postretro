// Jumps off ramps and landings onto them.
// See: context/lib/movement.md §2

use glam::Vec3;

use postretro_foundation::{
    ForgivenessParams, MovementStateKind, PlayerMovementComponent, PlayerMovementDescriptor,
    SlideParams,
};

use super::environment_tests::idle_input;
use super::overlap_tests::{Geometry, step_clear};
use super::slope_tests::{
    DT, ENV, HEADINGS_DEG, crouching, push, ramp, ramp_between_floors, rest_over, runner, speed,
    standing, uphill,
};
use super::{MovementInput, tick};
use crate::collision::CollisionWorld;

/// How a pawn moves up to its jump.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Approach {
    Walk,
    Run,
    CrouchWalk,
    Slide,
}

/// How far a jump lifts the feet, and its ticks off the ground: none when the
/// pawn climbs the ramp faster than the jump leaves it.
#[derive(Clone, Copy, Debug)]
struct Arc {
    rise: f32,
    airborne: u32,
}

/// Jump on one tick, then hold `input` without its crouch until the pawn lands.
/// Crouching in the air would lift the feet by itself.
fn jump(
    component: &mut PlayerMovementComponent,
    world: &CollisionWorld,
    position: Vec3,
    input: &MovementInput,
) -> Arc {
    let feet = |component: &PlayerMovementComponent, at: Vec3| at.y - component.capsule.half_height;
    let from = feet(component, position);
    let mut input = MovementInput {
        jump_pressed: true,
        ..input.clone()
    };
    let mut at = step_clear(component, world, &input, position, "launch");
    input.jump_pressed = false;
    input.crouch_intent = false;
    let mut arc = Arc {
        rise: 0.0,
        airborne: 0,
    };
    while !component.is_grounded() {
        arc.rise = arc.rise.max(feet(component, at) - from);
        arc.airborne += 1;
        assert!(arc.airborne < 400, "the jump lands");
        at = step_clear(component, world, &input, at, "in the air");
    }
    arc
}

/// Jump along `dir` from an endless ramp of `deg` rising along +X.
fn jump_from(desc: &PlayerMovementDescriptor, deg: f32, dir: Vec3, approach: Approach) -> Arc {
    let world = ramp(deg, 0.0);
    let start = Vec3::Y * rest_over(desc, deg, 0.0);
    let (mut component, mut position) = standing(desc, &world, start);
    let mut input = push(dir, matches!(approach, Approach::Run | Approach::Slide));
    input.crouch_intent = approach == Approach::CrouchWalk;
    for _ in 0..40 {
        position = step_clear(&mut component, &world, &input, position, "approach");
    }
    if approach == Approach::Slide {
        input.crouch_intent = true;
        for _ in 0..2 {
            position = step_clear(&mut component, &world, &input, position, "slide");
        }
        assert_eq!(component.movement_state.kind(), MovementStateKind::Slide);
    }
    jump(&mut component, &world, position, &input)
}

/// The rise of an unobstructed launch at `velocity`, stepped as the tick steps.
fn free_rise(velocity: f32) -> f32 {
    let (mut velocity, mut rise) = (velocity, 0.0);
    while velocity > 0.0 {
        rise += velocity * DT;
        velocity -= 20.0 * DT;
    }
    rise
}

fn sliding(desc: &mut PlayerMovementDescriptor) {
    crouching(desc);
    desc.slide = Some(SlideParams {
        min_speed: 5.0,
        slide_drag: 0.0,
        slope_assist: 1.0,
        steer_rate: 180.0,
        entry_boost: 1.5,
        min_duration_ms: 250.0,
    });
}

#[test]
fn a_flat_jump_rises_as_its_jump_velocity_alone_does_whatever_the_climb_cap() {
    for cap in [0.0, 6.86, 30.0] {
        let mut desc = runner();
        sliding(&mut desc);
        desc.air.climb_jump_cap = cap;
        for approach in [Approach::Run, Approach::Slide] {
            let arc = jump_from(&desc, 0.0, Vec3::X, approach);
            let expected = free_rise(desc.air.jump_velocity);
            assert!(
                (arc.rise - expected).abs() < 1.0e-3,
                "{approach:?}, cap {cap}: {arc:?}, expected {expected}"
            );
        }
    }
}

#[test]
fn an_uphill_jump_outrises_the_flat_one_from_every_gait() {
    let mut desc = runner();
    sliding(&mut desc);
    let mut uncapped = desc.clone();
    uncapped.air.climb_jump_cap = 0.0;
    for approach in [Approach::Run, Approach::CrouchWalk, Approach::Slide] {
        let flat = jump_from(&desc, 0.0, Vec3::X, approach);
        let up = jump_from(&desc, 30.0, Vec3::X, approach);
        let without = jump_from(&uncapped, 30.0, Vec3::X, approach);
        assert!(
            up.rise > flat.rise + 0.2,
            "{approach:?}: {up:?} over {flat:?}"
        );
        assert!(
            up.airborne > without.airborne,
            "{approach:?}: {up:?}, without the climb {without:?}"
        );
    }
}

#[test]
fn the_climb_cap_bounds_every_uphill_jump() {
    let desc = runner();
    let limit = free_rise(desc.air.jump_velocity + desc.air.climb_jump_cap);
    let mut highest = 0.0_f32;
    for deg in [30.0, 40.0, 50.0] {
        for approach in [Approach::Walk, Approach::Run] {
            let up = jump_from(&desc, deg, Vec3::X, approach);
            assert!(up.airborne > 0, "{approach:?} up {deg} degrees leaves it");
            assert!(
                up.rise <= limit + 1.0e-3,
                "{approach:?} up {deg} degrees: {up:?} over {limit}"
            );
            highest = highest.max(up.rise);
        }
    }
    assert!(highest > limit - 0.4, "some jump nears {limit}, {highest}");
}

#[test]
fn a_downhill_or_sideways_jump_launches_as_on_flat_ground() {
    let desc = runner();
    for deg in [30.0, 50.0] {
        for dir in [Vec3::NEG_X, Vec3::Z] {
            let arc = jump_from(&desc, deg, dir, Approach::Run);
            let expected = free_rise(desc.air.jump_velocity);
            assert!(
                (arc.rise - expected).abs() < 1.0e-3,
                "{deg} degrees along {dir}: {arc:?}, expected {expected}"
            );
        }
    }
}

// O6: landing took the horizontal speed a level floor would have left alone.
#[test]
fn a_landing_on_a_rising_ramp_keeps_the_speed_it_came_in_with() {
    let desc = runner();
    let run = desc.ground.speed.run;
    for deg in [30.0, 50.0] {
        for yaw in HEADINGS_DEG {
            let world = ramp_between_floors(deg, 40.0, yaw);
            let up = uphill(yaw);
            let input = push(up, true);
            // A jump off the flat before the foot, and drops over the ramp.
            for (before_foot, above) in [(1.0, 0.0), (1.7, 0.0), (0.0, 1.0), (-2.0, 2.3)] {
                let label = format!("{deg} degrees, heading {yaw}, {before_foot} m, up {above} m");
                let surface = (-before_foot * deg.to_radians().tan()).max(0.0);
                let ground = rest_over(&desc, if before_foot < 0.0 { deg } else { 0.0 }, surface);
                let mut position = up * -before_foot + Vec3::Y * (ground + above + 0.01);
                let mut component = PlayerMovementComponent::from_descriptor(&desc);
                component.velocity = up * run;
                if above == 0.0 {
                    component.velocity.y = desc.air.jump_velocity;
                }
                let mut landed = false;
                for tick in 0..90 {
                    let from = position;
                    position = step_clear(&mut component, &world, &input, from, &label);
                    landed |= component.is_grounded();
                    let moved = speed(from, position);
                    assert!(moved > run * 0.995, "{label}: {moved} m/s at tick {tick}");
                    let stored = component.velocity.with_y(0.0).length();
                    assert!(
                        stored > run * 0.995,
                        "{label}: {stored} m/s kept at tick {tick}"
                    );
                }
                assert!(landed, "{label}: landed");
                assert!(position.dot(up) > 4.0, "{label}: on the ramp");
            }
        }
    }
}

#[test]
fn a_straight_drop_onto_a_ramp_gains_no_horizontal_speed() {
    let desc = runner();
    for yaw in HEADINGS_DEG {
        let world = ramp(45.0, yaw);
        let start = Vec3::Y * (rest_over(&desc, 45.0, 0.0) + 3.0);
        let mut component = PlayerMovementComponent::from_descriptor(&desc);
        let mut position = start;
        for _ in 0..90 {
            position = step_clear(&mut component, &world, &idle_input(), position, "drop");
            assert!(component.velocity.with_y(0.0).length() < 1.0e-3);
        }
        assert!(component.is_grounded(), "heading {yaw}: landed");
        assert!(
            (position - start).with_y(0.0).length() < 1.0e-2,
            "heading {yaw}: drifted to {position}"
        );
    }
}

/// The vertical velocity a jump press leaves, on the tick it fires.
fn launch(
    component: &mut PlayerMovementComponent,
    world: &CollisionWorld,
    input: &MovementInput,
    position: Vec3,
) -> f32 {
    let pressed = MovementInput {
        jump_pressed: true,
        ..input.clone()
    };
    let (_, events) = tick(component, &pressed, world, ENV, DT, position);
    assert!(events.jumped, "the press jumps");
    component.velocity.y
}

#[test]
fn coyote_and_air_jumps_add_no_climb() {
    let mut desc = runner();
    desc.forgiveness = Some(ForgivenessParams {
        coyote_ms: 120.0,
        jump_buffer_ms: 0.0,
    });
    let input = push(Vec3::X, true);
    // A ramp that ends in the air.
    let rise = 10.0 * 40.0_f32.to_radians().tan();
    let edge = Geometry::default()
        .slope((-10.0, 0.0), (0.0, rise))
        .floor((-60.0, 60.0), -20.0)
        .build();
    let surface = 6.0 * 40.0_f32.to_radians().tan();
    let start = Vec3::new(-4.0, rest_over(&desc, 40.0, surface), 0.0);
    let (mut component, mut position) = standing(&desc, &edge, start);
    while component.is_grounded() {
        position = step_clear(&mut component, &edge, &input, position, "to the edge");
        assert!(position.x < 2.0, "the pawn runs off the edge");
    }
    let coyote = launch(&mut component, &edge, &input, position);
    assert_eq!(coyote, desc.air.jump_velocity, "coyote jump");

    desc.forgiveness = None;
    desc.air.jumps = 1;
    desc.air.jump_ceiling = 100.0;
    let world = ramp(40.0, 0.0);
    let mut component = PlayerMovementComponent::from_descriptor(&desc);
    component.air_jumps_remaining = 1;
    component.velocity = Vec3::X * desc.ground.speed.run;
    let over = Vec3::Y * (rest_over(&desc, 40.0, 0.0) + 0.5);
    let air = launch(&mut component, &world, &input, over);
    assert_eq!(air, desc.air.jump_velocity, "air jump");
}

#[test]
fn a_buffered_jump_landing_on_a_ramp_takes_its_climb() {
    let mut desc = runner();
    desc.forgiveness = Some(ForgivenessParams {
        coyote_ms: 0.0,
        jump_buffer_ms: 400.0,
    });
    let world = ramp(30.0, 0.0);
    let input = push(Vec3::X, true);
    let mut component = PlayerMovementComponent::from_descriptor(&desc);
    component.jump_spent = true;
    component.velocity = Vec3::X * desc.ground.speed.run;
    let mut position = Vec3::Y * (rest_over(&desc, 30.0, 0.0) + 0.4);
    for elapsed in 0..30 {
        let pressed = MovementInput {
            jump_pressed: elapsed == 0,
            ..input.clone()
        };
        let (at, events) = tick(&mut component, &pressed, &world, ENV, DT, position);
        position = at;
        if events.jumped {
            let climb = desc.ground.speed.run * 30.0_f32.to_radians().tan();
            let expected = desc.air.jump_velocity + climb;
            assert!(
                (component.velocity.y - expected).abs() < 0.1,
                "launched at {}, expected {expected}",
                component.velocity.y
            );
            return;
        }
    }
    panic!("the buffered jump never fired");
}
