use super::*;
use crate::cell_residency_bake::test_fixtures::{L_SOLID, l_corridor_sections};
use crate::partition::{Aabb, HullPiece};
use glam::DVec3;
use log::Level;
use postretro_level_format::cells::CELL_FLAG_EXTERIOR;
use postretro_level_format::environment_volumes::EnvironmentPlane;
use postretro_level_format::seams::{SeamActivation, SeamRecord};
use postretro_test_log_capture::LogCapture;

/// The L-shaped corridor: cells 0–4 run 10 m each along X, cells 5–10 turn off
/// cell 4 along Z, and cell 11 is solid. Along portals, cell 0's centre lies
/// 10 m from cell 1's, 57 m from cell 6's and 67 m from cell 7's.
struct Corridor {
    cells: CellsSection,
    portals: PortalsSection,
    hulls: Vec<CellHull>,
}

fn corridor() -> Corridor {
    let (cells, portals, _) = l_corridor_sections();
    let hulls = cells
        .cells
        .iter()
        .map(|cell| CellHull {
            pieces: vec![HullPiece {
                bounds: Aabb {
                    min: DVec3::from(cell.bounds_min.map(f64::from)),
                    max: DVec3::from(cell.bounds_max.map(f64::from)),
                },
                defining_planes: Vec::new(),
            }],
        })
        .collect();
    Corridor {
        cells,
        portals,
        hulls,
    }
}

impl Corridor {
    fn plan(
        &self,
        seams: &SeamsSection,
        authored: &[MapSeamPrefetchRegion],
    ) -> Vec<SeamWindowCells> {
        plan_seam_windows(SeamWindowInputs {
            seams,
            authored,
            cells: &self.cells,
            portals: &self.portals,
            hulls: &self.hulls,
        })
        .unwrap()
    }

    fn own(&self, seams: &SeamsSection) -> Vec<Vec<u32>> {
        seam_own_cells(seams, &self.cells, &self.hulls).unwrap()
    }
}

/// A brush well inside corridor cell `cell`, touching no other.
fn inside(cell: u32) -> EnvironmentBrush {
    let (x, z) = match cell {
        0..=4 => (10.0 * cell as f32 + 5.0, 2.0),
        _ => (45.0, 4.0 + 10.0 * (cell - 5) as f32 + 5.0),
    };
    spanning([x - 1.0, 1.0, z - 1.0], [x + 1.0, 2.0, z + 1.0])
}

fn spanning(min: [f32; 3], max: [f32; 3]) -> EnvironmentBrush {
    let planes = (0..3)
        .flat_map(|axis| {
            [-1.0, 1.0].map(|sign: f32| {
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                EnvironmentPlane {
                    normal,
                    distance: if sign > 0.0 { max[axis] } else { -min[axis] },
                }
            })
        })
        .collect();
    EnvironmentBrush {
        aabb_min: min,
        aabb_max: max,
        planes,
    }
}

/// A seam of one brush inside each of `cells`.
fn seam(name: &str, mode: SeamMode, cells: &[u32]) -> SeamRecord {
    SeamRecord {
        source_entity: 0,
        name: name.to_owned(),
        target: "next".to_owned(),
        activation: SeamActivation::Touch,
        mode,
        enabled_on_spawn: true,
        brushes: cells.iter().map(|&cell| inside(cell)).collect(),
        landmark_origin: [0.0; 3],
        landmark_yaw: 0.0,
        reactions: Default::default(),
    }
}

fn seams(seams: Vec<SeamRecord>) -> SeamsSection {
    SeamsSection { seams }
}

fn authored(seam_index: u32, cells: &[u32]) -> MapSeamPrefetchRegion {
    MapSeamPrefetchRegion {
        seam_index,
        brushes: cells.iter().map(|&cell| inside(cell)).collect(),
    }
}

fn range(end: u32) -> Vec<u32> {
    (0..=end).collect()
}

#[test]
fn a_seam_with_no_authored_region_prefetches_from_every_cell_within_the_distance_and_no_farther() {
    // Cell 6 is 57 m along portals and cell 7 is 67 m, so the distance must
    // fall between them for this fixture to test either side.
    assert!((57.0..67.0).contains(&GENERATED_PREFETCH_METERS));
    let door = seams(vec![seam("door", SeamMode::Seamless, &[0])]);
    assert_eq!(
        corridor().plan(&door, &[]),
        [SeamWindowCells {
            seam_index: 0,
            seam: vec![0],
            region: range(6),
            window: range(7),
        }]
    );
}

#[test]
fn a_generated_region_measures_from_every_cell_the_seam_overlaps() {
    let bent = seams(vec![seam("bent", SeamMode::Seamless, &[0, 2])]);
    let windows = corridor().plan(&bent, &[]);
    assert_eq!(windows[0].seam, [0, 2]);
    // Cell 8 is 57 m from cell 2; cell 9 is the first past it.
    assert_eq!(windows[0].region, range(8));
    assert_eq!(windows[0].window, range(9));
}

