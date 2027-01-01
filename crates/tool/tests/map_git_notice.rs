//! The notice that git is stopped over a map, from the built binary: the
//! commands it names as the working directory takes them, a machine without git
//! and a map in no repository. A process test, since what the tool finds there
//! is the process's own.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;
use std::process::{Command, Output};

mod support;

#[allow(dead_code, reason = "the unit tests over git share it")]
#[path = "../src/map/git/tests/bench.rs"]
mod bench;

use bench::{Bench, Way, no_repository};
use support::{postretro, prl_build};

fn map_text(light_x: u32) -> String {
    format!(
        "// Game: Generic\n// Format: Valve\n\
         // entity 0\n{{\n\"classname\" \"worldspawn\"\n}}\n\
         // entity 1\n{{\n\"classname\" \"light\"\n\"origin\" \"{light_x} 4 4\"\n}}\n"
    )
}

/// `postretro map <words>` from `project`, a folder that holds `maps/`, with
/// `path` to find commands on where one is given.
fn run(bench: &Bench, project: &Path, path: Option<&Path>, words: &[&str]) -> Output {
    let mut command = Command::new(postretro());
    command
        .current_dir(project)
        .arg("map")
        .args(words)
        .env("POSTRETRO_MAP_CACHE_DIR", bench.path("cache"));
    bench.isolate(&mut command);
    if let Some(path) = path {
        command.env("PATH", path);
    }
    command.output().expect("the postretro binary runs")
}

const LS: &[&str] = &["ls", "maps/keep.map"];
const SET: &[&str] = &["set", "maps/keep.map", "class:light", "light=250"];

#[test]
fn a_stopped_map_is_told_of_and_read_and_edited_as_before_where_no_git_answers() {
    let bench = Bench::new();
    let [base, ours, theirs] = [4, 8, 16].map(map_text);
    bench.stop(Way::Merge, "mod/maps/keep.map", [&base, &ours, &theirs]);

    // What `check` asks, beside the tool.
    prl_build();
    let project = bench.path("mod");
    // The same map in no repository.
    let elsewhere = no_repository();
    std::fs::create_dir(elsewhere.path().join("maps")).expect("a folder");
    std::fs::write(elsewhere.path().join("maps/keep.map"), &ours).expect("a map");
    // An empty folder is all there is to find a command in.
    let nothing = bench.path("nothing");
    std::fs::create_dir(&nothing).expect("a folder");
    let silent = [
        (project.as_path(), Some(nothing.as_path())),
        (elsewhere.path(), None),
    ];
    let said = |output: &Output| String::from_utf8_lossy(&output.stderr).into_owned();
    let notice = "git is stopped over this map";

    let dry = [SET, &["--dry-run"]].concat();
    for words in [LS, &["check", "maps/keep.map"], &dry] {
        let told = run(&bench, &project, None, words);
        let stderr = said(&told);
        assert!(
            stderr.contains(
                "Run `postretro map merge maps/keep.map`, then `git add -- maps/keep.map`"
            ),
            "{stderr}"
        );
        let rest = stderr.lines().filter(|line| !line.contains(notice));
        let rest: Vec<&str> = rest.collect();
        for (project, path) in silent {
            let output = run(&bench, project, path, words);
            assert_eq!(output.status.code(), told.status.code(), "{output:?}");
            assert_eq!(output.stdout, told.stdout, "the report is the same");
            assert_eq!(said(&output).lines().collect::<Vec<_>>(), rest, "{words:?}");
        }
    }

    // It needs git for the version to compare with, and says that alone.
    let changes = ["changes", "maps/keep.map"];
    let told = run(&bench, &project, None, &changes);
    assert_eq!(told.status.code(), Some(0), "{told:?}");
    assert!(said(&told).contains(notice), "{told:?}");
    let whys = ["could not run git", "the map is not inside a git work tree"];
    for ((project, path), why) in silent.into_iter().zip(whys) {
        let output = run(&bench, project, path, &changes);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(said(&output).contains(why), "{output:?}");
        assert!(!said(&output).contains("stopped"), "{output:?}");

        let output = run(&bench, project, path, SET);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(!said(&output).contains("stopped"), "{output:?}");
        let map = std::fs::read_to_string(project.join("maps/keep.map")).expect("the map");
        assert!(map.contains("\"light\" \"250\""), "{map}");
    }
}
