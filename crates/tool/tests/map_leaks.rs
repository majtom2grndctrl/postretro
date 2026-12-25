//! `postretro map leaks` end to end: the built tool runs the built
//! `prl-build` beside it on the compiler's leak fixtures. A process test,
//! since the verb runs another binary.
//!
//! See: context/lib/build_pipeline.md §Read surface · context/lib/testing_guide.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde_json::{Value, json};

fn postretro() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_postretro"))
}

/// `prl-build` beside the built `postretro`, built there once per test run
/// so the compiler under test is never a stale one.
fn prl_build() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let folder = postretro().parent().expect("the binary's folder");
            let profile = folder.file_name().and_then(|name| name.to_str());
            let target = folder.parent().expect("the target folder");
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut build = Command::new(cargo);
            build
                .args([
                    "build",
                    "-p",
                    "postretro-level-compiler",
                    "--bin",
                    "prl-build",
                ])
                .arg("--target-dir")
                .arg(target);
            if profile == Some("release") {
                build.arg("--release");
            }
            assert!(
                build.status().expect("cargo runs").success(),
                "prl-build builds"
            );
            folder.join(format!("prl-build{}", std::env::consts::EXE_SUFFIX))
        })
        .clone()
}

/// Every write of an executable and every start of a child goes through here,
/// one at a time. A child started mid-write inherits the write handle until it
/// execs, and running the new file meanwhile fails with "text file busy".
/// `prl_build`'s cargo needs no turn: every test waits for it before writing.
fn write_or_spawn<T>(work: impl FnOnce() -> T) -> T {
    static TURN: Mutex<()> = Mutex::new(());
    let _guard = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    work()
}

/// A project folder holding the named fixtures under `maps/`.
struct Project {
    root: tempfile::TempDir,
}

impl Project {
    fn with(fixtures: &[&str]) -> Self {
        prl_build();
        let root = tempfile::tempdir().expect("a temp dir");
        std::fs::create_dir_all(root.path().join("maps")).expect("a maps folder");
        let project = Self { root };
        for name in fixtures {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../level-compiler/tests/fixtures/leaks/{name}.map"));
            std::fs::copy(source, project.map(name)).expect("the fixture copies");
        }
        project
    }

    fn map(&self, name: &str) -> PathBuf {
        self.root.path().join(format!("maps/{name}.map"))
    }

    /// `postretro map <verb> <maps/name.map> <rest>…`.
    fn run(&self, verb: &str, name: &str, rest: &[&str]) -> Output {
        self.run_with(postretro(), verb, name, rest)
    }

