// See-through brushes in the partition: they shape no tree and bury nothing,
// their sides still project into open space, and solid brushes cut them.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::BTreeSet;

use super::test_fixtures::{MapText, P, engine};
use super::{ShippedCells, quake_pitch_m};
use crate::buried_lights::BuriedLights;
use crate::map_data::{Face, MapData};
use crate::map_format::MapFormat;
use crate::partition::find_leaf_for_point;

const HALL: [f64; 3] = [400.0, 400.0, 200.0];

/// The shipped cells of `map` with the brushes `see_through` lists seen
/// through.
fn cells_with(map: &MapText, see_through: &[usize]) -> (MapData, ShippedCells) {
    let map_data = map.parse();
    let flags: Vec<bool> = (0..map_data.brush_volumes.len())
        .map(|brush| see_through.contains(&brush))
        .collect();
    let movers = &map_data.kinematic_movers;
    let cells = ShippedCells::of_classed_map(&map_data, &flags, movers, quake_pitch_m())
        .expect("the partition builds");
    (map_data, cells)
}

fn area_q(face: &Face) -> f64 {
    let unit = MapFormat::IdTech2.units_to_meters();
    let v = &face.vertices;
    let twice: f64 = (2..v.len())
        .map(|i| (v[i - 1] - v[0]).cross(v[i] - v[0]).length())
        .sum();
    twice * 0.5 / (unit * unit)
}

/// The faces of brush `brush`.
fn faces_of(cells: &ShippedCells, brush: usize) -> Vec<&Face> {
    let faces = &cells.partition.result.faces;
    faces
        .iter()
        .filter(|face| face.brush_index == brush)
        .collect()
}

/// A hall split into a south and a north room by a full-height wall, `y` 496
/// to 528, with one doorway `x` 482 to 542 and 100 units tall. Its brushes
/// are 0 to 8, so the next one added is 9.
fn two_rooms() -> MapText {
    let mut map = MapText::new();
    map.hall([P, P, 256.0])
        .solid([0.0, 496.0, 0.0], [482.0, 528.0, 256.0])
        .solid([542.0, 496.0, 0.0], [P, 528.0, 256.0])
        .solid([482.0, 496.0, 100.0], [542.0, 528.0, 256.0]);
    map
}

/// The runtime cell of a Quake-unit point.
fn cell_at(cells: &ShippedCells, q: [f64; 3]) -> usize {
    find_leaf_for_point(&cells.runtime.cells.tree, engine(q))
}

/// Whether portals lead from the south room of [`two_rooms`] to the north.
fn rooms_join(cells: &ShippedCells) -> bool {
    let north = cell_at(cells, [500.0, 700.0, 60.0]);
    let mut reached = BTreeSet::from([cell_at(cells, [500.0, 300.0, 60.0])]);
    loop {
        let before = reached.len();
        for portal in &cells.runtime.portals {
            if reached.contains(&portal.front_leaf) || reached.contains(&portal.back_leaf) {
                reached.extend([portal.front_leaf, portal.back_leaf]);
            }
        }
        if reached.len() == before {
            return reached.contains(&north);
        }
    }
}

