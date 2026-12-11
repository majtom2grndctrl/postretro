use log::Level;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_test_log_capture::LogCapture;

use super::test_fixtures::{L_OPEN_CELLS, L_SOLID, l_corridor_sections};
use super::*;
use crate::reporter::StageProgress;

fn bake_uncached(
    cells: &CellsSection,
    portals: &PortalsSection,
    locator: &CellLocatorSection,
) -> Option<CellResidencySetSection> {
    cell_residency_set_bake_cached(
        cells,
        portals,
        locator,
        None,
        None,
        &BakeControl::unrestricted(),
    )
    .expect("the bake succeeds")
}

fn open_cache() -> (tempfile::TempDir, StageCache) {
    let dir = tempfile::tempdir().expect("cache directory");
    let cache = StageCache::new(dir.path()).expect("open stage cache");
    (dir, cache)
}

#[test]
fn bake_covers_every_cell_with_sorted_ranges_and_the_camera_first() {
    let (cells, portals, locator) = l_corridor_sections();
    let section = bake_uncached(&cells, &portals, &locator).expect("usable portals");
    assert_eq!(section.camera_cell_count(), cells.cells.len());
    assert_eq!(section.max_lead, meters_fixed(MAX_LEAD_METERS));
    assert!(
        section.entries_for(L_SOLID as usize).is_empty(),
        "a solid cell is no camera cell"
    );
    for camera in 0..L_OPEN_CELLS {
        let range = section.entries_for(camera as usize);
        assert!(
            range.iter().any(|e| e.cell_id == camera && e.lead == 0),
            "camera {camera} needs itself at lead 0: {range:?}"
        );
        assert!(
            range.windows(2).all(|w| w[0] < w[1]),
            "sorted by (lead, cell), no repeats: {range:?}"
        );
        assert!(range.iter().all(|e| e.lead <= section.max_lead));
    }
    // The format's own validation accepts it.
    let decoded = CellResidencySetSection::from_bytes(
        &section.to_bytes(postretro_level_format::coded_plane::BlockCodec::Zstd),
        cells.cells.len(),
    )
    .expect("the baked section decodes");
    assert_eq!(decoded, section);
}

#[test]
fn lead_grows_the_set_and_the_corner_hides_the_far_leg() {
    let (cells, portals, locator) = l_corridor_sections();
    let section = bake_uncached(&cells, &portals, &locator).expect("usable portals");
    let range = section.entries_for(0);
    let at = |lead_meters: u32| -> Vec<u32> {
        let mut set: Vec<u32> = range
            .iter()
            .take_while(|e| e.lead <= meters_fixed(lead_meters))
            .map(|e| e.cell_id)
            .collect();
        set.sort_unstable();
        set
    };
    // From the start of the X leg the far end of the Z leg is neither in view
    // nor within the maximum lead.
    assert!(!at(MAX_LEAD_METERS).contains(&10), "{range:?}");
    assert!(at(0).len() < at(MAX_LEAD_METERS).len(), "{range:?}");
    // The whole X leg is in view down the corridor at lead 0.
    for cell in 0..5 {
        assert!(at(0).contains(&cell), "{range:?}");
    }
    assert!(range.iter().all(|e| e.cell_id != L_SOLID));
}

#[test]
fn bake_is_deterministic() {
    let (cells, portals, locator) = l_corridor_sections();
    assert_eq!(
        bake_uncached(&cells, &portals, &locator),
        bake_uncached(&cells, &portals, &locator)
    );
}

#[test]
fn a_level_without_portals_emits_no_section() {
    let (mut cells, _, locator) = l_corridor_sections();
    for record in &mut cells.cells {
        record.portal_ref_count = 0;
    }
    cells.portal_refs.clear();
    let portals = PortalsSection {
        vertices: Vec::new(),
        portals: Vec::new(),
    };
    let capture = LogCapture::start();
    assert_eq!(bake_uncached(&cells, &portals, &locator), None);
    capture.assert_logged_once(Level::Info, "CellResidencySet: level has no portals");
}

#[test]
fn a_level_whose_portals_the_loader_rejects_emits_no_section() {
    let (cells, mut portals, locator) = l_corridor_sections();
    // A two-vertex portal: the loader drops the whole portal set.
    portals.portals[2].vertex_count = 2;
    let capture = LogCapture::start();
    assert_eq!(bake_uncached(&cells, &portals, &locator), None);
    capture.assert_logged_once(
        Level::Warn,
        "CellResidencySet: the runtime loader rejects this level's portals",
    );
}

#[test]
fn warm_bake_hits_the_cache_with_the_cold_section() {
    let (cells, portals, locator) = l_corridor_sections();
    let cold = bake_uncached(&cells, &portals, &locator);
    let (_dir, cache) = open_cache();

    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(1, false)),
        &progress,
    );
    let first =
        cell_residency_set_bake_cached(&cells, &portals, &locator, None, Some(&cache), &control)
            .expect("miss bakes");
    assert_eq!(first, cold);
    assert_eq!(progress.total(), Some(L_OPEN_CELLS as usize));
    assert_eq!(progress.completed(), L_OPEN_CELLS as usize);
    let access = cache.test_access(CELL_RESIDENCY_SET_STAGE_ID);
    assert_eq!((access.read_hits, access.writes), (0, 1));

    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(1, false)),
        &progress,
    );
    let capture = LogCapture::start();
    let second =
        cell_residency_set_bake_cached(&cells, &portals, &locator, None, Some(&cache), &control)
            .expect("hit loads");
    assert_eq!(second, cold);
    capture.assert_logged_once(Level::Info, "[cache] cell_residency_set hit");
    assert_eq!(progress.completed(), L_OPEN_CELLS as usize);
    let access = cache.test_access(CELL_RESIDENCY_SET_STAGE_ID);
    assert_eq!((access.read_hits, access.writes), (1, 1));
}

