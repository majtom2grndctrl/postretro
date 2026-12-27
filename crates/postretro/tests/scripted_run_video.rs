// GPU proof of a run that records a video: what the file holds and shows.
// These tests need `ffmpeg` and `ffprobe` on `PATH`.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::{
    Aim, Camera, Eye, FixtureMod, Frame, Hue, Input, Run, Shot, Video, View, differing_pixels,
};

const RANGE: &str = "scripted-run-range";

#[test]
#[ignore = "requires a GPU adapter, ffmpeg and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video -- --ignored`"]
fn rocket_take_reaches_the_file_through_ffmpeg() {
    const FIRED: u32 = 10;
    // The far wall is 11 m off, which takes the rocket 55 ticks.
    const TICKS: u32 = 80;
    let fixture = FixtureMod::bake(RANGE);
    let fire = Input {
        fire: true,
        ..Input::default()
    };
    let run = Run::new(TICKS)
        .input(FIRED, fire)
        .input(FIRED + 1, Input::default())
        .video(Video::default().sized([320, 240]));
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

#[test]
#[ignore = "requires a GPU adapter, ffmpeg and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video -- --ignored`"]
fn command_shows_on_the_next_frame() {
    const TICK: u32 = 90;
    const SIZE: [u32; 2] = [320, 240];
    // Its angles survive the turn to radians and the player's rotation.
    const AIM: Aim = Aim::new(36.0, -11.0);
    let fixture = FixtureMod::bake(RANGE);
    let still = |run: Run| {
        let frames = [TICK, TICK + 1].map(|tick| Frame::new(tick, View::Player).sized(SIZE));
        run.frames(frames)
    };
    let idle = Run::new(TICK + 1);
    let run = idle.clone().input(
        TICK,
        Input {
            aim: Some(AIM),
            fire: true,
            ..Input::default()
        },
    );
    let aimed = Eye::of_player(&fixture.batch(&run), AIM.pitch_deg.to_radians());
    assert_eq!(aimed.yaw_deg, AIM.yaw_deg);

    let Some(held) = fixture.capture(&still(idle.clone())) else {
        return;
    };
    let from_aim = Frame::new(TICK + 1, aimed).sized(SIZE);
    let stills = fixture
        .capture(&still(run.clone()).frames([from_aim]))
        .expect("the first run's adapter");
    let [before, after] = [TICK, TICK + 1].map(|tick| stills.at(tick, View::Player));
    assert!(
        before.png == held.at(TICK, View::Player).png,
        "the command shows on its own tick's frame"
    );
    assert!(
        after.png == stills.at(TICK + 1, aimed).png,
        "the next frame does not show the whole turn"
    );
    assert!(!after.hue(Hue::Green).is_empty(), "nor the shot");

    let take = fixture
        .record(&run.clone().video(Video::default().sized(SIZE)))
        .expect("the first run's adapter");
    let shots = take.shots();
    assert_eq!(shots.len(), TICK as usize + 2);
    // Compression moves a colour a little; the turn moves the whole room.
    let unlike = |tick: u32, still: &Shot| differing_pixels(&shots[tick as usize], still, 40);
    for (tick, same, other) in [(TICK, before, after), (TICK + 1, after, before)] {
        let (same, other) = (unlike(tick, same), unlike(tick, other));
        assert!(
            same < 1000 && other > 10 * same.max(500),
            "video frame {tick} differs from its still in {same} pixels, from the other in {other}"
        );
    }

    // Slowed, the turn is spread over the frames between, by equal parts.
    const FACTOR: u32 = 4;
    let level = Eye::of_player(&fixture.batch(&idle), 0.0);
    let turning = (1..FACTOR).map(|frame| {
        let part = frame as f32 / FACTOR as f32;
        let eye = Eye {
            yaw_deg: level.yaw_deg + (AIM.yaw_deg - level.yaw_deg) * part,
            pitch_deg: AIM.pitch_deg * part,
            ..level
        };
        Frame::new(TICK, eye).sized(SIZE)
    });
    let turning = fixture
        .capture(&idle.frames(turning))
        .expect("the first run's adapter");
    let video = Video::default()
        .sized(SIZE)
        .from(TICK)
        .slow(TICK, TICK + 1, FACTOR);
    let slow = fixture
        .take(&run.video(video))
        .expect("the first run's adapter");
    let due = [before].into_iter().chain(&turning.shots).chain([after]);
    assert_eq!(slow.shots.len() as u32, FACTOR + 1);
    for (frame, (shot, due)) in slow.shots.iter().zip(due).enumerate() {
        // A part of the turn is rounded at other steps than the same angles written
        // out, which may move an edge; lavapipe shows none.
        let apart = differing_pixels(shot, due, 4);
        assert!(
            apart <= 50,
            "slow frame {frame} differs from its part of the turn in {apart} pixels"
        );
        // The rocket and its light come with the tick that fires them.
        let fired = [Hue::Green, Hue::Blue].map(|hue| !shot.hue(hue).is_empty());
        assert_eq!(fired, [frame == FACTOR as usize; 2], "slow frame {frame}");
    }
}

// Regression: ffmpeg read the first as an option and the second as a protocol.
#[test]
#[ignore = "requires a GPU adapter, ffmpeg and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video -- --ignored`"]
fn relative_output_folder_may_have_any_name() {
    const TICKS: u32 = 4;
    let fixture = FixtureMod::bake(RANGE);
    let run = Run::new(TICKS).video(Video::default().with_sheet());
    for folder in ["-takes", "takes:9", "-takes:9"] {
        // Windows allows no `:` in a name.
        if cfg!(windows) && folder.contains(':') {
            continue;
        }
        let Some(take) = fixture.record_in(folder, &run) else {
            return;
        };
        assert_eq!(take.shots().len() as u32, TICKS + 1, "{folder}");
    }
}

#[test]
#[ignore = "requires a GPU adapter, ffmpeg and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video -- --ignored`"]
fn encoded_file_holds_the_take() {
    const FROM: u32 = 4;
    const TICKS: u32 = 13;
    let level = |position| Eye {
        fov_deg: 60.0,
        ..Camera::new(position, 0.0).into()
    };
    // Two flat views: a red glow panel, close enough to fill the picture, and
    // the empty space above the level, which is a dark blue.
    let red = level([262.0, 104.0, 72.0]);
    let blue = level([262.0, 104.0, 9000.0]);
    let fixture = FixtureMod::bake("scripted-run-pools");
    let video = Video::default()
        .sized([320, 240])
        .from(FROM)
        .path(&[(FROM, red), (FROM + 1, blue)])
        .with_sheet();
    let Some(take) = fixture.record(&Run::new(TICKS).video(video)) else {
        return;
    };

    let [stream] = &take.streams()[..] else {
        panic!("one stream");
    };
    for (key, value) in [
        ("codec_name", "h264"),
        ("r_frame_rate", "60/1"),
        ("nb_read_frames", "10"),
        ("color_range", "tv"),
        ("color_space", "bt709"),
        ("color_primaries", "bt709"),
        ("color_transfer", "bt709"),
    ] {
        assert_eq!(stream[key], value, "{key}");
    }
    let shots = take.shots();
    let sheet = take.sheet.as_ref().expect("the run asks for a sheet");
    // The video is shorter than the sheet, so tile n is frame n.
    for (frame, hue) in [(0, 0), (1, 2), (9, 2)] {
        let picture = sheet.picture(frame);
        let colour = *picture.get_pixel(0, 0);
        assert!(
            picture.pixels().all(|pixel| *pixel == colour),
            "the view of frame {frame} is not flat"
        );
        let [r, g, b, _] = colour.0;
        assert!([r, g, b][hue] > g + 10, "frame {frame} is {colour:?}");
        for decoded in shots[frame as usize].image.pixels() {
            for channel in 0..3 {
                assert!(
                    decoded.0[channel].abs_diff(colour.0[channel]) <= 3,
                    "frame {frame} decodes to {decoded:?} where the sheet has {colour:?}"
                );
            }
        }
    }
}
