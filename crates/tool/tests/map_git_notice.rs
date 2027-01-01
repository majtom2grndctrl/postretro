//! The notice that git is stopped over a map, from the built binary: the
//! commands it names as the working directory takes them, and a machine
//! without git. A process test, since both are the process's own.
//!
//! See: context/lib/testing_guide.md

use std::process::{Command, Output};

#[allow(dead_code, reason = "the unit tests over git share it")]
#[path = "../src/map/git/tests/bench.rs"]
mod bench;

use bench::{Bench, Way};

fn map_text(light_x: u32) -> String {
    format!(
        "// Game: Generic\n// Format: Valve\n\
         // entity 0\n{{\n\"classname\" \"worldspawn\"\n}}\n\
         // entity 1\n{{\n\"classname\" \"light\"\n\"origin\" \"{light_x} 4 4\"\n}}\n"
    )
}

/// `postretro map ls` on the map, from the project's folder.
fn ls(bench: &Bench, set: impl Fn(&mut Command)) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_postretro"));
    command
        .current_dir(bench.path("mod"))
        .args(["map", "ls", "maps/keep.map"])
        .env("POSTRETRO_MAP_CACHE_DIR", bench.path("cache"));
    bench.isolate(&mut command);
    set(&mut command);
    command.output().expect("the postretro binary runs")
}

#[test]
fn a_read_of_a_stopped_map_names_both_commands_and_needs_no_git() {
    let bench = Bench::new();
    let [base, ours, theirs] = [4, 8, 16].map(map_text);
    bench.stop(Way::Merge, "mod/maps/keep.map", [&base, &ours, &theirs]);

    let told = ls(&bench, |_| {});
    let stderr = String::from_utf8_lossy(&told.stderr);
    assert!(
        stderr.contains("Run `postretro map merge maps/keep.map`, then `git add -- maps/keep.map`"),
        "{stderr}"
    );

    // An empty folder is all there is to find a command in.
    let nothing = bench.path("nothing");
    std::fs::create_dir(&nothing).expect("a folder");
    let silent = ls(&bench, |command| {
        command.env("PATH", &nothing);
    });
    assert_eq!(silent.status.code(), Some(0), "{silent:?}");
    assert_eq!(String::from_utf8_lossy(&silent.stderr), "");
    assert_eq!(silent.stdout, told.stdout, "the report is the same");
}
