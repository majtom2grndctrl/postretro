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

/// A pane across x = 2, by its extents along x. No column centre lies in the
/// first, third or fourth: the centres near them are 1.875 and 2.125.
const PANES: [(&str, [f64; 2]); 4] = [
    ("4 units thick", [1.89, 1.9916]),
    ("16 units thick", [1.8, 2.2064]),
    ("with a face on a cell line", [2.0, 2.1016]),
    ("with a face on a column's centre", [1.875, 1.9766]),
];

#[test]
fn a_full_height_pane_routes_round_through_the_gap_beside_it() {
    for (name, [x0, x1]) in PANES {
        let pane = hull([x0, 0.0, 0.0], [x1, 3.0, 3.0]);
        let section = bake_with(&room(), &[pane], &no_erode_params());
        let path = route(&section, [0.5, 0.0, 0.5], [3.5, 0.0, 0.5]).expect("the gap is open");
        assert!(
            path.iter().any(|point| point.z > 2.99),
            "{name}: the path runs through the pane: {path:?}"
        );
    }
    let open = bake_with(&room(), &[], &no_erode_params());
    let path = route(&open, [0.5, 0.0, 0.5], [3.5, 0.0, 0.5]).expect("an open room");
    assert!(path.iter().all(|point| point.z < 0.6), "{path:?}");
}

#[test]
fn a_full_height_pane_across_the_room_leaves_no_route() {
    for (name, [x0, x1]) in PANES {
        let pane = hull([x0, 0.0, 0.0], [x1, 3.0, 4.0]);
        let section = bake_with(&room(), &[pane], &no_erode_params());
        assert_eq!(
            route(&section, [0.5, 0.0, 0.5], [3.5, 0.0, 0.5]),
            None,
            "{name}"
        );
    }
}

// The panes meet at z = 2.125, the line through a row of column centres, so
// each only touches the links along it.
#[test]
fn two_panes_meeting_on_a_line_of_column_centres_leave_no_route() {
    let panes = [
        hull([1.89, 0.0, 0.0], [1.9916, 3.0, 2.125]),
        hull([1.89, 0.0, 2.125], [1.9916, 3.0, 4.0]),
    ];
    let section = bake_with(&room(), &panes, &no_erode_params());
    assert_eq!(route(&section, [0.5, 0.0, 0.5], [3.5, 0.0, 0.5]), None);
}

// 6 cm thick, one along a diagonal of column centres and one midway between
// two. Either way it costs one column a row and parts the room.
#[test]
fn a_diagonal_pane_drops_one_column_a_row_and_leaves_no_route() {
    let across = DVec3::new(1.0, 0.0, -1.0).normalize();
    for (offset, lost) in [(0.0, 0), (0.125, 1)] {
        let mut pane = hull([0.0; 3], [4.0, 3.0, 4.0]);
        let middle = across.dot(DVec3::X * offset);
        for (normal, distance) in [(across, middle + 0.03), (-across, 0.03 - middle)] {
            pane.planes.push(BrushPlane { normal, distance });
        }
        let section = bake_with(&room(), &[pane], &no_erode_params());
        for z in 0..16_i32 {
            for x in 0..16_i32 {
                let at = |cell: i32| cell as f32 * 0.25 + 0.125;
                assert_eq!(
                    covers(&section, at(x), at(z), 0.0),
                    x - z != lost,
                    "offset {offset}: column {x}, {z}"
                );
            }
        }
        assert_eq!(route(&section, [3.5, 0.0, 0.5], [0.5, 0.0, 3.5]), None);
    }
}

/// Map units to metres.
const UNIT: f64 = 0.0254;

