//! `postretro map check` end to end: the built tool relays what the built
//! `prl-build` beside it says of a map. A process test, since the verb runs
//! another binary.
//!
//! See: context/lib/build_pipeline.md §Read surface · context/lib/testing_guide.md

use std::path::Path;

use serde_json::Value;

#[path = "support/project.rs"]
mod project;
mod support;

use project::{Project, json_of, write_or_spawn};
use support::postretro;

const SPAWN: &str = "{\n\"classname\" \"player_spawn\"\n\"origin\" \"64 64 32\"\n}\n";

/// The named leak fixtures beside the one texture they use, the sealed room
/// with a player in it as `room`.
fn project(fixtures: &[&str]) -> Project {
    let project = Project::with(&[&["sealed"], fixtures].concat());
    for entry in std::fs::read_dir(project.root.path().join("maps")).expect("the maps") {
        // The compiler finds a texture one folder down, never a bare name.
        let map = entry.expect("a map").path();
        let text = std::fs::read_to_string(&map).expect("the map reads");
        std::fs::write(&map, text.replace(") wall ", ") kit/wall ")).expect("writes");
    }
    let textures = project.root.path().join("textures/kit");
    std::fs::create_dir_all(&textures).expect("a folder");
    let file = std::fs::File::create(textures.join("wall.png")).expect("a png");
    let mut encoder = png::Encoder::new(file, 1, 1);
    encoder.set_color(png::ColorType::Grayscale);
    let mut writer = encoder.write_header().expect("a header");
    writer.write_image_data(&[0]).expect("a pixel");
    writer.finish().expect("the file ends");
    add(&project, "room", "");
    project
}

/// Write the sealed room with a player and `entities` as map `name`.
fn add(project: &Project, name: &str, entities: &str) {
    let sealed = std::fs::read_to_string(project.map("sealed")).expect("the map reads");
    std::fs::write(project.map(name), format!("{sealed}{SPAWN}{entities}")).expect("writes");
}

/// A 32-unit cube of the texture the project holds, at `x`.
fn cube(x: u32) -> String {
    let (low, high) = (f64::from(x), f64::from(x + 32));
    format!(
        "{{\n\
         ( {low} 0 0 ) ( {low} 1 0 ) ( {low} 0 1 ) kit/wall 0 0 0 1 1\n\
         ( {high} 0 0 ) ( {high} 0 1 ) ( {high} 1 0 ) kit/wall 0 0 0 1 1\n\
         ( 0 32 0 ) ( 0 32 1 ) ( 1 32 0 ) kit/wall 0 0 0 1 1\n\
         ( 0 64 0 ) ( 1 64 0 ) ( 0 64 1 ) kit/wall 0 0 0 1 1\n\
         ( 0 0 32 ) ( 1 0 32 ) ( 0 1 32 ) kit/wall 0 0 0 1 1\n\
         ( 0 0 64 ) ( 0 1 64 ) ( 1 0 64 ) kit/wall 0 0 0 1 1\n\
         }}\n"
    )
}

/// Each finding as its rule, and the finding.
fn findings(report: &Value) -> Vec<(&str, &Value)> {
    let findings = report["findings"].as_array().expect("findings");
    findings
        .iter()
        .map(|finding| (finding["rule"].as_str().expect("a rule"), finding))
        .collect()
}

/// The one finding of the report.
fn only(report: &Value) -> (&str, &Value) {
    match findings(report)[..] {
        [one] => one,
        _ => panic!("one finding: {report}"),
    }
}

fn message(finding: &Value) -> &str {
    finding["message"].as_str().expect("a message")
}

#[test]
fn a_healthy_map_has_no_finding_and_says_what_it_did_not_test() {
    let project = project(&[]);
    let (code, report) = project.json("check", "room", &[]);
    assert_eq!(code, 0, "{report}");
    assert!(findings(&report).is_empty(), "{report}");
    assert_eq!(report["maps"][0]["leaks_tested"], true);
    assert_eq!(
        report["not_tested"],
        "lighting, texture bake and script errors"
    );
    assert!(report.get("error").is_none(), "{report}");
}

