//! From no file to a compiled level by the built tool alone: `map new`,
//! `brush room`, `add player_spawn`, then the built `prl-build`. A process
//! test, since it runs both.
//!
//! See: context/lib/testing_guide.md

use std::process::Command;

mod support;

use support::{postretro, prl_build};

/// Make a room in a new map with `new`'s `options`, and compile it. The
/// map's text.
fn built(options: &[&str]) -> String {
    let project = tempfile::tempdir().expect("a temp dir");
    std::fs::create_dir(project.path().join("maps")).expect("a maps folder");
    let map = project.path().join("maps/hall.map");
    let new = [&["new", "maps/hall.map"], options].concat();
    let steps: [&[&str]; 3] = [
        &new,
        &[
            "brush",
            "room",
            "maps/hall.map",
            "0,0,0..256,256,128",
            "--wall",
            "16",
            "--texture",
            "concrete/wall",
        ],
        &[
            "add",
            "maps/hall.map",
            "player_spawn",
            "--origin",
            "128,128,8",
        ],
    ];
    for words in steps {
        let output = Command::new(postretro())
            .arg("map")
            .args(words)
            .current_dir(project.path())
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
        "the new map compiles\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(map.with_extension("prl").is_file(), "the level is written");
    std::fs::read_to_string(&map).expect("the map reads")
}

#[test]
fn a_new_map_builds_in_either_format() {
    for (options, format, stated_axes) in [
        (&[][..], "// Format: Valve", 2),
        (&["--format", "standard"], "// Format: Standard", 0),
    ] {
        let text = built(options);
        assert_eq!(text.lines().nth(1), Some(format), "{text}");
        let faces: Vec<&str> = text.lines().filter(|line| line.starts_with("( ")).collect();
        assert_eq!(faces.len(), 36, "six slabs: {text}");
        for face in faces {
            assert_eq!(face.matches('[').count(), stated_axes, "{format}: {face}");
        }
    }
}
