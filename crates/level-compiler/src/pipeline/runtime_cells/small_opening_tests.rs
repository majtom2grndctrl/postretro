// Small openings: every opening the portal clipper keeps between two interior
// cells has a runtime portal, whatever its area.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::{HashSet, VecDeque};
use std::path::Path;

use glam::Vec3;
use postretro_level_loader::LevelWorld;

use super::test_fixtures::{Cells, MapText, engine, try_compile, walk, walk_blocked};
use crate::affinity_grid::{light_portal_reach, portal_adjacency};
use crate::geometry_utils::polygon_area;
use crate::map_data::{LightType, MapLight};
use crate::map_format::MapFormat;

const NORTH: [f64; 3] = [0.0, 1.0, 0.0];
const SOUTH: [f64; 3] = [0.0, -1.0, 0.0];
const EAST: [f64; 3] = [1.0, 0.0, 0.0];
const WEST: [f64; 3] = [-1.0, 0.0, 0.0];

/// An opening of `width` by `height` map units, m².
fn area_m2(width: f64, height: f64) -> f64 {
    let unit = MapFormat::IdTech2.units_to_meters();
    width * unit * height * unit
}

/// Whether the walk from `eye` along `dir` reaches the cell holding `point`,
/// with the portals `blocked` lists closed.
fn sees(
    cells: &Cells,
    world: &LevelWorld,
    eye: [f64; 3],
    dir: [f64; 3],
    point: [f64; 3],
    blocked: &[u32],
) -> bool {
    let (seen, _) = walk_blocked(world, eye, dir, blocked);
    seen.contains(&(cells.cell_at(point) as u32))
}

// ---- niches in a hall wall ----

/// Points inside the niches of `tests/fixtures/niches.map`, whose header
/// gives each opening: A 64 units wide, B 64 wide across the cell-grid line
/// x = 1024, C 32 wide, D 48 wide.
const NICHE_A: [f64; 3] = [512.0, -2.0, 206.0];
const NICHE_B_WEST: [f64; 3] = [1008.0, -2.0, 206.0];
const NICHE_B_EAST: [f64; 3] = [1040.0, -2.0, 206.0];
const NICHE_C: [f64; 3] = [1536.0, -2.0, 206.0];
const NICHE_D: [f64; 3] = [1736.0, -2.0, 206.0];
/// The hall's two cells, either side of the grid line.
const HALL_WEST: [f64; 3] = [512.0, 256.0, 206.0];
const HALL_EAST: [f64; 3] = [1536.0, 256.0, 206.0];

fn niches() -> Cells {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/niches.map");
    let cells = Cells::of_map_data(
        crate::parse::parse_map_file(&path, MapFormat::IdTech2).expect("niche fixture parses"),
    );
    assert_ne!(
        cells.cell_at(HALL_WEST),
        cells.cell_at(HALL_EAST),
        "precondition: the grid line splits the hall"
    );
    cells
}

/// The areas of the runtime portals joining the cells holding `a` and `b`,
/// largest first.
fn portal_areas_between(cells: &Cells, a: [f64; 3], b: [f64; 3]) -> Vec<f64> {
    let (a, b) = (cells.cell_at(a), cells.cell_at(b));
    assert!(cells.is_interior_cell(a) && cells.is_interior_cell(b));
    assert_ne!(a, b, "the points lie in different cells");
    let mut areas: Vec<f64> = cells
        .runtime
        .portals
        .iter()
        .filter(|p| (p.front_leaf, p.back_leaf) == (a, b) || (p.front_leaf, p.back_leaf) == (b, a))
        .map(|p| polygon_area(&p.polygon))
        .collect();
    areas.sort_by(|a, b| b.total_cmp(a));
    areas
}

