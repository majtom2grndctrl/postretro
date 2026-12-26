// Players on ramps: speed, footing and launches by slope.
// See: context/lib/movement.md §2

use glam::{Quat, Vec2, Vec3};

use postretro_collision::{EnvironmentView, EnvironmentVolumes};
use postretro_entities::Transform;
use postretro_foundation::{
    BoolOrIr, CrouchParams, DashParams, GroundRef, MovementStateKind, NumberOrIr,
    PlayerMovementComponent, PlayerMovementDescriptor, SlideParams, SlopeParams, SwimParams,
};
use postretro_level_format::blocking_volumes::BlockedBodies;
use postretro_level_format::environment_volumes::EnvironmentPlane;

use super::environment_tests::{box_leaf, descriptor, idle_input, push_box};
use super::overlap_tests::{Geometry, step_clear, walk};
use super::{MovementInput, tick_with_immersion};
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider, MoverPose, MoverPoseSource};
use crate::collision::test_volumes::{box_brush, volume};
use crate::collision::{CollisionWorld, MovingBody, SKIN_DISTANCE};

pub(super) const DT: f32 = 1.0 / 60.0;
pub(super) const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);

/// Quarter turns and headings between them, so no result leans on an axis.
pub(super) const HEADINGS_DEG: [f32; 5] = [0.0, 27.0, 90.0, 135.0, 211.0];

/// The dev player's ground tuning, climbing by the default slopes.
pub(super) fn runner() -> PlayerMovementDescriptor {
    let mut desc = descriptor();
    desc.capsule.radius = 0.2;
    desc.ground.accel = 15.0;
    desc.ground.step_height = 0.5;
    desc.shared.slopes = SlopeParams::default();
    desc.air.jump_velocity = 6.86;
    desc.air.climb_jump_cap = 6.86;
    desc
}

/// Uphill for a ramp built along +X and turned by `yaw_deg`.
pub(super) fn uphill(yaw_deg: f32) -> Vec3 {
    Quat::from_rotation_y(yaw_deg.to_radians()) * Vec3::X
}

/// Input pushing along the world direction `dir`, facing down -Z.
pub(super) fn push(dir: Vec3, running: bool) -> MovementInput {
    MovementInput {
        running,
        ..walk(Vec2::new(dir.x, -dir.z))
    }
}

