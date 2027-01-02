//! `merge <map>` over the merges git stops, in real repositories.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
#[cfg(unix)]
use std::process::Command;

#[cfg(unix)]
use postretro_test_built_binary::built_binary;

use super::bench::{HALL, applied, edited};
use super::files::standard;
use crate::map::editor::Detection;
#[cfg(unix)]
use crate::map::git::tests::bench::shell;
use crate::map::git::tests::bench::{Bench, WAYS, Way};
use crate::map::output::Output;
use crate::map::prefab::test_mod::Mod;
use crate::map::three_way::tests::bench::{held, ids};
use crate::map::verbs::edit::Seams;
use crate::map::verbs::edit::tests::Fixed;

pub(super) const KEEP: &str = "mod/maps/keep hall.map";

/// `postretro map <verb> <words>…`; a word that starts `mod/` is a path of
/// the repository.
pub(super) fn tool(bench: &Bench, verb: &str, words: &[&str]) -> Output {
    let seams = Seams {
        cache: Some(bench.root().with_file_name("cache")),
        detector: &Fixed(Detection::NotRunning),
        prl_build: None,
        stops: Default::default(),
    };
    let word = |word: &&str| match word.starts_with("mod/") {
        true => bench.path(word).into(),
        false => OsString::from(word),
    };
    crate::map::verbs::execute_with(verb, words.iter().map(word).collect(), &seams)
}

/// [`tool`] over `file`, which the verb takes first.
fn run(bench: &Bench, verb: &str, file: &str, flags: &[&str]) -> Output {
    tool(bench, verb, &[&[file], flags].concat())
}

pub(super) fn merge(bench: &Bench, flags: &[&str]) -> Output {
    run(bench, "merge", KEEP, flags)
}

/// The merge wrote, and left git's index as it was.
#[track_caller]
pub(super) fn merged(bench: &Bench, flags: &[&str]) -> Output {
    let before = bench.state();
    let output = merge(bench, flags);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(bench.state(), before);
    output
}

/// The merge wrote nothing.
#[track_caller]
pub(super) fn refused(bench: &Bench) -> String {
    let before = (bench.state(), bench.read(KEEP));
    let output = merge(bench, &[]);
    assert_eq!(output.code, 1, "{}", output.stdout);
    assert_eq!((bench.state(), bench.read(KEEP)), before);
    output.stderr
}

/// [`HALL`] after `edits`.
fn hall(edits: &[&[&str]]) -> String {
    edited(&Mod::new(), HALL, edits)
}

pub(super) fn lit(lamp: u32, angle: u32) -> String {
    hall(&[
        &["set", "name:lamp", &format!("light={lamp}")],
        &["set", "name:start", &format!("angle={angle}")],
    ])
}

/// A group with a light in it, as a recipe adds one at the file's end.
fn sconce(name: &str, x: u32) -> [String; 3] {
    [
        format!("l = group --name {name}"),
        format!("add light --origin {x},0,80 light=90 _falloff_range=256 --into @l"),
        format!(
            "brush box {x},16,64..{},32,80 --texture test/grid64 --into @l",
            x + 16
        ),
    ]
}

pub(super) fn with_sconce(text: &str, name: &str, x: u32) -> String {
    let recipe = sconce(name, x);
    applied(text, &recipe.each_ref().map(String::as_str))
}

