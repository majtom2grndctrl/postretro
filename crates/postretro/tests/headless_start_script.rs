// What a headless run needs to start its mod: a start script in every build, and
// the `scripts-build` sidecar in a debug build alone. Each run uses a mod of its
// own, outside `content/`.
// See: context/lib/development_guide.md (Build and run)

use std::path::Path;
use std::process::{Command, Output};

#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use support::{compile_dev_map, workspace_root};

/// A precompiled entry script, as `scripts-build` leaves one: the default export
/// lowered to the engine's global.
const START_SCRIPT_JS: &str = "globalThis.__postretroModManifest = \
    { name: 'Start Script Test', id: 'start-script-test', version: '1.0.0' };";

/// Write a mod holding one level and no start script, with a runspec for it.
fn write_mod(root: &Path) {
    let map = compile_dev_map(&workspace_root(), "wedge-shared-plane");
    std::fs::create_dir_all(root.join("mod/maps")).expect("create the mod");
    std::fs::copy(&map, root.join("mod/maps/level.prl")).expect("copy the level");
    let runspec = serde_json::json!({ "map": "mod/maps/level.prl", "ticks": 2 });
    std::fs::write(root.join("runspec.json"), runspec.to_string()).expect("write runspec");
}

fn run_headless(engine: &Path, root: &Path) -> Command {
    let mut command = Command::new(engine);
    command
        .args(["--headless", "runspec.json"])
        .env_remove("RUST_LOG")
        .current_dir(root);
    command
}

/// The run failed before any tick: exit code 1, nothing on stdout, and one
/// `[Headless]` line on stderr, which is returned.
fn assert_refused(run: &Output) -> String {
    let stderr = String::from_utf8_lossy(&run.stderr).into_owned();
    assert_eq!(run.status.code(), Some(1), "{stderr}");
    assert!(run.stdout.is_empty(), "no partial document on failure");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert!(stderr.starts_with("[Headless]"), "{stderr}");
    stderr
}

#[test]
fn a_mod_without_a_start_script_fails_the_headless_run() {
    let temp = tempfile::tempdir().expect("create mod directory");
    write_mod(temp.path());
    let engine = Path::new(env!("CARGO_BIN_EXE_postretro-engine"));
    let run = run_headless(engine, temp.path())
        .output()
        .expect("launch postretro --headless");
    let stderr = assert_refused(&run);
    assert!(stderr.contains("start-script"), "{stderr}");
}

// Regression: the sidecar check named a debug-only module, so no release engine
// with `observability` compiled.
#[test]
fn only_a_debug_engine_needs_scripts_build_for_a_headless_run() {
    let engine = Path::new(env!("CARGO_BIN_EXE_postretro-engine"));
    // The engine looks beside its own executable, then on `PATH`: run it from a
    // directory holding nothing else, with an empty `PATH`. A hard link needs the
    // same filesystem, hence the target directory.
    let temp = tempfile::tempdir_in(engine.parent().expect("engine directory"))
        .expect("create mod directory");
    write_mod(temp.path());
    std::fs::write(temp.path().join("mod/start-script.js"), START_SCRIPT_JS)
        .expect("write start script");
    let bin = temp.path().join("bin");
    std::fs::create_dir(&bin).expect("create engine directory");
    let lone_engine = bin.join(engine.file_name().expect("engine file name"));
    std::fs::hard_link(engine, &lone_engine).expect("link the engine");

    let run = run_headless(&lone_engine, temp.path())
        .env("PATH", "")
        .output()
        .expect("launch postretro --headless");
    if cfg!(debug_assertions) {
        let stderr = assert_refused(&run);
        assert!(
            stderr.contains("`scripts-build` sidecar not found"),
            "{stderr}"
        );
    } else {
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{stderr}");
        let document: serde_json::Value =
            serde_json::from_slice(&run.stdout).expect("stdout is one JSON document");
        assert_eq!(document["ticks_run"], 2);
    }
}
