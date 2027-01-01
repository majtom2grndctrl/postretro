//! The common versions of a stop where two branches merged each other.
//!
//! See: context/lib/testing_guide.md

use super::bench::Bench;
use super::{KEEP, bases, lit, refused, stopped};

const OLD: &str = "mod/maps/old.map";

/// Two branches that each changed a light and then merged the other's
/// commit, so that both commits are common and neither is the older. Ends on
/// `main`, each branch holding both changes. `wing` first renames the map to
/// [`KEEP`] where `renames`.
fn merged_each_other(renames: bool) -> Bench {
    let bench = Bench::new();
    let start = if renames { OLD } else { KEEP };
    bench.save(start, &lit(300, 300), "the base");
    bench.branch("wing", "main");
    if renames {
        bench.git(&["mv", OLD, KEEP]);
        bench.commit("their first");
    } else {
        bench.save(KEEP, &lit(300, 100), "their first");
    }
    bench.git(&["tag", "theirs"]);
    bench.checkout("main");
    bench.save(start, &lit(200, 300), "our first");
    bench.git(&["tag", "ours"]);
    let both = if renames {
        lit(200, 300)
    } else {
        lit(200, 100)
    };
    for (branch, other) in [("main", "theirs"), ("wing", "ours")] {
        bench.checkout(branch);
        bench.run(&["merge", other]);
        bench.save(KEEP, &both, "both");
    }
    bench.checkout("main");
    bench
}

/// The subjects and texts of the common versions, in a fixed order.
fn common(bench: &Bench) -> Vec<(String, Option<String>)> {
    let found = stopped(bench);
    let mut common: Vec<_> = bases(&found)
        .into_iter()
        .map(|(name, text)| {
            let subject = name.split('"').nth(1).unwrap_or(name);
            (subject.to_string(), text.map(str::to_string))
        })
        .collect();
    common.sort();
    common
}

fn named(versions: &[(&str, String)]) -> Vec<(String, Option<String>)> {
    (versions.iter())
        .map(|(name, text)| (name.to_string(), Some(text.clone())))
        .collect()
}

#[test]
fn branches_that_merged_each_other_give_every_common_version() {
    for squash in [false, true] {
        let bench = merged_each_other(false);
        // `wing` puts the light `main` changed back to the oldest value.
        bench.checkout("wing");
        bench.save(KEEP, &lit(300, 50), "an undo");
        bench.checkout("main");
        bench.save(KEEP, &lit(200, 80), "our work");
        let merge: &[&str] = if squash {
            &["merge", "--squash", "wing"]
        } else {
            &["merge", "wing"]
        };
        bench.stops(merge);
        assert_eq!(
            common(&bench),
            named(&[("our first", lit(200, 300)), ("their first", lit(300, 100)),]),
            "squash: {squash}"
        );
    }
}

#[test]
fn a_replayed_commit_has_its_parent_alone_as_its_base() {
    let bench = merged_each_other(false);
    bench.checkout("wing");
    bench.save(KEEP, &lit(200, 50), "their work");
    bench.checkout("main");
    bench.save(KEEP, &lit(150, 100), "our work");
    bench.stops(&["cherry-pick", "wing"]);
    assert_eq!(common(&bench), named(&[("both", lit(200, 100))]));

    bench.git(&["cherry-pick", "--abort"]);
    bench.checkout("wing");
    bench.stops(&["rebase", "--onto", "main", "wing~1"]);
    assert_eq!(common(&bench), named(&[("both", lit(200, 100))]));
}

#[test]
fn a_common_version_from_before_a_rename_is_read_under_its_old_name() {
    let bench = merged_each_other(true);
    bench.checkout("wing");
    bench.save(KEEP, &lit(300, 50), "an undo");
    bench.checkout("main");
    bench.save(KEEP, &lit(200, 80), "our work");
    bench.stops(&["merge", "wing"]);
    assert_eq!(
        common(&bench),
        named(&[("our first", lit(200, 300)), ("their first", lit(300, 300)),])
    );
}

#[test]
fn a_common_version_that_never_had_the_map_has_no_text() {
    let bench = Bench::new();
    bench.branch("wing", "main");
    bench.save("note.txt", "theirs", "their first");
    bench.git(&["tag", "theirs"]);
    bench.checkout("main");
    bench.save(KEEP, &lit(300, 300), "our first");
    bench.git(&["tag", "ours"]);
    bench.git(&["merge", "-q", "--no-edit", "theirs"]);
    bench.checkout("wing");
    bench.git(&["merge", "-q", "--no-edit", "ours"]);
    bench.save(KEEP, &lit(300, 100), "their work");
    bench.checkout("main");
    bench.save(KEEP, &lit(200, 300), "our work");
    bench.stops(&["merge", "wing"]);
    let mut expected = named(&[("our first", lit(300, 300))]);
    expected.push(("their first".to_string(), None));
    assert_eq!(common(&bench), expected);
}

// The index holds a version older than each common one, so a comparison with
// it alone misses that the file took a common version whole.
#[test]
fn a_file_put_back_to_any_common_version_is_refused() {
    let bench = merged_each_other(false);
    bench.checkout("wing");
    bench.save(KEEP, &lit(300, 50), "an undo");
    bench.checkout("main");
    bench.save(KEEP, &lit(200, 80), "our work");
    bench.stops(&["merge", "wing"]);
    for (text, name) in [(lit(200, 300), "our first"), (lit(300, 100), "their first")] {
        bench.write(KEEP, &text);
        let refusal = refused(&bench);
        assert!(
            refusal.contains(&format!("\"{name}\" has, byte for byte")),
            "{refusal}"
        );
    }
}

// Where `ours` is itself a common version, the file is as git left it.
#[test]
fn ours_equal_to_a_common_version_is_read_like_any_other() {
    let bench = merged_each_other(false);
    bench.checkout("wing");
    bench.save(KEEP, &lit(300, 50), "an undo");
    bench.checkout("main");
    bench.save(KEEP, &lit(200, 300), "back to our first");
    bench.stops(&["merge", "wing"]);
    let found = stopped(&bench);
    assert_eq!(found.stopped_with, None);
    assert_eq!(found.ours.text, lit(200, 300));
    assert_eq!(found.bases.len(), 2);
}
