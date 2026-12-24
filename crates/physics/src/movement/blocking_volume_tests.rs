// Blocking volumes hold a player as drawn walls do, whatever the movement state.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/movement.md §1

use glam::{Vec2, Vec3};
use postretro_collision::EnvironmentView;
use postretro_foundation::{
    GroundRef, MovementStateKind, PlayerMovementComponent, PlayerMovementDescriptor, VaultEntry,
};
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};
use postretro_level_format::teleporters::{TeleportMode, TeleporterRecord, TeleportersSection};

use super::environment_tests::idle_input;
use super::overlap_tests::{Geometry, settled};
use super::seam_arrival::{Landmark, LandmarkRelative, SeamArrivalRefusal, apply_seam_arrival};
use super::slope_tests::{push, ramp, rest_over, runner, standing};
use super::vault_tests::{
    REACH, RISER_X, forward, ground_auto, grounded_at_riser, ledge_world, vault_descriptor,
    with_crouch_slide_dash,
};
use super::{MovementInput, tick_with_immersion};
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_volumes::{box_brush, volume_box};
use crate::collision::{
    CollisionCapsule, CollisionWorld, MovingBody, OVERLAP_TOLERANCE, SKIN_DISTANCE,
};
use crate::teleporters::Teleporters;

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);
const RADIUS: f32 = 0.4;
/// The boundary's inner faces sit this far from the origin on every side.
const HALF: f32 = 5.0;
const THICK: f32 = 0.05;

fn body() -> PlayerMovementDescriptor {
    let mut desc = with_crouch_slide_dash(vault_descriptor(ground_auto()));
    desc.air.jumps = 1;
    desc
}

/// Thin volumes round an open floor. The east side is two that meet at z = 0,
/// and neighbouring sides meet at the corners.
fn boundary() -> Vec<BlockingVolumeRecord> {
    let (low, high, out) = (-1.0, 8.0, HALF + THICK);
    [
        (Vec3::new(HALF, low, -out), Vec3::new(out, high, 0.0)),
        (Vec3::new(HALF, low, 0.0), Vec3::new(out, high, out)),
        (Vec3::new(-out, low, -out), Vec3::new(-HALF, high, out)),
        (Vec3::new(-HALF, low, HALF), Vec3::new(HALF, high, out)),
        (Vec3::new(-HALF, low, -out), Vec3::new(HALF, high, -HALF)),
    ]
    .map(|(min, max)| volume_box(BlockedBodies::EVERYONE, min, max))
    .to_vec()
}

fn open_floor() -> CollisionWorld {
    Geometry::default().floor((-50.0, 50.0), 0.0).build()
}

