//! What a held frame resolves reaches the streaming it steps: the pose a
//! client's hint moves, and the cells a mirror adds to the view.
//! See: context/lib/boot_sequence.md §1 (Settling, Presented pose)

use glam::Vec3;
use postretro_level_format::environment_volumes::EnvironmentSurfaceVertex;
use postretro_level_loader::{CellLocatorChild, LevelWorld};
use postretro_net::wire::SpawnPoseHint;

use super::settle::{catalog_app, follow_the_host, run_to_decision};
use super::streaming::probes_case;
use super::*;
use crate::lightmap_streaming::controller::BlockPhase;
use crate::options::ReflectionQuality;
use crate::render_preparation::planar_test_fixtures::{MIRROR_ROOMS, WATER_ROOM, world};
use crate::startup::lifecycle::tests::declare_fluids;
use crate::startup::session::SessionBootConfig;
use crate::startup::settle_decision::{SETTLE_TIMEOUT, SettleRelease};
use crate::startup::settle_hold::SettleHold;
use crate::startup::start_pose::StartPose;

fn block_phase(app: &App, set: LevelSetId, block: u32) -> BlockPhase {
    let session = app.session.as_ref().unwrap();
    let load = session.streaming.load(set).expect("the level streams");
    let lightmap = load.lightmap().expect("its lightmap streams");
    lightmap.controller().phase(block)
}

/// Where a host's hint puts the client: the last of the five cells, past the
/// reach of the first, where the level's own stand-in is.
const HINTED: [f32; 3] = [4.5, 0.5, 0.5];

/// A client holding the five-cell level at its stand-in, nothing decided.
fn client_in_the_first_cell(test: &str) -> Option<(App, TestExit, LevelSetId)> {
    let mut case = probes_case("hinted");
    case.edit_world = Some(|world| {
        for cell in &mut world.cells {
            cell.is_drawable = true;
        }
    });
    let mut app = catalog_app(test, &case)?;
    let exit = TestExit::default();
    follow_the_host(&mut app, &exit);
    run_to_undecided_hold(&mut app, &exit, "the client's hold");
    let set = held_set(&app);
    assert_ne!(block_phase(&app, set, 0), BlockPhase::Absent);
    assert_eq!(block_phase(&app, set, 4), BlockPhase::Absent);
    Some((app, exit, set))
}

fn receive_hint(app: &mut App) {
    let content_root = &app.level_load.as_ref().expect("a load").content_root;
    let level_identity = crate::startup::lifecycle::level_identity(
        &LevelSource::Catalog("level".into()),
        content_root,
    );
    app.receive_spawn_pose_hint(SpawnPoseHint {
        level_identity,
        level_life: Some(1),
        eye: HINTED,
        yaw: 0.0,
        pitch: 0.0,
    });
}

// P3: the held frames stream toward the hint from the next one on, and the
// client enters there with nothing missing.
#[test]
fn a_hint_mid_settle_moves_the_settle_set_the_client_enters_on() {
    let test = "a_hint_mid_settle_moves_the_settle_set_the_client_enters_on";
    let Some((mut app, exit, set)) = client_in_the_first_cell(test) else {
        return;
    };
    let capture = LogCapture::start();
    receive_hint(&mut app);
    run_to_decision(&mut app, &exit, "the hinted settle");
    assert!(held_answer(&app).settled());
    assert_eq!(block_phase(&app, set, 4), BlockPhase::Installed);
    assert_eq!(frame(&mut app, &exit), Some(LoadingFrame::Committed));
    assert_eq!(app.camera.position, Vec3::from(HINTED));
    let hinted_cell = VisibleCells::Culled(vec![4]);
    running_frame_in(&mut app, &exit, &hinted_cell, None).expect("Running");
    let load = app.running_level_streaming().unwrap();
    assert_eq!(load.last_frame_lightmap_misses(), Some(0));
    capture.assert_not_logged(log::Level::Warn, "the level settled toward");
    retire_all(&mut app);
}

