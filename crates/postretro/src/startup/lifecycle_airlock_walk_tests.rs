//! The airlock pair walked as a player walks it: from one room, through the
//! chamber, into the next map's room; a stop there until the door has shut; then
//! back in through it, and home. Real maps, doors, triggers, sight and streaming;
//! a frame for every tick, drawn offscreen.
//!
//! On demand, with both maps baked (`content/dev/maps/airlock-seam.README.md`):
//!
//! ```text
//! POSTRETRO_REQUIRE_GPU=1 cargo test -p postretro-engine --bin postretro-engine \
//!   a_player_walks_through_the_airlock_and_back -- --ignored --nocapture --test-threads=1
//! ```
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::f32::consts::PI;

use postretro_entities::{ComponentKind, ComponentValue};
use postretro_test_log_capture::LogCapture;
use winit::keyboard::KeyCode;

use super::*;
use crate::session::role_state::{RoleBoundState, SessionRole, apply_role};
use crate::trigger_system::TriggerSystem;

const MAPS: [&str; 2] = ["airlock-seam-a", "airlock-seam-b"];
/// A minute of ticks: a crossing takes a few seconds of them.
const MOST_FRAMES: usize = 3600;
/// Out in the room, in metres from the block's middle: past the reach of the
/// door's trigger, which would keep it open.
const IN_THE_ROOM: f32 = 10.5;
/// A door shuts by itself within this many ticks.
const DOOR_SHUTS_WITHIN: usize = 600;
/// More than a player walks in a tick, in metres.
const ONE_STEP: f32 = 0.3;

/// One frame as play runs it, but for its window.
fn play_frame(rig: &mut Rig, first: bool) {
    let app = &mut rig.app;
    let mut frame = OffscreenFrame::next_tick(app);
    assert_eq!(app.boot_state, BootState::Running, "no loading screen");
    app.dispatch_prefetch_target();
    app.poll_beside_level_load(&rig.exit);
    if first {
        frame.follow_commit(app);
    }
    frame.play(app, &rig.exit);
    let _ = frame.size_pools(app);
    app.settle_held_prefetch();
    frame.prepare(app);
    frame.draw(app, DrawInstead::default());
    let renderer = app.renderer.as_mut().unwrap();
    renderer.take_timed_frame_passes().expect("pass times");
    let _ = frame.close(app);
    assert!(app.level_requests.is_empty(), "no loading screen asked for");
}

fn body(app: &App) -> Vec3 {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let pawn = registry.local_player_movement_pawn().expect("a player");
    registry.get_component::<Transform>(pawn).unwrap().position
}

fn hold_forward(app: &mut App, down: bool) {
    let input = &mut app.session.as_mut().unwrap().input_system;
    input.handle_keyboard_event(KeyCode::KeyW, down);
}

/// Every door of the running level is shut, and at rest until told to open.
fn doors_shut(app: &App) -> bool {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let mut movers = registry.iter_with_kind(ComponentKind::KinematicMover);
    movers.all(|(_, value)| match value {
        ComponentValue::KinematicMover(door) => !door.started && door.segment_index == 0,
        _ => true,
    })
}

/// The session plays alone, as a real one does: its player has a seat, and doors
/// shut behind them.
fn play_alone(app: &mut App) {
    let ctx = script_ctx(app);
    let session = app.session.as_mut().unwrap();
    let alone = RoleBoundState::derive(SessionRole::SinglePlayer, None);
    let mut registry = ctx.registry.borrow_mut();
    apply_role(
        &mut session.scripting,
        &mut session.seat_table,
        &mut registry,
        &alone,
    );
    let timers = session.scripting.auto_close_timers.clone();
    session.trigger_system = TriggerSystem::with_mover_auto_close_timers(timers);
}

/// Every line a crossing told, as they came.
fn told(log: &LogCapture) -> Vec<String> {
    let lines = log.records().into_iter().map(|record| record.message);
    lines
        .filter(|line| line.contains("seam") || line.contains("[Swap]"))
        .collect()
}

#[test]
#[ignore = "the airlock pair baked, and a GPU"]
fn a_player_walks_through_the_airlock_and_back() {
    let test = "a_player_walks_through_the_airlock_and_back";
    let [Some(_), Some(_)] = MAPS.map(dev_map) else {
        return;
    };
    let Some(mut rig) = Rig::new(test) else {
        return;
    };
    let maps = MAPS.map(|map| catalog_map(map, &format!("maps/{map}.prl"), map, &[]));
    let ctx = script_ctx(&rig.app);
    ctx.data_registry.borrow_mut().replace_maps(maps.into());
    play_alone(&mut rig.app);
    let log = LogCapture::start();
    let first = LevelSource::Catalog(MAPS[0].into());
    rig.app.enqueue_level_request(LevelRequest::Load(first));
    run_to_commit(&mut rig.app, &rig.exit, MAPS[0]);
    // At the way in, facing the door.
    let place = parse_start_pose("0,0.81,9.75,0,0").unwrap();
    rig.stand_body_at(place);
    let pose = rig.stand.take().unwrap();
    stand_at(&mut rig.app, pose);
    play_frame(&mut rig, true);
    for _ in 0..60 {
        play_frame(&mut rig, false);
    }

    let mut printed = 0;
    // A's room is on +z, B's on -z: ahead at yaw 0, and behind.
    for (from, to, yaw, ahead) in [(0, 1, 0.0, -1.0), (1, 0, PI, 1.0)] {
        assert_eq!(rig.app.running_level_identity(), MAPS[from]);
        rig.app.camera.yaw = yaw;
        assert!(doors_shut(&rig.app), "the way in is shut");
        hold_forward(&mut rig.app, true);
        let mut crossed = None;
        for frame in 0..MOST_FRAMES {
            let left_at = body(&rig.app);
            play_frame(&mut rig, false);
            let runs = rig.app.running_level_identity();
            if runs == MAPS[to] && crossed.is_none() {
                let at = body(&rig.app);
                println!("{test}: in {runs} on frame {frame}, at {at}");
                // Both maps measure from the origin, so they stay where they are.
                assert!(at.distance(left_at) < ONE_STEP, "from {left_at} to {at}");
                crossed = Some(frame);
            }
            if body(&rig.app).z * ahead > IN_THE_ROOM {
                break;
            }
        }
        for line in told(&log).split_off(printed) {
            println!("  {line}");
            printed += 1;
        }
        assert!(crossed.is_some(), "still at {}", body(&rig.app));
        let at = body(&rig.app).z * ahead;
        assert!(at > IN_THE_ROOM, "it stopped at {at}");
        assert!(!doors_shut(&rig.app), "it opened");
        hold_forward(&mut rig.app, false);
        let shut = (0..DOOR_SHUTS_WITHIN).find(|_| {
            play_frame(&mut rig, false);
            doors_shut(&rig.app)
        });
        println!("{test}: the door shut after {shut:?} frames");
        assert!(shut.is_some(), "the door never shut");
        for _ in 0..60 {
            play_frame(&mut rig, false);
        }
    }
    let warned: Vec<_> = told(&log)
        .into_iter()
        .filter(|line| line.contains("loading screen") || line.contains("refused"))
        .collect();
    assert_eq!(warned, [""; 0]);
}
