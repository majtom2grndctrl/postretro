// Body spacing on one body: the distance, the nearest-body pick, the velocity
// rule, and a shove through the player sweep.
// See: context/lib/movement.md §6 (Body spacing)

use glam::{Vec2, Vec3};
use postretro_collision::EnvironmentView;
use postretro_foundation::{
    GroundRef, MovementStateKind, PlayerMovementComponent, PlayerMovementDescriptor, SlopeParams,
};

use super::agent_motion::{
    AgentCapsule, AgentMotion, SlideResult, collide_and_slide_in_parts, space_from_players,
};
use super::body_spacing::{
    BodySize, MAX_NEAR_BODIES, NearBodies, NearBody, SpacedBody, min_body_distance, space_motion,
};
use super::environment_tests::{descriptor, idle_input};
use super::overlap_tests::{Geometry, rest_y, toward_x, walk};
use super::vault_tests::{ground_auto, ledge_world, vault_descriptor};
use super::{MovementInput, tick_with_immersion_and_armed};
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{CollisionWorld, SKIN_DISTANCE};

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);

/// The stock player's capsule: 0.2 m radius, 0.8 m half height.
fn slim() -> PlayerMovementDescriptor {
    let mut desc = descriptor();
    desc.capsule.radius = 0.2;
    desc
}

fn player_at(centre: Vec3) -> SpacedBody {
    SpacedBody {
        centre,
        size: BodySize::player(0.2),
        half_extent: 1.0,
    }
}

fn npc_at(centre: Vec3) -> SpacedBody {
    SpacedBody {
        centre,
        size: BodySize::npc(0.35),
        half_extent: 0.9,
    }
}

/// `bodies` as the body `reader`, whose id sorts below theirs, sees them.
fn near(reader: &SpacedBody, bodies: &[SpacedBody]) -> NearBodies {
    NearBodies::nearest(0, reader, (1..).zip(bodies.iter().copied()))
}

/// One tick among `bodies`, asserting the sweep ends clear of the world.
fn step(
    component: &mut PlayerMovementComponent,
    world: &CollisionWorld,
    input: &MovementInput,
    position: Vec3,
    bodies: &[NearBody],
) -> Vec3 {
    let (next, events, _) =
        tick_with_immersion_and_armed(component, input, world, ENV, DT, position, bodies, |_| {
            false
        });
    assert!(events.static_overlap.is_none(), "embedded at {next:?}");
    next
}

fn standing(world: &CollisionWorld, at: Vec2) -> (PlayerMovementComponent, Vec3) {
    let desc = slim();
    let mut component = PlayerMovementComponent::from_descriptor(&desc);
    let mut position = Vec3::new(at.x, rest_y(&desc, 0.0), at.y);
    for _ in 0..10 {
        position = step(&mut component, world, &idle_input(), position, &[]);
    }
    assert!(component.is_grounded());
    (component, position)
}

/// Tick an idle pawn while a teammate keeps 0.3 m behind it along `heading`: well
/// inside the distance, so it shoves all the way.
fn shoved(
    component: &mut PlayerMovementComponent,
    world: &CollisionWorld,
    mut position: Vec3,
    heading: Vec3,
    ticks: u32,
) -> Vec3 {
    for _ in 0..ticks {
        let reader = player_at(position);
        let presser = player_at(position - heading * 0.3);
        let bodies = near(&reader, &[presser]);
        position = step(component, world, &idle_input(), position, bodies.as_slice());
    }
    position
}

#[test]
fn min_distance_is_symmetric_and_keeps_a_camera_clear_of_the_wider_body() {
    for (a, b, expected) in [
        (0.2, 0.2, 0.5),
        (0.2, 0.35, 0.65),
        (0.2, 0.4, 0.7),
        // Bodies wide enough to clear each other's cameras only have to not
        // overlap.
        (0.5, 0.6, 1.1),
    ] {
        let (a, b) = (BodySize::player(a), BodySize::npc(b));
        assert!((min_body_distance(a, b) - expected).abs() < 1.0e-6);
        assert_eq!(min_body_distance(a, b), min_body_distance(b, a));
    }
}

