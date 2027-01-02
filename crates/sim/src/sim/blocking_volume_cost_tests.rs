// What 2,000 blocking volumes cost a tick of movement and a navmesh bake, beside
// no walls and beside the same walls drawn.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use std::hint::black_box;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use postretro_collision::EnvironmentView;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_level_compiler::map_data::NavParams;
use postretro_level_compiler::navmesh_bake::bake_navmesh_with_movers;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};

use super::teleport_tick_tests::trigger_movement_descriptor;
use crate::agent_steering;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionCapsule, CollisionWorld, MovingBody, SKIN_DISTANCE};
use crate::movement::{MovementInput, tick_with_immersion_and_armed};
use crate::nav::bake_contract_tests::{floor_quad, geo_from_triangles};

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);
const WALLS: usize = 2_000;
const COLUMNS: usize = 45;
const SPACING: f32 = 2.75;
/// Half the floor's width: the walls and a rim to walk on.
const HALF: f32 = 64.0;
const ENEMIES: usize = 32;
const TICKS: usize = 1_800;
const ROUNDS: usize = 3;

type Triangle = [[f32; 3]; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Walls {
    None,
    Volumes,
    Drawn,
}

/// Where the bodies walk.
#[derive(Clone, Copy, Debug)]
enum Lane {
    /// Down the aisles, passing a wall every step or two and touching none.
    Aisle,
    /// Into the walls and along them.
    Walls,
}

/// The two ends of each wall: 1.5 m wide, 30 cm thick, 3 m tall.
fn wall_spans() -> impl Iterator<Item = (Vec3, Vec3)> {
    let first = -SPACING * (COLUMNS - 1) as f32 / 2.0;
    (0..WALLS).map(move |wall| {
        let at = |index: usize| first + index as f32 * SPACING;
        let foot = Vec3::new(at(wall / COLUMNS), 0.0, at(wall % COLUMNS));
        (
            foot - Vec3::new(0.15, 0.0, 0.75),
            foot + Vec3::new(0.15, 3.0, 0.75),
        )
    })
}

fn volumes(walls: Walls) -> Vec<BlockingVolumeRecord> {
    if walls != Walls::Volumes {
        return Vec::new();
    }
    wall_spans()
        .map(|(min, max)| volume_box(BlockedBodies::EVERYONE, min, max))
        .collect()
}

/// The floor in 2 m tiles, and the walls where they are drawn.
fn drawn(walls: Walls) -> Vec<Triangle> {
    let tiles = HALF as i32;
    let mut triangles: Vec<Triangle> = (0..tiles * tiles)
        .flat_map(|tile| {
            let corner = |index: i32| index as f32 * 2.0 - HALF;
            let (x, z) = (corner(tile % tiles), corner(tile / tiles));
            floor_quad(x, z, x + 2.0, z + 2.0, 0.0)
        })
        .collect();
    if walls == Walls::Drawn {
        triangles.extend(wall_spans().flat_map(|(min, max)| box_triangles(min, max)));
    }
    triangles
}

fn box_triangles(min: Vec3, max: Vec3) -> [Triangle; 12] {
    let at = |corner: usize| {
        [
            if corner & 1 == 0 { min.x } else { max.x },
            if corner & 2 == 0 { min.y } else { max.y },
            if corner & 4 == 0 { min.z } else { max.z },
        ]
    };
    [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ]
    .map(|corners| corners.map(at))
}

fn world(walls: Walls) -> CollisionWorld {
    let triangles = drawn(walls);
    let points = triangles
        .iter()
        .flatten()
        .copied()
        .map(Vec3::from)
        .collect();
    let indices = (0..triangles.len() as u32)
        .map(|triangle| [triangle * 3, triangle * 3 + 1, triangle * 3 + 2])
        .collect();
    CollisionWorld::from_triangles_for_test(points, indices)
        .with_blocking_volumes_for_test(&volumes(walls))
}

fn enemy_lane(lane: Lane, enemy: usize) -> f32 {
    let row = (enemy as f32 - ENEMIES as f32 / 2.0) * SPACING;
    match lane {
        Lane::Aisle => row + SPACING / 2.0,
        Lane::Walls => row + 0.3,
    }
}

fn head_for(registry: &mut EntityRegistry, id: EntityId, goal: Vec3) {
    let mut agent = registry
        .get_component::<AgentComponent>(id)
        .unwrap()
        .clone();
    agent.destination = Some(goal);
    agent.planned_destination = Some(goal);
    agent.path = vec![goal];
    agent.replan_cooldown_ticks = u32::MAX;
    registry.set_component(id, agent).unwrap();
}

/// Tick times for the crowd and then for the player.
fn walk(walls: Walls, lane: Lane) -> [Vec<Duration>; 2] {
    let world = world(walls);
    let (radius, height) = (0.35, 1.8);
    let rest_y = height / 2.0 + SKIN_DISTANCE;
    let mut registry = EntityRegistry::new();
    let crowd: Vec<EntityId> = (0..ENEMIES)
        .map(|enemy| {
            let id = registry.spawn(Transform {
                position: Vec3::new(-1.4, rest_y, enemy_lane(lane, enemy)),
                ..Transform::default()
            });
            registry
                .set_component(id, AgentComponent::new(radius, height, 0.4, 4.0))
                .unwrap();
            id
        })
        .collect();
    let mut player = PlayerMovementComponent::from_descriptor(&trigger_movement_descriptor());
    let half = player.capsule.half_height + player.capsule.radius;
    let mut at = Vec3::new(
        1.4,
        half + SKIN_DISTANCE,
        enemy_lane(lane, 0) - SPACING * 3.0,
    );

    let mut samples = [Vec::with_capacity(TICKS), Vec::with_capacity(TICKS)];
    for tick in 0..TICKS {
        let east = tick / 300 % 2 == 0;
        if tick % 300 == 0 {
            for (enemy, &id) in crowd.iter().enumerate() {
                let x = if east { 60.0 } else { -60.0 };
                let goal = Vec3::new(x, rest_y, enemy_lane(lane, enemy));
                head_for(&mut registry, id, goal);
            }
        }
        let npc = CombinedCollisionWorld::static_only(&world, MovingBody::Npc);
        let began = Instant::now();
        black_box(agent_steering::tick(&mut registry, &npc, None, ENV, DT));
        samples[0].push(began.elapsed());

        let input = MovementInput {
            wish_dir: Vec2::new(if east { 1.0 } else { -1.0 }, 0.0),
            jump_pressed: false,
            dash_pressed: false,
            running: true,
            crouch_intent: false,
            facing_yaw: 0.0,
            facing_pitch: 0.0,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        };
        let body = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
        let began = Instant::now();
        at = tick_with_immersion_and_armed(&mut player, &input, &body, ENV, DT, at, &[], |_| false)
            .0;
        samples[1].push(began.elapsed());
    }
    let capsule = CollisionCapsule::new(player.capsule.radius, player.capsule.half_height);
    assert!(!world.walls(MovingBody::Player).overlaps(at, capsule));
    samples
}

/// The navmesh bake, and rebuilding the volumes' shapes as a level loads.
fn setup(walls: Walls) -> String {
    let geometry = geo_from_triangles(&drawn(walls));
    let volumes = volumes(walls);
    let began = Instant::now();
    let baked = bake_navmesh_with_movers(&geometry, &NavParams::default(), &[], &volumes, &[]);
    let bake = began.elapsed();
    let regions = baked.expect("the floor bakes").regions.len();
    let empty = world(Walls::None);
    let began = Instant::now();
    black_box(empty.with_blocking_volumes_for_test(&volumes));
    let shapes = began.elapsed();
    format!("navmesh {bake:.1?} ({regions} regions) | shapes at load {shapes:.1?}")
}

fn summary(mut samples: Vec<Duration>) -> String {
    samples.sort_unstable();
    let at = |q: f64| {
        let index = ((samples.len() - 1) as f64 * q).round() as usize;
        samples[index].as_secs_f64() * 1.0e6
    };
    let mean = samples.iter().sum::<Duration>().as_secs_f64() * 1.0e6 / samples.len() as f64;
    format!(
        "mean {mean:.1} us, median {:.1}, p99 {:.1}",
        at(0.5),
        at(0.99)
    )
}

#[test]
#[ignore = "measurement: run release with --ignored --nocapture --test-threads=1"]
fn two_thousand_volumes_by_tick_and_bake() {
    eprintln!("[Volumes] debug assertions {}", cfg!(debug_assertions));
    for round in 1..=ROUNDS {
        for walls in [Walls::None, Walls::Volumes, Walls::Drawn] {
            // Not the walls drawn: a compiled map has no floor under a drawn
            // wall, and this one does.
            if walls != Walls::Drawn {
                eprintln!("[Volumes] round {round} | {walls:?} | {}", setup(walls));
            }
            for lane in [Lane::Aisle, Lane::Walls] {
                let [crowd, player] = walk(walls, lane);
                eprintln!(
                    "[Volumes] round {round} | {walls:?} | {lane:?} | {ENEMIES} enemies: {} | player: {}",
                    summary(crowd),
                    summary(player)
                );
            }
        }
    }
}
