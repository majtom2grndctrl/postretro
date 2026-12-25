// Enemies on ramps through the steering tick, stepped every tick and dormant.
// See: context/lib/movement.md §2

use std::sync::Arc;

use glam::{Quat, Vec3};
use postretro_foundation::{KnockbackResponse, SlopeParams};

use super::mover_contact_tests::{DT, ENV, HEIGHT, RADIUS, SPEED, agent, position, rest_y, spawn};
use super::*;
use crate::collision::CollisionWorld;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{MovingBody, SKIN_DISTANCE};
use crate::nav::slope_course::lame;

/// Quarter turns and headings between them, so no result leans on an axis.
pub(super) const HEADINGS_DEG: [f32; 5] = [0.0, 27.0, 90.0, 135.0, 211.0];

/// Every tick, a mid tier, and a dormant step of half a second.
pub(super) const STRIDES: [u32; 3] = [1, 6, 30];

/// A strip of floor along +X through `profile`'s `(x, y)` corners, turned by
/// `yaw`.
pub(super) fn strip(profile: &[(f32, f32)], yaw_deg: f32) -> CollisionWorld {
    let turn = Quat::from_rotation_y(yaw_deg.to_radians());
    let mut points = Vec::new();
    let mut triangles = Vec::new();
    for pair in profile.windows(2) {
        let [(x0, y0), (x1, y1)] = [pair[0], pair[1]];
        let base = points.len() as u32;
        points.extend(
            [
                Vec3::new(x0, y0, -40.0),
                Vec3::new(x1, y1, -40.0),
                Vec3::new(x1, y1, 40.0),
                Vec3::new(x0, y0, 40.0),
            ]
            .map(|point| turn * point),
        );
        triangles.push([base, base + 2, base + 1]);
        triangles.push([base, base + 3, base + 2]);
    }
    CollisionWorld::from_triangles_for_test(points, triangles)
}

/// The profile's height at `x`.
fn floor_at(profile: &[(f32, f32)], x: f32) -> f32 {
    profile
        .windows(2)
        .find(|pair| (pair[0].0..=pair[1].0).contains(&x))
        .map(|pair| {
            let along = (x - pair[0].0) / (pair[1].0 - pair[0].0);
            pair[0].1 + along * (pair[1].1 - pair[0].1)
        })
        .expect("x lies on the strip")
}

/// Drive one agent for `ticks`, stepping it every `stride` ticks, and hand each
/// step's start and end to `each`.
pub(super) fn drive(
    registry: &mut EntityRegistry,
    world: &CollisionWorld,
    id: EntityId,
    stride: u32,
    ticks: u32,
    each: impl FnMut(u32, Vec3, Vec3, &AgentComponent),
) {
    drive_on(registry, world, None, id, stride, ticks, each);
}

/// [`drive`] with a navmesh to plan on.
pub(super) fn drive_on(
    registry: &mut EntityRegistry,
    world: &CollisionWorld,
    nav_graph: Option<&NavGraph>,
    id: EntityId,
    stride: u32,
    ticks: u32,
    mut each: impl FnMut(u32, Vec3, Vec3, &AgentComponent),
) {
    let collision = CombinedCollisionWorld::static_only(world, MovingBody::Npc);
    for tick in 1..=ticks {
        let schedule = |_| {
            if tick.is_multiple_of(stride) {
                AgentStep::Ticks(stride)
            } else {
                AgentStep::CarryOnly
            }
        };
        let from = position(registry, id);
        tick_with_steps(
            registry,
            &collision,
            nav_graph,
            AgentSteps::scheduled(&schedule),
            ENV,
            DT,
        );
        if tick.is_multiple_of(stride) {
            each(tick, from, position(registry, id), agent(registry, id));
        }
    }
}