/// A free-standing box shows all six sides, whole, though no leaf was ever
/// built for it; and the hall around it is the hall without it.
#[test]
fn a_see_through_box_emits_every_side_and_leaves_the_hall_untouched() {
    let mut empty = MapText::new();
    empty.hall(HALL);
    let (_, bare) = cells_with(&empty, &[]);
    // Resting on the floor: a solid box would bury the floor under it.
    let mut map = MapText::new();
    map.hall(HALL)
        .solid([100.0, 100.0, 0.0], [164.0, 164.0, 96.0]);
    let (_, cells) = cells_with(&map, &[6]);

    assert_eq!(
        cells.partition.result.tree.leaves.len(),
        bare.partition.result.tree.leaves.len(),
        "the tree never saw the box"
    );
    assert_eq!(cells.runtime.portals.len(), bare.runtime.portals.len());
    for brush in 0..6 {
        let (with, without) = (faces_of(&cells, brush), faces_of(&bare, brush));
        assert_eq!(with.len(), without.len(), "hall slab {brush}");
        for (a, b) in with.iter().zip(&without) {
            assert_eq!(a.vertices, b.vertices, "hall slab {brush} is not cut");
        }
    }

    // The bottom lies on the floor, which buries it: five sides show.
    let sides = faces_of(&cells, 6);
    let area: f64 = sides.iter().map(|face| area_q(face)).sum();
    assert_eq!(sides.len(), 5, "{sides:#?}");
    assert!(
        (area - (4.0 * 64.0 * 96.0 + 64.0 * 64.0)).abs() < 0.1,
        "{area}"
    );
}

#[test]
fn a_solid_pillar_cuts_the_see_through_fence_it_stands_in() {
    let mut map = MapText::new();
    map.hall(HALL)
        .solid([100.0, 200.0, 0.0], [300.0, 208.0, 100.0])
        .solid([180.0, 150.0, 0.0], [220.0, 250.0, 200.0]);
    let (_, cells) = cells_with(&map, &[6]);

    let south = (engine([0.0, -1.0, 0.0]) - engine([0.0; 3])).normalize();
    let shown: f64 = faces_of(&cells, 6)
        .into_iter()
        .filter(|face| face.normal.dot(south) > 0.999)
        .map(area_q)
        .sum();
    assert!(
        (shown - (200.0 - 40.0) * 100.0).abs() < 0.1,
        "the pillar hides the 40 units it covers: {shown}"
    );
}

/// Every per-brush table indexes by the map's brush order, so a see-through
/// brush ahead of the solid ones shifts no index.
#[test]
fn faces_name_their_own_brush_with_a_see_through_brush_first() {
    let mut map = MapText::new();
    map.solid([100.0, 100.0, 40.0], [164.0, 164.0, 96.0])
        .hall(HALL);
    let (map_data, cells) = cells_with(&map, &[0]);

    assert_eq!(faces_of(&cells, 0).len(), 6);
    for face in &cells.partition.result.faces {
        let bounds = &map_data.brush_volumes[face.brush_index].aabb;
        for vertex in &face.vertices {
            assert!(
                (bounds.min - *vertex).max_element() < 1e-6
                    && (*vertex - bounds.max).max_element() < 1e-6,
                "a face of brush {} leaves its brush",
                face.brush_index
            );
        }
    }
}

#[test]
fn a_map_of_see_through_brushes_alone_builds_an_empty_tree() {
    let mut map = MapText::new();
    map.solid([0.0; 3], [64.0; 3]);
    let map_data = map.parse();
    let partition = super::partition_with_occluders(
        &map_data.brush_volumes,
        &[true],
        &map_data.kinematic_movers,
        &map_data.seams,
        quake_pitch_m(),
    )
    .expect("the partition builds");
    assert!(partition.result.tree.leaves.is_empty());
}

#[test]
fn a_pane_filling_a_doorway_leaves_the_rooms_joined_by_a_portal() {
    let mut map = two_rooms();
    map.solid([482.0, 496.0, 0.0], [542.0, 528.0, 100.0]);
    assert!(rooms_join(&cells_with(&map, &[9]).1));
    assert!(
        !rooms_join(&cells_with(&map, &[]).1),
        "the same brush opaque seals the doorway"
    );
}