#[test]
fn every_niche_has_one_portal_to_each_hall_cell_it_opens_onto() {
    // Regression: a niche whose openings were all under 0.1 m² got no portal,
    // so its cell never drew and the background colour showed there.
    let cells = niches();
    for (name, niche, hall) in [
        ("64 wide", NICHE_A, HALL_WEST),
        ("48 wide", NICHE_D, HALL_EAST),
        ("32 wide", NICHE_C, HALL_EAST),
        ("across the grid line, west", NICHE_B_WEST, HALL_WEST),
        ("across the grid line, east", NICHE_B_EAST, HALL_EAST),
    ] {
        assert_eq!(
            portal_areas_between(&cells, niche, hall).len(),
            1,
            "niche {name}"
        );
    }
}

#[test]
fn a_walk_down_the_hall_reaches_every_niche_in_view_and_none_behind() {
    let cells = niches();
    let world = cells.visibility_world();
    let niche_cells = [NICHE_A, NICHE_B_WEST, NICHE_B_EAST, NICHE_C, NICHE_D]
        .map(|niche| cells.cell_at(niche) as u32);
    let eye = [40.0, 480.0, 206.0];
    // Halfway between the bearings of the nearest and the farthest niche.
    let toward_all = [0.857, -0.515, 0.0];
    let (seen, _) = walk(&world, eye, toward_all);
    for cell in niche_cells {
        assert!(seen.contains(&cell), "niche cell {cell} is in view");
    }
    let (behind, _) = walk(&world, eye, NORTH);
    for cell in niche_cells {
        assert!(!behind.contains(&cell), "niche cell {cell} is behind");
    }
}

#[test]
fn light_crosses_a_small_niche_opening_both_ways() {
    let cells = niches();
    let adjacency = portal_adjacency(&cells.runtime.portals);
    let reach = |origin: [f64; 3]| -> HashSet<usize> {
        let light = MapLight {
            origin: engine(origin),
            light_type: LightType::Point,
            area: None,
            ..cells.map_data.lights[0].clone()
        };
        light_portal_reach(
            &light,
            cells.cell_tree(),
            &cells.runtime.cells.exterior_cells,
            &adjacency,
        )
        .expect("the light stands in open interior space")
    };
    assert!(
        reach(NICHE_C).contains(&cells.cell_at(HALL_EAST)),
        "a light in the niche reaches the hall"
    );
    assert!(
        reach(HALL_EAST).contains(&cells.cell_at(NICHE_C)),
        "a light in the hall reaches the niche"
    );
}

// ---- a vent between two rooms ----

/// A box `min`..`max` in worldspawn with the box `hole` cut clean through it
/// across `axis`, as the four pieces around the hole.
fn pierced(
    map: &mut MapText,
    (min, max): ([f64; 3], [f64; 3]),
    axis: usize,
    hole: ([f64; 3], [f64; 3]),
) {
    // A wall's jambs run its full height, so no sill plane cuts the rooms.
    let (u, v) = [(1, 2), (0, 2), (0, 1)][axis];
    let mut piece = |u_span: [f64; 2], v_span: [f64; 2]| {
        let (mut lo, mut hi) = (min, max);
        (lo[u], hi[u]) = (u_span[0], u_span[1]);
        (lo[v], hi[v]) = (v_span[0], v_span[1]);
        map.solid(lo, hi);
    };
    piece([min[u], hole.0[u]], [min[v], max[v]]);
    piece([hole.1[u], max[u]], [min[v], max[v]]);
    piece([hole.0[u], hole.1[u]], [min[v], hole.0[v]]);
    piece([hole.0[u], hole.1[u]], [hole.1[v], max[v]]);
}

/// A vent 8 × 8 units, 0.041 m², through the wall between two rooms.
const VENT: ([f64; 3], [f64; 3]) = ([400.0, 100.0, 60.0], [416.0, 108.0, 68.0]);
const VENT_WALL: ([f64; 3], [f64; 3]) = ([400.0, 0.0, 0.0], [416.0, 1800.0, 160.0]);
/// In the west room, facing the vent.
const VENT_EYE: [f64; 3] = [200.0, 104.0, 64.0];
/// Behind the vent, and in the room past the east room's own north wall.
const EAST_ROOM: [f64; 3] = [800.0, 104.0, 64.0];
const NORTH_EAST_ROOM: [f64; 3] = [800.0, 1400.0, 64.0];

