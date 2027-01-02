//! Each way git stops over a map, read as the three versions to merge.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Bench, WAYS, Way};
use super::{KEEP, bases, lit, read, stopped, versions};
use crate::map::git::stop;

/// A name with each commit's hash left out, once it is found to be that of a
/// commit with the subject beside it.
fn unhashed(bench: &Bench, name: &str) -> String {
    let all = bench.git(&["log", "--all", "--reflog", "--format=commit %h \"%s\""]);
    let titled = all.lines().find(|line| name.contains(line));
    let Some(titled) = titled else {
        return name.to_string();
    };
    let subject = titled.split_once('"').expect("a subject").1;
    name.replace(titled, &format!("commit \"{subject}"))
}

#[test]
fn every_way_git_stops_gives_the_three_versions_each_named_by_its_commit() {
    let on_main = "commit \"our change\" (branch main)";
    let on_wing = "commit \"their change\" (branch wing)";
    let the_base = "commit \"the base\"";
    let stash = "the stash stash@{0} \"On main: their change\"";
    for way in WAYS {
        let [ours_name, theirs_name, base_name] = match way {
            Way::Merge | Way::Squash | Way::CherryPick | Way::Rebase => {
                [on_main, on_wing, the_base]
            }
            Way::Revert => [
                on_main,
                "the revert of commit \"their change\"",
                "commit \"their change\"",
            ],
            Way::StashPop | Way::StashApply => [on_main, stash, the_base],
            Way::Autostash => [
                "commit \"other work\" (branch wing)",
                "the stash stash@{0} \"autostash\"",
                "commit \"other work\"",
            ],
        };
        let bench = Bench::new();
        let [base, ours, theirs] = versions();
        bench.stop(way, KEEP, [&base, &ours, &theirs]);
        let found = stopped(&bench);
        let names = [&found.ours.name, &found.theirs.name, &found.bases[0].name];
        let names = names.map(|name| unhashed(&bench, name));
        assert_eq!(names, [ours_name, theirs_name, base_name], "{way:?}");
        assert_eq!(found.bases.len(), 1, "{way:?}");
        assert_eq!(found.bases[0].text, Some(base), "{way:?}");
        assert_eq!(found.ours.text, ours, "{way:?}");
        assert_eq!(found.theirs.text, theirs, "{way:?}");
        assert_eq!(found.stopped_with, None, "{way:?}");
        assert!(found.add.ends_with(&format!("add -- '{KEEP}'")), "{way:?}");
    }
}

#[test]
fn a_rebase_of_two_commits_stops_at_the_second_over_its_own_change() {
    let bench = Bench::new();
    bench.save(KEEP, &lit(300, 300), "the base");
    bench.branch("wing", "main");
    bench.save(KEEP, &lit(300, 100), "first");
    bench.save(KEEP, &lit(300, 50), "second");
    bench.checkout("main");
    bench.save(KEEP, &lit(200, 300), "our change");
    bench.checkout("wing");
    bench.stops(&["rebase", "main"]);
    bench.write(KEEP, &lit(200, 100));
    bench.git(&["add", "-A"]);
    bench.stops(&["rebase", "--continue"]);

    let found = stopped(&bench);
    assert!(found.theirs.name.ends_with("\"second\" (branch wing)"));
    assert!(
        found.ours.name.ends_with("\"first\""),
        "{}",
        found.ours.name
    );
    assert!(found.bases[0].name.ends_with("\"first\""));
    assert_eq!(found.ours.text, lit(200, 100));
    assert_eq!(found.bases[0].text, Some(lit(300, 100)));
    assert_eq!(found.theirs.text, lit(300, 50));
}

// It merges as text and heeds no `*.map -merge` while its patch applies. Where
// it does not, git stops as any other rebase does.
#[test]
fn a_rebase_by_patches_that_stops_names_the_commit_it_replays() {
    let bench = Bench::new();
    bench.save(KEEP, &lit(300, 300), "the base");
    bench.branch("wing", "main");
    bench.save(KEEP, &lit(100, 300), "their change");
    bench.checkout("main");
    bench.save(KEEP, &lit(200, 300), "our change");
    bench.checkout("wing");
    bench.stops(&["rebase", "--apply", "main"]);
    let found = stopped(&bench);
    assert_eq!(
        unhashed(&bench, &found.theirs.name),
        "commit \"their change\" (branch wing)"
    );
    assert_eq!(found.ours.text, lit(200, 300));
    assert_eq!(found.bases[0].text, Some(lit(300, 300)));
}

// A finished rebase leaves `REBASE_HEAD`, and a stash is kept after it
// conflicts, so a later stop finds marks that are not its own.
#[test]
fn a_mark_left_by_an_earlier_stop_names_no_side_of_this_one() {
    let bench = Bench::new();
    let [base, ours, theirs] = versions();
    bench.stop(Way::Rebase, KEEP, [&base, &ours, &theirs]);
    bench.write(KEEP, &lit(200, 100));
    bench.git(&["add", "-A"]);
    bench.git(&["rebase", "--continue"]);
    for (second, message) in [(7, "wanted"), (2, "unrelated")] {
        bench.write(KEEP, &lit(200, second));
        bench.git(&["stash", "push", "-q", "-m", message]);
    }
    bench.save(KEEP, &lit(9, 100), "later");
    bench.stops(&["stash", "apply", "stash@{1}"]);
    let found = stopped(&bench);
    assert_eq!(found.theirs.name, "the stash stash@{1} \"On wing: wanted\"");
    assert_eq!(found.bases[0].text, Some(lit(200, 100)));
}

