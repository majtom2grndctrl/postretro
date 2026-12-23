// Co-op parity on ramps through the loopback harness: a predicted pawn crossing feet, crests and changes of face, replayed from every acked baseline.
// See: context/lib/networking.md · context/lib/movement.md §2

#![cfg(test)]

use glam::Vec3;
use postretro_foundation::MovementStateKind;

use super::predict_reconcile_harness_test_fixtures::{
    LoopbackHarness, NO_CORRECTION_M, forward_command, idle_command, light_link,
};
use crate::collision::CollisionWorld;
use crate::sim::SimCommand;

/// Heights by distance along -Z, the way `forward_command` runs: a foot, a
/// change of face, a crest, a foot met downhill, then flat ground.
const COURSE: [(f32, f32); 6] = [
    (-40.0, 0.0),
    (4.0, 0.0),
    (12.0, 3.0),
    (18.0, 7.5),
    (24.0, 7.5),
    (34.0, 2.0),
];

/// Where the course changes face, by distance along it.
const CREASES: [f32; 4] = [4.0, 12.0, 18.0, 24.0];

fn course_world() -> CollisionWorld {
    let mut points = Vec::new();
    let mut triangles = Vec::new();
    let end = [(34.0, 2.0), (500.0, 2.0)];
    for pair in COURSE.windows(2).chain(end.windows(2)) {
        let [(d0, y0), (d1, y1)] = [pair[0], pair[1]];
        let base = points.len() as u32;
        points.extend([
            Vec3::new(-100.0, y0, -d0),
            Vec3::new(100.0, y0, -d0),
            Vec3::new(100.0, y1, -d1),
            Vec3::new(-100.0, y1, -d1),
        ]);
        triangles.push([base, base + 1, base + 2]);
        triangles.push([base, base + 2, base + 3]);
    }
    CollisionWorld::from_triangles_for_test(points, triangles)
}

/// Run the course until past its last crease under `command_at`, given the tick,
/// and assert client and host never disagree. Returns the states predicted.
fn cross(name: &str, command_at: impl Fn(u32) -> SimCommand) -> Vec<MovementStateKind> {
    let mut h = LoopbackHarness::new(light_link());
    h.world = course_world();
    h.step_until_predicting(&idle_command());
    let mut worst = 0.0_f32;
    let mut corrections = 0;
    // Where the client stood after each tick it sent, to place replay windows.
    let mut track: Vec<(u32, f32)> = Vec::new();
    let mut spanned = [false; CREASES.len()];
    let mut states = Vec::new();
    for tick in 0..900 {
        h.step(&command_at(tick));
        for correction in h.latest_local_corrections.iter().copied() {
            worst = worst.max(correction);
            corrections += 1;
        }
        let sent = h.last_sent_client_tick.expect("sent this step");
        let along = -h.client_position().expect("the client is armed").z;
        track.push((sent, along));
        for (acked, last) in &h.latest_reconcile_windows {
            let at = |tick: Option<u32>| {
                track
                    .iter()
                    .find(|(sent, _)| Some(*sent) == tick)
                    .map(|(_, along)| *along)
            };
            if let (Some(from), Some(to)) = (at(*acked), at(*last)) {
                for (seen, crease) in spanned.iter_mut().zip(CREASES) {
                    *seen |= from < crease && crease < to;
                }
            }
        }
        let pawn = h.client_pawn.expect("armed");
        let state = h
            .client_registry
            .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
            .expect("client pawn movement")
            .movement_state
            .kind();
        if states.last() != Some(&state) {
            states.push(state);
        }
        if along > 38.0 {
            break;
        }
    }
    let along = track.last().expect("the run steps").1;
    assert!(
        along > 38.0,
        "{name}: the client crossed the course, at {along}"
    );
    assert_eq!(
        spanned,
        [true; CREASES.len()],
        "{name}: a replay spans every change of face"
    );
    assert!(corrections >= 20, "{name}: {corrections} reconciles ran");
    assert!(
        worst <= NO_CORRECTION_M,
        "{name}: every correction must be at most {NO_CORRECTION_M} m; worst {worst}"
    );
    states
}

fn command(edit: impl FnOnce(&mut crate::movement::MovementInput)) -> SimCommand {
    let mut command = forward_command(false);
    edit(&mut command.movement);
    command
}

#[test]
fn a_client_walking_running_or_crouching_over_ramps_is_never_corrected() {
    cross("walk", |_| command(|_| {}));
    cross("run", |_| command(|input| input.running = true));
    let states = cross("crouch", |_| command(|input| input.crouch_intent = true));
    assert!(states.contains(&MovementStateKind::Crouch), "{states:?}");
}

#[test]
fn a_client_jumping_dashing_or_sliding_over_ramps_is_never_corrected() {
    cross("jump", |tick| {
        command(|input| {
            input.running = true;
            input.jump_pressed = tick % 25 == 0;
        })
    });
    let states = cross("dash", |tick| {
        command(|input| input.dash_pressed = tick % 20 == 0)
    });
    assert!(states.contains(&MovementStateKind::Dash), "{states:?}");
    let states = cross("slide", |tick| {
        command(|input| {
            input.running = true;
            input.crouch_intent = tick % 60 > 30;
        })
    });
    assert!(states.contains(&MovementStateKind::Slide), "{states:?}");
}