#[test]
fn every_way_git_stops_over_a_group_from_each_side_ends_in_both() {
    let project = Bench::new();
    for way in WAYS {
        let bench = project.cloned();
        let [ours, theirs] = [
            with_sconce(HALL, "sconce", 400),
            with_sconce(HALL, "sconce", 600),
        ];
        assert_eq!(ids(&ours), ids(&theirs), "both took the next free id");
        bench.stop(way, KEEP, [HALL, &ours, &theirs]);
        let onto = bench.read(KEEP);
        let commit = |name: &str| bench.git(&["log", "-1", "--format=commit %h \"%s\"", name]);
        let brought_in = match way {
            Way::Merge | Way::Squash | Way::Rebase | Way::CherryPick => commit("wing"),
            Way::Revert => format!("the revert of {}", commit("HEAD~1")),
            Way::StashPop | Way::StashApply => {
                "the stash stash@{0} \"On main: their change\"".to_string()
            }
            Way::Autostash => "the stash stash@{0} \"autostash\"".to_string(),
        };

        let output = merged(&bench, &[]);

        let both = match way {
            // The stash stands on a commit of its own.
            Way::Autostash => with_sconce(&onto, "sconce", 600),
            _ => with_sconce(&ours, "sconce", 600),
        };
        let text = bench.read(KEEP);
        assert_eq!(held(&text), held(&both), "{way:?}");
        let ids: std::collections::BTreeSet<u64> =
            ids(&text).into_iter().map(|(_, id)| id).collect();
        assert_eq!(
            ids.len(),
            held(&both)
                .iter()
                .filter(|line| line.starts_with("group "))
                .count()
        );
        assert!(
            output.stdout.contains(" add -- "),
            "{way:?}: {}",
            output.stdout
        );
        let named = output.stdout.lines().next().expect("the sides");
        let named = named.strip_prefix("ours is ").expect("ours");
        let (ours, theirs) = named.split_once(", theirs is ").expect("theirs");
        assert!(ours.starts_with(&commit("HEAD")), "{way:?}: {ours}");
        assert!(theirs.starts_with(&brought_in), "{way:?}: {theirs}");

        let again = merged(&bench, &[]);
        assert!(
            again.stdout.contains("Nothing changed"),
            "{way:?}: {}",
            again.stdout
        );
        assert_eq!(bench.read(KEEP), text, "{way:?}");
    }
}

/// Two branches, `main` and `wing`, whose map is `lit(200, 0)` on both, and
/// that merged each other on the way there where `crossed`. Ends on `wing`.
fn two_branches(crossed: bool) -> Bench {
    let both = lit(200, 0);
    if !crossed {
        let bench = Bench::new();
        bench.save(KEEP, &both, "the base");
        bench.branch("wing", "main");
        return bench;
    }
    let bench = merged_each_other([&lit(200, 30), &both], [&lit(100, 0), &both], &lit(100, 30));
    let common = bench.git(&["merge-base", "--all", "main", "wing"]);
    assert_eq!(common.lines().count(), 2);
    bench.checkout("wing");
    bench
}

#[test]
fn a_rebase_of_two_commits_stops_at_the_second_over_its_own_change_alone() {
    for crossed in [false, true] {
        let bench = two_branches(crossed);
        bench.save(KEEP, &lit(300, 0), "first");
        bench.save(KEEP, &lit(300, 90), "second");
        bench.checkout("main");
        bench.save(KEEP, &lit(400, 45), "our change");
        bench.checkout("wing");
        bench.stops(&["rebase", "main"]);

        let said = refused(&bench);
        assert!(said.contains("light") && !said.contains("angle"), "{said}");
        merged(&bench, &["--prefer", "ours"]);
        assert_eq!(held(&bench.read(KEEP)), held(&lit(400, 45)));
        bench.git(&["add", "-A"]);
        // The first commit changes nothing now, so git drops it.
        bench.run(&["rebase", "--continue"]);

        let said = refused(&bench);
        assert!(
            said.contains("angle") && !said.contains("`light`"),
            "{said}"
        );
        merged(&bench, &["--prefer", "theirs"]);
        assert_eq!(held(&bench.read(KEEP)), held(&lit(400, 90)));
    }
}

#[test]
fn groups_at_two_places_that_merge_as_text_into_a_shared_id_stop_git_and_get_ids_of_their_own() {
    let theirs = with_sconce(HALL, "torch", 600);
    // The group of ours stands before the lamp, as one drawn there is saved.
    let ours = with_sconce(HALL, "sconce", 400);
    let group = ours.strip_prefix(HALL).expect("it is added at the end");
    let (world, rest) = HALL.split_once("// entity 1").expect("the lamp");
    let ours = format!("{world}{group}// entity 1{rest}");

    let text = Bench::without_line();
    text.save(KEEP, HALL, "the base");
    text.branch("wing", "main");
    text.save(KEEP, &theirs, "their change");
    text.checkout("main");
    text.save(KEEP, &ours, "our change");
    text.git(&["merge", "wing"]);
    let shared = text.read(KEEP).matches("\"_tb_id\" \"1\"").count();
    assert_eq!(shared, 2, "git merges it as text");

    let bench = Bench::new().cloned();
    bench.stop(Way::Merge, KEEP, [HALL, &ours, &theirs]);
    merged(&bench, &[]);
    let found = ids(&bench.read(KEEP));
    assert_eq!(found.len(), 2);
    assert_ne!(found[0].1, found[1].1);
    let both = with_sconce(&with_sconce(HALL, "sconce", 400), "torch", 600);
    assert_eq!(held(&bench.read(KEEP)), held(&both));
}

