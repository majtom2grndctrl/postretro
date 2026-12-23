// See-through brushes in the navmesh bake: a pane blocks as a wall does, and
// what one can walk on, under or over stays walkable.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::{DVec3, Vec3};
use postretro_level_format::navmesh::NavMeshSection;
use postretro_sim::nav::{NavGraph, find_path};

use super::mover_tests::{GEOMETRY, box_brush};
use super::stage::stage_key;
use super::tests::{ceiling_quad, floor_quad, geo_from_triangles, no_erode_params};
use super::{bake_navmesh_with_movers, see_through_hulls};
use crate::cache::CacheKey;
use crate::map_data::{BrushPlane, BrushVolume, NavParams};

type Triangle = [[f32; 3]; 3];

/// The room's floor and ceiling: 4 m square, 3 m tall. Sixteen columns each
/// way, their centres at 0.125 m and every 0.25 m on.
fn room() -> Vec<Triangle> {
    [
        floor_quad(0.0, 0.0, 4.0, 4.0, 0.0),
        ceiling_quad(0.0, 0.0, 4.0, 4.0, 3.0),
    ]
    .concat()
}

fn hull(min: [f64; 3], max: [f64; 3]) -> BrushVolume {
    box_brush(DVec3::from_array(min), DVec3::from_array(max))
}

fn bake_with(
    triangles: &[Triangle],
    see_through: &[BrushVolume],
    params: &NavParams,
) -> NavMeshSection {
    let hulls: Vec<&BrushVolume> = see_through.iter().collect();
    bake_navmesh_with_movers(&geo_from_triangles(triangles), params, &[], &[], &hulls)
        .expect("the fixture bakes")
}

fn route(section: &NavMeshSection, from: [f32; 3], to: [f32; 3]) -> Option<Vec<Vec3>> {
    let graph = NavGraph::from_section(section);
    find_path(&graph, Vec3::from_array(from), Vec3::from_array(to)).map(|path| path.to_vec())
}

/// Whether a region on floor level `floor` covers world `(x, z)`.
fn covers(section: &NavMeshSection, x: f32, z: f32, floor: f32) -> bool {
    let cell_x = (x - section.origin[0]) / section.cell_size;
    let cell_z = (z - section.origin[2]) / section.cell_size;
    section.regions.iter().any(|region| {
        (region.x0 as f32..region.x1 as f32).contains(&cell_x)
            && (region.z0 as f32..region.z1 as f32).contains(&cell_z)
            && (region.floor_y_min - floor).abs() < 0.01
    })
}

/// A pane 4 map units thick and one 16 units thick, by their extents along x.
/// The thin one lies between two column centres, 1.875 and 2.125.
const PANES: [[f64; 2]; 2] = [[1.89, 1.9916], [1.8, 2.2064]];

#[test]
fn a_full_height_pane_routes_round_through_the_gap_beside_it() {
    for [x0, x1] in PANES {
        let pane = hull([x0, 0.0, 0.0], [x1, 3.0, 3.0]);
        let section = bake_with(&room(), &[pane], &no_erode_params());
        let path = route(&section, [0.5, 0.0, 0.5], [3.5, 0.0, 0.5]).expect("the gap is open");
        assert!(
            path.iter().any(|point| point.z > 2.99),
            "x {x0}..{x1}: the path runs through the pane: {path:?}"
        );
    }
    let open = bake_with(&room(), &[], &no_erode_params());
    let path = route(&open, [0.5, 0.0, 0.5], [3.5, 0.0, 0.5]).expect("an open room");
    assert!(path.iter().all(|point| point.z < 0.6), "{path:?}");
}

#[test]
fn a_full_height_pane_across_the_room_leaves_no_route() {
    for [x0, x1] in PANES {
        let pane = hull([x0, 0.0, 0.0], [x1, 3.0, 4.0]);
        let section = bake_with(&room(), &[pane], &no_erode_params());
        assert_eq!(
            route(&section, [0.5, 0.0, 0.5], [3.5, 0.0, 0.5]),
            None,
            "x {x0}..{x1}"
        );
    }
}

// The pane fills whole columns, so the opaque twin's missing floor is exactly
// the floor it covers. Equal sections mean equal agent-radius margins too.
#[test]
fn a_pane_bakes_what_an_opaque_wall_in_its_place_bakes() {
    let params = NavParams {
        agent_radius: 0.4,
        ..no_erode_params()
    };
    let pane = hull([1.75, 0.0, 0.0], [2.25, 3.0, 4.0]);
    let walled = [
        floor_quad(0.0, 0.0, 1.75, 4.0, 0.0),
        floor_quad(2.25, 0.0, 4.0, 4.0, 0.0),
        ceiling_quad(0.0, 0.0, 4.0, 4.0, 3.0),
    ]
    .concat();
    assert_eq!(
        bake_with(&room(), &[pane], &params),
        bake_with(&walled, &[], &params)
    );
}