fn horizontal(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// An endless ramp through the origin.
pub(super) fn ramp(deg: f32, yaw_deg: f32) -> CollisionWorld {
    let rise = 60.0 * deg.to_radians().tan();
    Geometry::default()
        .slope((-60.0, 60.0), (-rise, rise))
        .turned(yaw_deg.to_radians())
        .build()
}

/// Flat ground, a ramp starting at the origin and rising `rise`, a flat top.
pub(super) fn ramp_between_floors(deg: f32, rise: f32, yaw_deg: f32) -> CollisionWorld {
    let run = rise / deg.to_radians().tan();
    Geometry::default()
        .floor((-60.0, 0.0), 0.0)
        .slope((0.0, run), (0.0, rise))
        .floor((run, run + 60.0), rise)
        .turned(yaw_deg.to_radians())
        .build()
}

/// The centre height of a pawn at rest over a face of `deg` whose surface under
/// the centre is at `surface_y`.
pub(super) fn rest_over(desc: &PlayerMovementDescriptor, deg: f32, surface_y: f32) -> f32 {
    surface_y
        + desc.capsule.half_height
        + (desc.capsule.radius + SKIN_DISTANCE) / deg.to_radians().cos()
}

/// A grounded pawn that has stood still long enough to settle.
pub(super) fn standing(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    position: Vec3,
) -> (PlayerMovementComponent, Vec3) {
    let mut component = PlayerMovementComponent::from_descriptor(desc);
    component.set_grounded(true);
    let mut position = position;
    for _ in 0..5 {
        position = step_clear(&mut component, world, &idle_input(), position, "settling");
    }
    assert!(component.is_grounded(), "the pawn settles on its feet");
    (component, position)
}

/// Horizontal metres per second over one tick.
pub(super) fn speed(from: Vec3, to: Vec3) -> f32 {
    horizontal(to - from).length() / DT
}

pub(super) fn crouching(desc: &mut PlayerMovementDescriptor) {
    desc.crouch = Some(CrouchParams {
        half_height: 0.4,
        eye_height: 0.3,
        transition_rate: 15.0,
    });
}

// The reported fault: a run lost most of its speed on any ramp, whatever
// slope its tuning allowed.
#[test]
fn grounded_gaits_hold_full_horizontal_speed_on_every_walkable_ramp() {
    let mut desc = runner();
    crouching(&mut desc);
    let gaits = [
        ("walk", desc.ground.speed.walk, false, false),
        ("run", desc.ground.speed.run, true, false),
        ("crouch", desc.ground.speed.crouch, false, true),
    ];
    for deg in [5.0, 30.0, 45.0, 50.0] {
        for yaw in HEADINGS_DEG {
            let world = ramp(deg, yaw);
            let up = uphill(yaw);
            for (way, dir) in [("up", up), ("across", up.cross(Vec3::Y)), ("down", -up)] {
                for (gait, target, running, crouch_intent) in gaits {
                    let label = format!("{gait} {way} {deg} degrees, heading {yaw}");
                    let start = Vec3::Y * rest_over(&desc, deg, 0.0);
                    let (mut component, mut position) = standing(&desc, &world, start);
                    let input = MovementInput {
                        crouch_intent,
                        ..push(dir, running)
                    };
                    for tick in 0..90 {
                        let from = position;
                        position = step_clear(&mut component, &world, &input, from, &label);
                        assert!(component.is_grounded(), "{label}: airborne at tick {tick}");
                        assert_eq!(component.velocity.y, 0.0, "{label}: stored rise");
                        if tick >= 45 {
                            let held = speed(from, position);
                            assert!(
                                (held - target).abs() < target * 0.005,
                                "{label}: {held} m/s at tick {tick}, not {target}"
                            );
                        }
                    }
                }
            }
        }
    }
}

// O2: at tick start the floor is flat, and the sweep meets the ramp within it.
#[test]
fn a_ramp_foot_costs_no_speed() {
    let desc = runner();
    for deg in [30.0, 45.0, 50.0] {
        for yaw in HEADINGS_DEG {
            let world = ramp_between_floors(deg, 20.0, yaw);
            let up = uphill(yaw);
            // Several starts, so the foot falls at different points of a tick.
            for offset in [0.0, 0.05, 0.11, 0.16] {
                let label = format!("{deg} degrees, heading {yaw}, offset {offset}");
                let start = -up * (8.0 + offset) + Vec3::Y * rest_over(&desc, 0.0, 0.0);
                let (mut component, mut position) = standing(&desc, &world, start);
                for tick in 0..90 {
                    let from = position;
                    position = step_clear(&mut component, &world, &push(up, true), from, &label);
                    assert!(component.is_grounded(), "{label}: airborne at tick {tick}");
                    if tick >= 30 {
                        let held = speed(from, position);
                        assert!(
                            held > desc.ground.speed.run * 0.995,
                            "{label}: {held} m/s at tick {tick}"
                        );
                    }
                }
                assert!(position.dot(up) > 3.0, "{label}: ran onto the ramp");
            }
        }
    }
}

#[test]
fn a_crest_and_a_foot_met_downhill_stay_grounded_at_speed() {
    let desc = runner();
    for deg in [30.0, 50.0] {
        let world = ramp_between_floors(deg, 6.0, 0.0);
        let run = 6.0 / deg.to_radians().tan();
        let onto_the_top = (Vec3::X, Vec3::new(-6.0, rest_over(&desc, 0.0, 0.0), 0.0));
        let onto_the_floor = (
            Vec3::NEG_X,
            Vec3::new(run + 6.0, rest_over(&desc, 0.0, 6.0), 0.0),
        );
        for (dir, start) in [onto_the_top, onto_the_floor] {
            let label = format!("{deg} degrees heading {dir}");
            let (mut component, mut position) = standing(&desc, &world, start);
            for tick in 0..120 {
                let from = position;
                position = step_clear(&mut component, &world, &push(dir, true), from, &label);
                assert!(component.is_grounded(), "{label}: airborne at tick {tick}");
                assert_eq!(component.velocity.y, 0.0, "{label}: carried rise");
                if tick >= 30 {
                    let held = speed(from, position);
                    assert!(
                        (held - desc.ground.speed.run).abs() < 0.06,
                        "{label}: {held} m/s at tick {tick}"
                    );
                }
            }
            assert!((position - start).dot(dir) > run + 8.0, "{label}: crossed");
        }
    }
}

// Following is one tick's path, not momentum, so leaving the ground at the end
// of a ramp starts a fall from rest, as leaving level ground does.
#[test]
fn running_off_a_downhill_edge_falls_from_rest() {
    let desc = runner();
    let world = Geometry::default()
        .slope((-10.0, 0.0), (10.0, 0.0))
        .floor((-60.0, 60.0), -20.0)
        .build();
    let start = Vec3::new(-6.0, rest_over(&desc, 45.0, 6.0), 0.0);
    let (mut component, mut position) = standing(&desc, &world, start);
    for _ in 0..120 {
        position = step_clear(
            &mut component,
            &world,
            &push(Vec3::X, true),
            position,
            "edge",
        );
        if !component.is_grounded() {
            assert_eq!(component.velocity.y, 0.0);
            return;
        }
    }
    panic!("the pawn never left the ramp, at {position}");
}

/// One mover, its deck a wide ramp, sliding sideways and rising.
struct CarriedRamp(MoverPose);

const RAMP_MOVER: u32 = 7;

impl CarriedRamp {
    const DRIFT: Vec3 = Vec3::new(1.2, 0.6, 1.8);

    fn collider(deg: f32) -> MoverCollider {
        let rise = 20.0 * deg.to_radians().tan();
        let points = [
            Vec3::new(-20.0, -rise, -20.0),
            Vec3::new(20.0, rise, -20.0),
            Vec3::new(20.0, rise, 20.0),
            Vec3::new(-20.0, -rise, 20.0),
        ];
        MoverCollider::from_local_triangles(RAMP_MOVER, &points, &[[0, 2, 1], [0, 3, 2]])
            .expect("a ramp deck")
    }

    fn at(tick: u32) -> Self {
        Self(MoverPose {
            transform: Transform {
                position: Self::DRIFT * DT * tick as f32,
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            },
            linear_velocity: Self::DRIFT,
            tick_delta: Self::DRIFT * DT,
            angular_velocity: Vec3::ZERO,
            tick_rotation_delta: Quat::IDENTITY,
            carry_yaw: false,
            tick_dt: DT,
        })
    }
}

impl MoverPoseSource for CarriedRamp {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        (mover_id == RAMP_MOVER).then_some(self.0)
    }
}