// P3: the hint's frame still ends a hold that is past its timeout.
#[test]
fn a_hint_mid_settle_leaves_the_timeout_running() {
    let test = "a_hint_mid_settle_leaves_the_timeout_running";
    let Some((mut app, exit, _)) = client_in_the_first_cell(test) else {
        return;
    };
    let started = Instant::now().checked_sub(SETTLE_TIMEOUT).unwrap();
    let hold = app.level_loads.settle_hold_mut().unwrap();
    let pose = hold.pose;
    *hold = SettleHold::new(started);
    hold.pose = pose;
    receive_hint(&mut app);
    frame(&mut app, &exit);
    let hold = app.level_loads.settle_hold_mut().unwrap();
    assert!(hold.pose != pose, "the hint moved it");
    assert!(matches!(hold.release(), Some(SettleRelease::TimedOut(_))));
    app.cancel_active_level_load();
    retire_all(&mut app);
}

/// The camera's cell, and one outside its baked set.
const POOL_ROOM: usize = 3;
const ROOM_ABOVE: usize = 0;

/// The five-cell level with two rooms: the camera's, its floor a pool, and one
/// over its ceiling that only the pool's mirror shows.
fn pool_under_a_room(level: &mut LevelWorld) {
    let rooms = world(WATER_ROOM);
    for (id, cell) in level.cells.iter_mut().enumerate() {
        *cell = rooms.cells[match id {
            POOL_ROOM => WATER_ROOM as usize,
            ROOM_ABOVE => MIRROR_ROOMS[0] as usize,
            _ => 1,
        }]
        .clone();
        cell.face_count = 0;
        cell.portal_ref_start = 0;
        cell.portal_ref_count = u32::from(!cell.is_solid);
    }
    let mut ceiling = rooms.portals[0].clone();
    (ceiling.front_cell, ceiling.back_cell) = (POOL_ROOM, ROOM_ABOVE);
    level.portals = vec![ceiling];
    level.cell_portal_refs = vec![0];
    level.cell_locator_root = CellLocatorChild::Cell(POOL_ROOM);
    for face in &mut level.environment_volumes.volumes[0].surface_faces {
        face.vertices = [[-4.0, -4.0], [-4.0, 4.0], [4.0, 4.0], [4.0, -4.0]]
            .map(|[x, z]| EnvironmentSurfaceVertex {
                position: [x, 0.0, z],
                uv: [0.0; 2],
            })
            .to_vec();
    }
}

// A held frame streams what its mirror draws: the block of a room only the
// mirror shows is resident at the commit, and is never read without a mirror.
#[test]
fn a_held_frames_mirror_settles_the_rooms_only_it_shows() {
    let test = "a_held_frames_mirror_settles_the_rooms_only_it_shows";
    for (quality, expected) in [
        (ReflectionQuality::VeryHigh, BlockPhase::Installed),
        (ReflectionQuality::High, BlockPhase::Absent),
    ] {
        let mut case = probes_case("a pool under a room");
        case.edit_world = Some(pool_under_a_room);
        let Some(mut app) = catalog_app(test, &case) else {
            return;
        };
        declare_fluids(&app, &["water"]);
        app.apply_player_reflection_quality(quality);
        let exit = TestExit::default();
        // Over the pool, looking down past the ceiling and what is over it.
        app.session_boot_config = SessionBootConfig::with_start_pose(StartPose {
            position: Vec3::new(0.0, 2.0, 3.0),
            yaw: 0.0,
            pitch: -0.9,
        });
        app.enqueue_level_request(LevelRequest::Load(LevelSource::Catalog("level".into())));
        run_to_decision(&mut app, &exit, "the settle");
        assert!(held_answer(&app).settled());
        let set = held_set(&app);
        assert_eq!(
            block_phase(&app, set, POOL_ROOM as u32),
            BlockPhase::Installed
        );
        assert_eq!(
            block_phase(&app, set, ROOM_ABOVE as u32),
            expected,
            "{quality:?}"
        );
        app.cancel_active_level_load();
        retire_all(&mut app);
    }
}
