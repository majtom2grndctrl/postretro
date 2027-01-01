//! `merge <map>` over the merges git stops, in real repositories.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;

use super::bench::{HALL, applied, edited};
use crate::map::editor::Detection;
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
    for way in WAYS {
        let bench = Bench::new();
        let [ours, theirs] = [
            with_sconce(HALL, "sconce", 400),
            with_sconce(HALL, "sconce", 600),
        ];
        assert_eq!(ids(&ours), ids(&theirs), "both took the next free id");
        bench.stop(way, KEEP, [HALL, &ours, &theirs]);
        let onto = bench.read(KEEP);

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
        let said = output.stdout.replace("ours is ", "");
        assert!(
            said.contains("their change") || said.contains("autostash"),
            "{way:?}: {said}"
        );

        let again = merged(&bench, &[]);
        assert!(
            again.stdout.contains("Nothing changed"),
            "{way:?}: {}",
            again.stdout
        );
        assert_eq!(bench.read(KEEP), text, "{way:?}");
    }
}

#[test]
fn a_rebase_of_two_commits_stops_at_the_second_over_its_own_change_alone() {
    let bench = Bench::new();
    bench.save(KEEP, &lit(200, 0), "the base");
    bench.branch("wing", "main");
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

    let bench = Bench::new();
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
        let text = applied(
            &lit(lamp, 0),
            &[&format!(
                "add light --origin 200,0,96 name=glow light={glow} _falloff_range=256 --undeclared"
            )],
        );
        text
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
    let bench = Bench::new();
    bench.save(KEEP, &lit(200, 0), "the base");
    bench.branch("wing", "main");
    bench.save(KEEP, &lit(300, 0), "first");
    bench.save(KEEP, &lit(300, 90), "second");
    bench.checkout("main");
    bench.save(
        KEEP,
        &with_sconce(&lit(200, 0), "sconce", 400),
        "our change",
    );
    bench.stops(&["cherry-pick", "wing"]);

    merged(&bench, &[]);

    let wanted = with_sconce(&lit(200, 90), "sconce", 400);
    assert_eq!(held(&bench.read(KEEP)), held(&wanted));
}

/// Two branches, `main` and `wing`, that each made the first of these, then
/// merged the other's and came to the second. Ends with git stopped over
/// `main`'s merge of `wing`.
fn crossed(ours: [&str; 2], theirs: [&str; 2], merge: &[&str]) -> Bench {
    let bench = Bench::new();
    bench.save(KEEP, &lit(200, 0), "the base");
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
    bench.stops(merge);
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

#[test]
fn a_merge_after_git_stopped_keeps_the_record_of_the_last_write() {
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
    bench.commit("our change");
    bench.checkout("wing");
    // `ours` of a rebase is the other branch, whose write is the last one.
    bench.stops(&["rebase", "main"]);

    let output = merged(&bench, &[]);

    assert_eq!(output.stderr, "");
    bench.git(&["add", "-A"]);
    bench.git(&["rebase", "--continue"]);
    let read = run(&bench, "ls", KEEP, &[]);
    assert_eq!((read.code, read.stderr.as_str()), (0, ""));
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
