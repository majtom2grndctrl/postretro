//! The presented pose of a ready bundle against the install that commits it:
//! equal to the bit whichever step answers, spending and logging nothing, with
//! a mover at its spawn state blocking an arrival on both.
//! See: context/lib/boot_sequence.md §1 (Presented pose)

use glam::Quat;
use postretro_entities::ComponentValue;
use postretro_foundation::{CapsuleParams, Seat};
use postretro_level_format::blocking_volumes::BlockedBodies;
use postretro_physics::collision::test_volumes::volume_box;
use postretro_physics::movement::seam_arrival::LandmarkRelative;
use postretro_scripting_core::runtime::MenuCamera;
use postretro_sim::scripting::map_entity::MapEntity;
use postretro_sim::scripting::save_files::SeamPoseRecord;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_test_fixtures::script_ctx;
use super::seam_test_fixtures::*;
use super::spawn_pose_handoff_fixtures::{Relay, standing_on};
use super::spawn_pose_stand_in_fixtures::{ClientView, hint_pose};
use super::*;
use crate::level_load::{BundleLevel, LevelCollision, LevelEntry};
use crate::seam_crossing::SeamCrossing;
use crate::session::saves::ContinueSeamPose;
use crate::session::saves::test_fixtures::present_frontend;
use crate::spawn_pose::tests::posture::with_crouched_state;
use crate::startup::presented_pose::PresentedPose;
use crate::startup::session::SessionBootConfig;
use crate::startup::start_pose::StartPose;

const CLIENT: u64 = 41;

/// The bits a presented frame reads.
fn bits(pose: PresentedPose) -> [u32; 5] {
    let [x, y, z] = pose.position.to_array();
    [x, y, z, pose.yaw, pose.pitch].map(f32::to_bits)
}

/// The pose `world` presents as a ready bundle of `load`, resolved on two
/// frames.
#[track_caller]
fn bundle_pose(
    app: &App,
    load: &InFlightLevelLoad,
    world: &postretro_level_loader::LevelWorld,
) -> PresentedPose {
    let collision = LevelCollision::from_level(world).expect("fixture collision is valid");
    let entry = LevelEntry::of_level(world);
    let bundle = BundleLevel {
        world,
        collision: &collision,
        entry: &entry,
        load,
    };
    let pose = app.bundle_presented_pose(bundle);
    assert_eq!(
        bits(app.bundle_presented_pose(bundle)),
        bits(pose),
        "every held frame gets one answer"
    );
    pose
}

/// The camera, and the pose the frame presents, once `app` installed.
fn installed_pose(app: &App) -> PresentedPose {
    let (position, yaw, pitch) = camera_pose(app);
    PresentedPose {
        position,
        yaw,
        pitch,
    }
}

/// Resolve `world` as a bundle, commit it as `catalog_id`, and hold the two
/// poses to the bit. Returns the pose.
#[track_caller]
fn assert_bundle_matches_install(
    app: &mut App,
    catalog_id: &str,
    world: postretro_level_loader::LevelWorld,
) -> PresentedPose {
    let load = app
        .level_load
        .clone()
        .unwrap_or_else(|| load_entry(catalog_id));
    let settled = bundle_pose(app, &load, &world);
    install(app, catalog_id, world);
    let presented = installed_pose(app);
    assert_eq!(
        bits(settled),
        bits(presented),
        "{settled:?} / {presented:?}"
    );
    assert!(!presented.differs_from(settled));
    presented
}

#[track_caller]
fn assert_eye(pose: PresentedPose, eye: Vec3) {
    assert!(
        pose.position.distance(eye) < 1e-4,
        "{:?} is not at {eye:?}",
        pose.position
    );
}

/// Two starts, the first one turned: a pose that lost its angles shows.
fn turned_points() -> Vec<MapEntity> {
    let mut points = spawn_points(2);
    points[0].angles = Vec3::new(-0.15, 0.6, 0.0);
    points
}

