// The per-camera-cell walk memo on the L corridor: an edit re-walks exactly the camera
// cells whose walks read an edited cell, cells renumbered by a cell added ahead serve
// every camera, and every warm section equals the cold one.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use postretro_level_format::cell_locator::{CellLocatorChild, CellLocatorSection};
use postretro_level_format::cells::{CELL_FLAG_SOLID, CellRecord, CellsSection};
use postretro_level_format::portals::PortalsSection;

use super::pvs_sampling::camera_dependencies;
use super::test_fixtures::{L_OPEN_CELLS, l_corridor_sections};
use super::walk_memo::{CELL_RESIDENCY_WALK_STAGE_ID, WalkEntry};
use super::*;

type Sections = (CellsSection, PortalsSection, CellLocatorSection);

fn outcome(sections: &Sections, cache: Option<&StageCache>) -> CellResidencyOutcome {
    let (cells, portals, locator) = sections;
    cell_residency_set_bake_outcome(
        cells,
        portals,
        locator,
        None,
        cache,
        &BakeControl::unrestricted(),
    )
    .expect("the bake succeeds")
}

fn open_cache() -> (tempfile::TempDir, StageCache) {
    let dir = tempfile::tempdir().expect("cache directory");
    let cache = StageCache::new(dir.path()).expect("open stage cache");
    (dir, cache)
}

/// Every camera cell's dependency set, walked afresh.
fn dependencies(sections: &Sections) -> Vec<(u32, Vec<u32>)> {
    let (cells, portals, locator) = sections;
    let world = residency_world(cells, portals, locator)
        .expect("a valid world")
        .expect("usable portals");
    camera_cells(cells)
        .into_iter()
        .map(|camera| {
            (
                camera,
                camera_dependencies(&world, (cells, portals), camera),
            )
        })
        .collect()
}

/// `sections` with a solid cell far west of the corridor written ahead of
/// every other: every cell index shifts by one, and no cell changes.
fn with_cell_ahead(sections: &Sections) -> Sections {
    let (cells, portals, locator) = sections.clone();
    let mut shifted = vec![CellRecord {
        bounds_min: [-100.0, 0.0, 0.0],
        bounds_max: [-90.0, 4.0, 4.0],
        flags: CELL_FLAG_SOLID,
        face_start: 0,
        face_count: 0,
        portal_ref_start: 0,
        portal_ref_count: 0,
    }];
    shifted.extend(cells.cells);
    let mut portals = portals;
    for portal in &mut portals.portals {
        portal.front_leaf += 1;
        portal.back_leaf += 1;
    }
    let shift = |child: CellLocatorChild| match child {
        CellLocatorChild::Cell(cell) => CellLocatorChild::Cell(cell + 1),
        node => node,
    };
    let locator = CellLocatorSection {
        root: shift(locator.root),
        nodes: locator
            .nodes
            .into_iter()
            .map(|mut node| {
                node.front = shift(node.front);
                node.back = shift(node.back);
                node
            })
            .collect(),
    };
    (
        CellsSection {
            cells: shifted,
            portal_refs: cells.portal_refs,
        },
        portals,
        locator,
    )
}

