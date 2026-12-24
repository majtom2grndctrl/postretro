// Enemies where a slope begins, ends or meets a wall, and thrown along one.
// See: context/lib/movement.md §2 (Slopes) · context/lib/entity_model.md §7

use glam::{Quat, Vec2, Vec3};

use super::{AgentCapsule, AgentClimb, AgentMotion, SlideResult, collide_and_slide_in_parts};
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionWorld, MovingBody, OVERLAP_TOLERANCE, SKIN_DISTANCE};
use crate::movement::overlap_tests::Geometry;
use postretro_collision::EnvironmentView;
use postretro_foundation::{GroundRef, SlopeParams};
use postretro_level_format::blocking_volumes::BlockedBodies;

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);
const STRIDES: [u32; 3] = [1, 4, 12];
const SPEED: f32 = 4.0;

/// A default enemy, 1.8 m tall.
struct Enemy {
    slopes: SlopeParams,
    at: SlideResult,
    knockback: Vec3,
}

impl Enemy {
    fn standing(position: Vec3) -> Self {
        Self {
            slopes: SlopeParams::default(),
            at: SlideResult {
                position,
                ground: GroundRef::World,
                velocity: Vec3::ZERO,
                overlap: None,
                walled_by_moving_mover: None,
                lost_to_slope: Vec3::ZERO,
                on_unclimbable: false,
            },
            knockback: Vec3::ZERO,
        }
    }

    fn capsule(&self) -> AgentCapsule {
        AgentCapsule {
            radius: 0.35,
            half_height: 0.55,
            step_height: 0.4,
            cos_footing: self.slopes.cos_footing(),
        }
    }

    fn step(&mut self, world: &CollisionWorld, steering: Vec3, stride: u32) {
        self.step_in_parts(world, steering, stride, stride);
    }

    fn step_in_parts(&mut self, world: &CollisionWorld, steering: Vec3, stride: u32, parts: u32) {
        let motion = AgentMotion {
            steering,
            thrown: self.knockback,
            climb: Some(AgentClimb {
                slopes: &self.slopes,
                walk_speed: SPEED,
            }),
            ..AgentMotion::default()
        };
        self.at = collide_and_slide_in_parts(
            &CombinedCollisionWorld::static_only(world, MovingBody::Npc),
            &self.capsule(),
            self.at.position,
            self.at.ground,
            &motion,
            self.at.velocity.y + self.knockback.y,
            &mut self.knockback,
            ENV,
            DT * stride as f32,
            parts,
        );
        assert!(self.at.overlap.is_none(), "embedded at {:?}", self.at);
    }
}

/// The centre of an enemy at rest on a slope of `deg` whose surface is at `y`.
fn rest_over(deg: f32, y: f32) -> f32 {
    y + 0.55 + (0.35 + SKIN_DISTANCE) / deg.to_radians().cos()
}

fn ramp(deg: f32) -> Geometry {
    let rise = 60.0 * deg.to_radians().tan();
    Geometry::default().slope((-60.0, 60.0), (-rise, rise))
}

// The upward part used to turn the sweep off the face, and the first contact
// then took most of the travel along the ground.
#[test]
fn a_shove_along_a_slope_goes_as_far_with_a_small_upward_part_as_without() {
    for deg in [20.0_f32, 35.0, 45.0] {
        let world = ramp(deg).build();
        for heading in [Vec3::X, Vec3::Z] {
            let travel = |lift: f32| {
                let mut enemy = Enemy::standing(Vec3::Y * rest_over(deg, 0.0));
                enemy.knockback = heading * 8.0 + Vec3::Y * lift;
                let start = enemy.at.position;
                for _ in 0..6 {
                    enemy.step(&world, Vec3::ZERO, 1);
                }
                (enemy.at.position - start).dot(heading)
            };
            let (level, lifted) = (travel(0.0), travel(0.5));
            assert!(
                (level - lifted).abs() < 0.1,
                "{deg} degrees along {heading}: {lifted} m, not {level}"
            );
        }
    }
}

#[test]
fn an_enemy_against_a_wall_skewed_across_a_face_climbs_no_faster_than_the_face_allows() {
    for deg in [60.0_f32, 65.0, 69.0] {
        let slope = deg.to_radians().tan();
        for skew in [10.0_f32, 25.0, 45.0] {
            let (sin, cos) = skew.to_radians().sin_cos();
            let along = Vec2::new(cos, sin) * 60.0;
            let world = ramp(deg)
                .wall(-along, along, (-200.0, 200.0), Vec3::new(sin, 0.0, -cos))
                .build();
            for stride in STRIDES {
                let start = Vec3::new(0.0, rest_over(deg, 0.0), -1.5);
                let mut enemy = Enemy::standing(start);
                let mut from = start;
                for _ in 0..(120 / stride) {
                    from = enemy.at.position;
                    enemy.step(&world, Vec3::Z * SPEED, stride);
                }
                let climbed = (enemy.at.position.y - from.y) / (DT * stride as f32);
                let honest = SPEED * enemy.slopes.speed_scale(deg).max(0.0) * slope;
                assert!(
                    climbed <= honest + 0.3,
                    "{deg} degrees, wall {skew} off, every {stride} ticks: \
                     {climbed} m/s up, {honest} by walking"
                );
            }
        }
    }
}

