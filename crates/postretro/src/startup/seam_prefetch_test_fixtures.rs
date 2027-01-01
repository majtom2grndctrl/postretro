//! A level with two seamless seams, each with its window, and the levels past
//! them, for tests of what loads ahead. No renderer: a load beside the level
//! waits, queued, until a test hands it its bundle.
//! See: context/lib/testing_guide.md · context/lib/entity_model.md §7e

use std::sync::Arc;
use std::time::Instant;

use postretro_foundation::Seat;
use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::seam_windows::{SeamWindowRecord, SeamWindowsSection};
use postretro_level_format::seams::{SeamMode, SeamRecord};
use postretro_level_loader::LevelWorld;

use super::lifecycle_beside::BesideLoadStep;
use super::lifecycle_load_tests::TestExit;
use super::seam_test_fixtures::*;
use super::*;
use crate::level_load::SeamLoad;
use crate::startup::level_loads::ActivePhase;
use crate::startup::settle_test_fixtures::checked_bundle;

/// The source level's seam past its door.
pub(super) const HATCH: &str = "hatch";
/// The two seams, by index.
pub(super) const DOOR_SEAM: u16 = 0;
pub(super) const HATCH_SEAM: u16 = 1;

/// Cells of the source level: each seam's region, the hop both windows share,
/// and one in neither window.
pub(super) const DOOR_REGION: u32 = 1;
pub(super) const BETWEEN: u32 = 2;
pub(super) const HATCH_REGION: u32 = 3;
pub(super) const CLEAR: u32 = 5;

pub(super) fn seamless(seam: SeamRecord) -> SeamRecord {
    SeamRecord {
        mode: SeamMode::Seamless,
        ..seam
    }
}

/// `world` with `count` open cells, all alike.
pub(super) fn with_cells(mut world: LevelWorld, count: usize) -> LevelWorld {
    let cell = world.cells[0].clone();
    world.cells.resize(count, cell);
    world
}

/// A window for each seam, by the cells the seam reaches into. They are its
/// region too, and one cell either side its window.
pub(super) fn windows(seams: &[&[u32]]) -> Option<SeamWindowsSection> {
    let records = (0..).zip(seams).map(|(seam_index, &cells)| {
        let first = cells[0].saturating_sub(1);
        let last = cells[cells.len() - 1] + 1;
        SeamWindowRecord {
            seam_index,
            seam_cells: cells.to_vec(),
            region_cells: cells.to_vec(),
            window_cells: (first..=last).collect(),
            sh_bound: Vec::new(),
            lightmap_layers: PerPool::default(),
        }
    });
    Some(SeamWindowsSection {
        records: records.collect(),
    })
}

/// The source level: a door to [`DESTINATION`] and a hatch to `beyond_hatch`.
pub(super) fn two_seam_world(beyond_hatch: &str) -> LevelWorld {
    let hatch = seam(HATCH, beyond_hatch, Vec3::new(60.0, 0.0, 0.0), 0.0);
    let seams = vec![seamless(source_door()), seamless(hatch)];
    let mut world = with_cells(seam_world(seams, &spawn_points(2)), CLEAR as usize + 1);
    world.seam_windows = windows(&[&[DOOR_REGION], &[HATCH_REGION]]);
    world
}

/// Running the source level, its host clear of both seams.
pub(super) fn two_seam_app() -> App {
    let mut app = seam_app();
    install(&mut app, SOURCE, two_seam_world(THIRD));
    app
}

/// [`DESTINATION`], its door in its first cell.
pub(super) fn beyond_the_door() -> LevelWorld {
    let mut world = with_cells(
        seam_world(vec![seamless(destination_door())], &spawn_points(2)),
        2,
    );
    world.seam_windows = windows(&[&[0]]);
    world
}

/// What a Running redraw does of a seam, the local eye in `cell`.
pub(super) fn frame(app: &mut App, cell: u32) -> BesideLoadStep {
    app.dispatch_prefetch_target();
    let step = app.poll_beside_level_load(&TestExit::default());
    app.step_seams(cell);
    app.settle_held_prefetch();
    step
}

/// The seam loaded for is the door, its load begun.
pub(super) fn loading_past_the_door() -> App {
    let mut app = two_seam_app();
    frame(&mut app, DOOR_REGION);
    frame(&mut app, DOOR_REGION);
    let (seam, _) = app.seam_transition.prefetch().expect("a prefetch");
    assert_eq!(seam, DOOR_SEAM);
    app
}

/// Hand the load beside the level the bundle of `world`, through its seam in
/// the cells `seam`, or through one it has no window at.
pub(super) fn deliver(app: &mut App, world: LevelWorld, seam: Option<&[u32]>) {
    let load = match seam {
        Some(cells) => SeamLoad::arriving_in(&world, cells),
        None => SeamLoad::NoWindow,
    };
    let bundle = checked_bundle(world, Some(Arc::new(load)));
    app.level_loads.test.world_without_a_renderer = true;
    let held = app.settle_checked_bundle(bundle, Instant::now());
    let active = app.level_loads.active_mut().expect("a load to deliver to");
    active.phase = ActivePhase::Ready(Box::new(held));
}

/// A guest seated beside the host, their pawn at `position`.
pub(super) fn seat_guest(app: &mut App, position: Vec3, yaw: f32) -> Seat {
    let seats = app.session.as_mut().unwrap().seat_table.as_mut().unwrap();
    let seat = seats.admit_or_reclaim(7, None, false).expect("a seat").seat;
    spawn_seat_pawn(app, seat, position, yaw);
    seat
}
