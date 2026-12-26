// What `capture.video` parses to, and every refusal of one of its keys, each
// beside the nearest video that parses.
// See: context/lib/testing_guide.md

use super::super::camera_path::CameraKey;
use super::*;
use crate::capture::{CameraPose, default_fov_deg};
use crate::observability::capture_run::CaptureRequest;
use crate::observability::runspec::parse_runspec;

const TICKS: u32 = 120;

/// The video of a runspec of [`TICKS`] ticks: `keys`, each led by a comma,
/// after an output and a size.
fn parse(keys: &str) -> Result<VideoRequest, String> {
    parse_video(&format!(
        r#"{{ "output": "a.mp4", "resolution": [64, 48]{keys} }}"#
    ))
}

fn parse_video(video: &str) -> Result<VideoRequest, String> {
    let spec = parse_runspec(&format!(
        r#"{{ "map": "m.prl", "ticks": {TICKS}, "capture": {{ "video": {video} }} }}"#
    ))
    .map_err(|error| error.to_string())?;
    match spec.capture.expect("the section is present").request {
        CaptureRequest::Video(video) => Ok(video),
        CaptureRequest::Frames(_) => panic!("the section asks for a video"),
    }
}

#[track_caller]
fn assert_refused(video: Result<VideoRequest, String>, named: &[&str]) {
    let error = video.expect_err("the video must be refused");
    for name in named {
        assert!(error.contains(name), "expected `{name}` in: {error}");
    }
}

