// Enemies against blocking volumes through the steering tick: whom each kind
// stops, and what holds a downed or a dead one.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{HealthDescriptor, LifeStatesDescriptor, NpcBody, NpcLifeStateProfile};
use postretro_foundation::GroundRef;
use postretro_level_format::blocking_volumes::BlockedBodies;
use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavPortal, NavRegion};

use super::mover_contact_tests::{DT, ENV, agent, floor_world, position, rest_y, spawn};
use super::*;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionCapsule, CollisionWorld, MovingBody, OVERLAP_TOLERANCE};
use crate::nav::NavGraph;
use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;

const KINDS: [BlockedBodies; 3] = [
    BlockedBodies::EVERYONE,
    BlockedBodies::PLAYERS,
    BlockedBodies::NPCS,
];

fn step(registry: &mut EntityRegistry, world: &CollisionWorld, nav: Option<&NavGraph>) {
    let collision = CombinedCollisionWorld::static_only(world, MovingBody::Npc);
    tick(registry, &collision, nav, ENV, DT);
}

/// How deep the enemy stands in what stops a living one.
fn overlap(world: &CollisionWorld, registry: &EntityRegistry, id: EntityId) -> f32 {
    let body = agent(registry, id);
    world.walls(MovingBody::Npc).overlap_depth_for_test(
        position(registry, id),
        CollisionCapsule::new(body.radius, body.half_height()),
    )
}

#[test]
fn a_walking_enemy_is_stopped_by_the_volumes_that_name_it_and_by_no_other() {
    for blocks in KINDS {
        let world = floor_world().with_blocking_volumes_for_test(&[volume_box(
            blocks,
            Vec3::new(5.0, 0.0, -20.0),
            Vec3::new(5.1, 3.0, 20.0),
        )]);
        let mut registry = EntityRegistry::new();
        let id = spawn(
            &mut registry,
            Vec3::new(0.0, rest_y(0.0), 0.0),
            Some(Vec3::new(12.0, rest_y(0.0), 0.0)),
        );
        for tick_index in 0..240 {
            step(&mut registry, &world, None);
            let depth = overlap(&world, &registry, id);
            assert!(
                !blocks.stops_npcs() || depth <= OVERLAP_TOLERANCE,
                "{blocks:?}, tick {tick_index}: {depth} m into the volume"
            );
        }
        let reached = position(&registry, id).x + agent(&registry, id).radius;
        if blocks.stops_npcs() {
            assert!((4.9..5.0).contains(&reached), "{blocks:?}: at {reached}");
        } else {
            assert!(reached > 11.0, "{blocks:?}: at {reached}");
        }
    }
}

// --- Downed and dead on a volume's top --------------------------------------------

/// Half the width of the top an enemy lies on: narrow enough that the routes
/// round it lie within an enemy's reach.
const TOP_HALF: f32 = 0.25;
const TOP: f32 = 1.0;
/// Where the routes begin beside the volume, a radius away on a 0.25 m grid.
const HOLE_HALF: f32 = 0.75;
const RADIUS: f32 = 0.4;

fn perch(blocks: BlockedBodies) -> CollisionWorld {
    floor_world().with_blocking_volumes_for_test(&[volume_box(
        blocks,
        Vec3::new(-TOP_HALF, 0.0, -TOP_HALF),
        Vec3::new(TOP_HALF, TOP, TOP_HALF),
    )])
}

/// Routes over a 12 m square floor, with a hole round the volume at its middle.
fn routes_round_the_perch() -> NavGraph {
    let cells = |metres: f32| ((metres + 6.0) / 0.25) as u32;
    let region = |x0, z0, x1, z1| NavRegion {
        x0: cells(x0),
        z0: cells(z0),
        x1: cells(x1),
        z1: cells(z1),
        floor_y_min: 0.0,
        floor_y_max: 0.25,
        slope_deg: 0.0,
    };
    let portal = |region_a, region_b, z: f32, x0: f32, x1: f32| NavPortal {
        region_a,
        region_b,
        left: [x0, 0.0, z],
        right: [x1, 0.0, z],
    };
    let (edge, hole) = (6.0, HOLE_HALF);
    NavGraph::from_section(&NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [-6.0, 0.0, -6.0],
        cell_size: 0.25,
        dim_x: 48,
        dim_z: 48,
        agent_radius: RADIUS,
        agent_height: 1.8,
        step_height: 0.4,
        max_slope_deg: 45.0,
        regions: vec![
            region(-edge, -edge, edge, -hole),
            region(-edge, -hole, -hole, hole),
            region(hole, -hole, edge, hole),
            region(-edge, hole, edge, edge),
        ],
        portals: vec![
            portal(0, 1, -hole, -edge, -hole),
            portal(0, 2, -hole, hole, edge),
            portal(1, 3, hole, -edge, -hole),
            portal(2, 3, hole, hole, edge),
        ],
        gates: Vec::new(),
        links: Vec::new(),
    })
}

