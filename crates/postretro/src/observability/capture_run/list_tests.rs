// Which captures a tick draws, and in what order a continuous run draws them.
// See: context/lib/testing_guide.md

use std::path::PathBuf;

use anyhow::anyhow;

use super::*;
use crate::capture::CameraPose;

const PLAYER: CapturePose = CapturePose::PlayerView { viewmodel: false };
const ARMED: CapturePose = CapturePose::PlayerView { viewmodel: true };

fn posed() -> CapturePose {
    CapturePose::Override(CameraPose {
        position: [1.0, 2.0, 3.0],
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        fov_deg: 90.0,
    })
}

fn frame(tick: u32, output: &str, pose: CapturePose) -> CaptureFrame {
    CaptureFrame {
        tick,
        output: output.into(),
        resolution: [64, 48],
        pose,
    }
}

fn names(due: &[DueCapture]) -> Vec<(usize, &str)> {
    due.iter()
        .map(|due| (due.index, due.frame.output.to_str().expect("a plain name")))
        .collect()
}

/// Where the tick's own frame is written.
fn written(tick: &HeldTick) -> Vec<PathBuf> {
    let mut outputs = Vec::new();
    tick.write_player_views(|output| {
        outputs.push(output.to_owned());
        Ok(())
    })
    .expect("every write succeeds");
    outputs
}

fn held(poses: &[(&str, CapturePose)]) -> HeldTick {
    let frames = poses
        .iter()
        .map(|(output, pose)| frame(4, output, pose.clone()))
        .collect();
    HeldTick::new(CaptureList::new(frames).take_due(4))
}

#[test]
fn capture_list_hands_out_each_capture_at_its_own_tick_once() {
    let mut captures = CaptureList::new(vec![
        frame(0, "a", PLAYER),
        frame(2, "b", posed()),
        frame(2, "c", PLAYER),
        frame(5, "d", PLAYER),
    ]);
    let mut drawn = Vec::new();
    for tick in 0..=6 {
        let due = captures.take_due(tick);
        assert!(due.iter().all(|due| due.frame.tick == tick));
        drawn.extend(due);
        assert!(captures.take_due(tick).is_empty());
    }
    assert_eq!(names(&drawn), [(0, "a"), (1, "b"), (2, "c"), (3, "d")]);
}

// The tick's own frame comes first wherever its captures are listed.
#[test]
fn held_tick_draws_its_own_frame_before_the_overrides_whatever_the_list_order() {
    let before = held(&[("x", posed()), ("y", posed()), ("p", PLAYER)]);
    let after = held(&[("p", PLAYER), ("x", posed()), ("y", posed())]);
    for tick in [&before, &after] {
        assert_eq!(written(tick), [PathBuf::from("p")]);
        let overrides = names(&tick.overrides);
        assert_eq!(
            overrides.iter().map(|(_, name)| *name).collect::<Vec<_>>(),
            ["x", "y"]
        );
    }
}

#[test]
fn held_tick_shares_one_frame_between_its_player_views() {
    let tick = held(&[("p", ARMED), ("x", posed()), ("q", ARMED)]);
    assert_eq!(written(&tick), [PathBuf::from("p"), PathBuf::from("q")]);
    assert_eq!(tick.first_person(), FirstPersonPass::Record);
    assert_eq!(held(&[("p", PLAYER)]).first_person(), FirstPersonPass::Omit);
}

#[test]
fn held_tick_without_a_player_view_writes_nothing_and_shows_no_weapon() {
    for tick in [held(&[]), held(&[("x", posed())])] {
        assert!(!tick.has_player_view());
        assert!(written(&tick).is_empty());
        assert_eq!(tick.first_person(), FirstPersonPass::Omit);
        assert_eq!(tick.failure(4), "the frame of tick 4 failed");
    }
}

// The frame is one between them, so a draw names the first; a PNG is its own.
#[test]
fn held_tick_names_the_player_view_whose_png_failed() {
    let tick = held(&[("p.png", PLAYER), ("q.png", PLAYER), ("r.png", PLAYER)]);
    let mut tried = 0;
    let error = tick
        .write_player_views(|output| {
            tried += 1;
            if output == Path::new("q.png") {
                return Err(anyhow!("disk full"));
            }
            Ok(())
        })
        .unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        "capture.frames[1] at tick 4 to `q.png` failed: disk full"
    );
    assert_eq!(tried, 2, "the first failure ends the run");
    assert_eq!(
        tick.failure(4),
        "capture.frames[0] at tick 4 to `p.png` failed"
    );
}

#[test]
fn capture_failure_names_the_list_entry_its_tick_and_its_output() {
    let tick = held(&[("x", posed()), ("p.png", PLAYER)]);
    assert_eq!(
        tick.failure(4),
        "capture.frames[1] at tick 4 to `p.png` failed"
    );
    assert_eq!(
        tick.overrides[0].failure(),
        "capture.frames[0] at tick 4 to `x` failed"
    );
}