#[test]
fn an_authored_region_replaces_the_generated_one_for_its_seam_alone() {
    let two = seams(vec![
        seam("door", SeamMode::Seamless, &[0]),
        seam("hatch", SeamMode::Seamless, &[1]),
    ]);
    let windows = corridor().plan(&two, &[authored(1, &[1, 2])]);
    assert_eq!(windows[0].region, range(6), "door still generates its own");
    assert_eq!(windows[1].seam, [1]);
    assert_eq!(windows[1].region, [1, 2]);
    assert_eq!(windows[1].window, [0, 1, 2, 3], "one portal hop past it");
}

#[test]
fn an_authored_region_that_leaves_out_its_seams_cells_holds_them_anyway() {
    let door = seams(vec![seam("door", SeamMode::Seamless, &[0])]);
    let windows = corridor().plan(&door, &[authored(0, &[3])]);
    assert_eq!(windows[0].seam, [0]);
    assert_eq!(windows[0].region, [0, 3]);
    assert_eq!(windows[0].window, [0, 1, 2, 3, 4]);
}

#[test]
fn an_authored_region_does_not_add_a_doorway_cell_the_seam_only_neighbours() {
    // Cell 1 is one portal from the seam: in the window, out of the region.
    let door = seams(vec![seam("door", SeamMode::Seamless, &[0])]);
    let windows = corridor().plan(&door, &[authored(0, &[0])]);
    assert_eq!(windows[0].region, [0]);
    assert_eq!(windows[0].window, [0, 1]);
}

#[test]
fn a_classic_seam_gets_no_window_and_keeps_its_place_in_the_numbering() {
    let mixed = seams(vec![
        seam("lift", SeamMode::Classic, &[4]),
        seam("door", SeamMode::Seamless, &[0]),
    ]);
    let windows = corridor().plan(&mixed, &[]);
    let indices: Vec<u32> = windows.iter().map(|window| window.seam_index).collect();
    assert_eq!(indices, [1]);

    let classic = seams(vec![seam("lift", SeamMode::Classic, &[4])]);
    assert!(corridor().plan(&classic, &[]).is_empty());
    assert!(corridor().plan(&seams(Vec::new()), &[]).is_empty());
}

#[test]
fn a_seam_and_a_region_drawn_flush_with_a_doorway_leave_out_the_room_past_it() {
    // Each fills its corridor cell from doorway to doorway.
    let filling = |cell: u32| {
        let x = 10.0 * cell as f32;
        spanning([x, 0.0, 0.0], [x + 10.0, 4.0, 4.0])
    };
    let corridor = corridor();
    let mut door = seam("door", SeamMode::Seamless, &[]);
    door.brushes = vec![filling(1)];
    let region = MapSeamPrefetchRegion {
        seam_index: 0,
        brushes: vec![filling(2)],
    };
    let windows = corridor.plan(&seams(vec![door]), &[region]);
    assert_eq!(windows[0].seam, [1]);
    assert_eq!(windows[0].region, [1, 2]);
    assert_eq!(
        windows[0].window,
        [0, 1, 2, 3],
        "the rooms past it, one hop on"
    );
}

/// A seamless seam whose one brush sits in the middle of solid cell 11.
fn buried_seam() -> SeamRecord {
    let mut buried = seam("buried", SeamMode::Seamless, &[]);
    let mut brush = inside(0);
    let shift = 30.0;
    brush.aabb_min[2] += shift;
    brush.aabb_max[2] += shift;
    for plane in &mut brush.planes {
        plane.distance += plane.normal[2] * shift;
    }
    buried.brushes = vec![brush];
    buried
}

#[test]
fn a_seam_in_solid_alone_gets_no_window_and_an_authored_region_gives_it_one() {
    let buried = seams(vec![buried_seam()]);
    let corridor = corridor();
    assert!(corridor.cells.cells[L_SOLID as usize].is_solid());
    assert_eq!(corridor.own(&buried), [Vec::<u32>::new()]);
    assert!(corridor.plan(&buried, &[]).is_empty());

    let windows = corridor.plan(&buried, &[authored(0, &[2])]);
    assert!(windows[0].seam.is_empty());
    assert_eq!(windows[0].region, [2]);
}

