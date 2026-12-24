// Enemies past their climb angle: slowed, held, slipping and sliding by their own
// slopes, stepped every tick and dormant.
// See: context/lib/movement.md §2 (Slopes)

use std::sync::Arc;

use glam::{Quat, Vec3};
use postretro_entities::Transform;
use postretro_foundation::{GroundRef, SlopeFalloffPoint, SlopeParams};

use super::mover_contact_tests::{DT, ENV, HEIGHT, MOVER, RADIUS, SPEED, agent, position, spawn};
use super::slope_tests::{HEADINGS_DEG, STRIDES, drive, horizontal, lame, strip};
use super::*;
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider, MoverPose, MoverPoseSource};
use crate::collision::{CollisionWorld, SKIN_DISTANCE};

/// One long face of `deg` through the origin, rising along `uphill`.
struct FaceCourse {
    world: CollisionWorld,
    deg: f32,
    uphill: Vec3,
}

/// Which way an agent wants to go on a face.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wants {
    Up,
    Down,
    /// Its path is walked and it has arrived.
    Arrived,
    Nothing,
}

impl FaceCourse {
    fn new(deg: f32, yaw: f32) -> Self {
        let rise = 40.0 * deg.to_radians().tan();
        Self {
            world: strip(&[(-40.0, -rise), (40.0, rise)], yaw),
            deg,
            uphill: Quat::from_rotation_y(yaw.to_radians()) * Vec3::X,
        }
    }

    fn rest_over(&self, along: f32) -> Vec3 {
        let face = self.deg.to_radians();
        let above = HEIGHT / 2.0 - RADIUS + (RADIUS + SKIN_DISTANCE) / face.cos();
        self.uphill * along + Vec3::Y * (along * face.tan() + above)
    }

    /// Climbing speed, m/s, over the last of `ticks`, and whether the agent was
    /// ever off its feet. Negative goes downhill. Stuck recovery never runs.
    fn climb(
        &self,
        slopes: &SlopeParams,
        wants: Wants,
        activity_speed: f32,
        stride: u32,
        ticks: u32,
    ) -> (f32, bool) {
        let mut registry = EntityRegistry::new();
        let goal = match wants {
            Wants::Up => Some(self.rest_over(30.0)),
            Wants::Down => Some(self.rest_over(-30.0)),
            Wants::Arrived => Some(self.rest_over(0.0)),
            Wants::Nothing => None,
        };
        let id = spawn(&mut registry, self.rest_over(0.0), goal);
        let mut climber = agent(&registry, id).clone();
        climber.slopes = Arc::new(slopes.clone());
        climber.activity_speed = activity_speed;
        climber.arrived = wants == Wants::Arrived;
        climber.ground = GroundRef::World;
        registry.set_component(id, climber).unwrap();
        let (mut last, mut airborne) = (0.0, false);
        let label = format!("{} degrees, {wants:?}, every {stride} ticks", self.deg);
        drive(
            &mut registry,
            &self.world,
            id,
            stride,
            ticks,
            |_, from, to, agent| {
                last = (to - from).dot(self.uphill) / (stride as f32 * DT);
                airborne |= !agent.ground.is_grounded();
                if agent.ground.is_grounded() {
                    assert_eq!(agent.stuck_ticks, 0, "{label}: read as stuck");
                    assert_eq!(agent.unstick_window_remaining, 0, "{label}: recovering");
                }
            },
        );
        (last, airborne)
    }
}

#[test]
fn a_default_enemy_slows_holds_and_slips_by_the_slope_it_climbs() {
    let slopes = SlopeParams::default();
    for (deg, share) in [(60.0, 9.0 / 19.0), (69.0, 0.0), (69.5, -0.05), (70.0, -0.1)] {
        for yaw in HEADINGS_DEG {
            let course = FaceCourse::new(deg, yaw);
            for stride in STRIDES {
                let (held, airborne) = course.climb(&slopes, Wants::Up, 1.0, stride, 120);
                let label = format!("{deg} degrees, heading {yaw}, every {stride} ticks");
                assert!(!airborne, "{label}: lost its footing");
                assert!(
                    (held - SPEED * share).abs() < 0.05,
                    "{label}: {held} m/s, not {}",
                    SPEED * share
                );
            }
        }
    }
}

#[test]
fn a_default_enemy_loses_its_footing_past_seventy_degrees() {
    for yaw in HEADINGS_DEG {
        let course = FaceCourse::new(71.0, yaw);
        for stride in STRIDES {
            for wants in [Wants::Up, Wants::Nothing] {
                let slopes = SlopeParams::default();
                let (held, airborne) = course.climb(&slopes, wants, 1.0, stride, 60);
                let label = format!("heading {yaw}, every {stride} ticks, {wants:?}");
                assert!(airborne, "{label}: stayed on its feet");
                assert!(held < -0.3, "{label}: slides at {held} m/s");
            }
        }
    }
}

