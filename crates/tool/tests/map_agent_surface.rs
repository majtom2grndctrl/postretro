//! The entity-edit stride's Agent surface: each command runs, in order, on
//! a committed fixture and exits 0, and the map they leave compiles. Beside it
//! the one line of a project with maps of its own whose paths all stand in the
//! working directory. Process tests, since they run the built `postretro` and
//! `prl-build`, and since the working directory is the process's own.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;
use std::process::Command;

mod support;

use support::{postretro, prl_build};

/// The Agent surface block, as words after `postretro map`. `maps/e1m1.map`
/// is the fixture's copy.
const COMMANDS: &[&[&str]] = &[
    &[
        "set",
        "maps/e1m1.map",
        "label:east_door_lamp",
        "light=300",
        "_color=255 200 160",
    ],
    &[
        "set",
        "maps/e1m1.map",
        "class:light",
        "in:arrival_hall",
        "--all",
        "light*=1.5",
        "--dry-run",
        "--json",
    ],
    &[
        "unset",
        "maps/e1m1.map",
        "light@1024,512,304",
        "_light_size",
    ],
    &[
        "set",
        "maps/e1m1.map",
        "name:door_east",
        "name=door_north",
        "--with-refs",
    ],
    &[
        "add",
        "maps/e1m1.map",
        "light",
        "--origin",
        "1024,512,304",
        "light=200",
        "_falloff_range=256",
        "label=hall_fill",
        "--into",
        "group#212",
    ],
    &[
        "add",
        "maps/e1m1.map",
        "trigger_volume",
        "brush[0,0,0..64,64,128]",
        "_tags=arena_start",
    ],
    &["remove", "maps/e1m1.map", "light@0,0,64~2"],
    &[
        "move",
        "maps/e1m1.map",
        "group#212",
        "0,128,0",
        "--resolve",
        "map_note@512,512,64",
    ],
];

#[test]
fn agent_surface_commands_run_and_map_compiles() {
    let project = tempfile::tempdir().expect("a temp dir");
    let maps = project.path().join("maps");
    std::fs::create_dir_all(&maps).expect("a folder");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/map/agent/agent-surface.map");
    let map = maps.join("e1m1.map");
    std::fs::copy(&fixture, &map).expect("the fixture copies");

    for words in COMMANDS {
        let output = Command::new(postretro())
            .arg("map")
            .args(*words)
            .current_dir(project.path())
            // The lost-write record goes here, never to the user's cache.
            .env("POSTRETRO_MAP_CACHE_DIR", project.path().join("cache"))
            .output()
            .expect("postretro runs");
        assert_eq!(
            output.status.code(),
            Some(0),
            "postretro map {}\n{}{}",
            words.join(" "),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let left = std::fs::read_to_string(&map).expect("the map reads");
    assert!(left.contains("\"label\" \"hall_fill\""), "{left}");
    assert!(left.contains("\"name\" \"door_north\""), "{left}");
    assert!(!left.contains("map_note"), "{left}");

    let output = Command::new(prl_build())
        .arg(&map)
        .args([
            "--no-tui",
            "--lightmap-density",
            "0.5",
            "--sh-probe-spacing",
            "4",
        ])
        .current_dir(project.path())
        .output()
        .expect("prl-build runs");
    assert!(
        output.status.success(),
        "the edited map compiles\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(maps.join("e1m1.prl").is_file(), "prl-build wrote the level");
}

/// A map of two lights, each of the brightness given.
fn lights(first: u32, second: u32) -> String {
    let light = |x: u32, value: u32| {
        format!("{{\n\"classname\" \"light\"\n\"origin\" \"{x} 0 64\"\n\"light\" \"{value}\"\n}}\n")
    };
    let world = "{\n\"classname\" \"worldspawn\"\n\"mapversion\" \"220\"\n}\n";
    format!(
        "// Game: Generic\n// Format: Valve\n{world}{}{}",
        light(0, first),
        light(128, second)
    )
}

#[test]
fn the_merge_of_three_files_beside_the_working_directory_runs_as_written() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let inputs = [
        ("base.map", lights(200, 300)),
        ("ours.map", lights(250, 300)),
        ("theirs.map", lights(200, 90)),
    ];
    for (file, text) in &inputs {
        std::fs::write(folder.path().join(file), text).expect("a map writes");
    }
    let line = "postretro map merge base.map ours.map theirs.map -o merged.map";

    let output = Command::new(postretro())
        .args(line.split(' ').skip(1))
        .current_dir(folder.path())
        .env("POSTRETRO_MAP_CACHE_DIR", folder.path().join("cache"))
        .output()
        .expect("postretro runs");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let read = |file: &str| std::fs::read_to_string(folder.path().join(file)).expect("a map");
    assert_eq!(read("merged.map"), lights(250, 90));
    for (file, text) in &inputs {
        assert_eq!(read(file), *text, "{file}");
    }
}