#[test]
fn a_ramp_carried_by_a_mover_climbs_as_a_static_one() {
    let desc = runner();
    let nothing = CollisionWorld::new();
    let run = desc.ground.speed.run;
    for (deg, yaw, share) in [
        (30.0, 0.0, 1.0),
        (30.0, 60.0, 1.0),
        (30.0, 180.0, 1.0),
        (60.0, 0.0, 9.0 / 19.0),
        (60.0, 180.0, 1.0),
    ] {
        let movers = [CarriedRamp::collider(deg)];
        let input = push(uphill(yaw), true);
        let mut component = PlayerMovementComponent::from_descriptor(&desc);
        component.ground = GroundRef::Mover(RAMP_MOVER);
        let mut position = Vec3::Y * rest_over(&desc, deg, 0.0);
        for tick in 1..70 {
            let poses = CarriedRamp::at(tick);
            let world = CombinedCollisionWorld::new(&nothing, &movers, &poses, MovingBody::Player);
            let from = position + CarriedRamp::DRIFT * DT;
            position = tick_with_immersion(&mut component, &input, &world, ENV, DT, position).0;
            assert!(component.is_grounded(), "airborne at tick {tick}");
            if tick >= 30 {
                let held = speed(from, position);
                assert!(
                    (held - run * share).abs() < 0.1,
                    "{deg} degrees, heading {yaw}: {held} m/s over the deck at tick {tick}"
                );
            }
        }
    }
}