fn arriving(app: &mut App, motion: LandmarkRelative) {
    let mut crossing = SeamCrossing::empty(DOOR);
    crossing.arrivals.insert(Seat(0), motion);
    app.seam_crossing = Some(crossing);
}

fn motion() -> LandmarkRelative {
    LandmarkRelative::at_rest(Vec3::new(1.0, 1.2, 1.0), 0.4, -0.2)
}

fn crouched_motion() -> LandmarkRelative {
    LandmarkRelative {
        crouched_capsule: Some(CapsuleParams {
            radius: 0.4,
            half_height: 0.3,
            eye_height: 0.15,
            spacing_radius: None,
        }),
        ..motion()
    }
}

fn destination(points: &[MapEntity]) -> postretro_level_loader::LevelWorld {
    seam_world(vec![destination_door()], points)
}

// --- Both sources, step by step ---------------------------------------------

#[test]
fn bundle_pose_matches_install_at_a_plain_start() {
    let points = turned_points();
    let mut app = seam_app();
    let pose = assert_bundle_matches_install(&mut app, SOURCE, seam_world(Vec::new(), &points));
    assert_eye(pose, player_eye(standing_on(&points, 0)));
    assert_eq!((pose.yaw, pose.pitch), (0.6, -0.15));
}

#[test]
fn bundle_pose_matches_install_at_a_checkpoint_set() {
    let mut points = turned_points();
    points[1]
        .key_values
        .insert("checkpoint".into(), "vault".into());
    let mut app = seam_app();
    let saves = &mut app.session.as_mut().unwrap().saves;
    saves.set_spawn_checkpoint(Some("vault".into()));
    let pose = assert_bundle_matches_install(&mut app, SOURCE, seam_world(Vec::new(), &points));
    assert_eye(pose, player_eye(standing_on(&points, 1)));
}

#[test]
fn bundle_pose_matches_install_on_a_level_with_no_start() {
    let mut app = seam_app();
    app.camera.yaw = 0.7;
    app.camera.pitch = -0.3;
    let world = seam_world(Vec::new(), &[]);
    let centre = world.spawn_position();
    let pose = assert_bundle_matches_install(&mut app, SOURCE, world);
    assert_eq!(pose.position, centre);
    assert_eq!((pose.yaw, pose.pitch), (0.7, -0.3), "the camera's facing");
}

#[test]
fn bundle_pose_matches_install_at_a_standing_seam_arrival() {
    let mut app = seam_app();
    arriving(&mut app, motion());
    let pose = assert_bundle_matches_install(&mut app, DESTINATION, destination(&turned_points()));
    assert_eye(pose, player_eye(destination_body(&motion())));
    assert!((pose.yaw - (0.4 + DESTINATION_YAW)).abs() < 1e-5);
}

#[test]
fn bundle_pose_matches_install_at_a_crouched_seam_arrival() {
    let mut app = seam_app();
    arriving(&mut app, crouched_motion());
    let pose = assert_bundle_matches_install(&mut app, DESTINATION, destination(&turned_points()));
    assert_eye(pose, destination_body(&motion()) + Vec3::Y * 0.15);
}

#[test]
fn bundle_pose_matches_install_at_continues_saved_pose() {
    let mut app = seam_app();
    let saved = ContinueSeamPose {
        catalog_id: DESTINATION.into(),
        seam: DOOR.into(),
        pose: SeamPoseRecord {
            offset: [1.0, 1.2, 1.0],
            view_yaw: 0.4,
            view_pitch: -0.2,
        },
    };
    let saves = &mut app.session.as_mut().unwrap().saves;
    saves.set_continue_seam_pose(Some(saved));
    let pose = assert_bundle_matches_install(&mut app, DESTINATION, destination(&turned_points()));
    assert_eye(pose, player_eye(destination_body(&motion())));
}

fn start_pose() -> StartPose {
    StartPose {
        position: Vec3::new(9.0, 3.0, -7.0),
        yaw: 1.1,
        pitch: 0.2,
    }
}

