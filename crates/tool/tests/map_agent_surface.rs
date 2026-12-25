//! The entity-edit stride's Agent surface: each command runs, in order, on
//! a committed fixture and exits 0, and the map they leave compiles. A
//! process test, since it runs the built `postretro` and `prl-build`.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};
use std::process::Command;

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

/// `prl-build` beside the built `postretro`, built there first when absent or
/// stale.
fn prl_build(postretro: &Path) -> PathBuf {
    let folder = postretro.parent().expect("the binary's folder");
    let profile = folder.file_name().and_then(|name| name.to_str());
    if let Some(binary) = profile
        .and_then(|profile| postretro_test_built_binary::fresh_binary("prl-build", profile))
        .filter(|binary| binary.parent() == Some(folder))
    {
        return binary;
    }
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
    let status = build.status().expect("cargo runs");
    assert!(status.success(), "prl-build builds");
    folder.join(format!("prl-build{}", std::env::consts::EXE_SUFFIX))
}

#[test]
fn agent_surface_commands_run_and_map_compiles() {
    let postretro = Path::new(env!("CARGO_BIN_EXE_postretro"));
    let project = tempfile::tempdir().expect("a temp dir");
    let maps = project.path().join("maps");
    std::fs::create_dir_all(&maps).expect("a folder");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/map/agent/agent-surface.map");
    let map = maps.join("e1m1.map");
    std::fs::copy(&fixture, &map).expect("the fixture copies");

    for words in COMMANDS {
        let output = Command::new(postretro)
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

    let output = Command::new(prl_build(postretro))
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