pub(super) fn dashing(desc: &mut PlayerMovementDescriptor) {
    desc.dash = Some(DashParams {
        boost_speed: NumberOrIr::Literal(46.0),
        momentum_retention: NumberOrIr::Literal(0.65),
        steer_control: NumberOrIr::Literal(0.2),
        dash_drag: NumberOrIr::Literal(18.0),
        cooldown_ms: NumberOrIr::Literal(600.0),
        air_dashes: 1,
        preserve_vertical: BoolOrIr::Literal(false),
    });
}

/// Horizontal metres an idle pawn covers along `dir` in `ticks` after a start.
fn carried(
    desc: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    start: Vec3,
    dir: Vec3,
    ticks: usize,
    launch: impl FnOnce(&mut PlayerMovementComponent) -> MovementInput,
) -> f32 {
    let (mut component, start) = standing(desc, world, start);
    let first = launch(&mut component);
    let mut position = step_clear(&mut component, world, &first, start, "launch");
    for _ in 1..ticks {
        position = step_clear(&mut component, world, &idle_input(), position, "coasting");
    }
    (position - start).dot(dir)
}

#[test]
fn a_dash_covers_the_same_ground_up_a_climbable_ramp_as_on_the_flat() {
    let mut desc = runner();
    dashing(&mut desc);
    let dash = |_: &mut PlayerMovementComponent| MovementInput {
        dash_pressed: true,
        ..push(Vec3::X, true)
    };
    let reach = |deg: f32| {
        let start = Vec3::Y * rest_over(&desc, deg, 0.0);
        carried(&desc, &ramp(deg, 0.0), start, Vec3::X, 45, dash)
    };
    let flat = reach(0.0);
    assert!(flat > 8.0, "the dash travels, {flat} m");
    for deg in [30.0, 50.0] {
        let up = reach(deg);
        assert!(
            (up - flat).abs() < 0.05,
            "{deg} degrees: {up} m, flat {flat} m"
        );
    }
}

// Before the ramp was followed, a shove into one died at its foot: the contact
// took the layer's horizontal speed as well as its fall.
#[test]
fn a_shove_carries_a_player_up_a_ramp_as_far_as_over_flat_ground() {
    let desc = runner();
    let shove = |component: &mut PlayerMovementComponent| {
        component.knockback_velocity = Vec3::X * 12.0;
        component.velocity += Vec3::X * 12.0;
        idle_input()
    };
    let start = Vec3::new(-0.5, rest_over(&desc, 0.0, 0.0), 0.0);
    let flat = carried(&desc, &ramp(0.0, 0.0), start, Vec3::X, 60, shove);
    let up = carried(
        &desc,
        &ramp_between_floors(30.0, 20.0, 0.0),
        start,
        Vec3::X,
        60,
        shove,
    );
    assert!(flat > 1.0, "the shove travels, {flat} m");
    assert!((up - flat).abs() < 0.05, "up {up} m, flat {flat} m");
}

