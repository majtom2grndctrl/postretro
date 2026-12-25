// Grid-first rows: in a region whose open space spans more than three
// pitches, the cap's grid line at a 0.9 open share splits before any occluder
// plane, so an occluder bounds cells only near itself; narrower regions keep
// the rank order.
// See: context/lib/build_pipeline.md §Compiler pipeline

use super::test_fixtures::{
    Cells, MapText, P, a_grid_line_inside, engine, interior_cell_bounds, key, on_a_grid_line,
};
use super::{FirstPass, classify, quake_pitch_m};
use crate::map_data::BrushVolume;
use crate::partition::occluder_classify::OccluderVerdict;
use crate::partition::region_polytope::RegionPolytope;
use crate::partition::{Aabb, CellSizeCap};

/// Hall height, Quake units: 640, about 16 m.
const HALL_HEIGHT_Q: f64 = 640.0;

/// A free-standing wall's top, Quake units: 384, about 9.75 m.
const WALL_TOP_Q: f64 = 384.0;

/// A free-standing wall along Quake x, `x0..x1` at y `y`, 32 units thick and
/// `WALL_TOP_Q` tall: 800 units is 20.3 m, past the occluder rule's 20 m.
fn wall_along_x(map: &mut MapText, x0: f64, x1: f64, y: f64) {
    map.solid([x0, y, 0.0], [x1, y + 32.0, WALL_TOP_Q]);
}

/// The hall fixture: a sealed hall four pitches square inside, its inner
/// faces on grid lines. Grid first leaves four two-pitch blocks. The block at
/// the origin holds a free-standing wall clear of the grid lines, inside one
/// grid square; the block diagonally across holds nothing, and the wall's
/// shadow, which runs along y within the wall's x span, never reaches it.
pub(super) fn hall_fixture() -> MapText {
    hall_fixture_of_length(4.0 * P)
}

/// The hall fixture with its length along Quake x set to `length_q`; the
/// wall and the other three inner faces stay where they are.
pub(super) fn hall_fixture_of_length(length_q: f64) -> MapText {
    let mut map = MapText::new();
    map.hall([length_q, 4.0 * P, HALL_HEIGHT_Q]);
    wall_along_x(&mut map, 112.0, 912.0, 1488.0);
    map
}

/// The hall's wall classifies as an occluder: every row below leans on it.
fn assert_wall_occludes(map: &MapText) {
    let brushes = map.parse().brush_volumes;
    let classification = classify(&brushes).expect("classifies");
    let occluders = classification
        .verdicts
        .iter()
        .filter(|verdict| **verdict == OccluderVerdict::Occludes)
        .count();
    assert!(
        occluders >= 1,
        "the fixture's free-standing wall occludes: {:?}",
        classification.verdicts
    );
}

#[test]
fn grid_first_keeps_a_grid_square_of_a_block_nothing_reaches_whole() {
    // P10. Before grid first, the wall's top crossed the whole hall and cut
    // this empty square at wall height.
    let map = hall_fixture();
    assert_wall_occludes(&map);
    let cells = Cells::of(&map);
    let (low, high) = ([3500.0, 3500.0, 100.0], [3500.0, 3500.0, 560.0]);
    assert_eq!(
        cells.cell_at(low),
        cells.cell_at(high),
        "below and above the wall's height in the empty block share a cell"
    );
    assert_eq!(
        cells.cell_at([3200.0, 3200.0, 100.0]),
        cells.cell_at([3900.0, 3900.0, 500.0]),
        "across the grid square too"
    );
}

#[test]
fn grid_first_still_parts_points_either_side_of_the_wall_and_caps_every_cell() {
    let map = hall_fixture();
    let cells = Cells::of(&map);
    assert_ne!(
        cells.cell_at([500.0, 1300.0, 100.0]),
        cells.cell_at([500.0, 1700.0, 100.0]),
        "points either side of the occluding wall lie in different cells"
    );
    for bounds in interior_cell_bounds(&cells) {
        assert!(
            within_the_cap(&bounds, quake_pitch_m()),
            "no interior cell is wider than the cap allows: {bounds:?}"
        );
    }
}

