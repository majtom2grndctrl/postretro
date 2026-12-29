//! Joiners' spawns reserved over a ready bundle, before its commit: the starts
//! and arrivals the commit's own resolution then keeps, and a door at its
//! spawn state in a remote seat's hint.
//! See: context/lib/networking.md §Slot lifecycle

use std::collections::BTreeMap;

use postretro_foundation::Seat;
use postretro_net::wire::SpawnPoseHint;
use postretro_physics::movement::seam_arrival::LandmarkRelative;
use postretro_sim::scripting::map_entity::MapEntity;
use postretro_test_log_capture::LogCapture;

use super::bundle_pose_tests::motion_onto;
use super::lifecycle_test_fixtures::{descriptor, script_ctx};
use super::seam_test_fixtures::*;
use super::spawn_pose_handoff_fixtures::{Relay, hint_pose_of, pose, standing_on};
use super::*;
use crate::level_load::{BundleLevel, EntryPoints, LevelCollision};
use crate::seam_crossing::SeamCrossing;
use crate::spawn_pose::ResolvedSpawn;

const CROSSER: u64 = 41;
const OTHER: u64 = 42;
const BLOCKED: &str = "seam `door` arrival blocked";

fn motion() -> LandmarkRelative {
    LandmarkRelative::at_rest(Vec3::new(1.0, 1.2, -0.5), 0.3, 0.15)
}

/// A host with both clients admitted whose unload harvested `arrivals`.
fn crossed(arrivals: &[(u64, LandmarkRelative)], host: Option<LandmarkRelative>) -> Relay {
    let mut relay = Relay::admitted(&[CROSSER, OTHER]);
    let mut crossing = SeamCrossing::empty(DOOR);
    for (client, motion) in arrivals {
        let seat = relay.seat(*client).unwrap();
        crossing.arrivals.insert(seat, motion.clone());
    }
    if let Some(motion) = host {
        crossing.arrivals.insert(Seat(0), motion);
    }
    relay.app.seam_crossing = Some(crossing);
    relay
}

/// What reserving over `world` names each client, whatever seats they drew.
fn reserve(
    relay: &mut Relay,
    world: &postretro_level_loader::LevelWorld,
) -> BTreeMap<u64, ResolvedSpawn> {
    let collision = LevelCollision::from_level(world).unwrap();
    let entry = EntryPoints::of_level(world, &collision.spawn_state);
    let load = load_entry(DESTINATION);
    let reserved = relay.app.reserve_bundle_spawn_poses(BundleLevel {
        world,
        collision: &collision,
        entry: &entry,
        load: &load,
    });
    let client_of = |seat| {
        [CROSSER, OTHER]
            .into_iter()
            .find(|client| relay.seat(*client) == Some(seat))
            .expect("only client seats are reserved")
    };
    reserved
        .into_iter()
        .map(|(seat, spawn)| (client_of(seat), spawn))
        .collect()
}

fn commit(relay: &mut Relay, world: postretro_level_loader::LevelWorld, points: &[MapEntity]) {
    relay
        .install_seam_level(DESTINATION, world, points.to_vec())
        .expect("the host spawns");
}

/// The pose a hint names, as the reservation holds it.
#[track_caller]
fn assert_hint_is(hint: &SpawnPoseHint, reserved: &ResolvedSpawn) {
    let named = reserved.pose();
    assert_eq!(
        pose(hint),
        (named.eye.to_array(), named.yaw, named.pitch),
        "the commit hints the reserved pose"
    );
}

#[track_caller]
fn assert_hint_at_start(hint: &SpawnPoseHint, points: &[MapEntity], start: usize) {
    let (eye, yaw, pitch) = hint_pose_of(points, start);
    let (hinted, hinted_yaw, hinted_pitch) = pose(hint);
    assert!(Vec3::from_array(hinted).distance(Vec3::from_array(eye)) < 1e-4);
    assert_eq!((hinted_yaw, hinted_pitch), (yaw, pitch));
}

// The crosser's arrival and the other seat's start are named before the commit
// and kept by it. The host's own start, held for a pawn that has not spawned,
// goes to neither, and the arrival is still offered for the seat's one spawn.
#[test]
fn reserved_spawns_are_the_ones_the_commit_hints() {
    let points = spawn_points(3);
    let world = seam_world(vec![destination_door()], &points);
    let mut relay = crossed(&[(CROSSER, motion())], None);
    let reserved = reserve(&mut relay, &world);
    assert_eq!(reserved.len(), 2);
    assert_eq!(relay.placement(CROSSER), None, "an arrival holds no start");
    assert_eq!(relay.placement(OTHER), Some(1), "the host's start is held");
    assert!(relay.app.seam_crossing().is_some(), "nothing is spent");

    commit(&mut relay, world, &points);
    assert_hint_is(&relay.await_hint(CROSSER), &reserved[&CROSSER]);
    assert_hint_is(&relay.await_hint(OTHER), &reserved[&OTHER]);
    assert_eq!(relay.placement(OTHER), Some(1));
    let hint = relay.await_hint(CROSSER);
    assert!(
        Vec3::from_array(hint.eye).distance(player_eye(destination_body(&motion()))) < 1e-4,
        "the arrival eye"
    );
}

