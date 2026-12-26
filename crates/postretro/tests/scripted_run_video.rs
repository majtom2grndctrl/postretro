// GPU proof of a run that records a video: what the file holds and shows.
// These tests need `ffmpeg` and `ffprobe` on `PATH`.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::{FixtureMod, Hue, Run, Shot, Video};

const RANGE: &str = "scripted-run-range";
/// Ahead of the player's eye, at its height.
const MUZZLE: [f32; 3] = [48.0, 128.0, 56.0];

#[test]
#[ignore = "requires a GPU adapter, ffmpeg and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video -- --ignored`"]
fn rocket_take_reaches_the_file_through_ffmpeg() {
    const FIRED: u32 = 10;
    // The far wall is 11 m off, which takes the rocket 55 ticks.
    const TICKS: u32 = 80;
    let fixture = FixtureMod::bake(RANGE);
    let run = Run::new(TICKS).shots(&[(FIRED, MUZZLE)]).video(Video {
        resolution: [320, 240],
    });
    let Some(take) = fixture.record(&run) else {
        return;
    };

    let [stream] = &take.streams()[..] else {
        panic!("one stream");
    };
    assert_eq!(stream["codec_name"], "h264");
    assert_eq!(stream["r_frame_rate"], "60/1");
    // Tick 0's frame, then one for each tick.
    assert_eq!(stream["nb_read_frames"], (TICKS + 1).to_string());

    let shots = take.shots();
    let size = |hue, shot: &Shot| shot.hue(hue).len();
    let body: Vec<usize> = shots.iter().map(|shot| size(Hue::Green, shot)).collect();
    let flash: Vec<usize> = shots.iter().map(|shot| size(Hue::Red, shot)).collect();
    // A command on tick c first shows on the frame after it.
    let fired = FIRED as usize;
    assert!(body[..=fired].iter().all(|&size| size == 0), "{body:?}");
    assert!(body[fired + 2] > body[fired + 20], "{body:?}");
    assert!(body[fired + 20] > body[fired + 40], "{body:?}");
    assert!(body[fired + 40] > 0, "{body:?}");
    let hit = flash
        .iter()
        .position(|&size| size > 0)
        .expect("the hit's flash shows");
    assert!(hit > fired + 40, "{flash:?}");
    assert!(body[hit..].iter().all(|&size| size == 0), "{body:?}");
}