#[test]
fn a_conflict_settled_in_the_map_keeps_the_rest_and_either_side_settles_it_whole() {
    let two = |lamp: u32, glow: u32| {
        applied(
            &lit(lamp, 0),
            &[&format!(
                "add light --origin 200,0,96 name=glow light={glow} _falloff_range=256 --undeclared"
            )],
        )
    };
    let theirs = with_sconce(&two(400, 80), "sconce", 600);
    let stop = || {
        let bench = Bench::new();
        bench.stop(Way::Merge, KEEP, [&two(200, 50), &two(300, 70), &theirs]);
        bench
    };

    let bench = stop();
    let said = refused(&bench);
    for name in ["lamp", "glow", "light@600,0,80"] {
        assert!(said.contains(name), "{name}: {said}");
    }
    assert_eq!(
        run(&bench, "set", KEEP, &["name:lamp", "light=400"]).code,
        0
    );
    let output = merged(&bench, &["--prefer", "ours"]);
    let wanted = with_sconce(&two(400, 70), "sconce", 600);
    assert_eq!(held(&bench.read(KEEP)), held(&wanted));
    assert!(
        output.stdout.contains("since git stopped"),
        "{}",
        output.stdout
    );

    let bench = stop();
    merged(&bench, &["--prefer", "theirs"]);
    assert_eq!(held(&bench.read(KEEP)), held(&theirs));
}

#[test]
fn a_cherry_pick_of_a_later_commit_brings_nothing_of_an_earlier_one() {
    let ours = with_sconce(&lit(200, 0), "sconce", 400);
    let wanted = with_sconce(&lit(200, 90), "sconce", 400);
    for crossed in [false, true] {
        let bench = two_branches(crossed);
        bench.save(KEEP, &lit(300, 0), "first");
        bench.save(KEEP, &lit(300, 90), "second");
        bench.checkout("main");
        bench.save(KEEP, &ours, "our change");
        bench.stops(&["cherry-pick", "wing"]);

        merged(&bench, &[]);

        assert_eq!(held(&bench.read(KEEP)), held(&wanted));
    }
}

/// [`merged_each_other`] from `lit(200, 0)`, and git stopped over `main`'s
/// next merge of `wing`.
fn crossed(ours: [&str; 2], theirs: [&str; 2], merge: &[&str]) -> Bench {
    let bench = merged_each_other(ours, theirs, &lit(200, 0));
    bench.stops(merge);
    bench
}

/// Two branches, `main` and `wing`, that each made the first of these of
/// `base`, then merged the other's and came to the second. Ends on `main`.
fn merged_each_other(ours: [&str; 2], theirs: [&str; 2], base: &str) -> Bench {
    let bench = Bench::new();
    bench.save(KEEP, base, "the base");
    bench.branch("wing", "main");
    bench.save(KEEP, theirs[0], "their first");
    bench.git(&["tag", "theirs"]);
    bench.checkout("main");
    bench.save(KEEP, ours[0], "our first");
    bench.git(&["tag", "ours"]);
    for (branch, other, then) in [("wing", "ours", theirs[1]), ("main", "theirs", ours[1])] {
        bench.checkout(branch);
        bench.stops(&["merge", other]);
        bench.save(KEEP, then, "their second");
    }
    bench
}

const BY_MERGE: &[&str] = &["merge", "wing"];
const BY_SQUASH: &[&str] = &["merge", "--squash", "wing"];

