//! What a guest's eye does to the pools of a level and of the next: a real
//! connection's pawn, in a level that streams on a real renderer.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use crate::startup::commit_edge::LevelEntry;
use postretro_entities::EntityId;

use super::level::middle_of;
use super::*;
use crate::startup::lifecycle::lifecycle_test_fixtures::test_app;
use crate::startup::lifecycle::seam_test_fixtures::place_client;
use crate::startup::lifecycle::spawn_pose_handoff_fixtures::{Relay, descriptors, player_spawn};

const GUEST: u64 = 41;

/// Where a body's eye is in `cell` of the row.
fn in_cell(cell: u32) -> Vec3 {
    Vec3::new(middle_of(cell), 0.0, 0.5)
}

/// The walk hosts its level from here on, and a guest plays there, in
/// [`OUTSIDE`]: their pawn.
fn guest_of(walk: &mut Walk) -> EntityId {
    let app = std::mem::replace(&mut walk.pair.app, test_app());
    script_ctx(&app).data_registry.borrow_mut().entities = descriptors();
    let mut relay = Relay::host_on(app);
    let app = &mut relay.app;
    app.host_spawn_points = vec![player_spawn(in_cell(OUTSIDE), 0.0, 0.0)];
    let level = app.level.as_ref().unwrap();
    let digest = crate::runtime_movers::level_content_digest(&level.kinematic_geometry, level);
    app.name_installing_level(digest, LevelEntry::LoadingScreen);
    app.publish_net_reveal();
    relay.level_digest = digest;
    relay.admit(&[GUEST]);
    relay.reveal(GUEST);
    let pawn = relay.await_pawn(GUEST);
    walk.pair.app = relay.app;
    stand(walk, pawn, OUTSIDE);
    pawn
}

fn stand(walk: &mut Walk, pawn: EntityId, cell: u32) {
    place_client(&mut walk.pair.app, pawn, in_cell(cell));
}

#[test]
fn a_guests_eye_loads_the_next_level_and_its_pools_wait_for_the_hosts() {
    let test = "a_guests_eye_loads_the_next_level_and_its_pools_wait_for_the_hosts";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let target = least_target(&mut walk, &entered);
    walk.regrow_alone();
    let capture = LogCapture::start();
    walk.look_from(OUTSIDE);
    walk.until("what the eye needs", Walk::resident);
    walk.pair.play_toward(&entered);
    let guest = guest_of(&mut walk);
    walk.set_target(target);
    walk.frames(10);
    assert!(!walk.pair.loading(), "no eye is near a seam");

    stand(&mut walk, guest, REGION);
    walk.until_beside_waits_for_its_pools();
    assert_eq!(walk.pair.app.seam_transition.prefetch().unwrap().0, 0);
    walk.assert_waits_beside_the_whole_map(sizes);
    walk.look_from(REGION);
    walk.assert_enters_at_window_size(sizes);
    assert_eq!(warnings(&capture), NONE);
}

#[test]
fn beside_a_guests_eye_the_running_level_stays_whole_until_the_hosts_comes_near() {
    let test = "beside_a_guests_eye_the_running_level_stays_whole_until_the_hosts_comes_near";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, OUTSIDE) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    walk.until("what the eye needs", Walk::resident);
    walk.pair.play_toward(&entered);
    let guest = guest_of(&mut walk);
    stand(&mut walk, guest, REGION);
    walk.until("the held level", |walk| held(&walk.pair.app));
    walk.frames(LONG_WAIT);
    assert_eq!(walk.sizes_now(), sizes.whole, "there is room for both");

    walk.look_from(REGION);
    walk.until("the window's size", |walk| walk.sizes_now() == sizes.window);
    let load = walk.pair.app.seam_transition.prefetch();
    walk.look_from(OUTSIDE);
    walk.until("the whole map's size again", |walk| {
        walk.sizes_now() == sizes.whole
    });
    assert_eq!(walk.pair.app.seam_transition.prefetch(), load, "kept");

    stand(&mut walk, guest, OUTSIDE);
    walk.until("the level beside gone", |walk| !walk.pair.loading());
}