/// True when the cell is no wider than the pitch on either horizontal axis,
/// or, where it is, the cap's own sliver guard refuses every grid line
/// through it: each leaves a piece under a quarter pitch. A free-standing
/// wall's end plane a little short of a grid line leaves exactly such a
/// cell, before grid first as after.
pub(super) fn within_the_cap(bounds: &Aabb, pitch: f64) -> bool {
    [0, 2].into_iter().all(|axis| {
        let (min, max) = (bounds.min[axis], bounds.max[axis]);
        if max - min <= pitch + 1e-6 {
            return true;
        }
        let least = crate::partition::CAP_MIN_PIECE_FRACTION * pitch;
        let first = (min / pitch).ceil() as i64;
        let last = (max / pitch).floor() as i64;
        (first..=last)
            .map(|k| k as f64 * pitch)
            .filter(|&line| line > min + 1e-6 && line < max - 1e-6)
            .all(|line| line - min < least || max - line < least)
    })
}

#[test]
fn no_runtime_portal_touches_an_exterior_cell_when_grid_first_cuts_the_void() {
    // Grid lines may cut the slack around the world into exterior cells,
    // which carry no runtime portal.
    let cells = Cells::of(&hall_fixture());
    let exterior = &cells.runtime.cells.exterior_cells;
    for portal in &cells.runtime.portals {
        assert!(
            !exterior.contains(&portal.front_leaf) && !exterior.contains(&portal.back_leaf),
            "portal between cells {} and {} touches an exterior cell",
            portal.front_leaf,
            portal.back_leaf
        );
    }
    assert_eq!(
        exterior.len(),
        HALL_FIXTURE_EXTERIOR_CELLS,
        "exterior cells as recorded with grid first"
    );
}

/// The hall fixture's exterior cells with grid first, recorded from this
/// row's own build; the build before grid first gave 26.
const HALL_FIXTURE_EXTERIOR_CELLS: usize = 39;

/// A sealed hall `width_q` square inside, under the hall height, holding the
/// fixture's wall in its first grid square.
fn square_hall_with_wall(width_q: f64) -> MapText {
    let mut map = MapText::new();
    map.hall([width_q, width_q, HALL_HEIGHT_Q]);
    wall_along_x(&mut map, 112.0, 912.0, 488.0);
    map
}

#[test]
fn a_hall_exactly_three_pitches_wide_inside_takes_no_grid_first_line() {
    // P1, P13: the width test is strict and reads the open space inside the
    // walls, so a hall built exactly three pitches wide keeps the rank order.
    let map = square_hall_with_wall(3.0 * P);
    assert_wall_occludes(&map);
    assert_eq!(key(&Cells::of(&map)), pre_change(THREE_PITCHES));
}

#[test]
fn a_hall_a_hair_over_three_pitches_wide_inside_takes_a_grid_first_line() {
    // The width test allows a millimetre, 0.03937 unit at 0.0254 m a unit.
    // 0.04 unit, 1.016 mm, is the hair just past it; 0.1 unit, 2.54 mm, is
    // the hair whose pre-change build was recorded, so it alone checks the
    // cells against that build.
    for (hair_q, recorded) in [(0.04, None), (0.1, Some(THREE_PITCHES_AND_A_HAIR))] {
        let width_q = 3.0 * P + hair_q;
        let cells = Cells::of(&square_hall_with_wall(width_q));
        let root = &cells.full_tree().nodes[0];
        assert!(
            a_grid_line_inside(
                root.plane_normal,
                root.plane_distance,
                quake_pitch_m(),
                [0.0; 3],
                [width_q, width_q, HALL_HEIGHT_Q],
            ),
            "{hair_q} unit over: the root splits on a grid line inside the hall: {:?} {}",
            root.plane_normal,
            root.plane_distance
        );
        if let Some(recorded) = recorded {
            assert_ne!(
                key(&cells),
                pre_change(recorded),
                "its cells differ from its own pre-change build's"
            );
        }
    }
}

