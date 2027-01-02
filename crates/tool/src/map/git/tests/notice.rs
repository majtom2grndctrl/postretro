//! Each command that reads a map says when git is still stopped over it.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;

use super::bench::{Bench, Way, no_repository};
use super::{KEEP, lit, versions};
use crate::map::git::Stops;
use crate::map::output::Output;
use crate::map::verbs::VERBS;
use crate::map::verbs::edit::EDIT_VERBS;

fn run(args: &[&str]) -> Output {
    crate::map::execute(args.iter().map(OsString::from).collect())
}

fn merging() -> (Bench, String) {
    let bench = Bench::new();
    let [base, ours, theirs] = versions();
    bench.stop(Way::Merge, KEEP, [&base, &ours, &theirs]);
    let map = bench.path(KEEP).display().to_string();
    (bench, map)
}

/// How often a run's stderr says it, each time with both commands.
fn told(output: &Output, map: &str) -> usize {
    let lines = output.stderr.lines();
    let said: Vec<&str> = lines
        .filter(|line| line.contains("git is stopped over this map"))
        .collect();
    for line in &said {
        assert!(line.starts_with(&format!("postretro map: {map}: warning: ")));
        assert!(
            line.contains(&format!("`postretro map merge '{map}'`")),
            "{line}"
        );
        assert!(line.contains(&format!(" add -- '{KEEP}'`")), "{line}");
        // It holds once the map is merged too, and not staged yet.
        assert!(line.contains("alone where the map is merged already"));
    }
    said.len()
}

/// The words each command takes with a map in its place.
fn words<'a>(verb: &'a str, map: &'a str) -> Vec<&'a str> {
    match verb {
        "rename-texture" => vec![verb, "wall", "stone", map, "--dry-run"],
        "update-prefabs" => vec![verb, "--all", map],
        "brush" => vec![verb, "box", map],
        "face" => vec![verb, "set", map],
        "diff" => vec![verb, map, map],
        "set" => vec![verb, map, "light@4,4,40", "light=250", "--dry-run"],
        _ => vec![verb, map],
    }
}

#[test]
fn every_command_that_reads_a_stopped_map_says_so_until_it_is_staged() {
    let (bench, map) = merging();
    // `new` makes a file, and reads none; `merge` ends the stop.
    let verbs = (VERBS.iter().chain(EDIT_VERBS))
        .copied()
        .filter(|verb| !["new", "merge"].contains(verb))
        .chain(["merge-brushes"]);
    let verbs: Vec<&str> = verbs.collect();
    for verb in &verbs {
        let output = run(&words(verb, &map));
        assert_eq!(told(&output, &map), 1, "{verb}: {output:?}");
    }
    bench.git(&["add", "--", KEEP]);
    for verb in &verbs {
        let output = run(&words(verb, &map));
        assert_eq!(told(&output, &map), 0, "{verb}: {output:?}");
    }
}

#[test]
fn a_json_report_lists_the_notice_with_its_warnings() {
    let (_bench, map) = merging();
    for (args, place) in [
        (&["set", &map, "light@4,4,40", "light=250"][..], "/warnings"),
        (&["merge-brushes", &map], "/warnings"),
        (
            &["rename-texture", "wall", "stone", &map],
            "/files/0/warnings",
        ),
        (&["update-prefabs", "--all", &map], "/files/0/warnings"),
    ] {
        let output = run(&[args, &["--json"]].concat());
        let report: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
        let listed = report.pointer(place).and_then(|list| list.as_array());
        let listed = listed.unwrap_or_else(|| panic!("{args:?}: {output:?}"));
        let said = listed.iter().filter(|warning| {
            let warning = warning.as_str().unwrap_or_default();
            warning.starts_with("warning: git is stopped over this map")
        });
        assert_eq!(said.count(), 1, "{args:?}: {report}");
        assert_eq!(told(&output, &map), 1, "{args:?}: {output:?}");
    }
}

#[test]
fn a_directory_run_says_it_of_the_stopped_map_alone() {
    let (bench, map) = merging();
    bench.write("mod/maps/other.map", &lit(300, 300));
    let folder = bench.path("mod");
    let output = run(&["ls", folder.to_str().expect("a UTF-8 path")]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(told(&output, &map), 1, "{output:?}");
    assert!(!output.stderr.contains("other.map"), "{output:?}");
}

#[test]
fn a_map_in_no_repository_is_read_with_nothing_said() {
    let folder = no_repository();
    let map = folder.path().join("keep.map");
    std::fs::write(&map, lit(300, 300)).expect("a map");
    let output = run(&["ls", map.to_str().expect("a UTF-8 path")]);
    assert_eq!((output.code, &*output.stderr), (0, ""));
    // A folder git does not take for a repository is none.
    std::fs::create_dir(folder.path().join(".git")).expect("a folder");
    let output = run(&["ls", map.to_str().expect("a UTF-8 path")]);
    assert_eq!((output.code, &*output.stderr), (0, ""));
}

#[test]
fn git_is_asked_once_a_repository_until_a_new_run() {
    let (bench, map) = merging();
    let path = bench.path(KEEP);
    let stops = Stops::default();
    assert_eq!(stops.messages(&path, &map).len(), 1);
    bench.git(&["add", "--", KEEP]);
    assert_eq!(stops.messages(&path, &map).len(), 1, "the answer it holds");
    stops.forget();
    assert_eq!(stops.messages(&path, &map).len(), 0);
}

#[test]
fn a_map_one_side_deleted_is_not_said_to_merge() {
    for deletes in ["main", "other"] {
        let bench = Bench::new();
        bench.save(KEEP, &lit(300, 300), "the base");
        bench.branch("other", "main");
        for branch in ["other", "main"] {
            bench.checkout(branch);
            if branch == deletes {
                std::fs::remove_file(bench.path(KEEP)).expect("no map");
                bench.commit("no map");
            } else {
                bench.save(KEEP, &lit(200, 300), "another light");
            }
        }
        bench.stops(&["merge", "other"]);
        let map = bench.path(KEEP).display().to_string();
        let output = run(&["ls", &map]);
        let said = &output.stderr;
        assert!(said.contains("as one side deleted it"), "{said}");
        for command in [" add -- ", " rm -- "] {
            assert!(said.contains(&format!("{command}'{KEEP}'`")), "{said}");
        }
        assert!(!said.contains("a commit before the merge"), "{said}");
    }
}