#[test]
fn an_enemy_slips_at_a_share_of_its_own_speed_whatever_it_is_doing() {
    let course = FaceCourse::new(69.5, 27.0);
    for wants in [Wants::Up, Wants::Arrived, Wants::Nothing] {
        for activity_speed in [0.25, 1.0] {
            for stride in STRIDES {
                let (held, airborne) = course.climb(
                    &SlopeParams::default(),
                    wants,
                    activity_speed,
                    stride,
                    if wants == Wants::Arrived { 30 } else { 120 },
                );
                let label = format!("{wants:?} at {activity_speed}, every {stride} ticks");
                assert!(!airborne, "{label}: lost its footing");
                assert!(
                    (held + 0.05 * SPEED).abs() < 0.02,
                    "{label}: slips at {held} m/s"
                );
            }
        }
    }
    let (down, _) = course.climb(&SlopeParams::default(), Wants::Down, 1.0, 1, 90);
    assert!(
        (down + SPEED).abs() < 0.05,
        "walks down at full speed, {down}"
    );
}

/// Full speed to `climb_angle`, and the points given past it.
fn slopes(climb_angle: f32, falloff: &[(f32, f32)]) -> SlopeParams {
    let falloff = falloff
        .iter()
        .map(|&(degrees_past, speed_scale)| SlopeFalloffPoint {
            degrees_past,
            speed_scale,
        })
        .collect();
    SlopeParams::validated(Some(climb_angle), Some(falloff)).expect("valid slopes")
}

#[test]
fn authored_slopes_decide_what_an_enemy_climbs() {
    let cliff = slopes(45.0, &[(0.0, 1.0)]);
    let curve = slopes(0.0, &[(0.0, 1.0), (45.0, 0.6), (69.0, 0.0), (70.0, -0.1)]);
    // The share of full speed kept, or `None` where footing is lost.
    for (who, slopes, deg, share) in [
        ("brute", lame(), 35.0, Some(1.0)),
        ("brute", lame(), 54.0, Some(0.0)),
        ("brute", lame(), 56.0, None),
        ("cliff", cliff.clone(), 44.0, Some(1.0)),
        ("cliff", cliff.clone(), 45.0, Some(1.0)),
        ("cliff", cliff, 46.0, None),
        ("curve", curve, 22.5, Some(0.8)),
    ] {
        for yaw in HEADINGS_DEG {
            let (held, airborne) = FaceCourse::new(deg, yaw).climb(&slopes, Wants::Up, 1.0, 1, 90);
            let label = format!("{who} on {deg} degrees, heading {yaw}: {held} m/s");
            match share {
                Some(share) => {
                    assert!(!airborne, "{label}: lost its footing");
                    assert!((held - SPEED * share).abs() < 0.05, "{label}");
                }
                None => assert!(airborne && held < -0.3, "{label}"),
            }
        }
    }
}

#[test]
fn enemies_on_one_course_each_climb_by_their_own_slopes() {
    let course = FaceCourse::new(54.0, 27.0);
    let across = course.uphill.cross(Vec3::Y);
    let mut registry = EntityRegistry::new();
    let mut climber = |slopes: SlopeParams, side: f32| {
        let at = |along: f32| course.rest_over(along) + across * side;
        let id = spawn(&mut registry, at(0.0), Some(at(30.0)));
        let mut climber = agent(&registry, id).clone();
        climber.slopes = Arc::new(slopes);
        registry.set_component(id, climber).unwrap();
        id
    };
    let brute = climber(lame(), -5.0);
    let grunt = climber(SlopeParams::default(), 5.0);
    drive(&mut registry, &course.world, brute, 1, 120, |_, _, _, _| {});
    let climbed = |id| position(&registry, id).dot(course.uphill);
    assert!(climbed(brute).abs() < 0.05, "the brute, {}", climbed(brute));
    assert!(climbed(grunt) > 5.0, "the grunt, {}", climbed(grunt));
}

// A long step reads the slope in each of its parts: from the flat it slows where
// the face begins, not at its next step.
#[test]
fn a_dormant_enemy_slows_within_the_step_that_meets_the_slope() {
    let rise = 60.0 * 69.0_f32.to_radians().tan();
    let world = strip(&[(-40.0, 0.0), (0.0, 0.0), (60.0, rise)], 0.0);
    let flat = HEIGHT / 2.0 + SKIN_DISTANCE;
    let reach = |stride: u32| {
        let mut registry = EntityRegistry::new();
        let id = spawn(
            &mut registry,
            Vec3::new(-7.0, flat, 0.0),
            Some(Vec3::new(30.0, flat, 0.0)),
        );
        drive(&mut registry, &world, id, stride, 240, |_, _, _, _| {});
        position(&registry, id).x
    };
    let every_tick = reach(1);
    for stride in STRIDES {
        let at = reach(stride);
        assert!(
            (at - every_tick).abs() < RADIUS,
            "every {stride} ticks: ends at {at}, not {every_tick}"
        );
    }
}