#[test]
fn a_corrupt_cache_entry_rebakes() {
    let (cells, portals, locator) = l_corridor_sections();
    let cold = bake_uncached(&cells, &portals, &locator);
    let (_dir, cache) = open_cache();
    cache.put(
        &cell_residency_set_cache_key_of(&cells, &portals, &locator, &Default::default(), None),
        b"not a residency set",
    );
    let capture = LogCapture::start();
    let rebaked = cell_residency_set_bake_cached(
        &cells,
        &portals,
        &locator,
        None,
        Some(&cache),
        &BakeControl::unrestricted(),
    )
    .expect("a corrupt entry re-bakes");
    assert_eq!(rebaked, cold);
    capture.assert_logged_once(Level::Warn, "[cache] corrupt cell_residency_set entry");
}

#[test]
fn cache_key_tracks_every_input_section() {
    let (cells, portals, locator) = l_corridor_sections();
    let key = |cells: &CellsSection, portals: &PortalsSection, locator: &CellLocatorSection| {
        cell_residency_set_cache_key_of(cells, portals, locator, &Default::default(), None)
            .as_filename()
    };
    let base = key(&cells, &portals, &locator);
    assert_eq!(base, key(&cells, &portals, &locator));

    let mut moved_cell = cells.clone();
    moved_cell.cells[3].bounds_max[1] = 5.0;
    let mut moved_portal = portals.clone();
    moved_portal.vertices[0][1] = 0.5;
    let mut moved_plane = locator.clone();
    moved_plane.nodes[2].plane_distance = 11.0;
    let mut undrawable = cells.clone();
    undrawable.cells[3].flags &= !postretro_level_format::cells::CELL_FLAG_DRAWABLE;
    let mut rerouted = cells.clone();
    rerouted.portal_refs[0] += 1;
    // Move one ref across a range boundary, leaving the flat refs untouched:
    // only the per-cell ranges tell the two apart.
    let mut shifted = cells.clone();
    let i = (0..shifted.cells.len() - 1)
        .find(|&i| {
            shifted.cells[i].portal_ref_count > 1 && shifted.cells[i + 1].portal_ref_count > 0
        })
        .expect("adjacent cells with portal refs");
    shifted.cells[i].portal_ref_count -= 1;
    shifted.cells[i + 1].portal_ref_start -= 1;
    shifted.cells[i + 1].portal_ref_count += 1;
    for changed in [
        key(&moved_cell, &portals, &locator),
        key(&cells, &moved_portal, &locator),
        key(&cells, &portals, &moved_plane),
        key(&undrawable, &portals, &locator),
        key(&rerouted, &portals, &locator),
        key(&shifted, &portals, &locator),
    ] {
        assert_ne!(changed, base);
    }
}

#[test]
fn cache_key_ignores_face_ranges() {
    let (cells, portals, locator) = l_corridor_sections();
    let base =
        cell_residency_set_cache_key_of(&cells, &portals, &locator, &Default::default(), None)
            .as_filename();
    let mut reranged = cells.clone();
    for record in reranged
        .cells
        .iter_mut()
        .filter(|record| record.is_drawable())
    {
        record.face_start += 100;
        record.face_count += 7;
    }
    assert_ne!(reranged.to_bytes(), cells.to_bytes());
    assert_eq!(
        cell_residency_set_cache_key_of(&reranged, &portals, &locator, &Default::default(), None)
            .as_filename(),
        base,
    );
    assert_eq!(
        bake_uncached(&reranged, &portals, &locator),
        bake_uncached(&cells, &portals, &locator),
        "face ranges must not reach the bake either",
    );
}

/// The L-corridor fixture's id-51 cache key on the last build before the
/// bounded-region walk (`PORTAL_WALK_EPOCH` 1).
const PRE_REGION_WALK_CACHE_KEY: &str =
    "f20c4934693e2d31d8faeeb4d9e763087579899a051266a996669a038fdc6c16";

#[test]
fn cache_key_differs_from_pre_region_walk_key_and_pins_sampling_projection() {
    // The region walk's epoch moves the key; the sampling projection and stage
    // version keep their pre-change values.
    let (cells, portals, locator) = l_corridor_sections();
    let key =
        cell_residency_set_cache_key_of(&cells, &portals, &locator, &Default::default(), None)
            .as_filename();
    assert_ne!(key, PRE_REGION_WALK_CACHE_KEY);
    assert_eq!(super::pvs_sampling::CUBE_FACE_FOV_DEGREES, 94.0);
    assert_eq!(super::pvs_sampling::LATTICE_FRACTIONS, [0.1, 0.5, 0.9]);
    // v5: the entry lists its walk entries' keys; v6 folds the
    // sections by digest. The key's inputs are unchanged by either. v7:
    // the cube-face projection takes its sin/cos from `bake_math`.
    assert_eq!(super::CELL_RESIDENCY_SET_STAGE_VERSION, 7);
}