/// A drawn block across the way east, low enough to vault onto, its top
/// running on past the boundary.
fn vault_block() -> CollisionWorld {
    Geometry::default()
        .floor((-50.0, 2.5), 0.0)
        .wall_x(2.5, (0.0, 1.0), Vec3::NEG_X)
        .floor((2.5, 50.0), 1.0)
        .build()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Approach {
    Run,
    Dash,
    Jump,
    Slide,
    Vault,
    Knocked,
}

/// Drive a pawn from `start` along `heading` for two seconds. Returns how far
/// past a boundary face its capsule ever reached, its furthest distance out,
/// and the states it passed through.
fn drive(
    world: &CollisionWorld,
    approach: Approach,
    start: Vec2,
    heading: Vec2,
) -> (f32, f32, Vec<MovementStateKind>) {
    let start = Vec3::new(start.x, REACH + 0.05, start.y);
    let (mut component, mut position) = settled(&body(), world, start);
    let (mut past, mut furthest) = (f32::MIN, f32::MIN);
    let mut states = Vec::new();
    for tick in 0..120 {
        let every_half_second = tick % 30 == 5;
        let input = MovementInput {
            // At yaw 0 right is world +X and forward is world -Z.
            wish_dir: Vec2::new(heading.x, -heading.y),
            running: true,
            jump_pressed: approach == Approach::Jump && every_half_second,
            dash_pressed: approach == Approach::Dash && every_half_second,
            crouch_intent: approach == Approach::Slide && tick >= 20,
            ..idle_input()
        };
        if approach == Approach::Knocked && every_half_second {
            assert!(component.add_knockback(Vec3::new(heading.x * 30.0, 4.0, heading.y * 30.0)));
        }
        position = tick_with_immersion(&mut component, &input, world, ENV, DT, position).0;
        states.push(component.movement_state.kind());
        let reach = position.x.abs().max(position.z.abs()) + RADIUS;
        past = past.max(reach - HALF);
        furthest = furthest.max(reach);
        let depth = overlap_depth(world, &component, position);
        assert!(
            depth <= OVERLAP_TOLERANCE,
            "{approach:?} toward {heading}, tick {tick}: {depth} m deep at {position}"
        );
    }
    (past, furthest, states)
}

fn overlap_depth(
    world: &CollisionWorld,
    component: &PlayerMovementComponent,
    position: Vec3,
) -> f32 {
    world.walls(MovingBody::Player).overlap_depth_for_test(
        position,
        CollisionCapsule::new(component.capsule.radius, component.capsule.half_height),
    )
}

#[track_caller]
fn assert_clear(world: &CollisionWorld, component: &PlayerMovementComponent, position: Vec3) {
    let depth = overlap_depth(world, component, position);
    assert!(depth <= OVERLAP_TOLERANCE, "{depth} m deep at {position}");
}

#[test]
fn a_boundary_holds_a_player_however_it_arrives() {
    let ways = [
        // Square on to each side, the east one off its join.
        (Vec2::new(0.0, 2.0), Vec2::X),
        (Vec2::ZERO, Vec2::NEG_X),
        (Vec2::ZERO, Vec2::Y),
        (Vec2::ZERO, Vec2::NEG_Y),
        // Straight at the join, and sliding along the side across it.
        (Vec2::ZERO, Vec2::X),
        (Vec2::new(0.0, -3.0), Vec2::new(1.0, 0.6)),
        // Into corners, square and glancing.
        (Vec2::ZERO, Vec2::new(1.0, 1.0)),
        (Vec2::ZERO, Vec2::new(-1.0, 1.0)),
        (Vec2::ZERO, Vec2::new(1.0, -0.8)),
    ];
    for approach in [
        Approach::Run,
        Approach::Dash,
        Approach::Jump,
        Approach::Slide,
        Approach::Vault,
        Approach::Knocked,
    ] {
        let open = || match approach {
            Approach::Vault => vault_block(),
            _ => open_floor(),
        };
        let bounded = open().with_blocking_volumes_for_test(&boundary());
        for (start, heading) in ways {
            // Only the block lies east.
            if approach == Approach::Vault && heading.x <= 0.0 {
                continue;
            }
            let heading = heading.normalize();
            let what = format!("{approach:?} from {start} toward {heading}");
            let (past, _, states) = drive(&bounded, approach, start, heading);
            assert!(past <= OVERLAP_TOLERANCE, "{what}: {past} m past the face");
            assert!(past > -0.1, "{what}: never reached the boundary, {past} m");
            let expected = match approach {
                Approach::Dash => Some(MovementStateKind::Dash),
                Approach::Slide => Some(MovementStateKind::Slide),
                Approach::Vault => Some(MovementStateKind::Vault),
                _ => None,
            };
            if let Some(expected) = expected {
                assert!(states.contains(&expected), "{what}: only {states:?}");
            }
            let (_, furthest, _) = drive(&open(), approach, start, heading);
            assert!(
                furthest > HALF + 2.0,
                "{what}: control stopped at {furthest}"
            );
        }
    }
}

/// The barrier rows below use these three marks, in this order.
const KINDS: [BlockedBodies; 3] = [
    BlockedBodies::EVERYONE,
    BlockedBodies::PLAYERS,
    BlockedBodies::NPCS,
];

// --- Whom it stops ------------------------------------------------------------

#[test]
fn a_player_walks_into_the_volumes_that_name_players_and_through_the_rest() {
    for blocks in KINDS {
        let world = open_floor().with_blocking_volumes_for_test(&[volume_box(
            blocks,
            Vec3::new(HALF, 0.0, -2.0),
            Vec3::new(HALF + THICK, 3.0, 2.0),
        )]);
        let (_, furthest, _) = drive(&world, Approach::Run, Vec2::ZERO, Vec2::X);
        assert_eq!(
            furthest <= HALF + OVERLAP_TOLERANCE,
            blocks.stops_players(),
            "{blocks:?}: reached {furthest}"
        );
    }
}

/// Thin upright volumes across a ramp, 1 m up it and down it from the origin.
fn walls_on_a_ramp(deg: f32) -> [BlockingVolumeRecord; 2] {
    let high = deg.to_radians().tan() + 12.0;
    let across = |x: f32| {
        volume_box(
            BlockedBodies::EVERYONE,
            Vec3::new(x, -high, -40.0),
            Vec3::new(x + THICK, high, 40.0),
        )
    };
    [across(1.0), across(-1.0 - THICK)]
}

#[test]
fn a_volume_across_a_steep_ramp_holds_a_player_going_up_and_down_it() {
    let desc = runner();
    for deg in [40.0_f32, 55.0, 62.0] {
        let bounded = ramp(deg, 0.0).with_blocking_volumes_for_test(&walls_on_a_ramp(deg));
        for way in [Vec3::X, Vec3::NEG_X] {
            for (heading, knocked) in [(way, false), (way, true), (way + Vec3::Z * 0.4, false)] {
                let run = |world: &CollisionWorld| {
                    let start = Vec3::Y * rest_over(&desc, deg, 0.0);
                    let (mut component, mut position) = standing(&desc, world, start);
                    let mut furthest = f32::MIN;
                    for tick in 0..90 {
                        if knocked && tick % 30 == 5 {
                            assert!(component.add_knockback(way * 20.0 + Vec3::Y * 4.0));
                        }
                        let input = push(heading.normalize(), true);
                        position =
                            tick_with_immersion(&mut component, &input, world, ENV, DT, position).0;
                        assert_clear(world, &component, position);
                        furthest = furthest.max(position.dot(way) + desc.capsule.radius);
                    }
                    furthest
                };
                let what = format!("{deg} degrees toward {heading}, knocked: {knocked}");
                let held = run(&bounded);
                assert!(
                    (0.85..=1.0 + OVERLAP_TOLERANCE).contains(&held),
                    "{what}: reached {held}"
                );
                let free = run(&ramp(deg, 0.0));
                assert!(free > 1.5, "{what}: control stopped at {free}");
            }
        }
    }
}

// --- Vault --------------------------------------------------------------------

/// Whether a pawn pressing toward the riser ever vaults: from the floor, or
/// from the air beside it.
fn vaults(world: &CollisionWorld, airborne: bool) -> bool {
    let desc = vault_descriptor(VaultEntry {
        ground: Some(postretro_foundation::VaultTrigger::Auto),
        ..VaultEntry::default()
    });
    let (mut component, mut position) = if airborne {
        let mut component = PlayerMovementComponent::from_descriptor(&desc);
        component.velocity = Vec3::new(7.0, 0.0, 0.0);
        component.coyote_timer_ms = 1000.0;
        let position = Vec3::new(RISER_X - RADIUS - 0.05, 0.5 + REACH, 0.0);
        (component, position)
    } else {
        grounded_at_riser(&desc, world, 0.05)
    };
    let mut vaulted = false;
    for _ in 0..40 {
        position = tick_with_immersion(&mut component, &forward(), world, ENV, DT, position).0;
        assert_clear(world, &component, position);
        vaulted |= component.movement_state.kind() == MovementStateKind::Vault;
    }
    vaulted
}

#[test]
fn a_volume_of_vault_height_offers_no_vault_where_a_drawn_block_does() {
    let volume = volume_box(
        BlockedBodies::EVERYONE,
        Vec3::new(RISER_X, 0.0, -10.0),
        Vec3::new(RISER_X + 10.0, 1.0, 10.0),
    );
    let bare = open_floor().with_blocking_volumes_for_test(&[volume]);
    for airborne in [false, true] {
        assert!(
            !vaults(&bare, airborne),
            "airborne {airborne}: onto a volume"
        );
        assert!(
            vaults(&ledge_world(1.0, None), airborne),
            "airborne {airborne}: control, onto a drawn block"
        );
    }
}

#[test]
fn a_volume_on_a_drawn_block_refuses_the_vault_onto_it() {
    // From a slab too thin to notice to one far taller than the reach, and one
    // hung too low over the block to stand under.
    for (low, high) in [(1.0, 1.1), (1.0, 1.8), (1.0, 6.0), (2.0, 3.0)] {
        for blocks in KINDS {
            let world = ledge_world(1.0, None).with_blocking_volumes_for_test(&[volume_box(
                blocks,
                Vec3::new(RISER_X, low, -10.0),
                Vec3::new(RISER_X + 10.0, high, 10.0),
            )]);
            for airborne in [false, true] {
                assert_eq!(
                    vaults(&world, airborne),
                    !blocks.stops_players(),
                    "{blocks:?} from {low} to {high}, airborne {airborne}"
                );
            }
        }
    }
}

// --- Standing on and under ------------------------------------------------------

#[test]
fn a_player_lands_on_a_volumes_flat_top_and_stands_there() {
    let top = 1.0;
    let world = open_floor().with_blocking_volumes_for_test(&[volume_box(
        BlockedBodies::PLAYERS,
        Vec3::new(-2.0, 0.0, -2.0),
        Vec3::new(2.0, top, 2.0),
    )]);
    let mut component = PlayerMovementComponent::from_descriptor(&body());
    let mut position = Vec3::new(0.0, top + REACH + 1.0, 0.0);
    let tick = |component: &mut _, input: &_, position| {
        let position = tick_with_immersion(component, input, &world, ENV, DT, position).0;
        assert_clear(&world, component, position);
        position
    };
    for _ in 0..60 {
        position = tick(&mut component, &idle_input(), position);
    }
    let rest = top + REACH + SKIN_DISTANCE;
    assert!(component.is_grounded());
    assert_eq!(component.ground, GroundRef::World);
    assert!((position.y - rest).abs() < 1.0e-3, "rests at {position}");
    // It walks along the top and off its edge like any floor.
    for _ in 0..10 {
        position = tick(&mut component, &forward(), position);
        assert!((position.y - rest).abs() < 1.0e-3 && component.is_grounded());
    }
    for _ in 0..80 {
        position = tick(&mut component, &forward(), position);
    }
    assert!(
        position.y < REACH + 0.1,
        "walked off onto the floor: {position}"
    );
}

#[test]
fn a_crouched_player_stands_up_only_once_no_volume_hangs_over_them() {
    let hung = |blocks| {
        open_floor().with_blocking_volumes_for_test(&[volume_box(
            blocks,
            Vec3::new(-3.0, 2.0, -3.0),
            Vec3::new(3.0, 5.0, 3.0),
        )])
    };
    let crouching = MovementInput {
        crouch_intent: true,
        ..idle_input()
    };
    let run = |component: &mut PlayerMovementComponent, world: &_, input: &_, mut position| {
        for _ in 0..30 {
            position = tick_with_immersion(component, input, world, ENV, DT, position).0;
            assert_clear(world, component, position);
        }
        position
    };
    let (mut component, position) =
        settled(&body(), &open_floor(), Vec3::new(0.0, REACH + 0.05, 0.0));
    let held = hung(BlockedBodies::EVERYONE);
    let position = run(&mut component, &open_floor(), &crouching, position);
    let position = run(&mut component, &held, &idle_input(), position);
    assert_eq!(component.movement_state.kind(), MovementStateKind::Crouch);
    // An NPC volume in its place is nothing to a player, and neither is none.
    for open in [hung(BlockedBodies::NPCS), open_floor()] {
        let mut component = component.clone();
        run(&mut component, &open, &idle_input(), position);
        assert_eq!(component.movement_state.kind(), MovementStateKind::Normal);
    }
}

// --- Arrivals --------------------------------------------------------------------

const ARRIVAL: Vec3 = Vec3::new(20.0, 3.0, 0.0);

/// A volume, or a drawn wall, through the arrival pose.
fn arrivals() -> Vec<(CollisionWorld, bool, String)> {
    let (min, max) = (ARRIVAL - Vec3::ONE, ARRIVAL + Vec3::ONE);
    let wall = Geometry::default()
        .floor((-5.0, 5.0), 0.0)
        .wall_x(ARRIVAL.x, (0.0, 6.0), Vec3::X)
        .build();
    let mut worlds = vec![(wall, true, String::from("a drawn wall"))];
    for blocks in KINDS {
        let world = Geometry::default()
            .floor((-5.0, 5.0), 0.0)
            .build()
            .with_blocking_volumes_for_test(&[volume_box(blocks, min, max)]);
        worlds.push((world, blocks.stops_players(), format!("{blocks:?}")));
    }
    worlds
}

#[test]
fn a_teleport_into_a_volume_that_stops_players_is_refused_as_one_into_a_wall_is() {
    for (mut world, blocked, what) in arrivals() {
        world.teleporters = Teleporters::from_section(&TeleportersSection {
            teleporters: vec![TeleporterRecord {
                source_entity: 1,
                mode: TeleportMode::Classic,
                enabled_on_spawn: true,
                brushes: vec![box_brush(Vec3::splat(-3.0), Vec3::splat(3.0))],
                destination_origin: ARRIVAL.to_array(),
                destination_yaw: 0.0,
                landmark_origin: [0.0; 3],
                landmark_yaw: 0.0,
                arrival_sound: String::new(),
                on_teleport: String::new(),
            }],
        });
        let mut component = PlayerMovementComponent::from_descriptor(&body());
        let start = Vec3::new(0.0, REACH + SKIN_DISTANCE, 0.0);
        let (position, events, _) =
            tick_with_immersion(&mut component, &idle_input(), &world, ENV, DT, start);
        assert_eq!(events.teleport.is_none(), blocked, "{what}");
        assert_eq!(position != ARRIVAL, blocked, "{what}: {position}");
    }
}

#[test]
fn a_seam_arrival_into_a_volume_that_stops_players_is_refused_as_one_into_a_wall_is() {
    let landmark = Landmark {
        origin: ARRIVAL,
        yaw: 0.0,
    };
    let arrival = LandmarkRelative::at_rest(Vec3::ZERO, 0.0, 0.0);
    for (world, blocked, what) in arrivals() {
        let mut component = PlayerMovementComponent::from_descriptor(&body());
        // The app builds this world for its other queries too, so the arrival
        // must not depend on whom it was built for.
        let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
        let placed = apply_seam_arrival(&mut component, &collision, &arrival, landmark, |_| false);
        assert_eq!(
            placed.err(),
            blocked.then_some(SeamArrivalRefusal::Blocked),
            "{what}"
        );
    }
}