/// A hall 1200 × 1800 × 160 units cut by a wall the vent pierces; past it,
/// the east half is two rooms joined by a doorway 60 units wide.
fn vented_rooms() -> MapText {
    let mut map = MapText::new();
    map.hall([1200.0, 1800.0, 160.0]);
    pierced(&mut map, VENT_WALL, 0, VENT);
    pierced(
        &mut map,
        ([416.0, 900.0, 0.0], [1200.0, 916.0, 160.0]),
        1,
        ([500.0, 900.0, 0.0], [560.0, 916.0, 100.0]),
    );
    map
}

#[test]
fn rooms_joined_only_by_a_small_vent_see_each_other_through_it_and_no_further() {
    let cells = Cells::of(&vented_rooms());
    let world = cells.visibility_world();
    assert!(area_m2(8.0, 8.0) < 0.1);
    assert!(sees(&cells, &world, VENT_EYE, EAST, EAST_ROOM, &[]));
    let back = [EAST_ROOM[0], VENT_EYE[1], VENT_EYE[2]];
    assert!(sees(&cells, &world, back, WEST, VENT_EYE, &[]));
    assert!(
        !sees(&cells, &world, VENT_EYE, EAST, NORTH_EAST_ROOM, &[]),
        "no line through the vent turns the corner into the far room"
    );
    let in_east_room = [530.0, 500.0, 64.0];
    assert!(
        sees(&cells, &world, in_east_room, NORTH, NORTH_EAST_ROOM, &[]),
        "precondition: the far room shows through its own doorway"
    );
}

#[test]
fn a_split_hint_across_a_small_vent_resolves() {
    // Regression: the vent had no runtime portal for the hint to match, so
    // the build failed.
    let mut map = vented_rooms();
    map.brush_entity(
        "stream_split_volume",
        &[],
        &[([396.0, 96.0, 56.0], [420.0, 112.0, 72.0])],
    );
    try_compile(&map).expect("the hint matches the vent's portal");
}

#[test]
fn a_hatch_in_a_small_vent_hides_the_room_only_while_closed() {
    let mut map = vented_rooms();
    map.mover("hatch", &[VENT], 8.0);
    let cells = Cells::of(&map);
    let world = cells.visibility_world();
    let sealed = &cells.sealed_portals()[0];
    assert!(sees(&cells, &world, VENT_EYE, EAST, EAST_ROOM, &[]));
    assert!(!sees(&cells, &world, VENT_EYE, EAST, EAST_ROOM, sealed));
}

// ---- several openings between two cells ----

/// Two rooms parted by a wall with one window, `width` × `height` units, its
/// sill at `SILL` and its west jamb at `JAMB`. Bars one unit wide stand on
/// the wall's south face at the offsets `bars` along the window, so the
/// window's cell opens onto the south room through the gaps between them.
fn barred_window(width: f64, height: f64, bars: &[f64]) -> Cells {
    let mut map = MapText::new();
    map.hall([1800.0, 640.0, 128.0]);
    pierced(
        &mut map,
        ([0.0, 320.0, 0.0], [1800.0, 336.0, 128.0]),
        1,
        ([JAMB, 320.0, SILL], [JAMB + width, 336.0, SILL + height]),
    );
    for &bar in bars {
        map.solid([JAMB + bar, 316.0, 0.0], [JAMB + bar + 1.0, 320.0, 128.0]);
    }
    Cells::of(&map)
}

const JAMB: f64 = 300.0;
const SILL: f64 = 40.0;
const SOUTH_ROOM: [f64; 3] = [320.0, 100.0, SILL + 1.0];