#[test]
fn a_reach_clears_the_camera_that_sees_it_and_never_adds_to_another() {
    let player = |reach| BodySize::player(0.2).reaching(Some(reach));
    let npc = |reach| BodySize::npc(0.4).reaching(Some(reach));
    for (a, b, expected) in [
        // Teammates of one size, then of two: the longer reach decides alone.
        (player(0.45), player(0.45), 0.75),
        (player(0.45), player(0.9), 1.2),
        (BodySize::player(0.2), player(0.9), 1.2),
        // The NPC's reach decides, however large the player's model is.
        (player(0.45), npc(0.75), 1.05),
        (player(0.9), npc(0.75), 1.05),
        (player(0.9), BodySize::npc(0.4), 0.7),
        // A small NPC comes as near as the capsules and its own reach allow.
        (BodySize::player(0.4), BodySize::npc(0.2), 0.6),
        // Inside the capsule, a reach changes nothing.
        (player(0.1), npc(0.1), 0.7),
        // Wide capsules still never overlap.
        (BodySize::player(0.8).reaching(Some(0.9)), npc(0.75), 1.2),
    ] {
        let distance = min_body_distance(a, b);
        assert!(
            (distance - expected).abs() < 1.0e-6,
            "{a:?}, {b:?}: {distance}"
        );
        assert_eq!(distance, min_body_distance(b, a));
    }
}

#[test]
fn nearest_keeps_the_closest_bodies_whatever_order_they_arrive_in() {
    let reader = player_at(Vec3::ZERO);
    let mut bodies: Vec<(u64, SpacedBody)> = (1..=12)
        .map(|n| (n, npc_at(Vec3::new(n as f32 * 0.5, 0.0, 0.0))))
        .collect();
    // Two at one distance, one two floors up, and the reader itself.
    bodies.push((20, npc_at(Vec3::new(0.0, 0.0, 0.5))));
    bodies.push((21, npc_at(Vec3::new(0.1, 6.0, 0.0))));
    bodies.push((0, reader));

    let forward = NearBodies::nearest(0, &reader, bodies.iter().copied());
    let backward = NearBodies::nearest(0, &reader, bodies.iter().rev().copied());

    assert_eq!(forward, backward);
    let distances: Vec<f32> = forward
        .as_slice()
        .iter()
        .map(|near| near.body.centre.length())
        .collect();
    assert_eq!(distances.len(), MAX_NEAR_BODIES);
    assert!(distances.is_sorted(), "{distances:?}");
    assert_eq!(distances[..3], [0.5, 0.5, 1.0]);
}

// A crowd one floor away must not hide the one body in the way.
#[test]
fn nearest_puts_bodies_at_the_readers_height_before_a_crowd_above() {
    let reader = player_at(Vec3::ZERO);
    let ahead = npc_at(Vec3::new(3.0, 0.0, 0.0));
    let mut bodies = vec![npc_at(Vec3::new(0.0, 2.5, 0.0)); MAX_NEAR_BODIES + 1];
    bodies.push(ahead);
    let picked = near(&reader, &bodies);
    assert_eq!(picked.as_slice().len(), MAX_NEAR_BODIES);
    assert_eq!(picked.as_slice()[0].body, ahead);
}