#[test]
fn bundle_pose_matches_install_at_the_start_pose() {
    let mut app = seam_app();
    app.session_boot_config = SessionBootConfig::with_start_pose(start_pose());
    let pose =
        assert_bundle_matches_install(&mut app, SOURCE, seam_world(Vec::new(), &turned_points()));
    assert_eye(pose, player_eye(start_pose().position));
    assert_eq!((pose.yaw, pose.pitch), (1.1, 0.2));
}

// A backdrop presents the menu's camera, and leaves the start pose for the
// level the player picks.
#[test]
fn bundle_pose_matches_install_under_the_menu_and_leaves_the_start_pose() {
    let mut app = seam_app();
    present_frontend(&mut app);
    let frontend = app.session.as_mut().unwrap().frontend.as_mut().unwrap();
    frontend.camera = MenuCamera {
        position: [40.0, 12.0, -30.0],
        yaw: 2.0,
        pitch: 0.35,
    };
    app.session_boot_config = SessionBootConfig::with_start_pose(start_pose());
    let pose =
        assert_bundle_matches_install(&mut app, SOURCE, seam_world(Vec::new(), &turned_points()));
    assert_eq!(pose.position, Vec3::new(40.0, 12.0, -30.0));
    assert_eq!((pose.yaw, pose.pitch), (2.0, 0.35));
    assert_eq!(app.session_boot_config.start_pose(), Some(start_pose()));
}

/// [`seam_app`] whose `player` class spawns crouched.
fn crouched_class_app() -> App {
    let app = seam_app();
    let mut classes = descriptors();
    with_crouched_state(&mut classes[0], "down");
    script_ctx(&app)
        .data_registry
        .borrow_mut()
        .replace_entity_types(classes);
    app
}

// A class whose initial life state crouches spawns feet-held and low, so its
// eye is neither its standing capsule's nor its standing centre's.
#[test]
fn bundle_pose_matches_install_for_a_class_that_spawns_crouched() {
    let points = turned_points();
    let mut app = crouched_class_app();
    let pose = assert_bundle_matches_install(&mut app, SOURCE, seam_world(Vec::new(), &points));
    let standing = standing_on(&points, 0);
    assert_eye(pose, standing + Vec3::Y * (0.4 - 0.8 + 0.2));
}

/// The bundle's pose and the camera a client's install of it leaves.
#[track_caller]
fn assert_client_bundle_matches_install(view: &mut ClientView) -> PresentedPose {
    view.hold();
    let settled = view.held_pose();
    assert_eq!(bits(view.held_pose()), bits(settled));
    view.commit_edge();
    assert_eq!(bits(settled), bits(view.camera()));
    settled
}

#[test]
fn bundle_pose_matches_install_on_a_client_with_a_hint_and_keeps_it_unspent() {
    let points = spawn_points(3);
    let mut relay = Relay::admitted(&[CLIENT]);
    relay.install(points.clone());
    let hint = relay.await_hint(CLIENT);
    let mut view = ClientView::new(points);
    view.follow(&mut relay, CLIENT);
    let settled = assert_client_bundle_matches_install(&mut view);
    assert_eq!(bits(settled), bits(hint_pose(&hint)));
}

// P91: with no hint the pose is the stand-in an install takes today, the first
// start's standing position with no eye height.
#[test]
fn bundle_pose_matches_install_on_a_client_without_a_hint() {
    let points = turned_points();
    let mut view = ClientView::new(points.clone());
    let settled = assert_client_bundle_matches_install(&mut view);
    assert_eye(settled, standing_on(&points, 0));
    assert_eq!((settled.yaw, settled.pitch), (0.6, -0.15));
}

// --- Beside a running level --------------------------------------------------