/// The areas of the portals between the south room and the window's cell.
fn window_portals(cells: &Cells) -> Vec<f64> {
    portal_areas_between(cells, SOUTH_ROOM, [JAMB + 0.5, 328.0, SILL + 1.0])
}

#[test]
fn a_cell_pairs_small_openings_share_one_portal_whatever_its_area() {
    let close = |area: f64, expected: f64| (area - expected).abs() < 1e-6;

    // Five gaps of 0.090 m², inside an outline over 0.1 m².
    let over = window_portals(&barred_window(39.0, 20.0, &[7.0, 15.0, 23.0, 31.0]));
    assert_eq!(over.len(), 1, "{over:?}");
    assert!(close(over[0], area_m2(39.0, 20.0)), "{over:?}");

    // Three gaps inside an outline under 0.1 m², which had no portal.
    let under = window_portals(&barred_window(12.0, 8.0, &[3.0, 8.0]));
    assert_eq!(under.len(), 1, "{under:?}");
    assert!(close(under[0], area_m2(12.0, 8.0)), "{under:?}");

    // Two gaps 20 units square keep a portal each; the two of 2 and 3
    // units beside them share the outline from one to the other.
    let mixed = window_portals(&barred_window(48.0, 20.0, &[20.0, 41.0, 44.0]));
    assert_eq!(mixed.len(), 3, "{mixed:?}");
    assert!(close(mixed[0], area_m2(20.0, 20.0)));
    assert!(close(mixed[1], area_m2(20.0, 20.0)));
    assert!(close(mixed[2], area_m2(6.0, 20.0)));
}

// ---- far from the origin ----

/// 154 grid pitches from the origin, 4.0 km, so the cell grid falls as it
/// does at the origin.
const FAR: f64 = 154.0 * 1024.0;

/// Two rooms 1800 units long, one above the other or side by side, joined by
/// one vent a unit square through the 16 units of solid between them.
fn unit_vent(at: f64, axis: usize) -> (Cells, [[f64; 3]; 2]) {
    let size = {
        let mut size = [400.0, 1800.0, 128.0];
        size[axis] = size[axis] * 2.0 + 16.0;
        size
    };
    let place = |p: [f64; 3]| [p[0] + at, p[1] + at, p[2]];
    let mut map = MapText::new();
    let t = 16.0;
    for side in 0..3 {
        for face in [-t, size[side]] {
            let (mut min, mut max) = ([-t; 3], size.map(|s| s + t));
            (min[side], max[side]) = (face, face + t);
            map.solid(place(min), place(max));
        }
    }
    let near = (size[axis] - t) / 2.0;
    let slab = |lo: [f64; 3], hi: [f64; 3]| {
        let (mut lo, mut hi) = (lo, hi);
        (lo[axis], hi[axis]) = (near, near + t);
        (place(lo), place(hi))
    };
    pierced(
        &mut map,
        slab([0.0; 3], size),
        axis,
        slab([24.0, 48.0, 40.0], [25.0, 49.0, 41.0]),
    );
    let mut rooms = [[24.5, 48.5, 40.5]; 2];
    rooms[0][axis] = near / 2.0;
    rooms[1][axis] = near + t + near / 2.0;
    (Cells::of(&map), rooms.map(place))
}

/// Whether the refusal test the loader once ran, on cross products of
/// absolute `f32` positions, takes `polygon` for degenerate.
fn absolute_positions_read_no_area(polygon: &[Vec3]) -> bool {
    polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .fold(Vec3::ZERO, |sum, (a, b)| sum + a.cross(*b))
        .length_squared()
        <= 1.0e-12
}

