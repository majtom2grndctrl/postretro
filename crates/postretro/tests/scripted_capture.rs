// GPU proof of a scripted run that captures: one headless run draws its PNGs at
// the ticks it names, and a second process draws the same bytes.
// See: context/lib/rendering_pipeline.md §7.8

use std::fs;
use std::path::Path;
use std::process::Command;

use image::RgbaImage;

#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use support::{compile_dev_map, load_capture_rgba, run_or_skip_without_adapter, workspace_root};

/// How much brighter a pixel under smoke must be in every channel, out of 255.
const SMOKE_LEAD: u8 = 20;
/// Far fewer than one near billboard covers at the fixture's resolution.
const MIN_BILLBOARD_PIXELS: usize = 100;

struct ScriptedRun {
    dump: Vec<u8>,
    /// Each capture's file bytes, in the runspec's order.
    pngs: Vec<Vec<u8>>,
    images: Vec<RgbaImage>,
}

/// Runs the committed fixture on `map`, writing its PNGs into `folder`.
/// `None` without an adapter.
fn run_fixture(workspace: &Path, map: &Path, folder: &Path) -> Option<ScriptedRun> {
    #[cfg(not(debug_assertions))]
    support::compile_dev_start_script(workspace);
    fs::create_dir_all(folder).expect("create the run's folder");
    let source = workspace.join("crates/postretro/tests/fixtures/scripted-capture.runspec.json");
    let mut spec: serde_json::Value =
        serde_json::from_slice(&fs::read(&source).expect("read the fixture runspec"))
            .expect("the fixture runspec is JSON");
    spec["map"] = serde_json::json!(map);
    let mut outputs = Vec::new();
    for (index, frame) in spec["capture"]["frames"]
        .as_array_mut()
        .expect("the fixture lists its captures")
        .iter_mut()
        .enumerate()
    {
        let output = folder.join(format!("{index}.png"));
        frame["output"] = serde_json::json!(output);
        outputs.push(output);
    }
    let runspec = folder.join("run.json");
    fs::write(&runspec, spec.to_string()).expect("write the runspec");

    let mut command = Command::new(env!("CARGO_BIN_EXE_postretro-engine"));
    command
        .arg("--headless")
        .arg(&runspec)
        .env_remove("POSTRETRO_SH_STREAMING")
        .current_dir(workspace);
    let run = run_or_skip_without_adapter(command)?;
    Some(ScriptedRun {
        dump: run.stdout,
        pngs: outputs
            .iter()
            .map(|path| fs::read(path).expect("the run wrote every PNG"))
            .collect(),
        images: outputs.iter().map(|path| load_capture_rgba(path)).collect(),
    })
}

/// How many pixels the emitter's pale smoke lifts above `before`. Nothing else
/// in view brightens.
fn brightened_pixels(before: &RgbaImage, after: &RgbaImage) -> usize {
    before
        .pixels()
        .zip(after.pixels())
        .filter(|(before, after)| {
            (0..3).all(|channel| after.0[channel] > before.0[channel].saturating_add(SMOKE_LEAD))
        })
        .count()
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_capture -- --ignored`"]
fn scripted_capture_repeats_byte_identically() {
    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "scripted-capture");
    let temp = tempfile::tempdir().expect("create output directory");

    let Some(first) = run_fixture(&workspace, &map, &temp.path().join("first")) else {
        return;
    };
    let [install, played] = &first.images[..] else {
        panic!("the fixture captures twice");
    };
    let emitted = brightened_pixels(install, played);
    assert!(
        emitted >= MIN_BILLBOARD_PIXELS,
        "the emitter's billboards draw at the later tick: {emitted} pixels"
    );
    assert_ne!(first.pngs[0], first.pngs[1]);
    let dump: serde_json::Value =
        serde_json::from_slice(&first.dump).expect("stdout is one JSON document");
    assert_eq!(dump["capture"], serde_json::json!(true));

    let second = run_fixture(&workspace, &map, &temp.path().join("second"))
        .expect("the adapter the first run used");
    // `assert_eq` would print both files.
    assert!(
        first.pngs == second.pngs,
        "a second process drew other bytes"
    );
}