#[test]
fn a_side_git_records_no_commit_for_says_so() {
    let bench = Bench::new();
    let [base, ours, theirs] = versions();
    bench.save(KEEP, &base, "the base");
    bench.branch("wing", "main");
    bench.save(KEEP, &theirs, "their change");
    bench.checkout("main");
    bench.save(KEEP, &ours, "our change");
    bench.stops(&["cherry-pick", "--no-commit", "wing"]);
    let found = stopped(&bench);
    assert_eq!(
        found.theirs.name,
        "the version git brought in, whose commit it does not record"
    );
    assert_eq!(
        bases(&found),
        [("the common version git stored", Some(&*base))]
    );
}

#[test]
fn a_file_edited_since_the_stop_is_ours_beside_what_git_stopped_with() {
    let bench = Bench::new();
    let [base, ours, theirs] = versions();
    bench.stop(Way::Merge, KEEP, [&base, &ours, &theirs]);
    bench.write(KEEP, &lit(150, 100));
    let found = stopped(&bench);
    assert_eq!(found.ours.text, lit(150, 100));
    assert_eq!(found.stopped_with, Some(ours));
}

#[test]
fn a_map_one_side_renamed_is_read_under_its_new_name() {
    let [base, ours, theirs] = versions();
    for renamer in ["main", "wing"] {
        let bench = Bench::new();
        bench.save("mod/maps/old.map", &base, "the base");
        bench.branch("wing", "main");
        for (branch, text, subject) in [
            ("wing", &theirs, "their change"),
            ("main", &ours, "our change"),
        ] {
            bench.checkout(branch);
            let name = if branch == renamer {
                bench.git(&["mv", "mod/maps/old.map", KEEP]);
                KEEP
            } else {
                "mod/maps/old.map"
            };
            bench.save(name, text, subject);
        }
        bench.stops(&["merge", "wing"]);
        let found = stopped(&bench);
        assert_eq!(found.ours.text, ours, "{renamer} renamed it");
        assert_eq!(found.theirs.text, theirs, "{renamer} renamed it");
        assert_eq!(found.bases.len(), 1, "{renamer} renamed it");
        assert_eq!(
            found.bases[0].text,
            Some(base.clone()),
            "{renamer} renamed it"
        );
    }
}

#[test]
fn a_file_both_sides_added_has_a_base_without_the_map() {
    let bench = Bench::new();
    bench.branch("wing", "main");
    bench.save(KEEP, &lit(300, 100), "their change");
    bench.checkout("main");
    bench.save(KEEP, &lit(200, 300), "our change");
    bench.stops(&["merge", "wing"]);
    let found = stopped(&bench);
    let [base] = &found.bases[..] else {
        panic!("{:?}", bases(&found));
    };
    assert_eq!(
        unhashed(&bench, &base.name),
        "commit \"merge maps by content\""
    );
    assert_eq!(base.text, None);
}

#[test]
fn line_ends_git_converts_are_no_change_since_the_stop() {
    let crlf = |text: &str| text.replace('\n', "\r\n");
    let bench = Bench::new();
    bench.git(&["config", "core.autocrlf", "true"]);
    let [base, ours, theirs] = versions();
    bench.stop(
        Way::Merge,
        KEEP,
        [&crlf(&base), &crlf(&ours), &crlf(&theirs)],
    );
    let found = stopped(&bench);
    assert_eq!(found.ours.text, crlf(&ours), "the file as it is on disk");
    assert_eq!(found.theirs.text, theirs, "a version as git stored it");
    assert_eq!(found.bases[0].text, Some(base));
    assert_eq!(found.stopped_with, None);

    bench.git(&["checkout", "--theirs", "--", KEEP]);
    assert_eq!(bench.read(KEEP), crlf(&theirs));
    assert!(read(&bench).is_err(), "the file holds `theirs`, in CRLF");
}

// `git hash-object` turns CRLF to LF here, though the index holds CRLF, so by
// it alone each version reads as one nobody has.
#[test]
fn a_map_stored_with_crlf_before_git_converted_line_ends_reads_unchanged() {
    let crlf = versions().map(|text| text.replace('\n', "\r\n"));
    let bench = Bench::new();
    bench.save(KEEP, &crlf[0], "stored with CRLF");
    bench.git(&["config", "core.autocrlf", "true"]);
    bench.branch("wing", "main");
    bench.save(KEEP, &crlf[2], "their change");
    bench.checkout("main");
    bench.save(KEEP, &crlf[1], "our change");
    bench.stops(&["merge", "wing"]);
    assert_eq!(stopped(&bench).stopped_with, None);
    bench.git(&["checkout", "--theirs", "--", KEEP]);
    assert!(read(&bench).is_err(), "the file holds `theirs`");
}

#[test]
fn a_linked_work_tree_reads_its_own_stop() {
    let bench = Bench::new();
    let [base, ours, theirs] = versions();
    bench.save(KEEP, &base, "the base");
    bench.branch("wing", "main");
    bench.save(KEEP, &theirs, "their change");
    bench.checkout("main");
    bench.save(KEEP, &ours, "our change");
    bench.git(&["worktree", "add", "-q", "-b", "side", "../side", "main"]);
    let side = bench.root().join("../side");
    let side = side.to_str().expect("a UTF-8 path");
    bench.run(&["-C", side, "merge", "wing"]);
    let found = stop(&std::path::Path::new(side).join(KEEP));
    let found = found.unwrap_or_else(|refusal| panic!("{refusal}"));
    assert!(found.ours.name.contains("our change"));
    assert!(
        found
            .theirs
            .name
            .ends_with("\"their change\" (branch wing)")
    );
    let elsewhere = super::refused(&bench);
    assert!(elsewhere.starts_with("git is not stopped over this map"));
}