#[test]
fn an_undo_of_what_two_branches_merged_is_refused_and_new_work_merges() {
    let (ours_first, theirs_first) = (lit(250, 0), lit(200, 45));
    let sconce = with_sconce(&lit(250, 45), "sconce", 400);
    for by in [BY_MERGE, BY_SQUASH] {
        // `wing` sets the light back to the oldest value: no change by git's
        // own base.
        let back = lit(200, 45);
        let bench = crossed([&ours_first, &sconce], [&theirs_first, &back], by);
        let said = refused(&bench);
        assert!(said.contains("versions in common"), "{said}");
        // By the common version it goes by, the light is one side's change.
        let (_, sides) = said.split_once("    ours:\n").expect("ours");
        let (ours, theirs) = sides.split_once("    theirs:\n").expect("theirs");
        let changed = ["key: light\n", "250\n", "200\n"];
        let changes = [ours, theirs].map(|side| changed.iter().all(|part| side.contains(part)));
        let keeps = [ours, theirs].map(|side| side.contains("as commit "));
        assert!(changes[0] != changes[1], "{said}");
        assert_eq!(keeps, changes.map(|changes| !changes), "{said}");
        // Settled in the map by the values of theirs, it merges.
        let settled = with_sconce(&back, "sconce", 400);
        bench.write(KEEP, &settled);
        merged(&bench, &[]);
        assert_eq!(held(&bench.read(KEEP)), held(&settled));

        let torch = with_sconce(&lit(250, 45), "torch", 600);
        let bench = crossed([&ours_first, &sconce], [&theirs_first, &torch], by);
        merged(&bench, &[]);
        let both = with_sconce(&sconce, "torch", 600);
        assert_eq!(held(&bench.read(KEEP)), held(&both));
    }
}

// Regression: against the one of two common versions that held the light still,
// both sides took it out now, and each new light stood in for it.
#[test]
fn a_lamp_removed_before_two_branches_merged_each_other_is_replaced_by_neither() {
    let with = |text: &str, x: u32| {
        let light = format!("add light --origin {x},0,80 light={x} _falloff_range=256");
        applied(text, &[&light])
    };
    let base = with(&lit(200, 0), 400);
    let (removed, changed) = (lit(200, 0), with(&lit(250, 0), 400));
    let [first, second] = [500, 700].map(|x| with(&lit(250, 0), x));
    for (ours, theirs) in [(&removed, &changed), (&changed, &removed)] {
        let bench = merged_each_other([ours, &first], [theirs, &second], &base);
        bench.stops(BY_MERGE);
        let output = merged(&bench, &[]);
        assert!(!output.stderr.contains("removed"), "{}", output.stderr);
        assert_eq!(held(&bench.read(KEEP)), held(&with(&first, 700)));
    }
}

#[test]
fn a_removal_of_what_the_other_branch_had_added_is_refused_where_it_was_merged() {
    let added = with_sconce(&lit(200, 0), "sconce", 400);
    let both = with_sconce(&lit(250, 0), "sconce", 400);
    let more = with_sconce(&both, "torch", 600);
    for by in [BY_MERGE, BY_SQUASH] {
        let bench = crossed([&lit(250, 0), &lit(250, 0)], [&added, &more], by);
        let said = refused(&bench);
        assert!(said.contains("versions in common"), "{said}");
        // Against the version that lacks it, ours removed nothing.
        assert!(
            said.contains("as commit") && said.contains("added: 'group#1'"),
            "{said}"
        );
    }
}

#[test]
fn one_conflict_settled_two_ways_is_refused_though_one_is_the_oldest_value() {
    let (ours_first, theirs_first) = (lit(250, 0), lit(300, 0));
    // Byte for byte the oldest, git would take the other unasked.
    let oldest = with_sconce(&lit(200, 0), "sconce", 400);
    let new = lit(300, 90);
    for (ours, theirs) in [(&oldest, &new), (&new, &oldest)] {
        for by in [BY_MERGE, BY_SQUASH] {
            let bench = crossed([&ours_first, ours], [&theirs_first, theirs], by);
            let said = refused(&bench);
            assert!(said.contains("200") && said.contains("300"), "{said}");
        }
    }
}

#[test]
fn ours_back_at_a_common_version_is_judged_like_any_other() {
    let first = lit(250, 0);
    let theirs = with_sconce(&lit(250, 45), "sconce", 400);
    let bench = crossed([&first, &first], [&lit(200, 45), &theirs], BY_MERGE);
    let said = refused(&bench);
    assert!(said.contains("versions in common"), "{said}");
}