// A client reads its candidates from a map, in no fixed order. Bodies on one spot
// differ only in which way the reader leaves them, by id.
#[test]
fn nearest_breaks_a_full_tie_by_id_whatever_order_bodies_arrive_in() {
    let body = player_at(Vec3::ZERO);
    let stacked: Vec<(u64, SpacedBody)> = (0..12).map(|id| (id, body)).collect();
    let forward = NearBodies::nearest(5, &body, stacked.iter().copied());
    let backward = NearBodies::nearest(5, &body, stacked.iter().rev().copied());
    assert_eq!(forward, backward);
    // The lowest ids stay: five below the reader's own, three above.
    let below = NearBodies::nearest(5, &body, [(0, body)]).as_slice()[0];
    let lower = forward.as_slice().iter().filter(|near| **near == below);
    assert_eq!(lower.count(), 5);
}

#[test]
fn a_body_walks_past_just_outside_the_distance_unhindered() {
    let reader = player_at(Vec3::ZERO);
    let clear = min_body_distance(BodySize::player(0.2), BodySize::npc(0.35)) + 0.01;
    for ahead in [-0.3, 0.0, 0.05, 0.3, 1.0] {
        let bodies = near(&reader, &[npc_at(Vec3::new(ahead, 0.0, clear))]);
        assert_eq!(
            space_motion(&reader, Vec3::X * 11.0, bodies.as_slice(), DT),
            None,
            "NPC {ahead} m ahead"
        );
    }
}

#[test]
fn bodies_on_one_spot_leave_it_opposite_ways() {
    let body = player_at(Vec3::ZERO);
    let shove = |own: u64, other: u64| {
        let bodies = NearBodies::nearest(own, &body, [(other, body)]);
        space_motion(&body, Vec3::ZERO, bodies.as_slice(), DT)
            .expect("overlapping bodies part")
            .shove
    };
    let (first, second) = (shove(3, 7), shove(7, 3));
    assert!(first.length() > 1.0, "{first:?}");
    assert_eq!(first, -second);
}

#[test]
fn several_bodies_on_one_side_shove_no_faster_than_the_nearest_alone() {
    let reader = player_at(Vec3::ZERO);
    let speed = |bodies: &[SpacedBody]| {
        space_motion(&reader, Vec3::ZERO, near(&reader, bodies).as_slice(), DT)
            .expect("overlapping bodies shove")
            .shove
            .length()
    };
    let crowd = [-0.06, -0.02, 0.02, 0.06].map(|z| player_at(Vec3::new(0.42, 0.0, z)));
    assert!(speed(&crowd) <= speed(&crowd[1..2]) + 1.0e-4);
}

#[test]
fn an_npc_between_two_players_is_never_shoved_into_the_second() {
    let npc = npc_at(Vec3::ZERO);
    let reach = min_body_distance(BodySize::player(0.2), BodySize::npc(0.35));
    let pressing = player_at(Vec3::new(-reach + 0.05, 0.0, 0.0));
    let still = player_at(Vec3::new(reach, 0.0, 0.0));
    let motion = space_motion(
        &npc,
        Vec3::ZERO,
        near(&npc, &[pressing, still]).as_slice(),
        DT,
    );
    assert!(
        motion.is_none_or(|motion| motion.shove.x <= 1.0e-3),
        "{motion:?}"
    );
}

// Prediction, reconcile and the golden traces all rest on this: a body that does
// not matter leaves no trace in the result, to the bit.
#[test]
fn a_body_too_far_to_matter_changes_nothing_to_the_bit() {
    let world = Geometry::default()
        .floor((-50.0, 5.0), 0.0)
        .wall_x(5.0, (0.0, 0.3), Vec3::NEG_X)
        .floor((5.0, 50.0), 0.3)
        .build();
    let run = |bodies: &[SpacedBody]| {
        let (mut component, mut position) = standing(&world, Vec2::ZERO);
        let mut track = Vec::new();
        for tick in 0..240 {
            let input = MovementInput {
                jump_pressed: tick == 30,
                running: tick > 60,
                facing_yaw: tick as f32 * 0.002,
                ..toward_x()
            };
            component.knockback_velocity.z += if tick == 90 { 6.0 } else { 0.0 };
            component.velocity.z += if tick == 90 { 6.0 } else { 0.0 };
            let bodies = near(&player_at(position), bodies);
            position = step(&mut component, &world, &input, position, bodies.as_slice());
            track.push((position, component.clone()));
        }
        track
    };
    let alone = run(&[]);
    let beside = run(&[
        npc_at(Vec3::new(4.0, 0.92, -8.0)),
        player_at(Vec3::new(-6.0, 1.0, 0.0)),
        npc_at(Vec3::new(3.0, 4.0, 0.0)),
    ]);
    assert!(alone == beside, "a distant body changed the track");
}

