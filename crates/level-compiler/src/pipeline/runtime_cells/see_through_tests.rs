// See-through brushes in the partition: they shape no tree and bury nothing,
// their sides still project into open space, and solid brushes cut them.
// See: context/lib/build_pipeline.md §Compiler pipeline

use super::test_fixtures::{MapText, engine};
use super::{ShippedCells, quake_pitch_m};
use crate::map_data::{Face, MapData};
use crate::map_format::MapFormat;

const HALL: [f64; 3] = [400.0, 400.0, 200.0];

/// The shipped cells of `map` with the brushes `see_through` lists seen
/// through.
fn cells_with(map: &MapText, see_through: &[usize]) -> (MapData, ShippedCells) {
    let map_data = map.parse();
    let flags: Vec<bool> = (0..map_data.brush_volumes.len())
        .map(|brush| see_through.contains(&brush))
        .collect();
    let cells = ShippedCells::of_classed_map(&map_data, &flags, quake_pitch_m())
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
        quake_pitch_m(),
    )
    .expect("the partition builds");
    assert!(partition.result.tree.leaves.is_empty());
}