#[test]
fn an_undo_after_one_branch_renamed_the_map_is_refused() {
    const OLD: &str = "mod/maps/old.map";
    let bench = Bench::new();
    bench.save(OLD, &lit(200, 0), "the base");
    bench.branch("wing", "main");
    bench.git(&["mv", OLD, KEEP]);
    bench.commit("their first");
    bench.git(&["tag", "theirs"]);
    bench.checkout("main");
    bench.save(OLD, &lit(250, 0), "our first");
    bench.git(&["tag", "ours"]);
    for (branch, other) in [("main", "theirs"), ("wing", "ours")] {
        bench.checkout(branch);
        bench.git(&["merge", "-q", "--no-edit", other]);
        assert_eq!(bench.read(KEEP), lit(250, 0));
    }
    bench.save(KEEP, &lit(200, 0), "an undo");
    bench.checkout("main");
    bench.save(KEEP, &lit(250, 90), "our work");
    bench.stops(&["merge", "wing"]);

    let said = refused(&bench);

    assert!(said.contains("versions in common"), "{said}");
}

#[test]
fn lines_ending_in_crlf_on_disk_alone_stay_so_throughout() {
    let crlf = |text: &str| text.replace('\n', "\r\n");
    let [base, ours, theirs] = [lit(200, 0), lit(300, 0), lit(200, 90)];
    let texts = |on_disk: bool| {
        let bench = Bench::new();
        let end = |text: &str| {
            if on_disk {
                crlf(text)
            } else {
                text.to_string()
            }
        };
        bench.git(&[
            "config",
            "core.autocrlf",
            if on_disk { "true" } else { "false" },
        ]);
        bench.stop(Way::Merge, KEEP, [&end(&base), &end(&ours), &end(&theirs)]);
        merged(&bench, &[]);
        let both = bench.read(KEEP);
        // The file holds what the base does, written otherwise, so `theirs`
        // alone changed it.
        bench.write(KEEP, &end(&format!("{base}// by hand\n")));
        let output = merge(&bench, &[]);
        assert_eq!(output.code, 0, "{}", output.stderr);
        [both, bench.read(KEEP)]
    };
    let (lf, as_crlf) = (texts(false), texts(true));
    assert_eq!(as_crlf, lf.each_ref().map(|text| crlf(text)));
}

#[test]
fn a_file_changed_since_git_stopped_is_ours_and_the_report_lists_the_change() {
    let bench = Bench::new();
    bench.stop(
        Way::Merge,
        KEEP,
        [&lit(200, 0), &lit(300, 90), &lit(400, 0)],
    );
    assert!(refused(&bench).contains("light"));

    // An agent settles it in the map, with an ordinary verb.
    assert_eq!(
        run(&bench, "set", KEEP, &["name:lamp", "light=400"]).code,
        0
    );
    let output = merged(&bench, &[]);

    let (_, since) = output
        .stdout
        .split_once("since git stopped")
        .expect("the change");
    assert!(since.contains("300") && since.contains("400"), "{since}");
    assert_eq!(held(&bench.read(KEEP)), held(&lit(400, 90)));
}

#[test]
fn a_map_git_did_not_stop_over_refuses() {
    let bench = Bench::new();
    bench.save(KEEP, HALL, "the base");
    assert!(refused(&bench).contains("not stopped over this map"));
}

#[test]
fn two_branches_that_each_add_the_file_merge_where_it_is_alike() {
    for (theirs, merges) in [
        // The same map, its blank lines gone: other bytes.
        (HALL.replace("// entity 1\n", ""), true),
        (lit(300, 0), false),
    ] {
        let bench = Bench::new();
        bench.branch("wing", "main");
        bench.save(KEEP, &theirs, "their change");
        bench.checkout("main");
        bench.save(KEEP, &lit(200, 0), "our change");
        if merges {
            bench.save(KEEP, HALL, "our change, again");
        }
        bench.stops(&["merge", "wing"]);
        if merges {
            merged(&bench, &[]);
            assert_eq!(bench.read(KEEP), HALL);
        } else {
            let said = refused(&bench);
            assert!(said.contains("ours has `200`, theirs `300`"), "{said}");
        }
    }
}

