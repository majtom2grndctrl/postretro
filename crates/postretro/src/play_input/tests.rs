// The timeline's file and flag: what plays, and what a launch refuses by name.
// See: context/lib/testing_guide.md · context/lib/development_guide.md §6.4

use super::*;

/// Hands `app` a launch's timeline, `json`, as `walk.json`.
pub(crate) fn launch_with(app: &mut App, json: serde_json::Value) {
    let timeline = Timeline::parse(&json.to_string()).expect("a timeline that plays");
    app.play_input.run = Some(Box::new(TimelineRun::new("walk.json".into(), timeline)));
}

fn args(rest: &[&str]) -> Vec<String> {
    let all = std::iter::once("postretro").chain(rest.iter().copied());
    all.map(str::to_string).collect()
}

/// What a launch says of a timeline file that holds `json`.
fn refusal(json: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("walk.json");
    std::fs::write(&file, json).unwrap();
    let file = file.to_str().unwrap();
    let launch = PlayInput::from_args(&args(&["maps/a.prl", PLAY_INPUT_FLAG, file]));
    let reason = launch.err().expect("a bad file is refused");
    assert!(reason.contains(file), "{reason}");
    reason
}

#[test]
fn a_bad_file_is_refused_by_its_name_and_reason() {
    for (json, reason) in [
        ("{", "EOF"),
        (r#"{ "ticks": 5 }"#, "missing field `commands`"),
        (r#"{ "ticks": 5, "commands": [], "loop": 2 }"#, "`loop`"),
        (r#"{ "ticks": 0, "commands": [] }"#, "ticks must be"),
        (r#"{ "ticks": 72001, "commands": [] }"#, "ticks must be"),
        (r#"{ "ticks": 5, "repeat": 0, "commands": [] }"#, "repeat"),
        (
            r#"{ "ticks": 5, "commands": [{ "tick": 1, "jump": true }] }"#,
            "`jump`",
        ),
        (
            r#"{ "ticks": 5, "commands": [{ "tick": 1 }, { "tick": 1 }] }"#,
            "commands[1].tick = 1",
        ),
        (
            r#"{ "ticks": 5, "commands": [{ "tick": 1, "select_slot": 0 }] }"#,
            "commands[0].select_slot",
        ),
    ] {
        let refused = refusal(json);
        assert!(refused.contains(reason), "{json}: {refused}");
    }
}

#[test]
fn an_absent_file_is_refused_by_its_name() {
    let launch = PlayInput::from_args(&args(&[PLAY_INPUT_FLAG, "no/such/walk.json"]));
    assert!(launch.err().unwrap().contains("no/such/walk.json"));
}

#[test]
fn a_launch_needs_a_file_and_no_camera_route() {
    for (rest, reason) in [
        (vec![PLAY_INPUT_FLAG], "needs a file"),
        (vec!["--play-input="], "needs a file"),
        (vec![PLAY_INPUT_FLAG, "--windowed"], "needs a file"),
        (
            vec![PLAY_INPUT_REPORT_FLAG, "r.jsonl"],
            "needs --play-input",
        ),
        (
            vec![PLAY_INPUT_FLAG, "a.json", PLAY_INPUT_REPORT_FLAG],
            "--play-input-report needs a file",
        ),
        (
            vec![PLAY_INPUT_FLAG, "a.json", CAMERA_ROUTE_FLAG, "b"],
            CAMERA_ROUTE_FLAG,
        ),
    ] {
        let refused = PlayInput::from_args(&args(&rest)).err();
        assert!(refused.unwrap().contains(reason), "{rest:?}");
    }
    let none = PlayInput::from_args(&args(&["maps/a.prl"])).unwrap();
    assert!(none.run.is_none());
}

#[test]
fn a_file_plays_once_and_exits_unless_it_says_otherwise() {
    let plain = Timeline::parse(r#"{ "ticks": 5, "commands": [] }"#).unwrap();
    assert_eq!((plain.total_ticks(), plain.hold), (5, false));
    let long = r#"{ "ticks": 72000, "repeat": 4000000000, "hold": true, "commands": [] }"#;
    let long = Timeline::parse(long).unwrap();
    assert_eq!((long.total_ticks(), long.hold), (288_000_000_000_000, true));
}