#[test]
fn a_seamless_seam_with_no_window_is_named_in_a_warning_and_one_with_a_window_is_not() {
    let corridor = corridor();
    let warnings_for = |seams: &SeamsSection, authored: &[MapSeamPrefetchRegion]| {
        let capture = LogCapture::start();
        corridor.plan(seams, authored);
        capture
            .records()
            .into_iter()
            .filter(|record| record.level == Level::Warn)
            .map(|record| record.message)
            .collect::<Vec<_>>()
    };

    let buried = seams(vec![
        seam("door", SeamMode::Seamless, &[0]),
        buried_seam(),
        seam("lift", SeamMode::Classic, &[4]),
    ]);
    let warnings = warnings_for(&buried, &[]);
    let [warning] = warnings.as_slice() else {
        panic!("one warning, for the buried seam alone: {warnings:?}");
    };
    assert!(warning.contains("`buried`"), "{warning}");
    assert!(warning.contains("can stand in"), "{warning}");

    let alone = seams(vec![buried_seam()]);
    assert!(
        warnings_for(&alone, &[authored(0, &[2])]).is_empty(),
        "an authored region over cells a player can stand in gives it a window"
    );
}

#[test]
fn a_seams_own_cells_are_one_list_for_classic_and_seamless_seams_alike() {
    let mixed = seams(vec![
        seam("lift", SeamMode::Classic, &[4, 3]),
        seam("door", SeamMode::Seamless, &[0, 6]),
    ]);
    let corridor = corridor();
    let own = corridor.own(&mixed);
    assert_eq!(own, [vec![3, 4], vec![0, 6]]);
    assert_eq!(corridor.plan(&mixed, &[])[0].seam, own[1]);
}

#[test]
fn a_region_holds_a_seam_cell_that_no_portal_reaches() {
    let mut corridor = corridor();
    corridor.portals.portals.clear();
    corridor.portals.vertices.clear();
    let door = seams(vec![seam("door", SeamMode::Seamless, &[0])]);
    let windows = corridor.plan(&door, &[]);
    assert_eq!(windows[0].region, [0]);
    assert_eq!(windows[0].window, [0]);
}

#[test]
fn a_cell_no_player_stands_in_is_in_no_region_and_no_window() {
    let mut corridor = corridor();
    corridor.cells.cells[1].flags |= CELL_FLAG_EXTERIOR;
    let door = seams(vec![seam("door", SeamMode::Seamless, &[2])]);
    let windows = corridor.plan(&door, &[authored(0, &[1, 2])]);
    assert_eq!(windows[0].region, [2]);
    assert_eq!(windows[0].window, [2, 3]);
}

/// How long the corridor's window for `door` takes to cross.
fn crossing(door: SeamRecord, authored_cells: Option<&[u32]>) -> RegionCrossing {
    let corridor = corridor();
    let regions: Vec<_> = authored_cells
        .map(|cells| authored(0, cells))
        .into_iter()
        .collect();
    let windows = corridor.plan(&seams(vec![door]), &regions);
    let window = &windows[0];
    let hubs = HubGraph::new(&portal_graph_from_sections(
        &corridor.cells,
        &corridor.portals,
    ));
    RegionCrossing::of(&hubs, &window.seam, &window.region, &window.window)
}

fn door_in(cell: u32) -> SeamRecord {
    seam("door", SeamMode::Seamless, &[cell])
}

#[test]
fn a_generated_region_is_crossed_from_its_far_doorway_to_the_seams_edge() {
    // In at the doorway between cells 6 and 7: 10 m through each of cells 1 to
    // 3, 5 + 2 m round the bend in cell 4, 10 m through each of cells 5 and 6.
    let crossing = crossing(door_in(0), None);
    assert_eq!(crossing, RegionCrossing::WayIn(57.0));
    assert_eq!(crossing.seconds(), Some(3.8), "at 15 m/s");
}

#[test]
fn an_authored_region_is_crossed_from_its_own_edge_and_not_the_generated_ones() {
    assert_eq!(
        crossing(door_in(0), Some(&[1, 2])),
        RegionCrossing::WayIn(20.0)
    );
    // Cell 3 opens straight into the seam, past no region.
    assert_eq!(
        crossing(door_in(2), Some(&[1])),
        RegionCrossing::WayIn(10.0)
    );
    assert_eq!(
        crossing(door_in(0), Some(&[0])),
        RegionCrossing::WayIn(0.0),
        "a region of the seam alone gives no time at all"
    );
}

#[test]
fn a_region_with_no_way_in_is_crossed_from_its_far_end_and_one_apart_from_its_seam_is_not() {
    // Every cell lies within the distance of cell 4; cell 10 is the farthest.
    assert_eq!(crossing(door_in(4), None), RegionCrossing::FarEnd(55.0));
    // Cell 5 opens straight into the seam, so the region does not hold every
    // way to it. Cell 0 is its far end.
    assert_eq!(
        crossing(door_in(4), Some(&[0, 1, 2, 3])),
        RegionCrossing::PastRegion(35.0)
    );
    let apart = crossing(buried_seam(), Some(&[2]));
    assert_eq!(apart, RegionCrossing::Apart);
    assert_eq!(apart.seconds(), None);
}