/// `main`, whose map is the last the tool wrote, a light set in it, and
/// `wing`, which gave that light another key.
fn written_last() -> Bench {
    let bench = Bench::new();
    bench.save(KEEP, HALL, "the base");
    bench.branch("wing", "main");
    bench.save(
        KEEP,
        &hall(&[&["set", "name:lamp", "_falloff_range=99"]]),
        "their change",
    );
    bench.checkout("main");
    assert_eq!(
        run(&bench, "set", KEEP, &["name:lamp", "light=300"]).code,
        0
    );
    bench
}

#[test]
fn a_merge_after_git_stopped_keeps_the_record_of_the_last_write() {
    let both = hall(&[&["set", "name:lamp", "light=300", "_falloff_range=99"]]);
    for rebase in [false, true] {
        let bench = written_last();
        bench.commit("our change");
        if rebase {
            // Its `ours` is the other branch, whose write is the last one.
            bench.checkout("wing");
            bench.stops(&["rebase", "main"]);
        } else {
            bench.stops(&["merge", "wing"]);
        }

        let output = merged(&bench, &[]);

        assert_eq!(output.stderr, "");
        assert_eq!(held(&bench.read(KEEP)), held(&both));
        bench.git(&["add", "-A"]);
        bench.git(&[if rebase { "rebase" } else { "merge" }, "--continue"]);
        let read = run(&bench, "ls", KEEP, &[]);
        assert_eq!((read.code, read.stderr.as_str()), (0, ""));
    }
}

#[test]
fn a_merge_after_git_stopped_warns_of_a_last_write_that_was_reverted_before_it() {
    let bench = written_last();
    bench.git(&["checkout", "-q", "--", KEEP]);
    bench.save(KEEP, &lit(200, 90), "our change");
    bench.stops(&["merge", "wing"]);

    let output = merged(&bench, &[]);

    let (_, lost) = (output.stderr.split_once("Lost changes:")).expect("the lost write");
    assert!(lost.contains("name:lamp"), "{lost}");
    let read = run(&bench, "ls", KEEP, &[]);
    assert_eq!(read.code, 0);
    assert!(!read.stderr.contains("Lost changes:"), "{}", read.stderr);
}

#[test]
fn a_copy_that_a_later_commit_adds_joins_the_link_its_group_took_in_an_earlier_merge() {
    let bench = Bench::new();
    bench.save(KEEP, HALL, "the base");
    bench.branch("wing", "main");
    let one = with_sconce(HALL, "torch", 600);
    bench.save(KEEP, &one, "first");
    let two = applied(&one, &["clone group:torch --linked --by 0,128,0"]);
    bench.save(KEEP, &two, "second");
    bench.checkout("main");
    bench.save(KEEP, &with_sconce(HALL, "sconce", 400), "our change");
    bench.checkout("wing");
    bench.stops(&["rebase", "main"]);
    merged(&bench, &[]);
    bench.git(&["add", "-A"]);
    bench.stops(&["rebase", "--continue"]);

    merged(&bench, &[]);

    let wanted = applied(
        &with_sconce(&with_sconce(HALL, "sconce", 400), "torch", 600),
        &["clone group:torch --linked --by 0,128,0"],
    );
    assert_eq!(held(&bench.read(KEEP)), held(&wanted));
}

#[test]
fn a_lamp_removed_by_one_side_stays_gone_where_either_renamed_the_map() {
    const OLD: &str = "mod/maps/old.map";
    let removed = hall(&[&["remove", "name:lamp"]]);
    let set = hall(&[&["set", "name:start", "angle=90"]]);
    let both = edited(&Mod::new(), &removed, &[&["set", "name:start", "angle=90"]]);
    for renamer in ["main", "wing"] {
        let bench = Bench::new();
        bench.save(OLD, HALL, "the base");
        bench.branch("wing", "main");
        for (branch, text) in [("wing", &removed), ("main", &set)] {
            bench.checkout(branch);
            let file = if branch == renamer { KEEP } else { OLD };
            if branch == renamer {
                bench.git(&["mv", OLD, KEEP]);
            }
            bench.save(file, text, branch);
        }
        bench.stops(&["merge", "wing"]);

        merged(&bench, &[]);

        assert_eq!(held(&bench.read(KEEP)), held(&both), "{renamer}");
    }
}