// The running level's own unload clears its camera and its crossing before the
// commit, so neither reaches the pose of a bundle held beside it; the camera,
// and the pawn it follows, stay where the running level has them.
#[test]
fn bundle_pose_beside_a_running_level_reads_and_moves_nothing_of_it() {
    let mut app = seam_app();
    install(
        &mut app,
        SOURCE,
        seam_world(vec![source_door()], &turned_points()),
    );
    app.camera.yaw = 0.9;
    let host = local_pawn(&app);
    let (before, body) = (installed_pose(&app), transform(&app, host));

    let world = destination(&[]);
    let centre = world.spawn_position();
    arriving(&mut app, motion());
    let pose = bundle_pose(&app, &load_entry(DESTINATION), &world);
    assert_eq!(pose.position, centre);
    assert_eq!((pose.yaw, pose.pitch), (0.0, 0.0));
    assert_eq!(bits(installed_pose(&app)), bits(before));
    assert_eq!(transform(&app, host), body);
}

// --- Movers at their spawn state ----------------------------------------------

/// Out of the arrival's way: 20 m up.
fn clear_of(point: Vec3) -> Vec3 {
    point + Vec3::Y * 20.0
}

// A door closed at its spawn state on the arrival blocks it on both sources:
// the start on each, one warning, and that from the commit alone.
#[test]
fn a_door_closed_at_spawn_state_blocks_the_arrival_on_both_sources_and_warns_once() {
    let points = turned_points();
    let mut app = seam_app();
    arriving(&mut app, motion());
    let at = destination_body(&motion());
    let world = door_from(destination(&points), at, clear_of(at));
    let capture = LogCapture::start();
    let load = load_entry(DESTINATION);
    bundle_pose(&app, &load, &world);
    capture.assert_nothing_above(log::Level::Error);
    capture.assert_not_logged(log::Level::Warn, "");
    assert!(app.seam_crossing().is_some(), "the arrival is unspent");

    let pose = assert_bundle_matches_install(&mut app, DESTINATION, world);
    assert_eye(pose, player_eye(standing_on(&points, 0)));
    capture.assert_logged_once(log::Level::Warn, "seam `door` arrival blocked");
    assert!(app.seam_crossing().is_none(), "the commit spent it");
}

#[test]
fn a_door_open_at_spawn_state_does_not_block_the_arrival() {
    let mut app = seam_app();
    arriving(&mut app, motion());
    let at = destination_body(&motion());
    let world = door_from(destination(&turned_points()), clear_of(at), at);
    let pose = assert_bundle_matches_install(&mut app, DESTINATION, world);
    assert_eye(pose, player_eye(at));
}

// A blocking volume on the arrival is part of the bundle's collision, so both
// sources keep the start where it stops players and take the arrival where it
// stops only NPCs.
#[test]
fn a_blocking_volume_on_the_arrival_counts_on_both_sources_only_where_it_stops_players() {
    for (blocks, stops) in [
        (BlockedBodies::EVERYONE, true),
        (BlockedBodies::PLAYERS, true),
        (BlockedBodies::NPCS, false),
    ] {
        let points = turned_points();
        let mut app = seam_app();
        arriving(&mut app, motion());
        let at = destination_body(&motion());
        let mut world = destination(&points);
        world.blocking_volumes = vec![volume_box(blocks, at - Vec3::ONE, at + Vec3::ONE)];
        let capture = LogCapture::start();
        let pose = assert_bundle_matches_install(&mut app, DESTINATION, world);
        if stops {
            assert_eye(pose, player_eye(standing_on(&points, 0)));
            capture.assert_logged_once(log::Level::Warn, "seam `door` arrival blocked");
        } else {
            assert_eye(pose, player_eye(at));
            capture.assert_not_logged(log::Level::Warn, "arrival blocked");
        }
    }
}

