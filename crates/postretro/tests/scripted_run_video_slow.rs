// GPU proof of a video's slow spans: the frames between two ticks, and that no
// other frame, nor the run, can tell they were drawn.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::effects::{ANIMATED_FOG, BURST, CARRIED_LIGHT, EMITTER, SLIDER};
use scripted_run::{Camera, FixtureMod, Run, Take, Video};

/// The ticks that each video below slows, and those it records.
const SLOW: (u32, u32) = (4, 10);
const RECORDED: (u32, u32) = (3, 12);

/// `video` of the recorded ticks, with `factor` frames to each slow one.
fn slowed(video: Video, factor: u32) -> Video {
    let video = video.from(RECORDED.0).to(RECORDED.1);
    if factor == 1 {
        return video;
    }
    video.slow(SLOW.0, SLOW.1, factor)
}

/// Asserts that `slow` shows on each tick what `plain` does.
#[track_caller]
fn assert_same_ticks(plain: &Take, slow: &Take, why: &str) {
    let ticks = slow.ticks();
    assert_eq!(plain.shots.len(), ticks.len(), "{why}: the number of ticks");
    for (plain, slow) in plain.shots.iter().zip(ticks) {
        assert_eq!(plain.frame.tick, slow.frame.tick);
        assert!(
            plain.image == slow.image,
            "{why}: tick {} shows something else",
            plain.frame.tick
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_slow -- --ignored`"]
fn slow_frames_move_and_leave_the_ticks_as_they_were() {
    let fixture = FixtureMod::bake("scripted-run-effects");
    for room in [EMITTER, BURST, ANIMATED_FOG, CARRIED_LIGHT, SLIDER] {
        let take = |factor| {
            let video = slowed(Video::default().camera(Camera::of_room(room)), factor);
            fixture.take(&Run::new(RECORDED.1 + 1).video(video))
        };
        let Some(plain) = take(1) else {
            return;
        };
        for factor in [4, 7] {
            let slow = take(factor).expect("the first run's adapter");
            let why = format!("room {room} at factor {factor}");
            assert_same_ticks(&plain, &slow, &why);
            // `assert_eq` would print both documents.
            assert!(plain.dump == slow.dump, "{why}: the dump differs");
            for tick in SLOW.0..SLOW.1 {
                let frames = slow.through(tick);
                assert_eq!(frames.len() as u32, factor + 1);
                assert!(
                    frames.windows(2).all(|pair| pair[0].image != pair[1].image),
                    "{why}: tick {tick} holds still"
                );
            }
        }
    }
}
