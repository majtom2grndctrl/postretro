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
            output: Some("a.mp4".into()),
            sheet: None,
            resolution: [64, 48],
            from: 0,
            to: None,
            slow: Vec::new(),
            view: VideoView::Player { viewmodel: false },
        }
    );
}

#[test]
fn video_reads_every_key() {
    let parsed =
        parse(r#", "sheet": "b.png", "sheet_tiles": 9, "from": 30, "to": 90, "slow": [{ "from": 40, "to": 50, "factor": 4 }], "viewmodel": true"#)
            .expect("the video parses");
    assert_eq!(
        parsed,
        VideoRequest {
            output: Some("a.mp4".into()),
            sheet: Some(SheetRequest {
                output: "b.png".into(),
                tiles: 9,
            }),
            resolution: [64, 48],
            from: 30,
            to: Some(90),
            slow: vec![SlowSpan {
                from: 40,
                to: 50,
                factor: 4,
            }],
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
    assert_refused(parse_video(r#"{ "output": "a.mp4" }"#), &["`resolution`"]);
}

#[test]
fn video_writes_an_mp4_a_png_sheet_or_both_and_not_neither() {
    let writing =
        |outputs: &str| parse_video(&format!(r#"{{ {outputs} "resolution": [63, 47] }}"#));
    assert_refused(
        writing(""),
        &["capture.video needs", "`output`", "`sheet`", "both"],
    );
    for sheet in ["takes/a.png", "A.PNG"] {
        let parsed = writing(&format!(r#""sheet": "{sheet}","#));
        // An odd size is only an encoder's trouble.
        let parsed = parsed.expect("a sheet stands alone");
        assert_eq!(parsed.output, None);
        assert_eq!(
            parsed.sheet,
            Some(SheetRequest {
                output: sheet.into(),
                tiles: 24
            })
        );
    }
    for sheet in ["", "a", "a.jpg", ".png", "a.mp4"] {
        assert_refused(
            writing(&format!(r#""sheet": "{sheet}","#)),
            &["capture.video.sheet", ".png", &format!("`{sheet}`")],
        );
    }
    // One path cannot be both files.
    assert_refused(
        parse(r#", "sheet": "a.mp4""#),
        &["capture.video.sheet", ".png", "`a.mp4`"],
    );
    assert_refused(
        writing(r#""output": "a.mp4", "sheet": "a.png","#),
        &["capture.video.resolution", "even"],
    );
}

#[test]
fn video_sheet_has_2_to_256_tiles() {
    let tiled = |tiles: u32| parse(&format!(r#", "sheet": "a.png", "sheet_tiles": {tiles}"#));
    for tiles in [2, 256] {
        let sheet = tiled(tiles).expect("the limits themselves").sheet;
        assert_eq!(sheet.expect("a sheet").tiles, tiles);
    }
    for tiles in [0, 1, 257] {
        let named = format!("capture.video.sheet_tiles = {tiles} ");
        assert_refused(tiled(tiles), &[&named, "2 to 256"]);
    }
    assert_refused(
        parse(r#", "sheet_tiles": 24"#),
        &["capture.video.sheet_tiles", "`sheet`"],
    );
}

#[test]
fn video_sheet_that_no_memory_would_hold_is_refused() {
    let sheet = |width: u32, tiles: u32| {
        parse_video(&format!(
            r#"{{ "sheet": "a.png", "sheet_tiles": {tiles}, "resolution": [{width}, 8192] }}"#
        ))
    };
    // Each picture is 320 by 40960.
    sheet(64, 12).expect("half the page");
    for (width, tiles) in [(64, 24), (2, 2), (1, 256)] {
        assert_refused(
            sheet(width, tiles),
            &[
                "capture.video.sheet ",
                "200 million",
                "`sheet_tiles`",
                "`resolution`",
            ],
        );
    }
    for resolution in ["[8192, 8192]", "[1080, 1920]", "[8192, 1]"] {
        parse_video(&format!(
            r#"{{ "sheet": "a.png", "sheet_tiles": 256, "resolution": {resolution} }}"#
        ))
        .expect("the most tiles of an everyday shape, and of the widest");
    }
    parse_video(r#"{ "output": "a.mp4", "resolution": [2, 8192] }"#).expect("no sheet to hold");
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
        ("sheet", "null"),
        ("sheet", "7"),
        ("sheet_tiles", "null"),
        ("sheet_tiles", "2.5"),
        ("from", "-1"),
        ("from", "1.5"),
        ("to", "null"),
        ("viewmodel", "1"),
        ("camera", "null"),
        ("camera", "3"),
        ("slow", "null"),
        ("slow", "4"),
    ] {
        assert_refused(
            parse(&format!(r#", "{key}": {value}"#)),
            &[&format!("capture.video.{key}")],
        );
    }
    for output in ["null", "7"] {
        assert_refused(
            parse_video(&format!(
                r#"{{ "output": {output}, "resolution": [64, 48] }}"#
            )),
            &["capture.video.output"],
        );
    }
    assert_refused(parse(r#", "camra": 1"#), &["`camra`"]);
    let pose = r#"{ "tick": 9, "position": [1.0, 2.0, 3.0], "yaw_deg": 0.0, "pitch_deg": 0.0, "fov_deg": 90.0 }"#;
    for (field, value, wrong) in [
        ("tick", "9", "-1"),
        ("position", "[1.0, 2.0, 3.0]", "[1.0, 2.0]"),
        ("yaw_deg", "0.0", "null"),
        ("pitch_deg", "0.0", r#""down""#),
        ("fov_deg", "90.0", "[]"),
    ] {
        let [right, wrong] = [value, wrong].map(|value| format!(r#""{field}": {value}"#));
        let pose = pose.replace(&right, &wrong);
        let named = format!("capture.video.camera[1]: {field}: ");
        assert_refused(parse(&path(&[key(0, 0.0, ""), pose.clone()])), &[&named]);
        if field != "tick" {
            let named = format!("capture.video.camera: {field}: ");
            let standing = pose.replace(r#""tick": 9, "#, "");
            assert_refused(parse(&camera(&standing)), &[&named]);
        }
    }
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

/// Slow spans, each its `from`, `to` and factor.
fn slow(spans: &[(u32, u32, u32)]) -> String {
    let spans: Vec<String> = spans
        .iter()
        .map(|(from, to, factor)| {
            format!(r#"{{ "from": {from}, "to": {to}, "factor": {factor} }}"#)
        })
        .collect();
    format!(r#", "slow": [{}]"#, spans.join(", "))
}

#[test]
fn slow_spans_parse_at_the_ends_of_the_recording_and_where_two_meet() {
    let whole = r#", "from": 10, "to": 40"#;
    for spans in [
        &[][..],
        &[(10, 40, 2)],
        &[(10, 20, 60), (20, 30, 4), (39, 40, 2)],
    ] {
        let parsed = parse(&format!("{whole}{}", slow(spans))).expect("the spans parse");
        assert_eq!(parsed.slow.len(), spans.len());
    }
    parse(&slow(&[(0, TICKS, 4)])).expect("the whole run");
}

#[test]
fn slow_span_that_breaks_a_rule_is_refused_by_name() {
    let refused = |keys: &str, named: &[&str]| assert_refused(parse(keys), named);
    for factor in [0, 1, 61] {
        let named = ["capture.video.slow[1].factor", "2 to 60"];
        refused(&slow(&[(0, 1, 4), (10, 20, factor)]), &named);
    }
    for to in [9, 10] {
        let named = ["capture.video.slow[0].from", "capture.video.slow[0].to"];
        refused(&slow(&[(10, to, 4)]), &named);
    }
    for second in [(19, 30, 4), (0, 5, 4)] {
        let named = ["capture.video.slow[1].from", "overlap"];
        refused(&slow(&[(10, 20, 4), second]), &named);
    }
    let recorded = r#", "from": 10, "to": 40"#;
    for span in [(9, 20, 4), (30, 41, 4)] {
        let named = ["capture.video.slow[0]", "recorded span, 10 to 40"];
        refused(&format!("{recorded}{}", slow(&[span])), &named);
    }
    refused(&slow(&[(100, TICKS + 1, 4)]), &["capture.video.slow[0]"]);
    for (span, named) in [
        (r#"{ "from": 1, "to": 2 }"#, "`factor`"),
        (r#"{ "to": 2, "factor": 4 }"#, "`from`"),
        (r#"{ "from": 1, "factor": 4 }"#, "`to`"),
        (r#"{ "from": -1, "to": 2, "factor": 4 }"#, ": from: "),
        (r#"{ "from": 1, "to": null, "factor": 4 }"#, ": to: "),
        (r#"{ "from": 1, "to": 2, "factor": 2.5 }"#, ": factor: "),
        (
            r#"{ "from": 1, "to": 2, "factor": 4, "ease": true }"#,
            "`ease`",
        ),
        ("4", "a slow span"),
    ] {
        let keys = format!(r#", "slow": [{{ "from": 0, "to": 1, "factor": 2 }}, {span}]"#);
        refused(&keys, &["capture.video.slow[1]: ", named]);
    }
}