#[test]
fn a_map_the_compiler_rejects_and_one_with_a_hole_are_errors() {
    let project = project(&["opened"]);
    add(
        &project,
        "dark",
        "{\n\"classname\" \"light\"\n\"origin\" \"96 64 32\"\n\"light\" \"200\"\n}\n",
    );
    let (code, report) = project.json("check", "dark", &[]);
    assert_eq!(code, 1, "{report}");
    let (rule, finding) = only(&report);
    assert_eq!((rule, &finding["severity"]), ("rejected", &"error".into()));
    assert!(message(finding).contains("_falloff_range"), "{finding}");
    assert_eq!(finding["objects"], serde_json::json!(["light@96,64,32"]));
    assert_eq!(report["maps"][0]["leaks_tested"], false);

    let (code, report) = project.json("check", "opened", &[]);
    assert_eq!(code, 1, "{report}");
    let found = findings(&report);
    let (_, leak) = found
        .iter()
        .find(|(rule, _)| *rule == "leak")
        .expect("a leak");
    assert_eq!(leak["objects"], serde_json::json!(["light@128,128,64"]));
    assert!(message(leak).contains("postretro map leaks"), "{leak}");
}

#[test]
fn a_map_with_no_point_entity_warns_that_leaks_went_untested() {
    let project = project(&["empty"]);
    let (code, report) = project.json("check", "empty", &[]);
    assert_eq!(code, 0, "warnings alone: {report}");
    let found = findings(&report);
    let (_, untested) = found
        .iter()
        .find(|(rule, _)| *rule == "leaks-untested")
        .expect("a warning");
    assert!(message(untested).contains("no point entity"), "{untested}");
    assert_eq!(report["maps"][0]["leaks_tested"], false);
}

/// The caller's `RUST_LOG=error` hides none of it.
#[test]
fn the_compilers_warnings_show_once_with_a_count_and_default_notices_do_not() {
    let project = project(&[]);
    let trigger = |x| format!("{{\n\"classname\" \"trigger_volume\"\n{}}}\n", cube(x));
    let light = |x| {
        format!(
            "{{\n\"classname\" \"light\"\n\"origin\" \"{x} 64 32\"\n\"light\" \"200\"\n\
             \"_falloff_range\" \"256\"\n}}\n"
        )
    };
    let entities = [trigger(32), trigger(96), light(160), light(192)].concat();
    add(&project, "inert", &entities);
    let (code, report) = project.json("check", "inert", &[]);
    assert_eq!(code, 0, "{report}");
    let (rule, finding) = only(&report);
    assert_eq!((rule, &finding["count"]), ("compiler-warning", &2.into()));
    assert!(message(finding).contains("it will be inert"), "{finding}");
}

#[test]
fn a_warning_that_gives_an_entity_number_names_the_entity() {
    let project = project(&[]);
    let area = |light, extra: &str| {
        format!(
            "{{\n\"classname\" \"light_area\"\n\"label\" \"panel\"\n\"light\" \"{light}\"\n\
             \"_falloff_range\" \"256\"\n{extra}{}}}\n",
            cube(96)
        )
    };
    let named = serde_json::json!(["label:panel"]);
    add(&project, "panel", &area(0, ""));
    let (_, report) = project.json("check", "panel", &[]);
    let (rule, finding) = only(&report);
    assert_eq!((rule, &finding["objects"]), ("compiler-warning", &named));
    assert!(message(finding).contains("`light` is 0"), "{finding}");

    // The tool names a key the class does not declare, so the compiler's
    // word for it is not said again.
    add(&project, "panel", &area(200, "\"delay\" \"1\"\n"));
    let (_, report) = project.json("check", "panel", &[]);
    let (rule, finding) = only(&report);
    assert_eq!((rule, &finding["objects"]), ("unknown-key", &named));
}

#[test]
fn two_groups_on_one_id_show_as_the_error_alone() {
    let project = project(&[]);
    let group = |name: &str, x| {
        format!(
            "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\"_tb_name\" \
             \"{name}\"\n\"_tb_id\" \"7\"\n{}}}\n",
            cube(x)
        )
    };
    let groups = [group("hall", 32), group("door", 96)].concat();
    add(&project, "shared", &groups);
    let (code, report) = project.json("check", "shared", &[]);
    assert_eq!(code, 1, "{report}");
    let (rule, finding) = only(&report);
    assert_eq!(rule, "shared-id");
    assert!(message(finding).contains("\"hall\", \"door\""), "{finding}");
}

