//! What cannot be merged out of git: why, and the way on, run as named.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Bench, Way, no_repository};
use super::{KEEP, lit, merge_refuses, refused, refused_at, stopped, versions};
use crate::map::git::stop;

const BY_NAME: &str = "`postretro map merge <base> <ours> <theirs> -o <out>`";

/// Stopped by a merge over the three versions of [`versions`].
fn merging() -> Bench {
    let bench = Bench::new();
    let [base, ours, theirs] = versions();
    bench.stop(Way::Merge, KEEP, [&base, &ours, &theirs]);
    bench
}

fn has(refusal: &str, parts: &[&str]) {
    for part in parts {
        assert!(refusal.contains(part), "no {part:?} in: {refusal}");
    }
}

/// `git -C <root> <words> <map>`, as a run from outside the repository
/// names it, each path one shell word.
fn named(bench: &Bench, words: &str, files: &[&str]) -> String {
    let root = std::fs::canonicalize(bench.root()).expect("a real path");
    let root = root.display().to_string();
    let root = root.trim_start_matches(r"\\?\");
    let files: String = files.iter().map(|file| format!(" '{file}'")).collect();
    format!("`git -C '{root}' {words}{files}`")
}

#[test]
fn a_map_outside_a_repository_is_refused_with_the_form_that_needs_none() {
    let folder = no_repository();
    let map = folder.path().join("keep.map");
    std::fs::write(&map, lit(300, 300)).expect("a map");
    let refusal = stop(&map).err().expect("no repository");
    has(
        &refusal,
        &["the map is not inside a git work tree", BY_NAME],
    );
    merge_refuses(&map, &refusal);
    let held = std::fs::read_to_string(&map).expect("the map");
    assert_eq!(held, lit(300, 300));
    let files = std::fs::read_dir(folder.path()).expect("the folder");
    assert_eq!(files.count(), 1);
}

#[test]
fn a_map_git_did_not_stop_over_is_refused_with_those_it_did() {
    let bench = Bench::new();
    bench.save(KEEP, &lit(300, 300), "a map");
    has(
        &refused(&bench),
        &["git is not stopped over this map", BY_NAME],
    );

    let [base, ours, theirs] = versions();
    bench.stop(Way::Merge, "mod/maps/other.map", [&base, &ours, &theirs]);
    has(&refused(&bench), &["it is stopped over mod/maps/other.map"]);
}

#[test]
fn a_map_one_side_deleted_is_refused_naming_who_has_it() {
    for deleter in ["main", "wing"] {
        let bench = Bench::new();
        bench.save(KEEP, &lit(300, 300), "the base");
        bench.branch("wing", "main");
        for (branch, subject) in [("wing", "their change"), ("main", "our change")] {
            bench.checkout(branch);
            if branch == deleter {
                std::fs::remove_file(bench.path(KEEP)).expect("a map to delete");
                bench.commit(subject);
            } else {
                bench.save(KEEP, &lit(200, 300), subject);
            }
        }
        bench.stops(&["merge", "wing"]);
        let refusal = refused(&bench);
        let (holds, lacks) = if deleter == "main" {
            ("their change", "our change")
        } else {
            ("our change", "their change")
        };
        let kept = refusal.find(holds).expect("the side that has it");
        let gone = refusal.find(lacks).expect("the side that deleted it");
        assert!(kept < gone, "{refusal}");
        has(
            &refusal,
            &[
                &named(&bench, "add --", &[KEEP]),
                &named(&bench, "rm --", &[KEEP]),
            ],
        );
        bench.git(&["rm", "-q", "--", KEEP]);
        assert_eq!(bench.git(&["ls-files", "--unmerged"]), "");
    }
}

#[test]
fn a_map_each_side_renamed_otherwise_is_refused_under_each_name() {
    let bench = Bench::new();
    let [old, den, hall] = ["mod/maps/keep.map", "mod/maps/the den.map", KEEP];
    bench.save(old, &lit(300, 300), "the base");
    bench.branch("wing", "main");
    for (branch, name, text) in [("wing", den, lit(300, 100)), ("main", hall, lit(200, 300))] {
        bench.checkout(branch);
        bench.git(&["mv", old, name]);
        bench.save(name, &text, branch);
    }
    bench.stops(&["merge", "wing"]);
    let root = std::fs::canonicalize(bench.root()).expect("a real path");
    for name in [old, den, hall] {
        let refusal = refused_at(&bench, name);
        has(
            &refusal,
            &[
                &format!("each side renamed {old} otherwise: to {hall} and to {den}"),
                &format!("checkout-index --temp --stage=all -- {old} '{hall}' '{den}'`"),
                &format!("in the top folder of the repository, '{}'", root.display()),
                BY_NAME,
            ],
        );
    }
    // The command gives git's own bytes, one file a version.
    let args = [
        "checkout-index",
        "--temp",
        "--stage=all",
        "--",
        old,
        hall,
        den,
    ];
    let printed = bench.git(&args);
    let files: Vec<&str> = (printed.lines())
        .filter_map(|line| line.split_once('\t'))
        .flat_map(|(files, _)| files.split(' ').filter(|&file| file != "."))
        .collect();
    let texts = files
        .iter()
        .map(|file| std::fs::read_to_string(root.join(file)).expect("a version written out"));
    let texts: Vec<String> = texts.collect();
    assert_eq!(texts, [lit(300, 300), lit(200, 300), lit(300, 100)]);
}

#[test]
fn a_file_changed_since_the_stop_to_another_version_whole_is_refused() {
    let bench = merging();
    for (stage, name) in [("3", "\"their change\""), ("1", "\"the base\"")] {
        bench.git(&[
            "checkout-index",
            "-f",
            &format!("--stage={stage}"),
            "--",
            KEEP,
        ]);
        let refusal = refused(&bench);
        let holds = refusal.find(name).expect("the version it holds");
        let loses = refusal.find("\"our change\"").expect("the version it lost");
        assert!(holds < loses, "{refusal}");
        has(
            &refusal,
            &[
                &named(&bench, "checkout --ours --", &[KEEP]),
                &named(&bench, "add --", &[KEEP]),
                "postretro map merge ",
            ],
        );
        bench.git(&["checkout", "--ours", "--", KEEP]);
        assert_eq!(stopped(&bench).stopped_with, None);
    }
}

#[test]
fn a_map_staged_too_soon_is_refused_with_the_command_that_brings_the_stop_back() {
    for way in [
        Way::Merge,
        Way::Squash,
        Way::Rebase,
        Way::Revert,
        Way::StashPop,
    ] {
        let bench = Bench::new();
        let [base, ours, theirs] = versions();
        bench.stop(way, KEEP, [&base, &ours, &theirs]);
        let before = bench.git(&["ls-files", "--unmerged"]);
        bench.write(KEEP, &lit(150, 300));
        bench.git(&["add", "--", KEEP]);
        let refusal = refused(&bench);
        has(
            &refusal,
            &[
                "it was staged",
                &named(&bench, "update-index --unresolve", &[KEEP]),
            ],
        );
        // An older git brings back the stop of a merge alone.
        assert_eq!(refusal.contains("git 2.43"), way != Way::Merge, "{refusal}");
        bench.git(&["update-index", "--unresolve", KEEP]);
        assert_eq!(bench.git(&["ls-files", "--unmerged"]), before, "{way:?}");
        assert_eq!(bench.read(KEEP), lit(150, 300), "the file as it was");
        assert_eq!(stopped(&bench).theirs.text, theirs, "{way:?}");
    }
}

// Git remembers the stop past its commit, and would bring it back over the
// merged map.
#[test]
fn a_merge_committed_already_is_sent_to_the_three_files() {
    let bench = merging();
    bench.save(KEEP, &lit(200, 100), "merged");
    assert!(!bench.git(&["ls-files", "--resolve-undo"]).is_empty());
    let refusal = refused(&bench);
    has(&refusal, &["git is not stopped over this map", BY_NAME]);

    // `ours` alone was committed: git's memory cannot tell it from a map
    // staged a moment ago.
    let bench = merging();
    bench.commit("merged, or so it says");
    has(&refused(&bench), &["nothing was committed since", BY_NAME]);
}

#[test]
fn a_squash_whose_message_names_no_commit_of_this_map_is_refused() {
    let bench = Bench::new();
    let [base, ours, theirs] = versions();
    bench.stop(Way::Squash, KEEP, [&base, &ours, &theirs]);
    let other = bench.git(&["rev-parse", "main~1"]);
    for message in ["squashed\n", &format!("commit {other}\n")] {
        bench.write(".git/SQUASH_MSG", message);
        let refusal = refused(&bench);
        has(&refusal, &["SQUASH_MSG", BY_NAME]);
        // The form it names writes the map, and leaves git's stop as it is.
        let last = format!("Then run {}", named(&bench, "add --", &[KEEP]));
        assert!(refusal.ends_with(&last), "{refusal}");
    }
}

#[test]
fn a_merge_of_several_branches_at_once_is_refused() {
    let [_, ours, theirs] = versions();
    for squash in ["--no-squash", "--squash"] {
        let bench = Bench::new();
        bench.save(KEEP, &lit(300, 300), "the base");
        for (branch, text) in [("one", &ours), ("two", &theirs)] {
            bench.branch(branch, "main");
            bench.save(KEEP, text, branch);
            bench.checkout("main");
        }
        bench.save("other.txt", "other", "other work");
        // Git merges these two as text, over each other.
        bench.save(KEEP, &lit(300, 300), "no change");
        bench.checkout("two");
        bench.save(KEEP, &lit(250, 100), "two again");
        bench.checkout("main");
        bench.stops(&["merge", squash, "one", "two"]);
        has(
            &refused(&bench),
            &["several branches at once", "`git reset --merge`"],
        );
        bench.git(&["reset", "--merge"]);
        bench.git(&["merge", "-q", "--no-edit", "one"]);
        bench.stops(&["merge", "two"]);
        stopped(&bench);
    }
}

#[test]
fn a_map_merged_as_text_is_refused_until_one_side_is_back_whole() {
    let bench = Bench::without_line();
    bench.stop(
        Way::Merge,
        KEEP,
        [&lit(300, 300), &lit(200, 300), &lit(100, 300)],
    );
    let refusal = refused(&bench);
    has(
        &refusal,
        &[
            "conflict marks",
            "`*.map -merge`",
            &named(&bench, "checkout --ours --", &[KEEP]),
        ],
    );
    bench.git(&["checkout", "--ours", "--", KEEP]);
    assert_eq!(stopped(&bench).ours.text, lit(200, 300));
}

#[test]
fn a_map_gone_from_disk_is_refused_with_the_command_that_puts_it_back() {
    let bench = merging();
    std::fs::remove_file(bench.path(KEEP)).expect("a map to delete");
    has(
        &refused(&bench),
        &[&named(&bench, "checkout --ours --", &[KEEP])],
    );
    bench.git(&["checkout", "--ours", "--", KEEP]);
    stopped(&bench);
}