// A layer left running into the body would rejoin next tick as a kick away from
// it, once locomotion had been cut to make up the difference.
#[test]
fn a_knockback_and_a_current_into_a_body_stop_there_without_a_rebound() {
    let world = Geometry::default().floor((-50.0, 50.0), 0.0).build();
    let (mut component, mut position) = standing(&world, Vec2::ZERO);
    component.knockback_velocity = Vec3::X * 9.0;
    component.push_velocity = Vec3::X * 2.0;
    component.velocity += Vec3::X * 11.0;
    let npc = npc_at(position + Vec3::X * 1.5);
    let mut furthest = position.x;
    for _ in 0..60 {
        let bodies = near(&player_at(position), &[npc]);
        position = step(
            &mut component,
            &world,
            &idle_input(),
            position,
            bodies.as_slice(),
        );
        furthest = furthest.max(position.x);
        assert!(component.velocity.x > -1.0e-3, "{:?}", component.velocity);
    }
    let gap = npc.centre.x - furthest;
    let distance = min_body_distance(BodySize::player(0.2), BodySize::npc(0.35));
    assert!((distance - 0.05..distance + 0.05).contains(&gap), "{gap} m");
}

#[test]
fn a_shove_climbs_steps_and_slopes_and_leaves_no_momentum() {
    let world = Geometry::default()
        .floor((-50.0, 1.0), 0.0)
        .wall_x(1.0, (0.0, 0.25), Vec3::NEG_X)
        .floor((1.0, 3.0), 0.25)
        .slope((3.0, 6.0), (0.25, 1.75))
        .floor((6.0, 50.0), 1.75)
        .build();
    let (mut component, start) = standing(&world, Vec2::ZERO);
    let top = shoved(&mut component, &world, start, Vec3::X, 180);
    assert!(top.x > 6.5, "shoved only to {top:?}");
    assert!((top.y - rest_y(&slim(), 1.75)).abs() < 0.03, "{top:?}");
    assert!(component.is_grounded());

    assert!(
        component.velocity.length() < 1.0e-3,
        "{:?}",
        component.velocity
    );
    let after = step(&mut component, &world, &idle_input(), top, &[]);
    assert!(after.distance(top) < 1.0e-3, "coasted {:?}", after - top);
}

#[test]
fn a_shove_stops_at_a_drop_and_slides_along_it() {
    let edge = 2.0;
    let world = Geometry::default()
        .floor((-50.0, edge), 0.0)
        .floor((edge, 50.0), -4.0)
        .build();

    let (mut component, start) = standing(&world, Vec2::ZERO);
    let held = shoved(&mut component, &world, start, Vec3::X, 180);
    assert!(component.is_grounded() && held.y > 0.9, "fell to {held:?}");
    assert!(held.x > edge - 0.3, "stopped short of the edge at {held:?}");

    let angled = Vec3::new(1.0, 0.0, 1.0).normalize();
    let (mut component, start) = standing(&world, Vec2::ZERO);
    let slid = shoved(&mut component, &world, start, angled, 180);
    assert!(component.is_grounded() && slid.y > 0.9, "fell to {slid:?}");
    assert!(slid.z > edge + 1.0, "stuck at the edge at {slid:?}");
}

const EDGE: f32 = 2.0;

