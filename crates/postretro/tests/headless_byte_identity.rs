// Batch dump byte-identity, with and without CPU stage timing requested.
// See: context/lib/networking.md §Not netcode: the live introspection channel

use std::fs;
use std::process::Command;

#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use support::{compile_dev_map, workspace_root};

fn headless_command(runspec: &std::path::Path) -> Command {
    #[cfg(not(debug_assertions))]
    support::compile_dev_start_script(&workspace_root());
    let mut command = Command::new(env!("CARGO_BIN_EXE_postretro-engine"));
    command
        .arg("--headless")
        .arg(runspec)
        .env_remove("POSTRETRO_CPU_TIMING")
        .current_dir(workspace_root());
    command
}

fn headless_dump(runspec: &std::path::Path, cpu_timing: Option<&str>) -> std::process::Output {
    let mut command = headless_command(runspec);
    if let Some(value) = cpu_timing {
        // Set on the child only: the test never mutates its own environment.
        command.env("POSTRETRO_CPU_TIMING", value);
    }
    command.output().expect("launch postretro --headless")
}

#[test]
fn identical_batch_runs_are_byte_identical_whatever_the_cpu_timing_env() {
    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "spawner-test");
    let temp = tempfile::tempdir().expect("create runspec directory");
    let runspec = temp.path().join("runspec.json");
    fs::write(
        &runspec,
        serde_json::to_vec(&serde_json::json!({
            "map": map.to_path_buf().display().to_string(),
            "ticks": 30
        }))
        .expect("serialize runspec"),
    )
    .expect("write runspec");

    let runs = [
        headless_dump(&runspec, None),
        headless_dump(&runspec, None),
        headless_dump(&runspec, Some("1")),
        headless_dump(&runspec, Some("1")),
    ];
    for run in &runs {
        assert!(
            run.status.success(),
            "headless run failed\nstderr:\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    assert!(!runs[0].stdout.is_empty());
    for run in &runs[1..] {
        assert_eq!(run.stdout, runs[0].stdout, "batch dump bytes differ");
    }

    // Same bake: the slots match the final pawn.
    let document: serde_json::Value =
        serde_json::from_slice(&runs[0].stdout).expect("stdout is one JSON document");
    let pawn = &document["player"]["health"];
    assert!(pawn["current"].is_number(), "spawner-test has a player");
    assert_eq!(document["slots"]["player.health"], pawn["current"]);
    assert_eq!(document["slots"]["player.maxHealth"], pawn["max"]);
    // The tick itself publishes health, for impact policies to read. The wielded
    // weapon reaches its slots only when the driver publishes them.
    let wielded = &document["slots"]["player.weapon.current"];
    assert!(
        wielded.as_str().is_some_and(|name| !name.is_empty()),
        "{wielded}"
    );
    assert_eq!(document["slots"]["player.weaponFeed"], "magazine");
}

// `WGPU_BACKEND=none` names no backend, so building any renderer fails on every
// machine: a run that still prints the same bytes built none.
#[test]
fn capture_free_run_builds_no_renderer() {
    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "scripted-capture");
    let temp = tempfile::tempdir().expect("create runspec directory");
    let runspec = temp.path().join("runspec.json");
    let mut spec = serde_json::json!({ "map": map.to_path_buf(), "ticks": 10 });
    fs::write(&runspec, spec.to_string()).expect("write runspec");
    let without_backends = |runspec: &std::path::Path| {
        headless_command(runspec)
            .env("WGPU_BACKEND", "none")
            .output()
            .expect("launch postretro --headless")
    };

    let plain = headless_dump(&runspec, None);
    let bare = without_backends(&runspec);
    for run in [&plain, &bare] {
        assert!(
            run.status.success(),
            "headless run failed\nstderr:\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    assert!(!plain.stdout.is_empty());
    assert_eq!(bare.stdout, plain.stdout, "batch dump bytes differ");

    // The variable does stop a run that needs a renderer.
    if cfg!(feature = "capture") {
        spec["capture"] = serde_json::json!({ "frames": [{
            "tick": 0,
            "output": temp.path().join("a.png"),
            "resolution": [64, 64],
            "camera": { "position": [-0.6, 2.2, -3.2], "yaw_deg": 90.0, "pitch_deg": 0.0 }
        }] });
        fs::write(&runspec, spec.to_string()).expect("write runspec");
        let refused = without_backends(&runspec);
        assert!(!refused.status.success());
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert!(stderr.contains("WGPU_BACKEND"), "{stderr}");
    }
}

#[test]
fn batch_runspec_requesting_cpu_timing_is_rejected_by_name() {
    let temp = tempfile::tempdir().expect("create runspec directory");
    let runspec = temp.path().join("runspec.json");
    fs::write(
        &runspec,
        br#"{ "map": "content/dev/maps/unused.prl", "ticks": 1, "dump": { "cpu_timing": true } }"#,
    )
    .expect("write runspec");

    let run = headless_dump(&runspec, Some("1"));
    assert!(!run.status.success());
    assert!(run.stdout.is_empty(), "no partial document on rejection");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("dump.cpu_timing"), "{stderr}");
}

// The named map does not exist, so a check made at map load would report that
// instead.
#[cfg(not(feature = "capture"))]
#[test]
fn capture_section_without_feature_fails_before_map_load() {
    let temp = tempfile::tempdir().expect("create runspec directory");
    let runspec = temp.path().join("runspec.json");
    for capture in [
        serde_json::json!({ "frames": [{ "tick": 0, "output": "a.png", "resolution": [64, 64] }] }),
        serde_json::json!({ "video": { "output": "a.mp4", "resolution": [64, 64] } }),
    ] {
        let spec = serde_json::json!({
            "map": "content/dev/maps/unused.prl",
            "ticks": 1,
            "capture": capture,
        });
        fs::write(&runspec, spec.to_string()).expect("write runspec");

        let run = headless_dump(&runspec, None);
        assert!(!run.status.success());
        assert!(run.stdout.is_empty(), "no document on rejection");
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(stderr.contains("`capture` section"), "{stderr}");
        assert!(stderr.contains("`capture` feature"), "{stderr}");
        assert!(!stderr.contains("map not found"), "{stderr}");
    }
}