#[test]
fn a_directory_names_the_map_of_each_finding_and_a_broken_map_ends_the_run() {
    let project = project(&["opened"]);
    let run = |rest: &[&str]| {
        let maps = project.root.path().join("maps");
        let mut command = std::process::Command::new(postretro());
        command.args(["map", "check"]).arg(maps).args(rest);
        write_or_spawn(|| command.output()).expect("postretro runs")
    };
    let output = run(&["--json"]);
    assert_eq!(output.status.code(), Some(1));
    let report = json_of(&output);
    let opened = project.map("opened").display().to_string();
    for (rule, finding) in findings(&report) {
        if rule == "leak" {
            assert_eq!(finding["file"], opened.as_str());
        }
    }
    assert_eq!(report["maps"].as_array().map(Vec::len), Some(3));
    let text = String::from_utf8(run(&[]).stdout).expect("text");
    assert!(
        text.contains(&format!("{opened}: error [leak] light@128,128,64: ")),
        "{text}"
    );

    std::fs::write(project.map("torn"), "{\n\"classname\" \"worldspawn\"\n").expect("writes");
    let output = run(&["--json"]);
    assert_eq!(output.status.code(), Some(2));
    let report = json_of(&output);
    assert_eq!(report["error"]["kind"], "input", "{report}");
    assert_eq!(report["file"], project.map("torn").display().to_string());
    assert!(report.get("findings").is_none(), "{report}");

    // Nothing checked is not nothing wrong.
    let none = project.root.path().join("none");
    std::fs::create_dir(&none).expect("a folder");
    let mut command = std::process::Command::new(postretro());
    command.args(["map", "check"]).arg(none);
    let output = write_or_spawn(|| command.output()).expect("postretro runs");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("no map"));
}

#[test]
fn without_a_compiler_the_tools_own_findings_print_and_the_run_exits_2() {
    let project = project(&[]);
    add(
        &project,
        "trap",
        "{\n\"classname\" \"projectile_trap\"\n\"origin\" \"96 64 32\"\n}\n",
    );
    let alone = tempfile::tempdir().expect("a temp dir");
    let copy = alone
        .path()
        .join(format!("postretro{}", std::env::consts::EXE_SUFFIX));
    write_or_spawn(|| std::fs::copy(postretro(), &copy)).expect("the tool copies");
    let output = project.run_with(&copy, "check", "trap", &["--json"]);
    assert_eq!(output.status.code(), Some(2));
    let report = json_of(&output);
    assert_eq!(only(&report).0, "needed-key", "{report}");
    let error = &report["error"];
    assert_eq!(error["kind"], "input", "{report}");
    assert!(message(error).contains("--prl-build"), "{report}");
    let text = project.run_with(&copy, "check", "trap", &[]);
    let stderr = String::from_utf8(text.stderr).expect("text");
    assert!(stderr.contains("--prl-build"), "{stderr}");
}

/// Every error in the engine's own dev maps, each found a real fault on
/// opening the map.
const DEV_ERRORS: &[(&str, &str, u64)] = &[
    // Smoke emitters under the floor slab, in the void.
    ("campaign-test.map", "leak", 78),
    ("campaign-test.map", "leak", 112),
    // A floor and nothing else: no wall or ceiling anywhere.
    ("trap-pools.map", "leak", 9),
    ("trigger-event-spike-trap.map", "leak", 1),
];

#[test]
#[ignore = "runs the compiler over every dev map"]
fn dev_map_errors_are_the_listed_faults() {
    support::prl_build();
    let maps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/maps");
    let mut command = std::process::Command::new(postretro());
    command.args(["map", "check", "--json"]).arg(maps);
    let report = json_of(&write_or_spawn(|| command.output()).expect("postretro runs"));
    let found = findings(&report);
    let errors: Vec<(&str, &str, u64)> = found
        .iter()
        .filter(|(_, finding)| finding["severity"] == "error")
        .map(|(rule, finding)| {
            let file = Path::new(finding["file"].as_str().expect("a file"));
            let name = file
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a name");
            (name, *rule, finding["count"].as_u64().expect("a count"))
        })
        .collect();
    assert_eq!(errors, DEV_ERRORS);
}