#[test]
fn a_change_since_a_common_version_without_the_map_is_refused_not_lost() {
    let bench = Bench::new();
    bench.branch("wing", "main");
    bench.save(KEEP, &lit(200, 0), "the map");
    bench.git(&["tag", "theirs"]);
    bench.checkout("main");
    bench.save("other.txt", "other", "other work");
    bench.git(&["tag", "ours"]);
    let torch = with_sconce(&lit(200, 0), "torch", 600);
    for (branch, other, text) in [("wing", "ours", &torch), ("main", "theirs", &lit(300, 0))] {
        bench.checkout(branch);
        bench.git(&["merge", "-q", "--no-edit", other]);
        bench.save(KEEP, text, "later");
    }
    bench.stops(&["merge", "wing"]);

    let said = refused(&bench);

    assert!(said.contains("200") && said.contains("300"), "{said}");
    assert!(said.contains("torch") || said.contains("group#1"), "{said}");
}

#[test]
fn a_map_one_side_renamed_merges_under_its_new_name() {
    const OLD: &str = "mod/maps/old.map";
    for renamer in ["main", "wing"] {
        let bench = Bench::new();
        bench.save(OLD, &lit(200, 0), "the base");
        bench.branch("wing", "main");
        for (branch, text) in [("wing", lit(200, 90)), ("main", lit(300, 0))] {
            bench.checkout(branch);
            let file = if branch == renamer {
                bench.git(&["mv", OLD, KEEP]);
                KEEP
            } else {
                OLD
            };
            bench.save(file, &text, branch);
        }
        bench.stops(&["merge", "wing"]);

        merged(&bench, &[]);

        assert_eq!(held(&bench.read(KEEP)), held(&lit(300, 90)), "{renamer}");
    }
}

/// The command a report names to stage the map, run as a shell takes it.
#[cfg(unix)]
#[track_caller]
fn staged(bench: &Bench, said: &str) {
    let (_, add) = said.split_once("that the map is merged: ").expect("it");
    let line = add.lines().next().expect("the command");
    shell(bench, std::path::Path::new("/"), line);
}

#[cfg(unix)]
#[test]
fn a_map_in_a_submodule_merges_there() {
    let theirs = with_sconce(HALL, "torch", 600);
    let game = Bench::new();
    game.save("maps/keep.map", HALL, "the base");
    game.branch("wing", "main");
    game.save("maps/keep.map", &theirs, "their change");
    game.checkout("main");

    let bench = Bench::new();
    let source = game.root().display().to_string();
    let add = ["submodule", "add", "-q", &source, "mod"];
    bench.git(&[&["-c", "protocol.file.allow=always"][..], &add].concat());
    bench.commit("the game");
    for (key, value) in [("user.name", "test"), ("user.email", "test@example.com")] {
        bench.git(&["-C", "mod", "config", key, value]);
    }
    let ours = with_sconce(HALL, "sconce", 400);
    bench.write("mod/maps/keep.map", &ours);
    bench.git(&["-C", "mod", "commit", "-q", "-a", "-m", "our change"]);
    bench.run(&["-C", "mod", "merge", "origin/wing"]);

    let output = run(&bench, "merge", "mod/maps/keep.map", &[]);

    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(output.stdout.contains("their change"), "{}", output.stdout);
    let both = with_sconce(&ours, "torch", 600);
    assert_eq!(held(&bench.read("mod/maps/keep.map")), held(&both));
    let open = || bench.git(&["-C", "mod", "ls-files", "--unmerged"]);
    assert!(!open().is_empty());
    staged(&bench, &output.stdout);
    assert_eq!(open(), "");
}

// Git prints such a name quoted, its letters as bytes, unless told not to.
#[cfg(unix)]
#[test]
fn a_map_whose_name_has_letters_beyond_ascii_and_a_space_merges() {
    let file = "mod/maps/größe höhle.map";
    for way in [Way::Merge, Way::StashPop] {
        let bench = Bench::new();
        bench.stop(way, file, [&lit(200, 0), &lit(300, 0), &lit(200, 90)]);

        let output = run(&bench, "merge", file, &[]);

        assert_eq!(output.code, 0, "{}", output.stderr);
        assert_eq!(held(&bench.read(file)), held(&lit(300, 90)));
        staged(&bench, &output.stdout);
        assert_eq!(bench.git(&["ls-files", "--unmerged"]), "");
    }
}

