//! A seamless seam with no compiled window: it crosses behind a loading screen,
//! with one warning that names a rebuild only when the level has no windows at all.
//! See: context/lib/entity_model.md §7e

use super::seam_test_fixtures::*;
use super::*;
use crate::startup::LevelRequest;
use log::Level;
use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::seam_windows::{SeamWindowRecord, SeamWindowsSection};
use postretro_level_format::seams::{SeamMode, SeamRecord};
use postretro_test_log_capture::LogCapture;

const HATCH: &str = "hatch";
/// Clear of the source door's box and of every start.
const HATCH_LANDMARK: Vec3 = Vec3::new(60.0, 0.0, 0.0);
const WARNING: &str = "crosses behind a loading screen";
const REBUILD: &str = "rebuild its map";

fn with_mode(mode: SeamMode, seam: SeamRecord) -> SeamRecord {
    SeamRecord { mode, ..seam }
}

/// Windows for the seams at `indices`, over one cell.
fn windows(indices: &[u32]) -> Option<SeamWindowsSection> {
    Some(SeamWindowsSection {
        records: indices
            .iter()
            .map(|&seam_index| SeamWindowRecord {
                seam_index,
                seam_cells: vec![0],
                region_cells: vec![0],
                window_cells: vec![0],
                sh_bound: Vec::new(),
                lightmap_layers: PerPool::default(),
            })
            .collect(),
    })
}

/// Walk the host into the first of two seams, `door` in `mode` and a seamless
/// `hatch`, on a level holding `windows`, and run what a frame does of its seams.
fn cross_door(mode: SeamMode, windows: Option<SeamWindowsSection>) -> App {
    let hatch = seam(HATCH, THIRD, HATCH_LANDMARK, 0.0);
    let mut world = seam_world(
        vec![
            with_mode(mode, source_door()),
            with_mode(SeamMode::Seamless, hatch),
        ],
        &spawn_points(2),
    );
    world.seam_windows = windows;
    let mut app = seam_app();
    install(&mut app, SOURCE, world);
    let host = local_pawn(&app);
    let inside = SOURCE_LANDMARK + Vec3::new(1.0, 1.2, 1.0);
    place(&app, host, inside, 0.0, Vec3::ZERO);
    trigger_tick(&mut app);
    let _ = app.evaluate_seams(std::time::Instant::now());
    app.pick_seam_level_request();
    app
}

/// The door's crossing behind a loading screen: its target's load, by name.
fn assert_crosses_classic(app: &App) {
    let requests: Vec<LevelRequest> = app.level_requests.iter().cloned().collect();
    assert_eq!(
        requests,
        [LevelRequest::Seam {
            catalog_id: DESTINATION.into(),
            seam: DOOR.into(),
            held: None,
        }]
    );
}

#[test]
fn a_seamless_seam_on_a_level_with_no_windows_crosses_classic_and_names_a_rebuild_once() {
    let capture = LogCapture::start();
    let app = cross_door(SeamMode::Seamless, None);

    assert_crosses_classic(&app);
    capture.assert_logged_once(Level::Warn, WARNING);
    capture.assert_logged_once(Level::Warn, "seamless seam `door`");
    capture.assert_logged_once(Level::Warn, REBUILD);
}

#[test]
fn a_seamless_seam_without_a_record_beside_one_that_has_it_crosses_classic_and_names_no_rebuild() {
    let capture = LogCapture::start();
    let app = cross_door(SeamMode::Seamless, windows(&[1]));

    assert_crosses_classic(&app);
    capture.assert_logged_once(Level::Warn, WARNING);
    capture.assert_logged_once(Level::Warn, "seamless seam `door`");
    capture.assert_not_logged(Level::Warn, REBUILD);
}

#[test]
fn a_seamless_seam_with_a_window_asks_for_no_loading_screen() {
    let capture = LogCapture::start();
    let app = cross_door(SeamMode::Seamless, windows(&[0, 1]));

    assert!(app.level_requests.is_empty());
    assert!(app.seam_transition.wait_open(), "nothing is loaded yet");
    capture.assert_not_logged(Level::Warn, WARNING);
}

#[test]
fn a_classic_seam_crosses_silently_whether_the_level_has_windows_or_not() {
    for (mode, windows) in [
        (SeamMode::Classic, None),
        (SeamMode::Classic, windows(&[1])),
    ] {
        let capture = LogCapture::start();
        let app = cross_door(mode, windows);

        assert_crosses_classic(&app);
        capture.assert_not_logged(Level::Warn, WARNING);
    }
}