/// A living enemy at rest on the volume's top, or above it when nothing there
/// stops it.
fn enemy_on_top(registry: &mut EntityRegistry, declares_states: bool) -> EntityId {
    let id = spawn(registry, Vec3::new(0.0, rest_y(TOP), 0.0), None);
    registry
        .set_component(id, AgentComponent::new(RADIUS, 1.8, 0.4, 4.0))
        .unwrap();
    let graph = behavior_enemy_descriptor("perched").behavior.unwrap();
    registry
        .set_component(id, BrainComponent::from_graph(&graph))
        .unwrap();
    registry
        .set_component(
            id,
            HealthComponent::from_descriptor(&HealthDescriptor {
                max: 10.0,
                ..Default::default()
            }),
        )
        .unwrap();
    if declares_states {
        let laid_out = |body| NpcLifeStateProfile {
            body,
            ..Default::default()
        };
        let states = LifeStatesDescriptor {
            initial: "alive".into(),
            states: Default::default(),
            npc_states: BTreeMap::from([
                ("alive".into(), NpcLifeStateProfile::default()),
                ("down".into(), laid_out(NpcBody::Down)),
                ("dead".into(), laid_out(NpcBody::Corpse)),
            ])
            .into(),
            state_ids: BTreeMap::from([
                ("alive".into(), 0),
                ("down".into(), 1),
                ("dead".into(), 2),
            ])
            .into(),
            rejoin: Default::default(),
            table_revision: 0,
        };
        registry.bind_npc_life_states(id, Some(&states), None);
    }
    id
}

fn set_health(registry: &mut EntityRegistry, id: EntityId, current: f32) {
    let mut health = registry
        .get_component::<HealthComponent>(id)
        .unwrap()
        .clone();
    health.current = current;
    registry.set_component(id, health).unwrap();
}

/// How an enemy comes to lie on the top.
#[derive(Debug, Clone, Copy)]
enum Downed {
    /// Its life state changes with health to spare.
    WithHealthLeft,
    /// The hit that empties its health downs it in the same tick.
    ByTheKillingHit,
}

#[test]
fn a_downed_enemy_stays_on_a_volume_and_walks_off_when_it_gets_up() {
    let nav = routes_round_the_perch();
    for downed in [Downed::WithHealthLeft, Downed::ByTheKillingHit] {
        let world = perch(BlockedBodies::EVERYONE);
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let id = enemy_on_top(&mut registry.borrow_mut(), true);
        for _ in 0..10 {
            step(&mut registry.borrow_mut(), &world, Some(&nav));
        }
        if matches!(downed, Downed::ByTheKillingHit) {
            set_health(&mut registry.borrow_mut(), id, 0.0);
        }
        registry.borrow_mut().enter_npc_life_state(id, "down");
        for tick_index in 0..180 {
            crate::sim::run_death_sweep(&registry);
            step(&mut registry.borrow_mut(), &world, Some(&nav));
            let at = position(&registry.borrow(), id);
            assert!(
                (at - Vec3::new(0.0, rest_y(TOP), 0.0)).length() < 1.0e-3,
                "{downed:?}, tick {tick_index}: at {at:?}"
            );
        }

        let mut registry = registry.borrow_mut();
        set_health(&mut registry, id, 10.0);
        registry.enter_npc_life_state(id, "alive");
        assert!(overlap(&world, &registry, id) <= OVERLAP_TOLERANCE);
        let mut body = agent(&registry, id).clone();
        body.destination = Some(Vec3::new(4.0, rest_y(0.0), 0.0));
        registry.set_component(id, body).unwrap();
        for _ in 0..240 {
            step(&mut registry, &world, Some(&nav));
            assert!(overlap(&world, &registry, id) <= OVERLAP_TOLERANCE);
        }
        let at = position(&registry, id);
        assert!(
            at.x > 3.0 && (at.y - rest_y(0.0)).abs() < 1.0e-2,
            "{downed:?}: it walked off to its destination, at {at:?}"
        );
    }
}

#[test]
fn an_enemy_killed_for_good_falls_through_from_the_tick_after_its_death_settles() {
    for declares_states in [false, true] {
        let world = perch(BlockedBodies::EVERYONE);
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let id = enemy_on_top(&mut registry.borrow_mut(), declares_states);
        for _ in 0..10 {
            step(&mut registry.borrow_mut(), &world, None);
        }
        set_health(&mut registry.borrow_mut(), id, 0.0);
        if declares_states {
            registry.borrow_mut().enter_npc_life_state(id, "dead");
        }
        // Zero health the sweep has not accepted may still turn into a downed
        // state, so the volume holds it.
        step(&mut registry.borrow_mut(), &world, None);
        let mut height = position(&registry.borrow(), id).y;
        assert!((height - rest_y(TOP)).abs() < 1.0e-3, "held at {height}");

        crate::sim::run_death_sweep(&registry);
        assert!(registry.borrow().npc_death_has_settled(id));
        for tick_index in 0..120 {
            step(&mut registry.borrow_mut(), &world, None);
            let now = position(&registry.borrow(), id).y;
            assert!(
                now < height || (now - rest_y(0.0)).abs() < 1.0e-2,
                "states {declares_states}, tick {tick_index}: stopped at {now}"
            );
            height = now;
        }
        assert!(
            (height - rest_y(0.0)).abs() < 1.0e-2,
            "states {declares_states}: it lies on the drawn floor, at {height}"
        );
        assert_eq!(agent(&registry.borrow(), id).ground, GroundRef::World);
    }
}