pub(super) fn horizontal(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// A chase from a strip's low end to a goal beyond its far one.
fn chase(
    registry: &mut EntityRegistry,
    profile: &[(f32, f32)],
    yaw_deg: f32,
    from_x: f32,
    to_x: f32,
) -> EntityId {
    let turn = Quat::from_rotation_y(yaw_deg.to_radians());
    let at = |x: f32| turn * Vec3::new(x, rest_y(floor_at(profile, x)), 0.0);
    spawn(registry, at(from_x), Some(at(to_x)))
}

#[test]
fn an_enemy_holds_its_speed_across_a_ramp_foot_and_up_the_ramp() {
    for deg in [30.0_f32, 45.0, 50.0] {
        let rise = 60.0 * deg.to_radians().tan();
        let profile = [(-20.0, 0.0), (0.0, 0.0), (60.0, rise)];
        for yaw in HEADINGS_DEG {
            let world = strip(&profile, yaw);
            for stride in STRIDES {
                let label = format!("{deg} degrees, heading {yaw}, every {stride} ticks");
                let mut registry = EntityRegistry::new();
                let id = chase(&mut registry, &profile, yaw, -6.0, 55.0);
                let step = stride as f32 * DT;
                drive(
                    &mut registry,
                    &world,
                    id,
                    stride,
                    240,
                    |tick, from, to, agent| {
                        assert!(agent.ground.is_grounded(), "{label}: airborne at {tick}");
                        if tick > 60 {
                            let held = horizontal(to - from).length() / step;
                            assert!(
                                held > SPEED * 0.99,
                                "{label}: {held} m/s at tick {tick}, not {SPEED}"
                            );
                        }
                    },
                );
                let end = position(&registry, id).y - HEIGHT / 2.0;
                assert!(
                    end > 5.0 * deg.to_radians().tan(),
                    "{label}: climbed to {end}"
                );
            }
        }
    }
}

// O3: the ramp ends within a step, and the rise that carried the agent up it
// must not carry it past the lip.
#[test]
fn an_enemy_stays_grounded_over_a_crest_and_carries_no_rise_past_it() {
    for deg in [30.0_f32, 50.0] {
        let run = 6.0 / deg.to_radians().tan();
        let flat_top = vec![(-20.0, 0.0), (0.0, 0.0), (run, 6.0), (run + 40.0, 6.0)];
        let ridge = vec![
            (-20.0, 0.0),
            (0.0, 0.0),
            (run, 6.0),
            (2.0 * run, 0.0),
            (2.0 * run + 40.0, 0.0),
        ];
        for (shape, profile, past) in [
            ("flat top", flat_top, run + 3.0),
            ("ridge", ridge, 2.0 * run + 3.0),
        ] {
            let world = strip(&profile, 27.0);
            for stride in STRIDES {
                let label = format!("{deg} degree {shape}, every {stride} ticks");
                let mut registry = EntityRegistry::new();
                let id = chase(&mut registry, &profile, 27.0, -3.0, past + 20.0);
                drive(
                    &mut registry,
                    &world,
                    id,
                    stride,
                    420,
                    |tick, _, _, agent| {
                        assert!(agent.ground.is_grounded(), "{label}: airborne at {tick}");
                        assert_eq!(agent.velocity.y, 0.0, "{label}: rise kept at {tick}");
                    },
                );
                let along = Quat::from_rotation_y(-27.0_f32.to_radians()) * position(&registry, id);
                assert!(along.x > past, "{label}: crossed, at {along}");
            }
        }
    }
}

#[test]
fn a_shove_carries_an_enemy_up_a_ramp_as_far_as_over_flat_ground() {
    let reach = |deg: f32| {
        let profile = [
            (-20.0, 0.0),
            (0.0, 0.0),
            (60.0, 60.0 * deg.to_radians().tan()),
        ];
        let world = strip(&profile, 0.0);
        let mut registry = EntityRegistry::new();
        let start = Vec3::new(-0.6, rest_y(0.0), 0.0);
        let id = spawn(&mut registry, start, None);
        let mut shoved = agent(&registry, id).clone();
        shoved.knockback = KnockbackResponse::default();
        shoved.knockback_velocity = Vec3::X * 12.0;
        shoved.velocity = Vec3::X * 12.0;
        shoved.ground = postretro_foundation::GroundRef::World;
        registry.set_component(id, shoved).unwrap();
        drive(&mut registry, &world, id, 1, 90, |_, _, _, _| {});
        position(&registry, id).x - start.x
    };
    let flat = reach(0.0);
    let up = reach(30.0);
    assert!(flat > 1.0, "the shove travels, {flat} m");
    assert!((up - flat).abs() < 0.05, "up {up} m, flat {flat} m");
}

#[test]
fn an_idle_enemy_rests_on_a_ramp_without_creeping() {
    let profile = [
        (-20.0, 0.0),
        (0.0, 0.0),
        (40.0, 40.0 * 45.0_f32.to_radians().tan()),
    ];
    let world = strip(&profile, 0.0);
    for stride in STRIDES {
        let mut registry = EntityRegistry::new();
        let rest = 10.0 + HEIGHT / 2.0 - RADIUS + (RADIUS + SKIN_DISTANCE) * 2.0_f32.sqrt();
        let id = spawn(&mut registry, Vec3::new(10.0, rest, 0.0), None);
        drive(&mut registry, &world, id, stride, 60, |_, _, _, _| {});
        let settled = position(&registry, id);
        drive(&mut registry, &world, id, stride, 300, |_, _, _, _| {});
        let drift = position(&registry, id).distance(settled);
        assert!(drift < 0.01, "every {stride} ticks: crept {drift} m");
    }
}

/// Metres to a map unit.
const UNIT: f32 = 0.0254;

#[test]
fn an_enemy_climbs_stairs_up_to_fifty_degrees_without_a_stall() {
    const STEPS: u32 = 16;
    for (rise, tread) in [
        (8.0, 16.0),
        (12.0, 16.0),
        (16.0, 16.0),
        (16.0, 24.0),
        (16.0, 32.0),
        (18.0, 16.0),
    ] {
        let (rise, tread) = (rise * UNIT, tread * UNIT);
        let mut profile = vec![(-20.0, 0.0), (0.0, 0.0)];
        for step in 0..STEPS {
            let x = step as f32 * tread;
            let y = (step + 1) as f32 * rise;
            profile.extend([(x, y), (x + tread, y)]);
        }
        let (end, top) = (STEPS as f32 * tread, STEPS as f32 * rise);
        profile.push((end + 40.0, top));
        for yaw in HEADINGS_DEG {
            let world = strip(&profile, yaw);
            for (stride, slopes) in STRIDES.into_iter().flat_map(|stride| {
                [SlopeParams::default(), lame()].map(|slopes| (stride, Arc::new(slopes)))
            }) {
                let label = format!(
                    "{rise}/{tread}, heading {yaw}, every {stride} ticks, climbs {}",
                    slopes.climb_angle
                );
                let mut registry = EntityRegistry::new();
                let id = chase(&mut registry, &profile, yaw, -3.0, end + 20.0);
                let mut climber = agent(&registry, id).clone();
                climber.step_height = 0.5;
                climber.slopes = Arc::clone(&slopes);
                registry.set_component(id, climber).unwrap();
                // A stall is half a second without ground gained.
                let turn = Quat::from_rotation_y(-yaw.to_radians());
                let (mut furthest, mut gained_at) = (f32::MIN, 0);
                drive(&mut registry, &world, id, stride, 360, |tick, _, to, _| {
                    let along = (turn * to).x;
                    if along > furthest + 0.05 {
                        (furthest, gained_at) = (along, tick);
                    }
                    assert!(
                        tick - gained_at <= 30,
                        "{label}: stalled at {to} since tick {gained_at}"
                    );
                });
                let feet = position(&registry, id).y - HEIGHT / 2.0;
                assert!(
                    (feet - top).abs() < 0.05,
                    "{label}: ends at {feet}, not {top}"
                );
            }
        }
    }
}