    fn run_with(&self, binary: &Path, verb: &str, name: &str, rest: &[&str]) -> Output {
        let mut command = Command::new(binary);
        command
            .args(["map", verb])
            .arg(self.map(name))
            .args(rest)
            .current_dir(self.root.path())
            .env("POSTRETRO_MAP_CACHE_DIR", self.root.path().join(".cache"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Only the start takes a turn, so the runs themselves still overlap.
        write_or_spawn(|| command.spawn())
            .and_then(|child| child.wait_with_output())
            .expect("postretro runs")
    }

    /// `leaks --json`, its exit status and its one JSON object.
    fn leaks(&self, name: &str, rest: &[&str]) -> (i32, Value) {
        let mut args = rest.to_vec();
        args.push("--json");
        let output = self.run("leaks", name, &args);
        (
            output.status.code().expect("an exit status"),
            json_of(&output),
        )
    }
}

fn json_of(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "one JSON object ({error}):\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn point(value: &Value) -> [f64; 3] {
    let array = value.as_array().expect("a point");
    [0, 1, 2].map(|axis| array[axis].as_f64().expect("a number"))
}

/// The fixtures' brushes span -16..272 on x and y and -16..144 on z.
fn within_bounds(at: [f64; 3]) -> bool {
    let (min, max) = ([-16.0, -16.0, -16.0], [272.0, 272.0, 144.0]);
    (0..3).all(|axis| at[axis] >= min[axis] && at[axis] <= max[axis])
}

#[test]
fn a_sealed_room_reports_nothing_and_the_same_room_opened_reports_its_light() {
    let project = Project::with(&["sealed", "opened"]);
    let (code, sealed) = project.leaks("sealed", &[]);
    assert_eq!(code, 0, "{sealed}");
    assert_eq!(sealed["leaks"], json!([]));

    let (code, opened) = project.leaks("opened", &[]);
    assert_eq!(code, 1, "a leak exits 1: {opened}");
    assert!(opened.get("error").is_none(), "a leak is records: {opened}");
    let leaks = opened["leaks"].as_array().expect("leaks");
    assert_eq!(leaks.len(), 1, "{opened}");
    assert_eq!(leaks[0]["seed"], "light@128,128,64");
    assert_eq!(leaks[0]["regions"], json!(["region:hall"]));
    assert_eq!(leaks[0]["outside"], false);
    let path: Vec<[f64; 3]> = leaks[0]["path"]
        .as_array()
        .expect("a path")
        .iter()
        .map(point)
        .collect();
    assert!(path.iter().all(|&at| within_bounds(at)), "{path:?}");
    // The opening's centre, where it meets the outside, in map units.
    assert!(path.contains(&[272.0, 128.0, 64.0]), "{path:?}");

    let text = project.run("leaks", "opened", &[]);
    assert_eq!(text.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("light@128,128,64"), "{stdout}");
    assert!(stdout.contains("272,128,64"), "{stdout}");
}

#[test]
fn from_finds_a_room_no_entity_reaches_and_skips_a_point_in_solid() {
    let project = Project::with(&["annex", "annex-sealed"]);
    let (code, report) = project.leaks("annex", &[]);
    assert_eq!(code, 0, "the hall's light is sealed: {report}");

    let (code, report) = project.leaks("annex", &["--from", "128,640,64"]);
    assert_eq!(code, 1, "{report}");
    let leaks = report["leaks"].as_array().expect("leaks");
    assert_eq!(leaks.len(), 1, "{report}");
    assert_eq!(leaks[0]["seed"], Value::Null);
    assert_eq!(leaks[0]["from"], json!([128, 640, 64]));
    assert_eq!(leaks[0]["regions"], json!(["region:annex"]));

    let (code, report) = project.leaks("annex-sealed", &["--from", "128,640,64"]);
    assert_eq!(code, 0, "{report}");

    let (code, report) = project.leaks("annex", &["--from", "-8,128,64"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(
        report["skipped"],
        json!([{"seed": null, "from": [-8, 128, 64], "reason": "lies in solid"}])
    );
}

#[test]
fn a_spawn_on_the_floor_and_a_light_flush_on_a_wall_leak_by_their_descriptors() {
    let project = Project::with(&["spawn", "flush"]);
    let found = project.run("find", "spawn", &["class:player_spawn", "--json"]);
    let found = json_of(&found);
    let descriptor = found["objects"][0]["descriptor"].clone();
    assert!(descriptor.is_string(), "{found}");
    let (code, report) = project.leaks("spawn", &[]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["leaks"][0]["seed"], descriptor, "{report}");

    let (code, report) = project.leaks("flush", &[]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["leaks"][0]["seed"], "light@0,192,64");
    assert_eq!(report["skipped"], json!([]));
}

#[test]
fn twin_lights_report_once_each_in_file_order_then_from_and_runs_repeat() {
    let project = Project::with(&["twins"]);
    let args = ["--from", "200,200,64", "--pointfile"];
    let first = project.run("leaks", "twins", &args);
    let second = project.run("leaks", "twins", &args);
    assert_eq!(first.stdout, second.stdout, "two runs print the same");
    let (code, report) = project.leaks("twins", &args);
    assert_eq!(code, 1);
    let seeds: Vec<Value> = report["leaks"]
        .as_array()
        .expect("leaks")
        .iter()
        .map(|leak| leak["seed"].clone())
        .collect();
    let found = json_of(&project.run("find", "twins", &["class:light", "--json"]));
    let mut expected: Vec<Value> = found["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|object| object["descriptor"].clone())
        .collect();
    expected.push(Value::Null);
    assert_eq!(seeds, expected, "{report}");
    assert_ne!(seeds[0], seeds[1], "each twin by its own descriptor");

    // The point file holds the first record's path, from its seed out.
    let pts = std::fs::read_to_string(project.map("twins").with_extension("pts"))
        .expect("--pointfile wrote <map>.pts");
    let lines: Vec<&str> = pts.lines().collect();
    assert_eq!(lines[0], "128 128 64");
    let path: Vec<String> = report["leaks"][0]["path"]
        .as_array()
        .expect("a path")
        .iter()
        .map(|at| {
            let [x, y, z] = point(at);
            format!("{x} {y} {z}")
        })
        .collect();
    assert_eq!(lines[1..], path[..], "{pts}");
    assert!(lines.len() >= 2, "TrenchBroom needs two points: {pts}");
}

/// Every file under `root`, bytes and all.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder reads") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.insert(path.clone(), std::fs::read(&path).expect("reads"));
            }
        }
    }
    found
}

#[test]
fn leaks_writes_only_its_point_file_and_leaves_an_earlier_one_when_none_has_a_path() {
    let project = Project::with(&["opened", "sealed", "note-outside"]);
    let before = files(project.root.path());
    project.leaks("opened", &[]);
    project.leaks("sealed", &[]);
    assert!(
        files(project.root.path()) == before,
        "leaks without --pointfile writes nothing"
    );

    let (_, report) = project.leaks("opened", &["--pointfile"]);
    let written = project.map("opened").with_extension("pts");
    assert_eq!(report["pointfile"], written.display().to_string());
    let mut after = files(project.root.path());
    assert!(after.remove(&written).is_some());
    assert!(after == before, "only <map>.pts is new");

    let earlier = project.map("sealed").with_extension("pts");
    std::fs::write(&earlier, "1 2 3\n4 5 6\n").expect("an earlier point file");
    let (code, report) = project.leaks("sealed", &["--pointfile"]);
    assert_eq!(code, 0);
    assert_eq!(report["pointfile"], Value::Null);
    assert_eq!(std::fs::read_to_string(&earlier).unwrap(), "1 2 3\n4 5 6\n");
    assert!(
        report["notes"][0]
            .as_str()
            .is_some_and(|note| note.contains("left in place")),
        "{report}"
    );

    // A map_note is no seed; a light past the brushes leaks with no path,
    // so no point file is written.
    let (code, report) = project.leaks("note-outside", &["--pointfile"]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(
        report["leaks"],
        json!([{"seed": "light@2000,2000,2000", "from": null, "regions": [], "outside": true, "path": []}])
    );
    assert_eq!(report["pointfile"], Value::Null);
    assert!(
        report["notes"][0]
            .as_str()
            .is_some_and(|note| note.contains("lies in the void or at its edge")),
        "{report}"
    );
    assert!(!project.map("note-outside").with_extension("pts").exists());
}

// The hall's window closed by a grate: the texture alone decides whether the
// brush seals it, and naming the brush writes nothing.
#[test]
fn a_leak_through_a_see_through_brush_names_the_brush_and_its_texture() {
    let project = Project::with(&["opened"]);
    let opened = std::fs::read_to_string(project.map("opened"))
        .expect("the map reads")
        .replace("\r\n", "\n");
    let grate = "{
( 256 0 0 ) ( 256 1 0 ) ( 256 0 1 ) fences/grate 0 0 0 1 1
( 272 0 0 ) ( 272 0 1 ) ( 272 1 0 ) fences/grate 0 0 0 1 1
( 0 96 0 ) ( 0 96 1 ) ( 1 96 0 ) fences/grate 0 0 0 1 1
( 0 160 0 ) ( 1 160 0 ) ( 0 160 1 ) fences/grate 0 0 0 1 1
( 0 0 32 ) ( 1 0 32 ) ( 0 1 32 ) fences/grate 0 0 0 1 1
( 0 0 96 ) ( 0 1 96 ) ( 1 0 96 ) fences/grate 0 0 0 1 1
}
";
    let world = "\"classname\" \"worldspawn\"\n";
    assert_eq!(opened.matches(world).count(), 1);
    let plugged = opened.replacen(world, &format!("{world}{grate}"), 1);
    std::fs::write(project.map("plugged"), &plugged).expect("the map writes");
    let holed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/dev/textures/test/metal_fence_cutout.png");
    let textures = project.root.path().join("textures/fences");
    std::fs::create_dir_all(&textures).expect("a textures folder");
    std::fs::copy(holed, textures.join("grate.png")).expect("the texture copies");

    let before = files(project.root.path());
    let (code, report) = project.leaks("plugged", &[]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["leaks"][0]["seed"], "light@128,128,64");
    assert_eq!(
        report["leaks"][0]["see_through"],
        json!([{"brush": "brush[256,96,32..272,160,96]", "texture": "fences/grate"}])
    );
    let text = project.run("leaks", "plugged", &[]);
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        stdout.contains("brush[256,96,32..272,160,96]") && stdout.contains("fences/grate"),
        "{stdout}"
    );
    assert!(
        files(project.root.path()) == before,
        "naming the brush wrote or changed a file"
    );