// P15's mirror case: the door that blocked at spawn state has opened since, so
// the installed level now answers another pose than the bundle settled, and
// the comparison says so.
#[test]
fn a_door_opened_since_makes_the_installed_pose_differ_from_the_settled_one() {
    let mut app = seam_app();
    arriving(&mut app, motion());
    let at = destination_body(&motion());
    let world = door_from(destination(&turned_points()), at, clear_of(at));
    let settled = assert_bundle_matches_install(&mut app, DESTINATION, world);

    let ctx = script_ctx(&app);
    {
        let mut registry = ctx.registry.borrow_mut();
        let door = crate::runtime_movers::mover_entity(&registry, 7).expect("the door");
        let ComponentValue::KinematicMover(mut mover) = registry
            .iter_with_kind(postretro_entities::ComponentKind::KinematicMover)
            .find_map(|(id, value)| (id == door).then(|| value.clone()))
            .expect("the door moves")
        else {
            panic!("a mover component");
        };
        mover.started = true;
        registry.set_component(door, mover).unwrap();
        for _ in 0..10 {
            crate::kinematic_mover::run_kinematic_mover_tick(
                &mut registry,
                &mut app.kinematic_mover_tick_states,
                0.05,
            );
        }
    }
    arriving(&mut app, motion());
    let first_spawn = app.install_level_seams(None);
    app.install_level_camera_pose(first_spawn);
    let moved = installed_pose(&app);
    assert_eye(moved, player_eye(at));
    assert!(moved.differs_from(settled));
}

// --- Peek, never spend ---------------------------------------------------------

// Resolving twice, then committing: the start pose, Continue's pose and the
// crossing survive both resolutions, and the commit spends each.
#[test]
fn resolving_a_bundle_leaves_every_one_shot_for_the_commit() {
    let mut app = seam_app();
    app.session_boot_config = SessionBootConfig::with_start_pose(start_pose());
    let saved = ContinueSeamPose {
        catalog_id: DESTINATION.into(),
        seam: DOOR.into(),
        pose: SeamPoseRecord {
            offset: [1.0, 1.2, 1.0],
            view_yaw: 0.4,
            view_pitch: -0.2,
        },
    };
    let saves = &mut app.session.as_mut().unwrap().saves;
    saves.set_continue_seam_pose(Some(saved.clone()));
    arriving(&mut app, motion());
    let world = destination(&turned_points());
    bundle_pose(&app, &load_entry(DESTINATION), &world);

    let continue_pose = |app: &App| {
        let saves = &app.session.as_ref().unwrap().saves;
        saves.continue_seam_pose(Some(DESTINATION)).cloned()
    };
    assert_eq!(app.session_boot_config.start_pose(), Some(start_pose()));
    assert_eq!(continue_pose(&app), Some(saved));
    assert!(app.seam_crossing().is_some());

    install(&mut app, DESTINATION, world);
    assert_eq!(app.session_boot_config.start_pose(), None);
    assert_eq!(continue_pose(&app), None);
    assert!(app.seam_crossing().is_none());
}

// --- The comparison --------------------------------------------------------------

// Exact, in each of the three things a settled view covers.
#[test]
fn poses_differ_by_any_change_of_position_yaw_or_pitch() {
    let pose = PresentedPose {
        position: Vec3::new(1.0, 2.0, 3.0),
        yaw: 0.5,
        pitch: -0.25,
    };
    let next = |value: f32| f32::from_bits(value.to_bits() + 1);
    let moved = PresentedPose {
        position: Vec3::new(1.0, next(2.0), 3.0),
        ..pose
    };
    let turned = PresentedPose {
        yaw: next(0.5),
        ..pose
    };
    let tilted = PresentedPose {
        pitch: next(-0.25),
        ..pose
    };
    assert!(!pose.differs_from(pose));
    for other in [moved, turned, tilted] {
        assert!(other.differs_from(pose), "{other:?}");
    }
}

/// The offset from the destination door that lands on `body`.
pub(super) fn motion_onto(body: Vec3) -> LandmarkRelative {
    let offset = Quat::from_rotation_y(-DESTINATION_YAW) * (body - DESTINATION_LANDMARK);
    LandmarkRelative::at_rest(offset, 0.3, 0.15)
}