/// Floor up to [`EDGE`], a drop beyond it, and a wall across the edge that faces
/// back along it, turned `angle` from square: whoever is pushed along -Z next to
/// the edge meets the wall and is turned outward.
fn wall_across_a_ledge(angle: f32) -> CollisionWorld {
    let along = Vec2::from_angle(-angle) * 6.0;
    let foot = Vec2::new(EDGE, 0.0);
    Geometry::default()
        .floor((-50.0, EDGE), 0.0)
        .floor((EDGE, 50.0), -4.0)
        .wall(
            foot - along,
            foot + along,
            (-4.0, 4.0),
            Vec3::new(angle.sin(), 0.0, angle.cos()),
        )
        .build()
}

/// Walls and shoves that meet beside a ledge: a shallow, an even and a steep turn
/// outward, pushed straight along the edge, outward and inward.
fn turned_shoves() -> impl Iterator<Item = (CollisionWorld, Vec3)> {
    [0.3_f32, 0.8, 1.2].into_iter().flat_map(|angle| {
        [-0.3, 0.0, 0.5].map(|out| {
            let heading = Vec3::new(out, 0.0, -1.0).normalize();
            (wall_across_a_ledge(angle), heading)
        })
    })
}

#[test]
fn a_wall_never_turns_a_shove_over_a_ledge() {
    for (world, heading) in turned_shoves() {
        let (mut component, start) = standing(&world, Vec2::new(EDGE - 0.05, 2.0));
        let held = shoved(&mut component, &world, start, heading, 180);
        assert!(component.is_grounded() && held.y > 0.9, "fell to {held:?}");
        assert!(held.x <= EDGE, "turned out over the drop to {held:?}");
        assert!(held.z < 1.0, "never reached the wall at {held:?}");
    }
}

/// Step an idle NPC while a player keeps 0.4 m behind it along `heading`, `ticks`
/// host ticks a step as a dormant agent does.
fn shoved_npc(
    collision: &CombinedCollisionWorld<'_>,
    start: Vec3,
    heading: Vec3,
    ticks: u32,
    steps: u32,
) -> SlideResult {
    // A default enemy, on its feet up to 70 degrees.
    let capsule = AgentCapsule {
        radius: 0.35,
        half_height: 0.55,
        step_height: 0.4,
        cos_footing: SlopeParams::default().cos_footing(),
    };
    let dt = DT * ticks as f32;
    let mut at = SlideResult {
        position: start,
        ground: GroundRef::World,
        velocity: Vec3::ZERO,
        overlap: None,
        walled_by_moving_mover: None,
        lost_to_slope: Vec3::ZERO,
        on_unclimbable: false,
    };
    for _ in 0..steps {
        let players = near(
            &npc_at(at.position),
            &[player_at(at.position - heading * 0.4)],
        );
        let (mut desired, mut knockback) = (Vec3::ZERO, Vec3::ZERO);
        let shove = space_from_players(
            collision,
            &capsule,
            BodySize::npc(capsule.radius),
            at.position,
            at.ground,
            &mut desired,
            &mut knockback,
            &players,
            dt,
        )
        .expect("a player this near shoves");
        at = collide_and_slide_in_parts(
            collision,
            &capsule,
            at.position,
            at.ground,
            &AgentMotion {
                shove,
                ..AgentMotion::steered(desired)
            },
            at.velocity.y,
            &mut knockback,
            ENV,
            dt,
            ticks,
        );
        assert!(at.overlap.is_none(), "embedded at {at:?}");
    }
    at
}

#[test]
fn a_wall_never_turns_an_npcs_shove_over_a_ledge() {
    let start = Vec3::new(EDGE - 0.05, 0.9 + SKIN_DISTANCE, 2.0);
    for (world, heading) in turned_shoves() {
        for ticks in [1, 4] {
            let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
            let at = shoved_npc(&collision, start, heading, ticks, 180);
            let held = at.position;
            assert!(
                at.ground.is_grounded() && held.y > 0.8,
                "{ticks}-tick steps: fell to {held:?}"
            );
            assert!(held.x <= EDGE, "turned out over the drop to {held:?}");
            assert!(held.z < 1.2, "never reached the wall at {held:?}");
        }
    }
}

