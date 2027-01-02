//! Merges of a mod's maps beside its prefabs and textures, its folder below
//! the top of the repository.
//!
//! See: context/lib/testing_guide.md

use super::bench::{HALL, applied};
use super::git::{KEEP, merge, merged, tool};
use crate::map::git::tests::bench::Bench;
use crate::map::three_way::tests::bench::held;
use crate::map::verbs::edit::moves_tests::write_png;

const PREFAB: &str = "mod/prefabs/gate.prefab.map";
const WIDE: &str = "mod/textures/test/wide128x32.png";

#[track_caller]
fn done(bench: &Bench, verb: &str, words: &[&str]) -> String {
    let output = tool(bench, verb, words);
    assert_eq!(output.code, 0, "{verb} {words:?}: {}", output.stderr);
    output.stdout
}

/// What `ls` calls each instance in the map.
fn states(bench: &Bench) -> Vec<String> {
    let listed = done(bench, "ls", &[KEEP, "--json"]);
    let listed: serde_json::Value = serde_json::from_str(&listed).expect("json");
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let instances = groups.iter().filter_map(|group| group.get("instance"));
    instances
        .map(|instance| instance["state"].as_str().expect("a word").to_string())
        .collect()
}

/// A repository on `main` with a map of two gates, and `wing` beside it.
fn gates() -> Bench {
    let bench = Bench::new();
    let grid = bench.write("mod/textures/test/grid64.png", "");
    write_png(&grid, 64, 64);
    let map = applied(
        HALL,
        &[
            "g = group --name gate",
            "brush box 400,0,0..464,8,96 --texture test/grid64 --into @g",
            "add light --origin 432,32,80 light=90 _falloff_range=256 label=lamp --into @g",
            "face set members:gate offset=16,8 --all",
        ],
    );
    bench.write(KEEP, &map);
    std::fs::create_dir_all(bench.path("mod/prefabs")).expect("a folder");
    let pivot = ["--name", "gate", "--pivot", "400,0,0"];
    done(
        &bench,
        "extract",
        &[&[KEEP, "group:gate"][..], &pivot].concat(),
    );
    done(&bench, "place", &[KEEP, "gate", "--at", "400,256,0"]);
    bench.commit("the base");
    bench.branch("wing", "main");
    bench
}

#[test]
fn a_prefab_that_two_branches_add_to_merges_and_its_instances_update() {
    let bench = gates();
    let brushes = [("wing", "0,0,96..64,8,112"), ("main", "0,0,112..64,8,120")];
    for (branch, bounds) in brushes {
        bench.checkout(branch);
        done(
            &bench,
            "brush",
            &["box", PREFAB, bounds, "--texture", "test/grid64"],
        );
        bench.commit(branch);
    }
    bench.stops(&["merge", "wing"]);

    done(&bench, "merge", &[PREFAB]);

    let listed = done(&bench, "ls", &[PREFAB, "--json"]);
    let listed: serde_json::Value = serde_json::from_str(&listed).expect("json");
    assert_eq!(listed["files"][0]["brushes"], 3, "{listed}");
    assert_eq!(states(&bench), ["outdated", "outdated"]);
    done(&bench, "update-prefabs", &["gate", KEEP]);
    assert_eq!(states(&bench), ["current", "current"]);
}

#[test]
fn an_instance_updated_with_a_texture_only_the_other_branch_has_goes_where_ours_moved_it() {
    let bench = gates();
    let moves = |bench: &Bench| {
        let gate = "group#1";
        done(bench, "move", &[KEEP, gate, "32,64,0"]);
        done(bench, "rotate", &[KEEP, gate, "90", "--about", "432,64,0"]);
    };
    bench.checkout("wing");
    write_png(&bench.write(WIDE, ""), 128, 32);
    let words = [
        "box",
        PREFAB,
        "0,0,96..64,8,112",
        "--texture",
        "test/wide128x32",
    ];
    done(&bench, "brush", &words);
    done(&bench, "update-prefabs", &["gate", KEEP]);
    bench.commit("their change");
    bench.checkout("main");
    assert!(!bench.path(WIDE).exists());
    moves(&bench);
    bench.commit("our change");
    bench.stops(&["merge", "wing"]);

    let output = merged(&bench, &[]);

    assert_eq!(output.stderr, "");
    assert_eq!(states(&bench), ["current", "current"]);
    let text = bench.read(KEEP);
    let folder = tempfile::tempdir().expect("a folder in no project");
    let versions = ["main~1", "main", "wing"].map(|commit| {
        let file = folder.path().join(format!("{commit}.map"));
        let blob = bench.run(&["show", &format!("{commit}:{KEEP}")]).stdout;
        std::fs::write(&file, blob).expect("a file writes");
        file.to_str().expect("a path in UTF-8").to_string()
    });
    const AFRESH: &str = "mod/maps/afresh.map";
    let [base, ours, theirs] = &versions;
    done(&bench, "merge", &[base, ours, theirs, "-o", AFRESH]);
    assert_eq!(bench.read(AFRESH), text);
    // As the move after the update leaves it.
    bench.git(&["checkout", "-q", "--theirs", KEEP]);
    moves(&bench);
    assert_eq!(held(&text), held(&bench.read(KEEP)));
}

#[test]
fn an_instance_whose_texture_has_no_file_refuses_naming_the_file() {
    let bench = gates();
    bench.checkout("wing");
    done(&bench, "move", &[KEEP, "group#1", "32,64,0"]);
    bench.commit("their change");
    bench.checkout("main");
    let prefab = bench.read(PREFAB).replace("test/grid64", "test/plate64");
    let plate = "mod/textures/test/plate64.png";
    write_png(&bench.write(plate, ""), 64, 64);
    bench.write(PREFAB, &prefab);
    done(&bench, "update-prefabs", &["gate", KEEP]);
    let grid = bench.path("mod/textures/test/grid64.png");
    std::fs::remove_file(&grid).expect("the old texture goes");
    bench.commit("our change");
    bench.stops(&["merge", "wing"]);

    let refused = merge(&bench, &[]);

    assert_eq!(refused.code, 1, "{}", refused.stdout);
    for said in ["that may be no edit", "test/grid64"] {
        assert!(refused.stderr.contains(said), "{said}: {}", refused.stderr);
    }
    write_png(&grid, 64, 64);
    merged(&bench, &[]);
    assert_eq!(states(&bench), ["current", "current"]);
}

#[test]
fn an_instance_each_branch_updated_to_a_version_of_its_own_is_told() {
    let bench = gates();
    for (branch, bounds) in [("wing", "0,0,96..64,8,112"), ("main", "0,0,112..64,8,120")] {
        bench.checkout(branch);
        let words = ["box", PREFAB, bounds, "--texture", "test/grid64"];
        done(&bench, "brush", &words);
        done(&bench, "update-prefabs", &["gate", KEEP]);
        bench.commit(branch);
    }
    bench.stops(&["merge", "wing"]);
    done(&bench, "merge", &[PREFAB]);

    let output = merged(&bench, &[]);

    assert!(
        output.stderr.contains("update-prefabs"),
        "{}",
        output.stderr
    );
    assert_eq!(states(&bench), ["outdated", "outdated"]);
    done(&bench, "update-prefabs", &["gate", KEEP]);
    assert_eq!(states(&bench), ["current", "current"]);
}