// L11 (camera cells): shrinking the far end of the Z leg (cell 10) changes
// that cell's label and the portal record of its neighbour, cell 9. Exactly
// the camera cells whose walks read cell 9 or 10, by a fresh walk of the
// base, re-walk (cell 10 among them, under its new label); every other camera
// cell is served, and the warm section equals the cold one.
#[test]
fn a_far_cell_edit_rewalks_only_the_cameras_whose_walks_read_it() {
    let base = l_corridor_sections();
    let (_dir, cache) = open_cache();
    let cold_fill = outcome(&base, Some(&cache));
    assert_eq!(
        (cold_fill.walks.served, cold_fill.walks.walked),
        (0, L_OPEN_CELLS as usize)
    );

    let mut edited = base.clone();
    edited.0.cells[10].bounds_max[2] = 63.0;
    let read_edit: Vec<u32> = dependencies(&base)
        .into_iter()
        .filter(|(_, deps)| deps.contains(&9) || deps.contains(&10))
        .map(|(camera, _)| camera)
        .collect();
    assert!(read_edit.contains(&10), "{read_edit:?}");
    assert!(
        !read_edit.contains(&0),
        "the corner hides the far leg from the X leg's start: {read_edit:?}"
    );

    let warm = outcome(&edited, Some(&cache));
    assert!(!warm.section_hit);
    assert_eq!(
        (warm.walks.served, warm.walks.walked),
        (L_OPEN_CELLS as usize - read_edit.len(), read_edit.len())
    );
    assert_eq!(warm.section, outcome(&edited, None).section);
}

// L2 (camera cells): a cell written ahead of every other renumbers every
// cell and portal end but changes no cell: every camera cell's walk entry
// serves, and the warm section equals the cold one.
#[test]
fn cells_renumbered_by_a_cell_added_ahead_serve_every_camera() {
    let base = l_corridor_sections();
    let (_dir, cache) = open_cache();
    outcome(&base, Some(&cache));

    let shifted = with_cell_ahead(&base);
    let warm = outcome(&shifted, Some(&cache));
    assert!(!warm.section_hit, "the section memo keys on cell indices");
    assert_eq!(
        (warm.walks.served, warm.walks.walked),
        (L_OPEN_CELLS as usize, 0)
    );
    assert_eq!(warm.section, outcome(&shifted, None).section);
}

// A walk entry that fails to decode is no baseline: its camera re-walks, the
// others serve, and the warm section equals the cold one.
#[test]
fn a_corrupt_walk_entry_rewalks_its_camera() {
    let base = l_corridor_sections();
    let (dir, cache) = open_cache();
    outcome(&base, Some(&cache));
    // Truncate one walk entry on disk: its payload no longer validates.
    let entry = std::fs::read_dir(dir.path())
        .expect("list cache")
        .map(|entry| entry.expect("cache entry").path())
        .find(|path| {
            path.is_file()
                && std::fs::read(path)
                    .ok()
                    .and_then(|bytes| bytes.get(44..).map(WalkEntry::from_bytes))
                    .flatten()
                    .is_some()
        })
        .expect("a walk entry on disk");
    let bytes = std::fs::read(&entry).expect("read entry");
    std::fs::write(&entry, &bytes[..bytes.len() - 3]).expect("truncate entry");

    let shifted = with_cell_ahead(&base);
    let warm = outcome(&shifted, Some(&cache));
    assert_eq!(warm.walks.walked, 1, "{:?}", warm.walks);
    assert_eq!(warm.walks.served, L_OPEN_CELLS as usize - 1);
    assert_eq!(warm.section, outcome(&shifted, None).section);
    assert!(cache.test_access(CELL_RESIDENCY_WALK_STAGE_ID).writes >= 1);
}

#[test]
fn a_walk_entry_round_trips_and_rejects_malformed_bytes() {
    let entry = WalkEntry {
        deps: vec![3, 1 << 100, 7],
        visible: vec![0, 2],
        step_limit_walks: 1,
        frustum_all_walks: 0,
    };
    let bytes = entry.to_bytes();
    assert_eq!(WalkEntry::from_bytes(&bytes), Some(entry.clone()));
    assert_eq!(WalkEntry::from_bytes(&bytes[..bytes.len() - 1]), None);
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(WalkEntry::from_bytes(&trailing), None);
    let outside = WalkEntry {
        visible: vec![0, 3],
        ..entry.clone()
    };
    assert_eq!(WalkEntry::from_bytes(&outside.to_bytes()), None);
    let unsorted = WalkEntry {
        visible: vec![2, 0],
        ..entry
    };
    assert_eq!(WalkEntry::from_bytes(&unsorted.to_bytes()), None);
}