// Deeper than a step, though no deeper than a body's foot may hang over the
// steepest slope it can stand on.
#[test]
fn an_npc_is_never_shoved_off_a_ledge_a_little_over_a_step_high() {
    let start = Vec3::new(EDGE - 0.5, 0.9 + SKIN_DISTANCE, 0.0);
    for drop in [0.5, 0.6, 0.75] {
        let world = Geometry::default()
            .floor((-50.0, EDGE), 0.0)
            .floor((EDGE, 50.0), -drop)
            .build();
        for ticks in [1, 4] {
            let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
            let held = shoved_npc(&collision, start, Vec3::X, ticks, 180).position;
            assert!(
                held.x <= EDGE && held.y > 0.85,
                "{drop} m drop, {ticks}-tick steps: shoved to {held:?}"
            );
        }
    }
}

#[test]
fn a_shove_carries_an_npc_down_a_steep_slope_it_can_stand_on() {
    for deg in [45.0_f32, 65.0] {
        let slope = deg.to_radians().tan();
        let world = Geometry::default()
            .slope((-50.0, 50.0), (50.0 * slope, -50.0 * slope))
            .build();
        let rest = 0.55 + (0.35 + SKIN_DISTANCE) / deg.to_radians().cos();
        for ticks in [1, 4] {
            let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
            let down = shoved_npc(&collision, Vec3::Y * rest, Vec3::X, ticks, 60).position;
            assert!(
                down.x > 0.5,
                "{deg} degrees, {ticks}-tick steps: held at {down:?}"
            );
        }
    }
}

// The body rides high over a steep face, so the level floor at its foot is far
// below its centre without being a drop.
#[test]
fn a_shove_carries_an_npc_off_the_foot_of_a_steep_ramp() {
    for deg in [62.0_f32, 65.0, 69.0] {
        let slope = deg.to_radians().tan();
        let world = Geometry::default()
            .slope((-20.0, 0.0), (20.0 * slope, 0.0))
            .floor((0.0, 50.0), 0.0)
            .build();
        let rest = 0.55 + (0.35 + SKIN_DISTANCE) / deg.to_radians().cos();
        for ticks in [1, 4] {
            let start = Vec3::new(-0.3, 0.3 * slope + rest, 0.0);
            let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
            let down = shoved_npc(&collision, start, Vec3::X, ticks, 90).position;
            assert!(
                down.x > 0.5,
                "{deg} degrees, {ticks}-tick steps: held at {down:?}"
            );
        }
    }
}

