// Every refusal of a runspec's `capture` section, each beside the nearest
// section that parses.
// See: context/lib/testing_guide.md

use super::super::super::parse_runspec;
use super::*;

const TICKS: u32 = 10;

fn parse(capture: &str) -> Result<CaptureSection, String> {
    parse_in_run(TICKS, capture)
}

fn parse_in_run(ticks: u32, capture: &str) -> Result<CaptureSection, String> {
    parse_runspec(&format!(
        r#"{{ "map": "m.prl", "ticks": {ticks}, "capture": {capture} }}"#
    ))
    .map(|spec| spec.capture.expect("the section is present"))
    .map_err(|error| error.to_string())
}

/// A section holding `frames`, with `keys` (each ending in a comma) before them.
fn section(keys: &str, frames: &[String]) -> String {
    format!("{{ {keys} \"frames\": [{}] }}", frames.join(", "))
}

/// A 64x48 frame writing `<name>.png`, with `keys` (each led by a comma) added.
fn frame(tick: u32, name: &str, keys: &str) -> String {
    format!(r#"{{ "tick": {tick}, "output": "{name}.png", "resolution": [64, 48]{keys} }}"#)
}

fn sized_frame(tick: u32, name: &str, resolution: &str) -> String {
    format!(r#"{{ "tick": {tick}, "output": "{name}.png", "resolution": {resolution} }}"#)
}

fn frames_of(section: &CaptureSection) -> &[CaptureFrame] {
    match &section.request {
        CaptureRequest::Frames(frames) => frames,
        CaptureRequest::Video(_) => panic!("the section asks for stills"),
    }
}

#[track_caller]
fn assert_refused(capture: &str, named: &[&str]) {
    let error = parse(capture).expect_err("the section must be refused");
    for name in named {
        assert!(error.contains(name), "expected `{name}` in: {error}");
    }
}

const CAMERA: &str =
    r#", "camera": { "position": [1.0, 2.0, 3.0], "yaw_deg": 45.0, "pitch_deg": -10.0 }"#;
const CONTINUOUS: &str = r#""mode": "continuous","#;

#[test]
fn capture_section_defaults_to_isolated_player_views_without_the_viewmodel() {
    let parsed = parse(&section("", &[frame(3, "a", "")])).expect("a minimal section parses");
    assert_eq!(
        parsed,
        CaptureSection {
            mode: CaptureMode::Isolated,
            reflection_quality: None,
            request: CaptureRequest::Frames(vec![CaptureFrame {
                tick: 3,
                output: "a.png".into(),
                resolution: [64, 48],
                pose: CapturePose::PlayerView { viewmodel: false },
            }]),
        }
    );
}

#[test]
fn capture_section_carries_every_key() {
    let parsed = parse(&section(
        r#""mode": "continuous", "residency": "streamed", "reflection_quality": "very_high","#,
        &[
            frame(0, "a", r#", "viewmodel": true"#),
            frame(0, "b", CAMERA),
        ],
    ))
    .expect("a full section parses");
    assert_eq!(
        parsed.mode,
        CaptureMode::Continuous {
            residency: CaptureResidency::Streamed
        }
    );
    assert_eq!(
        parsed.reflection_quality,
        Some(CaptureReflectionQuality::VeryHigh)
    );
    assert_eq!(
        frames_of(&parsed)[0].pose,
        CapturePose::PlayerView { viewmodel: true }
    );
    let CapturePose::Override(camera) = &frames_of(&parsed)[1].pose else {
        panic!(
            "a camera makes an override pose: {:?}",
            frames_of(&parsed)[1]
        );
    };
    assert_eq!(
        camera,
        &CameraPose {
            position: [1.0, 2.0, 3.0],
            yaw_deg: 45.0,
            pitch_deg: -10.0,
            fov_deg: 100.0,
        }
    );
}

#[test]
fn capture_must_be_an_object_with_a_non_empty_frame_list() {
    assert_refused("null", &["`capture` section object"]);
    assert_refused("{}", &["frames"]);
    assert_refused(&section("", &[]), &["capture.frames must not be empty"]);
}

#[test]
fn captures_run_in_tick_order_and_may_share_a_tick() {
    assert_refused(
        &section("", &[frame(5, "a", ""), frame(4, "b", "")]),
        &["capture.frames[1].tick = 4", "previous tick 5"],
    );
    let shared = parse(&section("", &[frame(5, "a", ""), frame(5, "b", "")]));
    assert_eq!(frames_of(&shared.expect("one tick, two captures")).len(), 2);
}

// The dumped state is the state after `ticks` ticks, so `ticks` is in range.
#[test]
fn capture_tick_reaches_the_runs_end_and_no_further() {
    for ticks in [0, TICKS] {
        let at = |tick| parse_in_run(ticks, &section("", &[frame(tick, "a", "")]));
        assert_eq!(
            frames_of(&at(ticks).expect("the last state"))[0].tick,
            ticks
        );
        let error = at(ticks + 1).expect_err("a tick the run never reaches");
        assert!(
            error.contains(&format!("capture.frames[0].tick = {}", ticks + 1)),
            "{error}"
        );
    }
}

#[test]
fn capture_outputs_must_be_named_and_distinct() {
    assert_refused(
        &section(
            "",
            &[frame(1, "a", ""), frame(2, "b", ""), frame(3, "a", "")],
        ),
        &[
            "capture.frames[2].output",
            "capture.frames[0].output",
            "a.png",
        ],
    );
    assert_refused(
        &section(
            "",
            &[r#"{ "tick": 1, "output": " ", "resolution": [64, 48] }"#.to_string()],
        ),
        &["capture.frames[0].output must not be empty"],
    );
}

#[test]
fn malformed_frame_values_are_refused_by_key() {
    let good = frame(1, "a", r#", "viewmodel": true"#);
    parse(&section("", std::slice::from_ref(&good))).expect("the frame they are made from");
    for (value, malformed, key) in [
        (r#""tick": 1"#, r#""tick": -1"#, "tick"),
        (r#""tick": 1"#, r#""tick": 1.5"#, "tick"),
        (r#""output": "a.png""#, r#""output": 7"#, "output"),
        (r#""viewmodel": true"#, r#""viewmodel": "on""#, "viewmodel"),
    ] {
        let bad = good.replace(value, malformed);
        assert_ne!(bad, good, "{value} is in the frame");
        assert_refused(
            &section("", &[bad]),
            &[&format!("capture.frames[].{key}: ")],
        );
    }
}

// Forcing and measurement stay on the static scene spec.
#[test]
fn capture_frames_refuse_static_scene_fields_by_name() {
    for (field, value) in [
        ("force_active", "[]"),
        ("force_promotion", "[]"),
        ("force_movers", "[]"),
        (
            "measurement",
            r#"{ "report": "r.json", "warmup_frames": 1, "sample_frames": 1 }"#,
        ),
    ] {
        assert_refused(
            &section("", &[frame(1, "a", &format!(", \"{field}\": {value}"))]),
            &["unknown field", field],
        );
        assert_refused(
            &section(&format!("\"{field}\": {value},"), &[frame(1, "a", "")]),
            &["unknown field", field],
        );
    }
}

#[test]
fn capture_resolution_is_what_static_capture_accepts() {
    for resolution in ["[0, 48]", "[64, 0]", "[8193, 48]", "[64, 8193]"] {
        assert_refused(
            &section("", &[sized_frame(1, "a", resolution)]),
            &["capture.frames[0]", "resolution"],
        );
    }
    for malformed in ["[-1, 48]", "[64]", "64"] {
        assert_refused(
            &section("", &[sized_frame(1, "a", malformed)]),
            &["capture.frames[].resolution"],
        );
    }
    let bounds = parse(&section("", &[sized_frame(1, "a", "[1, 8192]")]));
    assert_eq!(
        frames_of(&bounds.expect("the bounds"))[0].resolution,
        [1, 8192]
    );
}

#[test]
fn capture_camera_is_what_static_capture_accepts() {
    let camera = |position: &str, pitch: &str, fov: &str| {
        let keys = format!(
            r#", "camera": {{ "position": {position}, "yaw_deg": 0.0, "pitch_deg": {pitch}, "fov_deg": {fov} }}"#
        );
        section("", &[frame(1, "a", &keys)])
    };
    let origin = "[0.0, 0.0, 0.0]";
    let endless_turn =
        camera(origin, "0.0", "100.0").replace("\"yaw_deg\": 0.0", "\"yaw_deg\": 1e40");
    assert_refused(&endless_turn, &["capture.frames[0].camera", "yaw_deg"]);
    for (position, pitch, fov, field) in [
        (origin, "89.5", "100.0", "pitch_deg"),
        (origin, "0.0", "59.9", "fov_deg"),
        (origin, "0.0", "130.1", "fov_deg"),
        ("[1e40, 0.0, 0.0]", "0.0", "100.0", "position"),
        ("[3e38, 3e38, 3e38]", "0.0", "100.0", "position"),
    ] {
        assert_refused(
            &camera(position, pitch, fov),
            &["capture.frames[0].camera", field],
        );
    }
    assert_refused(
        &section("", &[frame(1, "a", r#", "camera": "north""#)]),
        &["capture.frames[].camera"],
    );
    for (pitch, fov) in [("-89.0", "60.0"), ("89.0", "130.0")] {
        parse(&camera(origin, pitch, fov)).expect("the bounds parse");
    }
}

#[test]
fn viewmodel_is_refused_only_when_true_beside_a_camera() {
    assert_refused(
        &section(
            "",
            &[frame(1, "a", &format!("{CAMERA}, \"viewmodel\": true"))],
        ),
        &["capture.frames[0].viewmodel", "camera"],
    );
    let off = parse(&section(
        "",
        &[frame(1, "a", &format!("{CAMERA}, \"viewmodel\": false"))],
    ))
    .expect("the default value beside a camera changes nothing");
    assert!(matches!(frames_of(&off)[0].pose, CapturePose::Override(_)));
}

#[test]
fn residency_belongs_to_continuous_mode() {
    let frames = [frame(1, "a", "")];
    for mode in ["", r#""mode": "isolated","#] {
        for residency in ["settled", "streamed"] {
            assert_refused(
                &section(&format!("{mode} \"residency\": \"{residency}\","), &frames),
                &["capture.residency", "capture.mode"],
            );
        }
    }
    for (residency, expected) in [
        ("", CaptureResidency::Settled),
        (r#""residency": "settled","#, CaptureResidency::Settled),
        (r#""residency": "streamed","#, CaptureResidency::Streamed),
    ] {
        let parsed = parse(&section(&format!("{CONTINUOUS} {residency}"), &frames))
            .expect("continuous mode takes a residency");
        assert_eq!(
            parsed.mode,
            CaptureMode::Continuous {
                residency: expected
            }
        );
    }
}

#[test]
fn unknown_mode_residency_and_reflection_quality_are_refused_by_key() {
    let frames = [frame(1, "a", "")];
    for (keys, field) in [
        (r#""mode": "steady","#, "capture.mode"),
        (
            r#""mode": "continuous", "residency": "async","#,
            "capture.residency",
        ),
        (
            r#""reflection_quality": "probes","#,
            "capture.reflection_quality",
        ),
        (
            r#""reflection_quality": "High","#,
            "capture.reflection_quality",
        ),
    ] {
        assert_refused(&section(keys, &frames), &[field, "unknown variant"]);
    }
}

#[test]
fn a_continuous_run_draws_at_one_resolution() {
    let frames = [
        sized_frame(1, "a", "[64, 48]"),
        sized_frame(2, "b", "[64, 64]"),
    ];
    assert_refused(
        &section(CONTINUOUS, &frames),
        &["capture.frames[1].resolution", "64x64", "64x48"],
    );
    parse(&section("", &frames)).expect("isolated captures choose their own");
    parse(&section(
        CONTINUOUS,
        &[frame(1, "a", ""), frame(2, "b", "")],
    ))
    .expect("one resolution is one run");
}

#[test]
fn continuous_player_views_of_one_tick_agree_on_the_viewmodel() {
    let on = r#", "viewmodel": true"#;
    // The override between them draws its own frame, so it settles nothing.
    let split = [frame(1, "a", on), frame(1, "b", CAMERA), frame(1, "c", "")];
    assert_refused(
        &section(CONTINUOUS, &split),
        &[
            "capture.frames[2].viewmodel",
            "capture.frames[0].viewmodel",
            "tick 1",
        ],
    );
    parse(&section("", &split)).expect("isolated captures choose their own");
    for agreeing in [
        [frame(1, "a", on), frame(1, "b", on)],
        [frame(1, "a", on), frame(2, "b", "")],
        [frame(1, "a", on), frame(1, "b", CAMERA)],
    ] {
        parse(&section(CONTINUOUS, &agreeing)).expect("no shared frame disagrees");
    }
}

const VIDEO: &str = r#""video": { "output": "a.mp4", "resolution": [64, 48] }"#;

#[test]
fn video_makes_the_run_continuous_and_stands_alone() {
    let parsed = parse(&format!("{{ {VIDEO} }}")).expect("a minimal video parses");
    assert_eq!(
        parsed,
        CaptureSection {
            mode: CaptureMode::Continuous {
                residency: CaptureResidency::Settled
            },
            reflection_quality: None,
            request: CaptureRequest::Video(VideoRequest {
                output: "a.mp4".into(),
                resolution: [64, 48],
                viewmodel: false,
            }),
        }
    );
    assert_refused(
        &section(&format!("{VIDEO},"), &[frame(0, "a", "")]),
        &["capture.video", "capture.frames"],
    );
    assert_refused(
        &format!(r#"{{ "mode": "isolated", {VIDEO} }}"#),
        &["capture.video", "capture.mode", "isolated"],
    );
    assert_refused("{}", &["capture", "`frames`", "`video`"]);
    assert_refused(
        r#"{ "video": { "output": "a.mp4", "resolution": [64, 47] } }"#,
        &["capture.video.resolution", "64x47", "even"],
    );
}