#[test]
fn a_push_volume_drives_an_idle_player_up_a_ramp_as_over_flat_ground() {
    let desc = runner();
    let volumes = EnvironmentVolumes::build(vec![push_box(
        Vec3::splat(-90.0),
        Vec3::splat(90.0),
        Vec3::X * 40.0,
    )]);
    let wind = EnvironmentView::new(-20.0, &volumes, &[]);
    let reach = |deg: f32| {
        let world = ramp(deg, 0.0);
        let start = Vec3::Y * rest_over(&desc, deg, 0.0);
        let (mut component, start) = standing(&desc, &world, start);
        let mut position = start;
        for _ in 0..60 {
            position =
                tick_with_immersion(&mut component, &idle_input(), &world, wind, DT, position).0;
        }
        assert!(component.is_grounded(), "{deg} degrees: blown off the ramp");
        position.x - start.x
    };
    let flat = reach(0.0);
    assert!(flat > 1.0, "the wind carries the pawn, {flat} m");
    let up = reach(30.0);
    assert!((up - flat).abs() < 0.05, "up {up} m, flat {flat} m");
}

// Figures recorded from the build before slopes were followed, at b8770db0.
#[test]
fn a_downhill_slide_keeps_its_recorded_distances_and_exit() {
    let mut desc = runner();
    crouching(&mut desc);
    desc.slide = Some(SlideParams {
        min_speed: 8.0,
        slide_drag: 0.0,
        slope_assist: 1.0,
        steer_rate: 180.0,
        entry_boost: 1.5,
        min_duration_ms: 250.0,
    });
    let recorded = [
        (10.0, 6.0, [5.938284, 11.231635, 15.880039], None),
        (30.0, 6.0, [6.5714417, 13.807932, 21.709478], None),
        (44.0, 6.0, [6.7325954, 14.463657, 23.193188], None),
        (10.0, 20.0, [4.2466297, 5.798544, 7.298527], Some(36)),
        (30.0, 20.0, [4.879776, 7.0565004, 8.556506], Some(52)),
    ];
    for (deg, drag, distances, exit_tick) in recorded {
        if let Some(slide) = &mut desc.slide {
            slide.slide_drag = drag;
        }
        let world = ramp(deg, 0.0);
        let start = Vec3::new(30.0, 0.0, 0.0)
            + Vec3::Y * rest_over(&desc, deg, 30.0 * deg.to_radians().tan());
        let (mut component, mut position) = standing(&desc, &world, start);
        for _ in 0..40 {
            position = step_clear(
                &mut component,
                &world,
                &push(Vec3::NEG_X, true),
                position,
                "run",
            );
        }
        let slide = MovementInput {
            crouch_intent: true,
            ..push(Vec3::NEG_X, true)
        };
        let from = position.x;
        let mut at = [0.0; 3];
        let mut exit = None;
        for tick in 1..=90 {
            position = step_clear(&mut component, &world, &slide, position, "slide");
            if tick == 1 {
                assert_eq!(component.movement_state.kind(), MovementStateKind::Slide);
            }
            if tick % 30 == 0 {
                at[tick / 30 - 1] = from - position.x;
            }
            if exit.is_none() && component.movement_state.kind() != MovementStateKind::Slide {
                exit = Some(tick);
            }
        }
        let label = format!("{deg} degrees, drag {drag}");
        for (distance, was) in at.into_iter().zip(distances) {
            assert!(
                (distance - was).abs() < 1.0e-3,
                "{label}: slid {distance} m, recorded {was}"
            );
        }
        assert_eq!(exit, exit_tick, "{label}: exit tick");
    }
}