// Leaning on a ramp's foot, the body stands on the landing the ramp comes down
// to, however far below it the ramp's own plane runs on.
#[test]
fn a_body_at_the_foot_of_a_steep_ramp_is_not_shoved_off_the_landings_side() {
    for deg in [60.0_f32, 65.0, 69.0] {
        let slope = deg.to_radians().tan();
        for drop in [0.5_f32, 0.6, 0.75, 1.0] {
            let top = 20.0 * slope;
            let world = Geometry::default()
                .quad(
                    [
                        Vec3::new(-20.0, top, -EDGE),
                        Vec3::new(-20.0, top, EDGE),
                        Vec3::new(0.0, 0.0, EDGE),
                        Vec3::new(0.0, 0.0, -EDGE),
                    ],
                    Vec3::Y,
                )
                .quad(
                    [
                        Vec3::new(0.0, 0.0, -EDGE),
                        Vec3::new(0.0, 0.0, EDGE),
                        Vec3::new(20.0, 0.0, EDGE),
                        Vec3::new(20.0, 0.0, -EDGE),
                    ],
                    Vec3::Y,
                )
                .floor((-50.0, 50.0), -drop)
                .build();
            // The body's side touches the face, its centre this far past it.
            for past in [0.05_f32, 0.1, 0.15, 0.2, 0.24] {
                let touching = 0.55 + (0.35 + SKIN_DISTANCE) / deg.to_radians().cos();
                let rest = (touching - past * slope).max(0.9 + SKIN_DISTANCE);
                let start = Vec3::new(past, rest, EDGE - 0.02);
                for ticks in [1, 4] {
                    let label = format!("{deg} degrees, {drop} m, {past} past, {ticks}-tick steps");
                    let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
                    let held = shoved_npc(&collision, start, Vec3::Z, ticks, 180).position;
                    assert!(
                        held.z <= EDGE && held.y > 0.85,
                        "{label}: shoved to {held:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_shove_carries_a_body_down_a_step_it_could_walk_down() {
    let world = Geometry::default()
        .floor((-50.0, 2.0), 0.0)
        .floor((2.0, 50.0), -0.28)
        .build();
    let (mut component, start) = standing(&world, Vec2::ZERO);
    let down = shoved(&mut component, &world, start, Vec3::X, 120);
    assert!(down.x > 3.0 && component.is_grounded(), "{down:?}");
}

#[test]
fn a_body_walks_off_a_ledge_while_it_is_shoved() {
    let world = Geometry::default()
        .floor((-50.0, 2.0), 0.0)
        .floor((2.0, 50.0), -4.0)
        .build();
    let (mut component, mut position) = standing(&world, Vec2::ZERO);
    for _ in 0..60 {
        let bodies = near(&player_at(position), &[player_at(position - Vec3::X * 0.3)]);
        position = step(
            &mut component,
            &world,
            &toward_x(),
            position,
            bodies.as_slice(),
        );
    }
    assert!(position.y < 0.0, "held at {position:?}");
}

#[test]
fn a_vault_runs_its_course_through_a_body() {
    let world = ledge_world(1.2, None);
    let run = |bodies: &[SpacedBody]| {
        let mut desc = vault_descriptor(ground_auto());
        desc.capsule.radius = 0.2;
        let mut component = PlayerMovementComponent::from_descriptor(&desc);
        let mut position = Vec3::new(4.0, rest_y(&desc, 0.0), 0.0);
        let mut vault = Vec::new();
        for _ in 0..90 {
            let bodies = near(&player_at(position), bodies);
            let vaulting = component.movement_state.kind() == MovementStateKind::Vault;
            position = step(
                &mut component,
                &world,
                &toward_x(),
                position,
                bodies.as_slice(),
            );
            if vaulting {
                vault.push(position);
            }
        }
        vault
    };
    let alone = run(&[]);
    assert!(!alone.is_empty(), "fixture: the pawn vaults");
    let through = run(&[npc_at(Vec3::new(5.4, 2.1, 0.0))]);
    assert_eq!(alone, through);
}

#[test]
fn spacing_a_crowded_player_allocates_nothing() {
    use postretro_sim::alloc_probe::AllocSnapshot;
    let world = Geometry::default().floor((-50.0, 50.0), 0.0).build();
    let (mut component, position) = standing(&world, Vec2::ZERO);
    let ring: Vec<SpacedBody> = (0..12)
        .map(|n| {
            let angle = n as f32 * std::f32::consts::TAU / 12.0;
            npc_at(position + Vec3::new(angle.cos(), 0.0, angle.sin()) * 0.55)
        })
        .collect();
    let input = walk(Vec2::new(0.6, 0.6));
    let crowded_tick = |component: &mut PlayerMovementComponent| {
        let bodies = near(&player_at(position), &ring);
        step(component, &world, &input, position, bodies.as_slice())
    };
    crowded_tick(&mut component);
    let snapshot = AllocSnapshot::arm();
    crowded_tick(&mut component);
    assert_eq!(snapshot.allocs_since(), 0);
}