// A host arriving through the seam holds no start, so the first is a joiner's;
// one reserved for a joiner whose arrival the host's body blocks stays its
// start at the commit, whose own test is the only one that warns.
#[test]
fn a_host_arrival_frees_its_start_and_blocks_an_arrival_onto_it_with_one_warning() {
    let points = spawn_points(3);
    let world = seam_world(vec![destination_door()], &points);
    let capture = LogCapture::start();
    let mut relay = crossed(&[(CROSSER, motion())], Some(motion()));
    let reserved = reserve(&mut relay, &world);
    capture.assert_not_logged(log::Level::Warn, BLOCKED);
    let starts = [CROSSER, OTHER].map(|client| relay.placement(client).unwrap());
    assert!(starts.contains(&0), "the start the host left: {starts:?}");

    commit(&mut relay, world, &points);
    let hint = relay.await_hint(CROSSER);
    assert_hint_is(&hint, &reserved[&CROSSER]);
    assert_hint_at_start(&hint, &points, starts[0]);
    capture.assert_logged_once(log::Level::Warn, BLOCKED);
}

// P15: a door closed at spawn state on a remote seat's arrival sends that seat
// to a start, reserved and hinted alike.
#[test]
fn a_door_closed_at_spawn_state_sends_a_joiner_to_its_start_in_its_hint() {
    let points = spawn_points(3);
    let at = destination_body(&motion());
    let world = door_from(
        seam_world(vec![destination_door()], &points),
        at,
        at + Vec3::Y * 20.0,
    );
    let mut relay = crossed(&[(CROSSER, motion())], None);
    let reserved = reserve(&mut relay, &world);
    commit(&mut relay, world, &points);
    let hint = relay.await_hint(CROSSER);
    assert_hint_is(&hint, &reserved[&CROSSER]);
    let start = relay.placement(CROSSER).expect("a start of its own");
    assert_hint_at_start(&hint, &points, start);
}

#[test]
fn a_door_open_at_spawn_state_leaves_a_joiners_arrival_in_its_hint() {
    let points = spawn_points(3);
    let at = destination_body(&motion());
    let world = door_from(
        seam_world(vec![destination_door()], &points),
        at + Vec3::Y * 20.0,
        at,
    );
    let mut relay = crossed(&[(CROSSER, motion())], None);
    commit(&mut relay, world, &points);
    let hint = relay.await_hint(CROSSER);
    assert!(Vec3::from_array(hint.eye).distance(player_eye(at)) < 1e-4);
}

// The first player blocks where its pawn will stand: an arrival onto the host's
// start takes another, unless the host arrives elsewhere.
#[test]
fn an_arrival_onto_the_hosts_start_is_reserved_a_start_of_its_own() {
    let mut points = spawn_points(3);
    // Clear of the level's own geometry.
    points.swap(0, 2);
    let world = seam_world(vec![destination_door()], &points);
    let onto_start = || motion_onto(standing_on(&points, 0));
    let mut relay = crossed(&[(CROSSER, onto_start())], None);
    let reserved = reserve(&mut relay, &world);
    let ResolvedSpawn::Placement { map_index, .. } = reserved[&CROSSER] else {
        panic!("the host's pawn blocks the arrival");
    };
    assert_ne!(map_index, 0, "the host stands there");

    let mut relay = crossed(&[(CROSSER, onto_start())], Some(motion()));
    let reserved = reserve(&mut relay, &world);
    assert!(
        matches!(reserved[&CROSSER], ResolvedSpawn::Unbacked(_)),
        "{:?}",
        reserved[&CROSSER]
    );
}

// A first player whose class has no `movement` blocks no body, but its start is
// taken all the same: the commit binds it, and so does the reservation.
#[test]
fn a_host_with_no_movement_class_still_holds_its_start() {
    let mut points = spawn_points(3);
    for point in &mut points {
        let class = ("entity_class".to_string(), "bodiless".to_string());
        point.key_values.extend([class]);
    }
    let world = seam_world(vec![], &points);
    let mut relay = crossed(&[], None);
    let ctx = script_ctx(&relay.app);
    let class = descriptor("bodiless");
    assert!(class.movement.is_none());
    ctx.data_registry.borrow_mut().entities.push(class);
    let reserved = reserve(&mut relay, &world);
    let starts = |relay: &Relay| [CROSSER, OTHER].map(|client| relay.placement(client).unwrap());
    let mut held = starts(&relay);
    held.sort_unstable();
    assert_eq!(held, [1, 2]);

    let held = starts(&relay);
    commit(&mut relay, world, &points);
    assert_eq!(starts(&relay), held, "the commit keeps both");
    assert_hint_is(&relay.await_hint(OTHER), &reserved[&OTHER]);
}

// Beside a running level the seats' starts are that level's: nothing is
// reserved, and its assignments stand.
#[test]
fn nothing_is_reserved_beside_a_running_level() {
    let points = spawn_points(3);
    let mut relay = crossed(&[], None);
    commit(
        &mut relay,
        seam_world(vec![destination_door()], &points),
        &points,
    );
    let held = relay.placement(OTHER);
    assert!(held.is_some());
    let next = seam_world(vec![destination_door()], &spawn_points(1));
    assert!(reserve(&mut relay, &next).is_empty());
    assert_eq!(relay.placement(OTHER), held);
}

// With the host on the only start, both joiners share it; the commit keeps
// that and warns no seat a second time.
#[test]
fn joiners_sharing_the_only_start_are_reserved_and_warned_once_each() {
    let points = spawn_points(1);
    let world = seam_world(vec![destination_door()], &points);
    let capture = LogCapture::start();
    let mut relay = crossed(&[], None);
    let reserved = reserve(&mut relay, &world);
    commit(&mut relay, world, &points);
    for client in [CROSSER, OTHER] {
        let hint = relay.await_hint(client);
        assert_hint_is(&hint, &reserved[&client]);
        assert_hint_at_start(&hint, &points, 0);
    }
    let warnings = capture
        .records()
        .iter()
        .filter(|record| record.message.contains("every player_spawn placement"))
        .count();
    assert_eq!(warnings, 2);
}