// Figures recorded from the build before slopes were followed, at b8770db0.
#[test]
fn a_swimmer_on_a_sloped_pool_floor_keeps_its_recorded_track() {
    let mut desc = runner();
    desc.swim = Some(SwimParams {
        speed: 4.5,
        accel: 6.0,
        sink_speed: 1.6,
        enter_depth: 0.5,
        exit_depth: 0.35,
        fluid_jump_velocity: Some(6.5),
    });
    let water = EnvironmentVolumes::build(vec![postretro_collision::EnvironmentVolume {
        source_entity: 1,
        priority: 0,
        gravity: None,
        push: None,
        force: 1.0,
        fluid: Some(0),
        brushes: vec![box_leaf(Vec3::splat(-90.0), Vec3::new(90.0, 80.0, 90.0))],
    }]);
    let view = EnvironmentView::new(-20.0, &water, &[2.0]);
    let recorded = [
        (15.0, Vec3::X, [2.055676, 1.5785782], [0.813831, 0.0]),
        (
            15.0,
            Vec3::NEG_X,
            [-4.3180246, 0.016640041],
            [-2.783165, -0.97398627],
        ),
        (35.0, Vec3::X, [0.70091885, 1.5593599], [0.13608633, 0.0]),
        (
            35.0,
            Vec3::NEG_X,
            [-4.3180246, 0.057449657],
            [-2.783165, -0.97398627],
        ),
    ];
    for (deg, dir, at, moving) in recorded {
        let world = ramp(deg, 0.0);
        let mut position = Vec3::Y * (rest_over(&desc, deg, 0.0) + 0.5);
        let mut component = PlayerMovementComponent::from_descriptor(&desc);
        for _ in 0..120 {
            let input = push(dir, false);
            position = tick_with_immersion(&mut component, &input, &world, view, DT, position).0;
        }
        assert_eq!(component.movement_state.kind(), MovementStateKind::Swim);
        let label = format!("{deg} degrees heading {dir}");
        assert!(
            position.distance(Vec3::new(at[0], at[1], 0.0)) < 1.0e-3,
            "{label}: at {position}"
        );
        assert!(
            component
                .velocity
                .distance(Vec3::new(moving[0], moving[1], 0.0))
                < 1.0e-3,
            "{label}: moving at {}",
            component.velocity
        );
    }
}

// The face a body follows is read by the same casts that stop it: a sloped
// volume carries a player it stops, and is not there for one it does not.
#[test]
fn a_sloped_volume_carries_only_the_players_it_stops() {
    const DEG: f32 = 40.0;
    let desc = runner();
    let run = desc.ground.speed.run;
    let level = rest_over(&desc, 0.0, 0.0);
    for (blocks, stops_players) in [
        (BlockedBodies::EVERYONE, true),
        (BlockedBodies::PLAYERS, true),
        (BlockedBodies::NPCS, false),
    ] {
        let face = Quat::from_rotation_z(DEG.to_radians()) * Vec3::Y;
        let mut wedge = box_brush(Vec3::new(0.0, 0.0, -20.0), Vec3::new(40.0, 40.0, 20.0));
        wedge.planes.push(EnvironmentPlane {
            normal: face.to_array(),
            distance: 0.0,
        });
        let world = Geometry::default()
            .floor((-60.0, 60.0), 0.0)
            .build()
            .with_blocking_volumes_for_test(&[volume(blocks, vec![wedge])]);

        let start = Vec3::new(-6.0, level, 0.0);
        let (mut component, mut position) = standing(&desc, &world, start);
        for tick in 0..90 {
            let from = position;
            let input = push(Vec3::X, true);
            position = tick_with_immersion(&mut component, &input, &world, ENV, DT, from).0;
            if position.x < 1.0 {
                continue;
            }
            assert!(component.is_grounded(), "{blocks:?}: airborne at {tick}");
            let held = speed(from, position);
            assert!((held - run).abs() < 0.1, "{blocks:?}: {held} m/s");
            let rest = if stops_players {
                rest_over(&desc, DEG, position.x * DEG.to_radians().tan())
            } else {
                level
            };
            assert!(
                (position.y - rest).abs() < 0.03,
                "{blocks:?}: at {position:?}, not {rest} high"
            );
        }
        assert!(position.x > 4.0, "{blocks:?}: got to {position:?}");
    }
}
