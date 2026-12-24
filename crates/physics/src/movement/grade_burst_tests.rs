// Dashes and slides on faces past the climb angle: no higher than a run.
// See: context/lib/movement.md §2

use glam::Vec3;

use postretro_foundation::{MovementStateKind, PlayerMovementDescriptor, SlideParams};

use super::MovementInput;
use super::environment_tests::idle_input;
use super::overlap_tests::step_clear;
use super::slope_tests::{
    DT, HEADINGS_DEG, crouching, dashing, push, ramp, ramp_between_floors, rest_over, runner,
    speed, standing, uphill,
};

/// Half a second.
const WINDOW: usize = 30;
const RAMP_RISE: f32 = 40.0;

fn burster() -> PlayerMovementDescriptor {
    let mut desc = runner();
    crouching(&mut desc);
    dashing(&mut desc);
    desc.slide = Some(SlideParams {
        min_speed: 8.0,
        slide_drag: 6.0,
        slope_assist: 1.0,
        steer_rate: 180.0,
        entry_boost: 1.5,
        min_duration_ms: 250.0,
    });
    desc
}

/// The highest a pawn rises in the half second after `began`, and its fastest
/// tick in it, from `start` on a run of `input` by tick.
fn climbs(
    desc: &PlayerMovementDescriptor,
    deg: f32,
    yaw: f32,
    start: Vec3,
    began: impl Fn(Vec3, usize) -> bool,
    input: impl Fn(Vec3, usize) -> MovementInput,
) -> (f32, f32) {
    let label = format!("{deg} degrees, heading {yaw}");
    let world = ramp_between_floors(deg, RAMP_RISE, yaw);
    let (mut component, mut position) = standing(desc, &world, start);
    let mut window: Option<(f32, usize)> = None;
    let (mut highest, mut fastest) = (0.0_f32, 0.0_f32);
    for tick in 0..600 {
        let from = position;
        position = step_clear(&mut component, &world, &input(from, tick), from, &label);
        if window.is_none() && began(position, tick) {
            window = Some((from.y, tick));
        }
        if let Some((base, at)) = window {
            highest = highest.max(position.y - base);
            fastest = fastest.max(speed(from, position));
            if tick - at >= WINDOW {
                return (highest, fastest);
            }
        }
    }
    panic!("{label}: the pawn never met the face");
}

// O1: a dash that starts airborne meets the face mid-tick, and is held from the
// first tick that starts on it.
#[test]
fn a_burst_climbs_no_higher_than_a_running_start() {
    let desc = burster();
    for deg in [55.0_f32, 60.0, 69.0] {
        let slope = deg.to_radians().tan();
        for yaw in HEADINGS_DEG {
            let up = uphill(yaw);
            let run = push(up, true);
            let on_flat = -up * 8.0 + Vec3::Y * rest_over(&desc, 0.0, 0.0);
            let on_face = up * 2.0 + Vec3::Y * rest_over(&desc, deg, 2.0 * slope);
            // The capsule meets the face before its centre is over it.
            let met = |at: Vec3, _: usize| at.dot(up) > -desc.capsule.radius - 0.05;
            let dash_near = |at: Vec3| at.dot(up) > -4.0;
            let (limit, _) = climbs(&desc, deg, yaw, on_flat, met, |_, _| run.clone());
            let dash = |pressed: bool| MovementInput {
                dash_pressed: pressed,
                ..push(up, true)
            };
            let at_once = |_: Vec3, tick: usize| tick == 0;
            let cases = [
                (
                    "a dash on the face",
                    climbs(&desc, deg, yaw, on_face, at_once, |_, tick| dash(tick == 0)),
                ),
                (
                    "a dash in from the flat",
                    climbs(&desc, deg, yaw, on_flat, met, |at, _| dash(dash_near(at))),
                ),
                (
                    "a dash in from the air",
                    climbs(&desc, deg, yaw, on_flat, met, |at, _| MovementInput {
                        jump_pressed: (-5.5..-4.5).contains(&at.dot(up)),
                        ..dash(dash_near(at))
                    }),
                ),
                (
                    "a jump and a dash together",
                    climbs(&desc, deg, yaw, on_face, at_once, |_, tick| MovementInput {
                        jump_pressed: tick == 0,
                        ..dash(tick == 0)
                    }),
                ),
                (
                    "a slide in",
                    climbs(&desc, deg, yaw, on_flat, met, |at, _| MovementInput {
                        crouch_intent: at.dot(up) > -2.0,
                        ..push(up, true)
                    }),
                ),
            ];
            for (what, (rise, fastest)) in cases {
                let allowed = limit + 2.0 * fastest * DT * slope;
                assert!(
                    rise <= allowed,
                    "{what}, {deg} degrees, heading {yaw}: {rise} m, a run {limit} m, \
                     allowed {allowed} m"
                );
                assert!(rise < RAMP_RISE - 1.0, "{what}: reached the top");
            }
        }
    }
}

#[test]
fn a_dash_across_or_down_a_steep_face_covers_the_ground_it_does_on_the_flat() {
    let desc = burster();
    let reach = |deg: f32, dir: Vec3| {
        let world = ramp(deg, 0.0);
        let (mut component, start) = standing(&desc, &world, Vec3::Y * rest_over(&desc, deg, 0.0));
        let mut position = start;
        for tick in 0..45 {
            let input = if tick == 0 {
                MovementInput {
                    dash_pressed: true,
                    ..push(dir, true)
                }
            } else {
                idle_input()
            };
            position = step_clear(&mut component, &world, &input, position, "dash");
        }
        (position - start).dot(dir)
    };
    let flat = reach(0.0, Vec3::X);
    for dir in [Vec3::NEG_X, Vec3::Z] {
        let steep = reach(60.0, dir);
        assert!(
            (steep - flat).abs() < 0.05,
            "towards {dir}: {steep} m, flat {flat} m"
        );
    }
}

// O7: at a scale of zero the pawn stands between dashes.
#[test]
fn repeated_dashes_gain_no_more_than_the_first() {
    let desc = burster();
    let deg = 69.0;
    for yaw in HEADINGS_DEG {
        let world = ramp(deg, yaw);
        let start = Vec3::Y * rest_over(&desc, deg, 0.0);
        let (mut component, mut position) = standing(&desc, &world, start);
        let mut gains = Vec::new();
        for _ in 0..5 {
            let from = position.y;
            for tick in 0..40 {
                let input = MovementInput {
                    dash_pressed: tick == 0,
                    ..push(uphill(yaw), true)
                };
                position = step_clear(&mut component, &world, &input, position, "dashes");
                if tick == 0 {
                    assert_eq!(component.movement_state.kind(), MovementStateKind::Dash);
                }
            }
            gains.push(position.y - from);
        }
        assert!(gains[0] > 0.5, "heading {yaw}: the dash climbs, {gains:?}");
        assert!(
            gains.iter().all(|gain| *gain <= gains[0] + 0.01),
            "heading {yaw}: {gains:?}"
        );
    }
}