#[test]
fn a_one_unit_vent_joins_its_rooms_at_the_origin_and_kilometres_out() {
    // Regression: the loader read a square inch 4 km from the origin as
    // degenerate and dropped the whole Portals section.
    for (axis, vent) in [(0, "wall"), (2, "floor")] {
        for at in [0.0, FAR] {
            let (cells, rooms) = unit_vent(at, axis);
            let world = cells.visibility_world();
            assert!(world.has_portals, "{vent} vent at {at}: portals load");
            let vents: Vec<&[Vec3]> = world
                .portals
                .iter()
                .map(|portal| portal.polygon.as_slice())
                .filter(|polygon| {
                    let corners: Vec<_> = polygon.iter().map(|v| v.as_dvec3()).collect();
                    (polygon_area(&corners) / area_m2(1.0, 1.0) - 1.0).abs() < 0.1
                })
                .collect();
            assert!(
                !vents.is_empty(),
                "{vent} vent at {at} has a portal: {:?}",
                world.portals.iter().map(|p| &p.polygon).collect::<Vec<_>>()
            );
            if vent == "floor" && at > 0.0 {
                assert!(
                    vents.iter().any(|v| absolute_positions_read_no_area(v)),
                    "precondition: the far floor vent stands where the loader once refused it"
                );
            }
            assert!(
                joined(&cells, rooms),
                "{vent} vent at {at} joins its two rooms"
            );
        }
    }
}

/// Whether portals lead from one room's cell to the other's.
fn joined(cells: &Cells, rooms: [[f64; 3]; 2]) -> bool {
    let adjacency = portal_adjacency(&cells.runtime.portals);
    let [from, to] = rooms.map(|room| cells.cell_at(room));
    assert!(cells.is_interior_cell(from) && cells.is_interior_cell(to));
    let mut reached = HashSet::from([from]);
    let mut queue = VecDeque::from([from]);
    while let Some(cell) = queue.pop_front() {
        for &next in adjacency.get(&cell).into_iter().flatten() {
            if reached.insert(next) {
                queue.push_back(next);
            }
        }
    }
    reached.contains(&to)
}

// ---- a closed door's gap ----

/// Two rooms joined only by a doorway 60 × 100 units, filled by `door`.
fn door_between_rooms(door: ([f64; 3], [f64; 3])) -> Cells {
    let mut map = MapText::new();
    map.hall([800.0, 1800.0, 160.0]);
    pierced(
        &mut map,
        ([400.0, 0.0, 0.0], [416.0, 1800.0, 160.0]),
        0,
        DOORWAY,
    );
    map.mover("door", &[door], 96.0);
    Cells::of(&map)
}

const DOORWAY: ([f64; 3], [f64; 3]) = ([400.0, 860.0, 0.0], [416.0, 920.0, 100.0]);
/// Low enough to look under a one-unit gap 16 units deep.
const DOOR_EYE: [f64; 3] = [200.0, 890.0, 8.0];
const BEHIND_DOOR: [f64; 3] = [600.0, 890.0, 64.0];

#[test]
fn a_closed_door_hides_its_room_unless_a_one_unit_gap_shows_past_it() {
    let (min, max) = DOORWAY;
    let flush = door_between_rooms(DOORWAY);
    let gapped = door_between_rooms(([min[0], min[1], 1.0], max));

    let world = flush.visibility_world();
    let sealed = &flush.sealed_portals()[0];
    assert!(
        sees(&flush, &world, DOOR_EYE, EAST, BEHIND_DOOR, &[]),
        "precondition: the doorway shows the room once the door is open"
    );
    assert!(!sees(&flush, &world, DOOR_EYE, EAST, BEHIND_DOOR, sealed));

    // Regression: the gap's opening was under 0.1 m², so the background
    // colour showed through it.
    let world = gapped.visibility_world();
    let sealed = &gapped.sealed_portals()[0];
    assert!(!sealed.is_empty(), "the door still seals its own face");
    assert!(sees(&gapped, &world, DOOR_EYE, EAST, BEHIND_DOOR, sealed));
    for away in [WEST, NORTH, SOUTH] {
        assert!(!sees(&gapped, &world, DOOR_EYE, away, BEHIND_DOOR, sealed));
    }
}