/// A two-brush door fills the doorway of [`two_rooms`]: opaque, with its upper
/// brush see-through, and with both.
#[test]
fn a_door_cuts_cells_by_its_opaque_brushes_alone() {
    let mut map = two_rooms();
    let bare = cells_with(&map, &[]).1;
    let sill = ([482.0, 496.0, 0.0], [542.0, 528.0, 40.0]);
    let pane = ([482.0, 496.0, 40.0], [542.0, 528.0, 100.0]);
    map.mover("door", &[sill, pane], 96.0);
    let map_data = map.parse();
    let solid = vec![false; map_data.brush_volumes.len()];
    // The door less every brush from `kept` on.
    let cut_by = |kept: usize| {
        let mut movers = map_data.kinematic_movers.clone();
        movers[0].brush_volumes.truncate(kept);
        ShippedCells::of_classed_map(&map_data, &solid, &movers, quake_pitch_m())
            .expect("the partition builds")
    };
    let corners = |cells: &ShippedCells| -> Vec<_> {
        let portals = &cells.runtime.portals;
        portals
            .iter()
            .map(|portal| portal.polygon.clone())
            .collect()
    };
    let faces = |cells: &ShippedCells| -> Vec<_> {
        let faces = &cells.partition.result.faces;
        faces.iter().map(|face| face.vertices.clone()).collect()
    };

    let glass = cut_by(0);
    assert_eq!(corners(&glass), corners(&bare));
    assert_eq!(faces(&glass), faces(&bare));

    let [framed, opaque] = [1, 2].map(cut_by);
    assert_ne!(corners(&opaque), corners(&bare));
    assert_ne!(corners(&framed), corners(&bare));
    let sill_top = engine(sill.1).y;
    let ends_at_the_sill = |polygon: &Vec<glam::DVec3>| {
        let top = polygon.iter().map(|at| at.y).fold(f64::MIN, f64::max);
        (top - sill_top).abs() < 1e-3
    };
    assert!(
        corners(&framed).iter().any(ends_at_the_sill),
        "a portal ends where the opaque brush does"
    );
}

#[test]
fn a_fence_through_a_doorway_shows_a_face_in_each_rooms_cell() {
    let mut map = two_rooms();
    map.solid([508.0, 400.0, 0.0], [516.0, 624.0, 90.0]);
    let (_, cells) = cells_with(&map, &[9]);
    let runtime = &cells.runtime.cells;

    let full = &cells.partition.result;
    let mut listed = BTreeSet::new();
    for (leaf, cell) in full.tree.leaves.iter().zip(&runtime.leaf_cell) {
        for &face in &leaf.face_indices {
            if full.faces[face].brush_index == 9 {
                listed.insert(*cell);
            }
        }
    }
    let south = cell_at(&cells, [507.0, 440.0, 60.0]);
    let north = cell_at(&cells, [507.0, 584.0, 60.0]);
    assert_ne!(south, north, "the wall parts the rooms' cells");
    assert!(
        listed.contains(&south) && listed.contains(&north),
        "cells {south} and {north} each list the fence: {listed:?}"
    );
}

#[test]
fn the_part_of_a_fence_embedded_in_a_wall_shows_no_face() {
    let mut map = two_rooms();
    map.solid([400.0, 508.0, 0.0], [624.0, 516.0, 100.0]);
    let (_, cells) = cells_with(&map, &[9]);
    let shown: f64 = faces_of(&cells, 9).into_iter().map(area_q).sum();
    // The floor and the lintel bury its underside and top.
    assert!(
        (shown - 2.0 * 60.0 * 100.0).abs() < 0.1,
        "only the doorway's 60 units of each side show: {shown}"
    );
}

#[test]
fn a_light_inside_a_see_through_brush_is_not_buried() {
    let mut map = MapText::new();
    map.hall(HALL)
        .solid([100.0, 100.0, 40.0], [164.0, 164.0, 96.0])
        .light([132.0, 132.0, 68.0], 300.0);
    let buried = |see_through: &[usize]| {
        let (map_data, cells) = cells_with(&map, see_through);
        BuriedLights::classify(&cells.partition.result.tree, &map_data.lights).is_buried(0)
    };
    assert!(!buried(&[6]));
    assert!(buried(&[]), "the same brush opaque buries it");
}
