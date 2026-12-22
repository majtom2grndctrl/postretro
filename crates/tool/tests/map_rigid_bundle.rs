//! `postretro map`'s `clone`, `rotate` and `mirror` read the FGD embedded at
//! build time, so a binary with no `sdk/` beside it, and a map in no
//! project, turn an entity's facing. A process test, since it runs a copy of
//! the built binary from a folder of its own.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;
use std::process::Command;

const MAP: &str = "// entity 0\n{\n\"classname\" \"worldspawn\"\n}\n\
// entity 1\n{\n\"classname\" \"light\"\n\"origin\" \"0 0 64\"\n\"light\" \"200\"\n\
\"_falloff_range\" \"256\"\n\"label\" \"lamp\"\n\"mangle\" \"0 -45 0\"\n}\n";

/// The clone-then-rotate pattern, then a mirror, each on the descriptor the
/// last report gave.
#[test]
fn rigid_verbs_run_from_a_binary_without_sdk() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let built = Path::new(env!("CARGO_BIN_EXE_postretro"));
    let binary = folder.path().join(built.file_name().expect("a file name"));
    std::fs::copy(built, &binary).expect("the binary copies");
    let map = folder.path().join("lamps.map");
    std::fs::write(&map, MAP).expect("a map");

    let run = |words: &[&str]| -> serde_json::Value {
        let output = Command::new(&binary)
            .args(["map", words[0], "lamps.map"])
            .args(&words[1..])
            .arg("--json")
            .current_dir(folder.path())
            // The lost-write record goes here, never to the user's cache.
            .env("POSTRETRO_MAP_CACHE_DIR", folder.path().join("cache"))
            .output()
            .expect("postretro runs");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{words:?}\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("one JSON object")
    };
    let cloned = run(&["clone", "label:lamp", "--by", "128,0,0"]);
    assert_eq!(cloned["added"][0]["source"], "label:lamp", "{cloned}");
    let copy = cloned["added"][0]["new"].as_str().expect("a descriptor");
    let mangles = || -> Vec<String> {
        let text = std::fs::read_to_string(&map).expect("the map");
        text.lines()
            .filter_map(|line| line.strip_prefix("\"mangle\" "))
            .map(|value| value.trim_matches('"').to_string())
            .collect()
    };
    assert_eq!(copy, "light@128,0,64");
    run(&["rotate", copy, "90"]);
    assert_eq!(mangles(), ["0 -45 0", "90 -45 0"]);
    run(&["mirror", copy, "y"]);
    assert_eq!(mangles(), ["0 -45 0", "270 -45 0"]);
}