/// A ramp of `deg` on a deck drifting level at `DRIFT`, `tick` ticks in.
struct CarriedFace(MoverPose);

const DRIFT: Vec3 = Vec3::new(0.6, 0.0, 0.9);

impl CarriedFace {
    fn at(tick: u32) -> Self {
        Self(MoverPose {
            transform: Transform {
                position: DRIFT * DT * tick as f32,
                ..Transform::default()
            },
            linear_velocity: DRIFT,
            tick_delta: DRIFT * DT,
            angular_velocity: Vec3::ZERO,
            tick_rotation_delta: Quat::IDENTITY,
            carry_yaw: false,
            tick_dt: DT,
        })
    }
}

impl MoverPoseSource for CarriedFace {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        (mover_id == MOVER).then_some(self.0)
    }
}

/// Where an agent ends over the deck after `ticks` on a drifting 60° or gentler
/// face, stepping every `stride` ticks.
fn ride_a_face(deg: f32, climbs: bool, stride: u32, ticks: u32) -> Vec3 {
    let rise = 40.0 * deg.to_radians().tan();
    let corners = [
        Vec3::new(-40.0, -rise, -40.0),
        Vec3::new(40.0, rise, -40.0),
        Vec3::new(40.0, rise, 40.0),
        Vec3::new(-40.0, -rise, 40.0),
    ];
    let movers = [
        MoverCollider::from_local_triangles(MOVER, &corners, &[[0, 2, 1], [0, 3, 2]])
            .expect("a ramp deck"),
    ];
    let nothing = CollisionWorld::new();
    let rest = FaceCourse::new(deg, 0.0).rest_over(0.0);
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, rest, climbs.then_some(rest + Vec3::X * 35.0));
    let mut rider = agent(&registry, id).clone();
    rider.ground = GroundRef::Mover(MOVER);
    registry.set_component(id, rider).unwrap();
    for tick in 1..=ticks {
        let poses = CarriedFace::at(tick);
        let collision = CombinedCollisionWorld::new(&nothing, &movers, &poses);
        let schedule = |_| {
            if tick.is_multiple_of(stride) {
                AgentStep::Ticks(stride)
            } else {
                AgentStep::CarryOnly
            }
        };
        let steps = AgentSteps::scheduled(&schedule);
        tick_with_steps(&mut registry, &collision, None, steps, ENV, DT);
        let over_deck = position(&registry, id) - poses.0.transform.position;
        assert_eq!(
            agent(&registry, id).ground,
            GroundRef::Mover(MOVER),
            "{deg} degrees: let go at tick {tick}"
        );
        if !climbs {
            assert!(
                over_deck.distance(rest) < 0.02,
                "{deg} degrees: left behind at tick {tick}, {over_deck}"
            );
        }
    }
    position(&registry, id) - CarriedFace::at(ticks).0.transform.position
}

#[test]
fn an_enemy_climbs_a_ramp_a_mover_carries_as_a_static_one() {
    for (deg, share) in [(30.0, 1.0), (60.0, 9.0 / 19.0)] {
        let ticks = 120;
        let early = ride_a_face(deg, true, 1, ticks / 2);
        let late = ride_a_face(deg, true, 1, ticks);
        let held = horizontal(late - early).length() / (DT * (ticks / 2) as f32);
        assert!(
            (held - SPEED * share).abs() < 0.05,
            "{deg} degrees: {held} m/s over the deck"
        );
    }
}

#[test]
fn an_enemy_at_rest_on_a_carried_steep_face_rides_between_its_steps() {
    ride_a_face(60.0, false, 30, 90);
}

// O9, without a route: whatever threw it there, a face past its footing or its
// grip lets go of it.
#[test]
fn an_enemy_knocked_onto_a_face_it_cannot_climb_comes_off_it() {
    for deg in [70.0_f32, 72.0] {
        let rise = 60.0 * deg.to_radians().tan();
        let world = strip(&[(-40.0, 0.0), (0.0, 0.0), (60.0, rise)], 0.0);
        for stride in STRIDES {
            let mut registry = EntityRegistry::new();
            let start = Vec3::new(-0.6, HEIGHT / 2.0 + SKIN_DISTANCE, 0.0);
            let id = spawn(&mut registry, start, None);
            let mut thrown = agent(&registry, id).clone();
            thrown.knockback_velocity = Vec3::new(8.0, 6.0, 0.0);
            thrown.velocity = thrown.knockback_velocity;
            registry.set_component(id, thrown).unwrap();
            let mut highest = f32::MIN;
            drive(&mut registry, &world, id, stride, 900, |_, _, to, _| {
                highest = highest.max(to.y);
            });
            let end = position(&registry, id);
            let label = format!("{deg} degrees, every {stride} ticks: ends at {end}");
            assert!(highest > start.y + 0.5, "{label}, never thrown up it");
            assert!((end.y - start.y).abs() < 0.05, "{label}");
        }
    }
}