// A wall 16 units thick with a doorway, against its opaque twin, whose floor
// stops at its faces. 64 units is 6.5 columns, so where the grid falls decides
// whether the agent radius leaves a way through; 72 always does.
#[test]
fn a_glass_doorway_bakes_what_an_opaque_one_does_wherever_the_grid_falls() {
    let params = NavParams {
        agent_radius: 0.4,
        ..no_erode_params()
    };
    let ceiling = ceiling_quad(0.0, 0.0, 6.0, 6.0, 3.0);
    let glass_room = [floor_quad(0.0, 0.0, 6.0, 6.0, 0.0), ceiling].concat();
    let (x0, x1) = (2.9, 2.9 + 16.0 * UNIT);
    let (from, to) = ([0.9, 0.0, 3.0], [5.1, 0.0, 3.0]);
    for (width, open_at) in [(64.0, 4), (72.0, 8)] {
        let mut routed = 0;
        for eighth in 0..8 {
            let z0 = 2.0 + (f64::from(eighth) + 0.5) / 8.0 * 0.25;
            let z1 = z0 + width * UNIT;
            let panes = [
                hull([x0, 0.0, 0.0], [x1, 3.0, z0]),
                hull([x0, 0.0, z1], [x1, 3.0, 6.0]),
            ];
            let opaque_room = [
                floor_quad(0.0, 0.0, x0 as f32, 6.0, 0.0),
                floor_quad(x1 as f32, 0.0, 6.0, 6.0, 0.0),
                floor_quad(x0 as f32, z0 as f32, x1 as f32, z1 as f32, 0.0),
                ceiling,
            ]
            .concat();
            let glass = bake_with(&glass_room, &panes, &params);
            let opaque = bake_with(&opaque_room, &[], &params);
            let opens = |section| route(section, from, to).is_some();
            assert!(
                opens(&glass) || !opens(&opaque),
                "{width} units from z {z0}: only the opaque doorway routes"
            );
            assert_eq!(glass, opaque, "{width} units from z {z0}");
            routed += usize::from(opens(&glass));
        }
        assert_eq!(routed, open_at, "{width} units: offsets that route");
    }
}

// Seven columns wide, which the agent radius cuts to one. The rails stand on
// its edges with no floor past them in reach of a step.
#[test]
fn thin_rails_on_a_catwalk_cost_it_no_width() {
    let params = NavParams {
        agent_radius: 0.4,
        ..no_erode_params()
    };
    let triangles = [
        floor_quad(0.0, 0.0, 6.0, 4.0, 0.0),
        floor_quad(0.0, 1.0, 6.0, 2.75, 3.0),
        ceiling_quad(0.0, 1.0, 6.0, 2.75, 2.9),
    ]
    .concat();
    let rails = [
        hull([0.0, 3.0, 1.0], [6.0, 4.0, 1.05]),
        hull([0.0, 3.0, 2.7], [6.0, 4.0, 2.75]),
    ];
    let railed = bake_with(&triangles, &rails, &params);
    assert!(covers(&railed, 3.1, 1.875, 3.0), "the middle column");
    assert!(route(&railed, [1.0, 3.0, 1.875], [5.0, 3.0, 1.875]).is_some());
    assert_eq!(railed, bake_with(&triangles, &[], &params));
}

// The slab, 16 to 24 units up, is near enough the floor under it to merge with
// it into one span at floor height, which the slab would then block.
#[test]
fn a_thin_raised_grate_keeps_its_top_up_a_step() {
    let [step, under, top] = [12.0, 16.0, 24.0].map(|units| units * UNIT);
    let triangles = [
        floor_quad(0.0, 0.0, 1.0, 4.0, 0.0),
        floor_quad(1.0, 0.0, 2.0, 4.0, step as f32),
        floor_quad(2.0, 0.0, 4.0, 4.0, 0.0),
        ceiling_quad(2.0, 0.0, 3.0, 4.0, under as f32),
        floor_quad(2.0, 0.0, 3.0, 4.0, top as f32),
    ]
    .concat();
    let slab = hull([2.0, under, 0.0], [3.0, top, 4.0]);
    let params = NavParams {
        step_height: 0.5,
        ..no_erode_params()
    };
    let section = bake_with(&triangles, &[slab], &params);
    assert!(covers(&section, 2.6, 2.1, top as f32), "its top");
    assert!(!covers(&section, 2.6, 2.1, 0.0), "not the floor under it");
    assert!(route(&section, [0.5, 0.0, 2.0], [2.6, top as f32, 2.0]).is_some());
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