fn camera(value: &str) -> String {
    format!(r#", "camera": {value}"#)
}

/// A key of a path, looking level, with `keys` (each led by a comma) added.
fn key(tick: u32, yaw_deg: f32, keys: &str) -> String {
    format!(
        r#"{{ "tick": {tick}, "position": [1.0, 2.0, 3.0], "yaw_deg": {yaw_deg}, "pitch_deg": 0.0{keys} }}"#
    )
}

fn path(keys: &[String]) -> String {
    camera(&format!("[{}]", keys.join(", ")))
}

fn level_pose(yaw_deg: f32, fov_deg: f32) -> CameraPose {
    CameraPose {
        position: [1.0, 2.0, 3.0],
        yaw_deg,
        pitch_deg: 0.0,
        fov_deg,
    }
}

#[test]
fn video_records_the_players_view_of_the_whole_run_unless_told() {
    assert_eq!(
        parse("").expect("a minimal video parses"),
        VideoRequest {
            output: "a.mp4".into(),
            resolution: [64, 48],
            from: 0,
            to: None,
            view: VideoView::Player { viewmodel: false },
        }
    );
}

#[test]
fn video_reads_every_key() {
    let parsed = parse(r#", "from": 30, "to": 90, "viewmodel": true"#).expect("the video parses");
    assert_eq!(
        parsed,
        VideoRequest {
            output: "a.mp4".into(),
            resolution: [64, 48],
            from: 30,
            to: Some(90),
            view: VideoView::Player { viewmodel: true },
        }
    );
    let standing = r#"{ "position": [1.0, 2.0, 3.0], "yaw_deg": 45.0, "pitch_deg": 0.0 }"#;
    assert_eq!(
        parse(&camera(standing)).expect("one pose parses").view,
        VideoView::Camera(CameraPath::standing(level_pose(45.0, default_fov_deg())))
    );
    let keys = [key(0, 45.0, ""), key(TICKS, -45.0, r#", "fov_deg": 60.0"#)];
    let through = [
        (0, level_pose(45.0, default_fov_deg())),
        (TICKS, level_pose(-45.0, 60.0)),
    ]
    .map(|(tick, pose)| CameraKey { tick, pose });
    assert_eq!(
        parse(&path(&keys)).expect("a path parses").view,
        VideoView::Camera(CameraPath::through(through.into()))
    );
}

#[test]
fn video_needs_an_mp4_output_and_an_even_resolution_within_the_limits() {
    let sized = |output: &str, resolution: &str| {
        parse_video(&format!(
            r#"{{ "output": "{output}", "resolution": {resolution} }}"#
        ))
    };
    for output in ["takes/a.mp4", "A.MP4", "a.b.mp4"] {
        sized(output, "[64, 48]").expect("an .mp4 file");
    }
    for output in ["", "a", "a.mkv", "mp4", ".mp4", "a.mp4.png"] {
        assert_refused(
            sized(output, "[64, 48]"),
            &["capture.video.output", ".mp4", &format!("`{output}`")],
        );
    }
    for resolution in ["[64, 47]", "[63, 48]"] {
        let named = resolution.trim_matches(['[', ']']).replace(", ", "x");
        assert_refused(
            sized("a.mp4", resolution),
            &["capture.video.resolution", &named, "even"],
        );
    }
    for resolution in ["[0, 48]", "[64, 100000]"] {
        assert_refused(sized("a.mp4", resolution), &["capture.video", "resolution"]);
    }
    assert_refused(parse_video(r#"{ "resolution": [64, 48] }"#), &["`output`"]);
    assert_refused(parse_video(r#"{ "output": "a.mp4" }"#), &["`resolution`"]);
}

#[test]
fn video_span_must_hold_a_tick_step_inside_the_run() {
    for keys in [
        r#", "to": 1"#,
        r#", "from": 119"#,
        r#", "from": 0, "to": 120"#,
    ] {
        parse(keys).expect("the span is inside the run");
    }
    for (keys, named) in [
        (r#", "to": 121"#, ["capture.video.to = 121", "ticks is 120"]),
        (
            r#", "from": 60, "to": 60"#,
            ["capture.video.from = 60", "capture.video.to = 60"],
        ),
        (
            r#", "from": 61, "to": 60"#,
            ["capture.video.from = 61", "capture.video.to = 60"],
        ),
        (
            r#", "from": 120"#,
            ["capture.video.from = 120", "capture.video.to = 120"],
        ),
        (
            r#", "to": 0"#,
            ["capture.video.from = 0", "capture.video.to = 0"],
        ),
    ] {
        assert_refused(parse(keys), &named);
    }
}

#[test]
fn video_camera_path_needs_two_rising_ticks_inside_the_run() {
    let at = |tick| key(tick, 0.0, "");
    parse(&path(&[at(0), at(1), at(TICKS)])).expect("three keys in order");
    for keys in [vec![], vec![at(3)]] {
        assert_refused(
            parse(&path(&keys)),
            &[
                "capture.video.camera",
                "at least two",
                &format!("got {}", keys.len()),
            ],
        );
    }
    for second in [5, 4] {
        assert_refused(
            parse(&path(&[at(5), at(second), at(9)])),
            &[&format!("capture.video.camera[1].tick = {second}"), "5"],
        );
    }
    assert_refused(
        parse(&path(&[at(0), at(TICKS + 1)])),
        &["capture.video.camera[1].tick = 121", "ticks is 120"],
    );
}

#[test]
fn video_camera_poses_hold_static_captures_limits() {
    let standing = |pose: &str| {
        camera(&format!(
            r#"{{ "position": [1.0, 2.0, 3.0], "yaw_deg": 0.0, {pose} }}"#
        ))
    };
    parse(&standing(r#""pitch_deg": 89.0, "fov_deg": 130.0"#)).expect("the limits themselves");
    for (pose, field) in [
        (r#""pitch_deg": 89.1"#, "pitch_deg"),
        (r#""pitch_deg": 0.0, "fov_deg": 59.9"#, "fov_deg"),
    ] {
        assert_refused(parse(&standing(pose)), &["capture.video.camera", field]);
    }
    let wide = key(9, 0.0, r#", "fov_deg": 130.1"#);
    assert_refused(
        parse(&path(&[key(0, 0.0, ""), wide])),
        &["capture.video.camera[1]", "fov_deg"],
    );
}

#[test]
fn video_cannot_show_the_weapon_from_a_camera() {
    let standing = camera(&key(0, 0.0, "").replace(r#""tick": 0, "#, ""));
    for beside in [&standing, &path(&[key(0, 0.0, ""), key(9, 0.0, "")])] {
        parse(&format!(r#"{beside}, "viewmodel": false"#)).expect("no weapon is asked for");
        assert_refused(
            parse(&format!(r#"{beside}, "viewmodel": true"#)),
            &["capture.video.viewmodel", "`camera`"],
        );
    }
}

#[test]
fn video_names_a_key_of_the_wrong_type_and_one_it_does_not_have() {
    for (key, value) in [
        ("from", "-1"),
        ("from", "1.5"),
        ("to", "null"),
        ("viewmodel", "1"),
        ("camera", "null"),
        ("camera", "3"),
    ] {
        assert_refused(
            parse(&format!(r#", "{key}": {value}"#)),
            &[&format!("capture.video.{key}")],
        );
    }
    assert_refused(parse(r#", "camra": 1"#), &["`camra`"]);
    // One pose holds for the whole run, so it takes no tick; a path's needs one.
    let without_tick = key(0, 0.0, "").replace(r#""tick": 0, "#, "");
    for (value, field) in [
        (key(0, 0.0, ""), "`tick`"),
        (format!("[{}, {without_tick}]", key(0, 0.0, "")), "`tick`"),
        (
            format!("[{}, {}]", key(0, 0.0, ""), key(9, 0.0, r#", "roll": 1"#)),
            "`roll`",
        ),
    ] {
        assert_refused(parse(&camera(&value)), &["capture.video.camera", field]);
    }
}
