// Enemies finding their way past blocking volumes, over the navmesh the
// compiler bakes from them and the collision the engine builds from them.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;
use postretro_entities::EntityRegistry;
use postretro_level_compiler::map_data::NavParams;
use postretro_level_compiler::navmesh_bake::bake_navmesh_with_movers;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};

use super::mover_contact_tests::{DT, ENV, agent, floor_world, position, rest_y, spawn};
use super::*;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionCapsule, MovingBody, OVERLAP_TOLERANCE};
use crate::nav::bake_contract_tests::{floor_quad, geo_from_triangles};
use crate::nav::{NavGraph, find_path};

const START: Vec3 = Vec3::new(-4.0, 0.0, 0.0);
const GOAL: Vec3 = Vec3::new(4.0, 0.0, 0.0);
/// Long enough to walk twice the way round.
const TICKS: u32 = 900;

/// A 12 x 12 m floor, its middle at the origin.
fn routes(volumes: &[BlockingVolumeRecord]) -> NavGraph {
    let geometry = geo_from_triangles(&floor_quad(-6.0, -6.0, 6.0, 6.0, 0.0));
    let params = NavParams::default();
    let section =
        bake_navmesh_with_movers(&geometry, &params, &[], &[], volumes).expect("the floor bakes");
    NavGraph::from_section(&section)
}

/// Every place an enemy sent from [`START`] to [`GOAL`] is, tick by tick, and
/// whether it reports the way blocked at the end.
fn walk(volumes: &[BlockingVolumeRecord]) -> (Vec<Vec3>, bool) {
    let world = floor_world().with_blocking_volumes_for_test(volumes);
    let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Npc);
    let graph = routes(volumes);
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, START.with_y(rest_y(0.0)), None);
    set_destination(&mut registry, id, GOAL.with_y(rest_y(0.0)));
    let places = (0..TICKS)
        .map(|_| {
            tick(&mut registry, &collision, Some(&graph), ENV, DT);
            let at = position(&registry, id);
            let body = agent(&registry, id);
            let depth = world
                .walls(MovingBody::Npc)
                .overlap_depth_for_test(at, CollisionCapsule::new(body.radius, body.half_height()));
            assert!(depth <= OVERLAP_TOLERANCE, "{depth} m into a volume");
            at
        })
        .collect();
    let blocked = path_state(&registry, id).expect("an agent").blocked;
    (places, blocked)
}

fn arrives(places: &[Vec3]) -> bool {
    places
        .last()
        .is_some_and(|at| (*at - GOAL).with_y(0.0).length() < 0.6)
}

/// A wall one map unit thick across the straight way, from the floor's south
/// edge up to `north`, at `heights`.
fn thin_wall(blocks: BlockedBodies, north: f32, heights: [f32; 2]) -> BlockingVolumeRecord {
    volume_box(
        blocks,
        Vec3::new(0.0, heights[0], -7.0),
        Vec3::new(0.0254, heights[1], north),
    )
}

#[test]
fn an_enemy_walks_round_a_volume_across_its_way() {
    for blocks in [BlockedBodies::EVERYONE, BlockedBodies::NPCS] {
        // Too tall to pass, and one it could look over.
        for top in [3.0, 0.5] {
            let (places, blocked) = walk(&[thin_wall(blocks, 1.0, [0.0, top])]);
            assert!(arrives(&places), "{blocks:?}: ends at {:?}", places.last());
            assert!(!blocked);
            let widest = places.iter().map(|at| at.z).fold(f32::MIN, f32::max);
            assert!(widest > 1.0, "{blocks:?}: it went no further than {widest}");
        }
    }
}

// Erosion crowds the portals round a wall's end closer than a body's radius, and
// a search that gives up there leaves the enemy standing.
#[test]
fn a_route_round_a_volumes_end_joins_every_pair_of_places() {
    let graph = routes(&[thin_wall(BlockedBodies::NPCS, 1.0, [0.0, 3.0])]);
    let places = |side: f32| {
        (0..6).flat_map(move |x| {
            (0..15).map(move |z| {
                Vec3::new(side * (0.7 + 0.93 * x as f32), 0.0, -5.4 + 0.77 * z as f32)
            })
        })
    };
    for from in places(-1.0) {
        for to in places(1.0) {
            for (from, to) in [(from, to), (to, from)] {
                let path = find_path(&graph, from, to)
                    .unwrap_or_else(|| panic!("no route from {from} to {to}"));
                let mut at = from;
                for &next in &path.into_parts().0 {
                    if (at.x < 0.0) != (next.x < 0.0) {
                        let z = at.z + (next.z - at.z) * at.x / (at.x - next.x);
                        assert!(z > 1.0, "{from} to {to} crosses the volume at z {z}");
                    }
                    at = next;
                }
            }
        }
    }
}

#[test]
fn an_enemy_reports_its_target_unreachable_when_a_volume_closes_the_only_way() {
    for heights in [[0.0, 3.0], [0.0, 0.3], [1.0, 3.0]] {
        let (places, blocked) = walk(&[thin_wall(BlockedBodies::EVERYONE, 7.0, heights)]);
        assert!(blocked, "{heights:?}");
        assert!(places.iter().all(|at| at.x < 0.0), "{heights:?}");
    }
}

#[test]
fn a_volume_an_enemy_can_walk_under_or_that_stops_only_players_leaves_it_the_straight_way() {
    let height = NavParams::default().agent_height;
    for volume in [
        thin_wall(BlockedBodies::PLAYERS, 7.0, [0.0, 3.0]),
        thin_wall(BlockedBodies::EVERYONE, 7.0, [height + 0.05, 4.0]),
    ] {
        let (places, blocked) = walk(&[volume]);
        assert!(arrives(&places), "ends at {:?}", places.last());
        assert!(!blocked);
        assert!(places.iter().all(|at| at.z.abs() < 0.1));
    }
}