#[test]
fn an_enemy_thrown_over_a_curb_lands_no_higher_than_its_top() {
    for height in [0.08_f32, 0.15, 0.25, 0.39] {
        let world = Geometry::default()
            .floor((-60.0, 0.0), 0.0)
            .wall_x(0.0, (0.0, height), Vec3::NEG_X)
            .floor((0.0, 60.0), height)
            .build();
        for stride in STRIDES {
            for offset in 0..10 {
                let back = 0.6 + offset as f32 * 0.07;
                let start = Vec3::new(-back, rest_over(0.0, 0.0), 0.0);
                let mut enemy = Enemy::standing(start);
                enemy.knockback = Vec3::X * 32.0;
                for _ in 0..(12 / stride) {
                    enemy.step(&world, Vec3::ZERO, stride);
                    let over = enemy.at.position.y - rest_over(0.0, height);
                    assert!(
                        over < 0.05,
                        "{height} m curb from {back} m, every {stride} ticks: {over} m over it"
                    );
                }
            }
        }
    }
}

// A route may not start on a face the body gains nothing up, so the flag must go
// the step the body leaves the face.
#[test]
fn an_enemy_past_the_lip_of_an_unclimbable_face_no_longer_stands_on_it() {
    let deg = 69.5_f32;
    let run = 4.0 / deg.to_radians().tan();
    let world = Geometry::default()
        .slope((-run, 0.0), (-4.0, 0.0))
        .floor((0.0, 60.0), 0.0)
        .build();
    for stride in STRIDES {
        for offset in 0..10 {
            let x = -0.5 - offset as f32 * 0.025;
            let start = Vec3::new(x, rest_over(deg, x * deg.to_radians().tan()), 0.0);
            let mut enemy = Enemy::standing(start);
            enemy.step(&world, Vec3::ZERO, 1);
            assert!(enemy.at.on_unclimbable, "stands on the face first");
            enemy.at.position = start;
            enemy.knockback = Vec3::X * 8.0;
            for _ in 0..(12 / stride) {
                enemy.step(&world, Vec3::ZERO, stride);
                let at = enemy.at;
                assert!(
                    at.position.x < 0.02 || !at.ground.is_grounded() || !at.on_unclimbable,
                    "from {x} every {stride} ticks: at {}",
                    at.position
                );
            }
            assert!(enemy.at.position.x > 0.4, "thrown past the lip");
        }
    }
}

// The sweep meets the face with its foot, its centre still over the flat.
#[test]
fn a_sweep_onto_a_steep_face_takes_its_share_from_the_contact_on() {
    let deg = 69.0_f32;
    let turn = Quat::from_rotation_y(0.47);
    let rise = 60.0 * deg.to_radians().tan();
    let world = Geometry::default()
        .floor((-60.0, 0.0), 0.0)
        .slope((0.0, 60.0), (0.0, rise))
        .turned(0.47)
        .build();
    let up = turn * Vec3::X;
    let foot = 0.37 * (deg.to_radians() / 2.0).tan();
    // One swept part, long enough to run well up the face.
    for gap in [0.02, 0.05, 0.1] {
        let start = up * -(foot + gap) + Vec3::Y * rest_over(0.0, 0.0);
        let mut enemy = Enemy::standing(start);
        enemy.step_in_parts(&world, up * SPEED, 4, 1);
        let past = (enemy.at.position - start).dot(up) - gap;
        assert!(
            past < 0.03,
            "met the face {gap} m on, then ran {past} m up it"
        );
    }
}

#[test]
fn a_volume_across_a_steep_ramp_holds_an_enemy_going_up_and_down_it() {
    for deg in [40.0_f32, 55.0, 62.0] {
        for way in [Vec3::X, Vec3::NEG_X] {
            let high = deg.to_radians().tan() + 12.0;
            let near = if way.x > 0.0 { 1.0 } else { -1.05 };
            for (blocks, holds) in [
                (BlockedBodies::EVERYONE, true),
                (BlockedBodies::NPCS, true),
                (BlockedBodies::PLAYERS, false),
            ] {
                let world = ramp(deg)
                    .build()
                    .with_blocking_volumes_for_test(&[volume_box(
                        blocks,
                        Vec3::new(near, -high, -40.0),
                        Vec3::new(near + 0.05, high, 40.0),
                    )]);
                for stride in STRIDES {
                    for thrown in [Vec3::ZERO, way * 12.0] {
                        let mut enemy = Enemy::standing(Vec3::Y * rest_over(deg, 0.0));
                        enemy.knockback = thrown;
                        for _ in 0..120 / stride {
                            enemy.step(&world, way * SPEED, stride);
                        }
                        let reach = enemy.at.position.dot(way) + 0.35;
                        let what = format!(
                            "{deg} degrees toward {way}, {blocks:?}, {stride}-tick steps, thrown {thrown}: {reach}"
                        );
                        if holds {
                            assert!((0.85..=1.0 + OVERLAP_TOLERANCE).contains(&reach), "{what}");
                        } else {
                            assert!(reach > 1.5, "{what}");
                        }
                    }
                }
            }
        }
    }
}