// A pane from corner to corner, 6 cm thick. It stands in the columns along the
// diagonal and reaches a corner of each one beside them, and drops no other.
#[test]
fn a_diagonal_pane_drops_only_the_columns_it_stands_in() {
    let across = DVec3::new(1.0, 0.0, -1.0).normalize();
    let mut pane = hull([0.0; 3], [4.0, 3.0, 4.0]);
    for normal in [across, -across] {
        pane.planes.push(BrushPlane {
            normal,
            distance: 0.03,
        });
    }
    let section = bake_with(&room(), &[pane], &no_erode_params());
    for z in 0..16_i32 {
        for x in 0..16_i32 {
            let at = |cell: i32| cell as f32 * 0.25 + 0.125;
            assert_eq!(
                covers(&section, at(x), at(z), 0.0),
                (x - z).abs() >= 2,
                "column {x}, {z}"
            );
        }
    }
    assert_eq!(route(&section, [3.5, 0.0, 0.5], [0.5, 0.0, 3.5]), None);
}

#[test]
fn a_catwalk_and_the_floor_under_it_stay_walkable() {
    let mut triangles = floor_quad(0.0, 0.0, 4.0, 4.0, 0.0).to_vec();
    triangles.extend(floor_quad(0.0, 1.5, 4.0, 2.5, 2.3));
    triangles.extend(ceiling_quad(0.0, 1.5, 4.0, 2.5, 2.2));
    let catwalk = hull([0.0, 2.2, 1.5], [4.0, 2.3, 2.5]);
    let section = bake_with(&triangles, &[catwalk], &no_erode_params());

    assert!(covers(&section, 2.1, 2.1, 0.0), "the floor under it");
    assert!(covers(&section, 2.1, 2.1, 2.3), "its top");
    assert_eq!(
        section,
        bake_with(&triangles, &[], &no_erode_params()),
        "the catwalk's hull drops nothing"
    );
}

#[test]
fn a_low_curb_stays_climbable() {
    let mut triangles = room();
    triangles.extend(floor_quad(1.5, 0.0, 2.5, 4.0, 0.25));
    let curb = hull([1.5, 0.0, 0.0], [2.5, 0.25, 4.0]);
    let section = bake_with(&triangles, &[curb], &no_erode_params());

    assert!(covers(&section, 2.1, 2.1, 0.25), "one stands on the curb");
    assert!(!covers(&section, 2.1, 2.1, 0.0), "not on the floor in it");
    assert!(covers(&section, 1.4, 2.1, 0.0), "the floor beside it");
    assert!(route(&section, [0.5, 0.0, 2.0], [3.5, 0.0, 2.0]).is_some());
}

// The floor runs on under the ramp, as it does under any see-through brush.
#[test]
fn a_ramp_carries_a_route_up_to_a_platform() {
    // Rises 30 degrees, from the floor at x = 1 to the platform at x = 3.
    let rise = 2.0 * 30.0_f64.to_radians().tan();
    let top = rise as f32;
    let mut triangles = floor_quad(0.0, 0.0, 3.0, 4.0, 0.0).to_vec();
    triangles.extend(floor_quad(3.0, 0.0, 4.0, 4.0, top));
    let without = triangles.clone();
    triangles.extend([
        [[1.0, 0.0, 0.0], [3.0, top, 4.0], [3.0, top, 0.0]],
        [[1.0, 0.0, 0.0], [1.0, 0.0, 4.0], [3.0, top, 4.0]],
    ]);
    let mut ramp = hull([1.0, 0.0, 0.0], [3.0, rise, 4.0]);
    let up = DVec3::new(-rise, 2.0, 0.0).normalize();
    ramp.planes.push(BrushPlane {
        normal: up,
        distance: up.dot(DVec3::X),
    });

    let (floor, platform) = ([0.5, 0.0, 2.0], [3.5, top, 2.0]);
    let section = bake_with(&triangles, &[ramp], &no_erode_params());
    assert!(route(&section, floor, platform).is_some());
    let section = bake_with(&without, &[], &no_erode_params());
    assert_eq!(route(&section, floor, platform), None, "only the ramp");
}

#[test]
fn the_stage_key_follows_the_hulls_and_ignores_an_empty_list() {
    let params = no_erode_params();
    let key = |brushes: &[BrushVolume], see_through: &[bool]| {
        let hulls = see_through_hulls(brushes, see_through);
        stage_key(&GEOMETRY, &params, &[], &[], &hulls).as_filename()
    };
    let pane = hull([1.75, 0.0, 0.0], [2.0, 3.0, 4.0]);
    let mut retextured = pane.clone();
    for side in &mut retextured.sides {
        side.texture = "glass/other".to_string();
    }
    let moved = hull([2.0, 0.0, 0.0], [2.25, 3.0, 4.0]);
    let mut tilted = pane.clone();
    tilted.planes[0].normal = DVec3::new(0.0, 1.0, 0.01).normalize();

    let base = key(std::slice::from_ref(&pane), &[true]);
    assert_eq!(key(&[retextured], &[true]), base);
    assert_ne!(key(&[moved], &[true]), base);
    assert_ne!(key(&[tilted], &[true]), base, "same bounds, other planes");

    // The key of a map with no mover and no waypoint, as it was laid out
    // before the bake read see-through brushes.
    let mut buf = Vec::new();
    buf.extend_from_slice(b"geometry");
    buf.extend_from_slice(&GEOMETRY);
    buf.extend_from_slice(&postcard::to_allocvec(&params).expect("nav params serialize"));
    buf.extend_from_slice(&[0; 16]);
    let before = CacheKey::new("navmesh", 7, blake3::hash(&buf).as_bytes()).as_filename();
    assert_eq!(key(&[], &[]), before);
    assert_eq!(key(&[pane], &[false]), before);
    assert_ne!(base, before, "a map with a pane misses its older entry");
}
