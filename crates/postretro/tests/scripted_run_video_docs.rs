// GPU proof that the video runspecs `docs/agent-runs.md` shows run as written.
// Only the map and the files they write are the test's own.
// See: docs/agent-runs.md (Video)

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::fs;
use std::process::Command;

use scripted_run::{FixtureMod, Sheet, sent_file, stand_in_encoder};
use serde_json::{Value, json};
use support::{run_or_skip_without_adapter, workspace_root};

/// A player with a launcher in slot 1 and nothing in the slot the runspecs pick.
const RANGE: &str = "scripted-run-range";
/// How many frames the document says its example has.
const FRAMES: u64 = 237;
/// Four tiles across and six down, as the document says, with their labels.
const SHEET_SIZE: (u32, u32) = (1300, 1282);
/// A tile well after the shot, and after the camera path has left its start.
const LATER_TILE: u32 = 10;

/// Every JSON block of `document` that asks for a video.
fn video_runspecs(document: &str) -> Vec<Value> {
    document
        .split("```json")
        .skip(1)
        .map(|rest| rest.split("```").next().expect("a split has a first part"))
        .filter_map(|block| serde_json::from_str::<Value>(block).ok())
        .filter(|spec| spec["capture"]["video"].is_object())
        .collect()
}

/// Runs `spec` on the range through the stand-in encoder. `None` without an
/// adapter.
fn run(range: &FixtureMod, mut spec: Value) -> Option<()> {
    let folder = tempfile::tempdir().expect("create the run's folder");
    let [runspec, output, sheet] =
        ["run.json", "take.mp4", "take.png"].map(|name| folder.path().join(name));
    let ticks = spec["ticks"].clone();
    spec["map"] = json!(range.map());
    let video = &mut spec["capture"]["video"];
    video["output"] = json!(output);
    video["sheet"] = json!(sheet);
    let resolution: [u32; 2] =
        serde_json::from_value(video["resolution"].clone()).expect("a resolution is two numbers");
    fs::write(&runspec, spec.to_string()).expect("write the runspec");

    let mut engine = Command::new(env!("CARGO_BIN_EXE_postretro-engine"));
    engine
        .arg("--headless")
        .arg(&runspec)
        .arg("--ffmpeg")
        .arg(stand_in_encoder())
        .current_dir(workspace_root());
    let played = run_or_skip_without_adapter(engine)?;

    let document: Value =
        serde_json::from_slice(&played.stdout).expect("stdout is one JSON document");
    assert_eq!(document["ticks_run"], ticks);
    assert!(output.exists(), "the video has its own name");
    // The frames take most of a gigabyte, so they are counted and not read.
    let sent = fs::metadata(sent_file(folder.path())).expect("the frames sent");
    let [width, height] = resolution.map(u64::from);
    assert_eq!(sent.len(), FRAMES * width * height * 4);
    let sheet = Sheet::read(&sheet, resolution);
    assert_eq!(sheet.image.dimensions(), SHEET_SIZE);
    assert!(
        sheet.picture(0) != sheet.picture(LATER_TILE),
        "the video shows something happen"
    );
    Some(())
}

/// At the documented size this takes two to three minutes on a software driver.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_docs -- --ignored`"]
fn documented_video_runspec_runs() {
    let document =
        fs::read_to_string(workspace_root().join("docs/agent-runs.md")).expect("read the document");
    assert!(document.contains(&format!("{FRAMES} frames")));
    let specs = video_runspecs(&document);
    let [players_view, camera_path] = &specs[..] else {
        panic!("the document shows two video runspecs, not {}", specs.len());
    };
    assert!(players_view["capture"]["video"]["camera"].is_null());
    assert!(camera_path["capture"]["video"]["camera"].is_array());

    let range = FixtureMod::bake(RANGE);
    for spec in specs {
        if run(&range, spec).is_none() {
            return;
        }
    }
}