#[test]
fn a_hall_under_three_pitches_inside_but_over_with_its_walls_keeps_its_cells() {
    // P16: 3,056 units inside, 3,088 with its 16-unit walls.
    let map = square_hall_with_wall(3.0 * P - 16.0);
    assert_eq!(key(&Cells::of(&map)), pre_change(UNDER_INSIDE_OVER_OUTSIDE));
}

#[test]
fn rooms_each_under_three_pitches_but_over_together_take_a_grid_first_line() {
    // P17: the width test reads all the region's open space together, sealed
    // pockets included. One wall, full height and across the hall, divides
    // a hall five pitches long into two rooms two and a half pitches long.
    let mut map = MapText::new();
    map.hall([5.0 * P, P, HALL_HEIGHT_Q]);
    map.solid(
        [2.5 * P - 16.0, 0.0, 0.0],
        [2.5 * P + 16.0, P, HALL_HEIGHT_Q],
    );
    let cells = Cells::of(&map);
    let root = &cells.full_tree().nodes[0];
    assert!(
        on_a_grid_line(root.plane_normal, root.plane_distance, quake_pitch_m()),
        "a grid line through a room splits ahead of the dividing wall: {:?} {}",
        root.plane_normal,
        root.plane_distance
    );
}

#[test]
fn grid_first_leaves_a_room_scale_hall_and_one_with_closed_grid_slices_as_before() {
    // Under the limit: two and a half pitches square, with the wall.
    let room = square_hall_with_wall(2.5 * P);
    assert_eq!(key(&Cells::of(&room)), pre_change(ROOM_SCALE));

    // Over the limit, but a partition with one doorway stands on every grid
    // line across it, so each line's slice is mostly solid and none splits
    // first.
    let mut map = MapText::new();
    map.hall([4.0 * P, P, HALL_HEIGHT_Q]);
    for k in 1..4 {
        let x = k as f64 * P;
        map.solid([x - 16.0, 0.0, 0.0], [x + 16.0, 448.0, HALL_HEIGHT_Q])
            .solid([x - 16.0, 576.0, 0.0], [x + 16.0, P, HALL_HEIGHT_Q])
            .solid([x - 16.0, 448.0, 256.0], [x + 16.0, 576.0, HALL_HEIGHT_Q]);
    }
    assert_eq!(key(&Cells::of(&map)), pre_change(CLOSED_SLICES));
}

// ---- guards read directly ----

/// The cap over `brushes` at `pitch`, as the partition builds it.
fn cap_reading<R>(brushes: &[BrushVolume], pitch: f64, read: impl FnOnce(&CellSizeCap) -> R) -> R {
    let classification = classify(brushes).expect("classifies");
    let first_pass = FirstPass::build(brushes, &vec![false; brushes.len()])
        .expect("first pass builds")
        .expect("brushes");
    read(&CellSizeCap::new(
        pitch,
        first_pass.space(),
        &classification,
    ))
}

/// The engine-space box between two Quake-unit corners.
fn region_between(a: [f64; 3], b: [f64; 3]) -> RegionPolytope {
    let (a, b) = (engine(a), engine(b));
    RegionPolytope::from_aabb(&Aabb {
        min: a.min(b),
        max: a.max(b),
    })
}

#[test]
fn a_grid_line_exactly_nine_tenths_open_does_not_split_first_and_a_hair_over_does() {
    // P2. A hall four pitches long, one wide; an exempt pillar stands across
    // the grid line at two pitches, blocking a share of its slice.
    let slice_open = |block_q: f64| {
        let mut map = MapText::new();
        map.hall([4.0 * P, P, HALL_HEIGHT_Q]);
        map.solid(
            [2.0 * P - 48.0, 0.0, 0.0],
            [2.0 * P + 48.0, block_q, HALL_HEIGHT_Q],
        );
        let brushes = map.parse().brush_volumes;
        let region = region_between([0.0, 0.0, 0.0], [4.0 * P, P, HALL_HEIGHT_Q]);
        let line = engine([2.0 * P, 0.0, 0.0]).z;
        cap_reading(&brushes, quake_pitch_m(), |cap| {
            assert!(
                cap.grid_first_acts_in(&region),
                "the hall is over the limit"
            );
            cap.accepts_grid_first_line(2, line, &region)
        })
    };
    assert!(
        !slice_open(0.1 * P),
        "a slice exactly nine tenths open does not split first"
    );
    assert!(
        slice_open(0.1 * P - 0.1),
        "a slice a hair over nine tenths open splits first"
    );
}