    // The same brush opaque seals the window, and an open window names none.
    let solid = plugged.replace("fences/grate", "fences/plate");
    std::fs::write(project.map("solid"), solid).expect("the map writes");
    let (code, report) = project.leaks("solid", &[]);
    assert_eq!(code, 0, "{report}");
    let (_, report) = project.leaks("opened", &[]);
    assert!(
        report["leaks"][0].get("see_through").is_none(),
        "no brush to name: {report}"
    );
}

#[test]
fn a_run_with_no_seed_to_test_refuses_naming_from() {
    let project = Project::with(&["empty"]);
    for rest in [&[][..], &["--from", "-8,128,64"][..]] {
        let (code, report) = project.leaks("empty", rest);
        assert_eq!(code, 1, "{rest:?}: {report}");
        assert_eq!(report["error"]["kind"], "refused");
        assert!(
            report["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("--from")),
            "{report}"
        );
    }
}

#[test]
fn bad_points_a_missing_compiler_and_a_rejected_map_exit_2() {
    let project = Project::with(&["sealed"]);
    for bad in ["1,2", "a,b,c"] {
        let (code, report) = project.leaks("sealed", &["--from", bad]);
        assert_eq!(code, 2, "{bad}: {report}");
        assert_eq!(report["error"]["kind"], "input");
    }

    // A copy of the tool with no prl-build beside it.
    let alone = tempfile::tempdir().expect("a temp dir");
    let copy = alone
        .path()
        .join(format!("postretro{}", std::env::consts::EXE_SUFFIX));
    write_or_spawn(|| std::fs::copy(postretro(), &copy)).expect("the tool copies");
    let output = project.run_with(&copy, "leaks", "sealed", &["--json"]);
    assert_eq!(output.status.code(), Some(2));
    let report = json_of(&output);
    assert_eq!(report["error"]["kind"], "input");
    assert!(
        report["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("--prl-build")),
        "{report}"
    );

    let rejected = std::fs::read_to_string(project.map("sealed"))
        .expect("the map reads")
        .replace(
            "\"light\" \"200\"",
            "\"light\" \"200\"\n\"always_active\" \"2\"",
        );
    std::fs::write(project.map("rejected"), rejected).expect("writes");
    let (code, report) = project.leaks("rejected", &[]);
    assert_eq!(code, 2, "{report}");
    assert_eq!(report["error"]["kind"], "input");
    assert!(
        report["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("`always_active` value `2` must be 0 or 1")),
        "{report}"
    );
}

// The probe cannot land in solid on an ordinary map, so a stand-in compiler
// reports it: the tool's translation is what this proves.
#[cfg(unix)]
#[test]
fn a_probe_in_solid_refuses() {
    let project = Project::with(&["sealed"]);
    let fake = stand_in(&project, "echo '{\"probe\":\"solid\",\"seeds\":[]}'");
    let (code, report) = project.leaks("sealed", &["--prl-build", &fake]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["error"]["kind"], "refused");
    assert!(
        report["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("probe lands in solid")),
        "{report}"
    );
}

/// A stand-in compiler running `script` with the map as `$1`, in a file of its
/// own.
#[cfg(unix)]
fn stand_in(project: &Project, script: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let fake = project.root.path().join(format!(
        "fake-prl-build-{}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    write_or_spawn(|| std::fs::write(&fake, format!("#!/bin/sh\n{script}\n"))).expect("writes");
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    fake.display().to_string()
}

// A save while the compiler reads the map would pair its entity numbers
// with the wrong objects; a report naming an outcome the tool does not know
// is a compiler from another SDK. Both exit 2.
#[cfg(unix)]
#[test]
fn a_map_saved_mid_run_and_an_unknown_outcome_exit_2() {
    let project = Project::with(&["sealed"]);
    let saved = stand_in(
        &project,
        "echo '// saved' >> \"$1\"\necho '{\"probe\":\"empty\",\"seeds\":[]}'",
    );
    let (code, report) = project.leaks("sealed", &["--prl-build", &saved]);
    assert_eq!(code, 2, "{report}");
    assert_eq!(report["error"]["kind"], "input");
    assert!(
        report["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("the map changed while the compiler read it")),
        "{report}"
    );

    let unknown = stand_in(
        &project,
        "echo '{\"probe\":\"empty\",\"seeds\":[{\"from\":0,\"origin\":[0,0,0],\"outcome\":\"maybe\",\"path\":[]}]}'",
    );
    let (code, report) = project.leaks("sealed", &["--prl-build", &unknown, "--from", "0,0,0"]);
    assert_eq!(code, 2, "{report}");
    assert!(
        report["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("outcome `maybe`")),
        "{report}"
    );
}

#[test]
fn a_point_file_that_cannot_be_written_is_noted_and_the_leaks_still_report() {
    let project = Project::with(&["opened"]);
    let blocked = project.map("opened").with_extension("pts");
    std::fs::create_dir(&blocked).expect("a folder where the point file goes");
    let (code, report) = project.leaks("opened", &["--pointfile"]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(
        report["leaks"].as_array().map(Vec::len),
        Some(1),
        "{report}"
    );
    assert_eq!(report["pointfile"], Value::Null);
    assert!(
        report["notes"][0]
            .as_str()
            .is_some_and(|note| note.starts_with("could not write")),
        "{report}"
    );
}

// The compiler names an entity with no classname key `unknown`, and one with
// an empty classname by its empty name; the tool pairs both with the map.
#[test]
fn entities_with_no_or_an_empty_classname_pair_with_the_compiler() {
    let project = Project::with(&["sealed"]);
    let sealed = std::fs::read_to_string(project.map("sealed")).expect("the map reads");
    for (name, keys) in [
        ("keyless", "\"origin\" \"96 96 64\""),
        ("blank", "\"classname\" \"\"\n\"origin\" \"96 96 64\""),
    ] {
        std::fs::write(project.map(name), format!("{sealed}{{\n{keys}\n}}\n")).expect("writes");
        let (code, report) = project.leaks(name, &[]);
        assert_eq!(code, 0, "{name}: {report}");
    }
}