#[cfg(unix)]
#[test]
fn a_merge_run_from_a_hook_of_another_repository_reads_the_maps_own() {
    use std::os::unix::fs::PermissionsExt;

    let bench = Bench::new();
    let texts = [lit(200, 0), lit(300, 0), lit(200, 90)];
    bench.stop(Way::Merge, KEEP, texts.each_ref().map(String::as_str));
    // A linked work tree, whose hooks git gives a `GIT_DIR` too.
    let other = Bench::new();
    other.git(&["worktree", "add", "-q", "linked"]);
    let hook = other.write(
        ".git/hooks/pre-commit",
        "#!/bin/sh\ntest -n \"$GIT_DIR\" && test -n \"$GIT_INDEX_FILE\" || exit 9\n\
         \"$POSTRETRO\" map merge \"$MAP\"\n",
    );
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("it is set");
    let before = bench.state();

    let mut commit = Command::new("git");
    commit
        .arg("-C")
        .arg(other.path("linked"))
        .args(["commit", "--allow-empty", "-m", "work"])
        .env("POSTRETRO", built_binary("postretro"))
        .env(
            "POSTRETRO_MAP_CACHE_DIR",
            bench.root().with_file_name("cache"),
        )
        .env("MAP", bench.path(KEEP));
    let output = other.isolate(&mut commit).output().expect("git runs");

    assert!(output.status.success(), "{output:?}");
    assert_eq!(held(&bench.read(KEEP)), held(&lit(300, 90)));
    assert_eq!(bench.state(), before);
}

#[test]
fn a_stop_over_two_map_formats_is_refused_with_the_command_that_writes_the_versions_out() {
    let [base, ours, theirs] = [lit(200, 0), lit(300, 0), lit(200, 90)];
    let theirs = standard(&theirs);
    let bench = Bench::new();
    bench.stop(Way::Merge, KEEP, [&base, &ours, &theirs]);

    let said = refused(&bench);

    for part in [
        "\"their change\" (branch wing)) is in format Standard",
        "are in format Valve",
        " checkout-index --temp --stage=all -- ",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
}

/// The three versions of a stop as files beside the repository.
fn versions(bench: &Bench, texts: [&str; 3]) -> [String; 3] {
    let files = ["base.map", "ours.map", "theirs.map"].map(|name| {
        let file = bench.root().with_file_name(name);
        file.to_str().expect("a path in UTF-8").to_string()
    });
    for (file, text) in files.iter().zip(texts) {
        std::fs::write(file, text).expect("a file writes");
    }
    files
}

#[test]
fn a_squash_that_names_no_commit_merges_by_name_and_is_told_of_the_git_add_alone() {
    let texts = [lit(200, 0), lit(300, 0), lit(200, 90)];
    let texts = texts.each_ref().map(String::as_str);
    let bench = Bench::new();
    bench.stop(Way::Squash, KEEP, texts);
    bench.write(".git/SQUASH_MSG", "squashed\n");
    assert!(refused(&bench).contains("merge <base> <ours> <theirs>"));
    let [base, _, theirs] = versions(&bench, texts);

    let output = tool(
        &bench,
        "merge",
        &[&base, KEEP, &theirs, "-o", KEEP, "--json"],
    );

    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(held(&bench.read(KEEP)), held(&lit(300, 90)));
    // Once, though the map is both read and written.
    let told = "git is stopped over this map";
    assert_eq!(output.stderr.matches(told).count(), 1, "{}", output.stderr);
    assert!(output.stderr.contains("`git add` alone"));
    let json: serde_json::Value = serde_json::from_str(&output.stdout).expect("json");
    assert_eq!(json["warnings"].to_string().matches(told).count(), 1);
}

#[test]
fn a_merge_done_again_after_an_abort_loses_nothing() {
    let bench = Bench::new();
    let named = hall(&[&["set", "name:lamp", "label=sun"]]);
    bench.stop(Way::Merge, KEEP, [&lit(200, 0), &lit(300, 0), &named]);
    let first = merged(&bench, &["--prefer", "ours"]);
    assert_eq!(first.stderr, "");
    let text = bench.read(KEEP);
    bench.git(&["merge", "--abort"]);
    bench.stops(&["merge", "wing"]);

    let again = merged(&bench, &["--prefer", "ours"]);

    assert_eq!(again.stderr, "");
    assert_eq!(bench.read(KEEP), text);
}