#[test]
fn grid_first_reads_its_width_limit_in_the_resolved_pitch() {
    // P1, P11: at half the pitch, a hall two pitches long is four of that
    // pitch wide and grid first acts; one exactly three half pitches long
    // takes none. At the full pitch neither would.
    let half = quake_pitch_m() / 2.0;
    let acts = |length_q: f64, pitch: f64| {
        let mut map = MapText::new();
        map.hall([length_q, 0.4 * P, HALL_HEIGHT_Q]);
        let brushes = map.parse().brush_volumes;
        let region = region_between(
            [-16.0, -16.0, -16.0],
            [length_q + 16.0, 0.4 * P + 16.0, HALL_HEIGHT_Q + 16.0],
        );
        cap_reading(&brushes, pitch, |cap| cap.grid_first_acts_in(&region))
    };
    assert!(
        acts(2.0 * P, half),
        "four half pitches wide: grid first acts"
    );
    assert!(
        !acts(1.5 * P, half),
        "exactly three half pitches: it does not"
    );
    assert!(
        !acts(2.0 * P, quake_pitch_m()),
        "two full pitches: it does not"
    );

    // The hall fixture, eight half pitches square inside, built at half the
    // pitch: grid first takes the root's line on that pitch's grid.
    let mut map_data = hall_fixture().parse();
    map_data.cell_grid_pitch_m = Some(half);
    let cells = Cells::of_map_data(map_data);
    let root = &cells.full_tree().nodes[0];
    assert!(
        a_grid_line_inside(
            root.plane_normal,
            root.plane_distance,
            half,
            [0.0; 3],
            [4.0 * P, 4.0 * P, HALL_HEIGHT_Q],
        ),
        "the root splits on a half-pitch grid line inside the hall: {:?} {}",
        root.plane_normal,
        root.plane_distance
    );
}

// ---- pre-change figures ----

/// A fixture's `key` on the build without grid first: interior cells,
/// runtime portals, and the first 16 hex digits of the blake3 digest over its
/// encoded Cells, Portals and CellLocator sections. Unless noted, that build
/// is the cell-grid pitch change alone, before section counting.
///
/// Recorded by switching grid first off in a scratch copy of that build (the
/// grid-first splitter returning no line), running each fixture through
/// `Cells::of`, and printing `key`. To re-record, do the same: switch grid
/// first off, print `key` for the fixture, and paste the three values. Never
/// record with grid first on; these figures are what grid first is compared
/// against. A change to how the sections encode moves every digest and
/// re-records them all.
struct PreChange(usize, usize, &'static str);

fn pre_change(PreChange(cells, portals, digest): PreChange) -> (usize, usize, String) {
    (cells, portals, digest.to_owned())
}

const THREE_PITCHES: PreChange = PreChange(28, 63, "d4485e995080d855");
const THREE_PITCHES_AND_A_HAIR: PreChange = PreChange(28, 63, "ca32cbb9f866ae7a");
const UNDER_INSIDE_OVER_OUTSIDE: PreChange = PreChange(28, 63, "461c27e79d676851");
const ROOM_SCALE: PreChange = PreChange(28, 63, "9f3c330e17fa7f9c");
/// Its doorway partitions are occluding sections, so section counting moved
/// it; recorded on the section-counting build with grid first switched off
/// (4, 3, "e70cf1b6565a4f24" before section counting). Faces per pocket moved
/// only its cells' face ranges, re-recorded with grid first switched off
/// ("70adc8fe6b0aa4b0" before; portals, locator and every other cell field
/// unchanged).
const CLOSED_SLICES: PreChange = PreChange(4, 3, "9cf99795a361d92d");
