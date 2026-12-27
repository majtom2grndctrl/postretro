//! The references of `references.map` through recipes, whose lines each judge
//! nothing for good: what one line breaks a later one may mend, hide or undo.
//!
//! See: context/lib/testing_guide.md

use super::clone_tests::ok;
use super::tests::{Bench, assert_refused_unchanged};
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

pub(super) const REFERENCES: &str = include_str!("../../../../tests/fixtures/map/references.map");

/// What a recipe on the fixture says of redirected references.
pub(super) fn redirects(output: &Output) -> Vec<&str> {
    let lines = output.stdout.lines().chain(output.stderr.lines());
    lines
        .filter(|line| line.contains(" now reaches ") || line.contains(" now finds "))
        .collect()
}

#[track_caller]
fn refuses(lines: &[&str], says: &[&str]) {
    let bench = Bench::new(REFERENCES);
    let output = bench.apply(&lines.join("\n"), &[]);
    assert_refused_unchanged(&bench, REFERENCES, &output, says);
}

#[track_caller]
pub(super) fn written(lines: &[&str]) -> (Bench, Output) {
    let bench = Bench::new(REFERENCES);
    let output = bench.apply(&lines.join("\n"), &[]);
    ok(&output);
    (bench, output)
}

const EXIT_OLD: &str = "set label:exit1 name=old";
const LOBBY: &str = "set label:exit0 name=lobby --with-refs";

// Regression: a later --with-refs rewrote a reference an earlier line had cut,
// and the run passed without a word of what it first reached. It follows what
// it reached in the map as read, so another's new name is none of its own.
#[test]
fn with_refs_hides_no_reference_an_earlier_line_cut() {
    let fell = "label:seamless1: target = exit; it now finds label:exit2";
    refuses(
        &[EXIT_OLD, LOBBY],
        &[
            "line 1: renaming `exit` to `old` on label:exit1",
            fell,
            "pass --with-refs",
        ],
    );
    refuses(
        &["remove label:exit1", LOBBY],
        &["line 1: label:exit1 no longer carries `exit`", fell],
    );
    // Rewritten twice, or copied, it is as broken.
    refuses(
        &[EXIT_OLD, LOBBY, "set label:exit0 name=foyer --with-refs"],
        &["line 1: renaming", "label:seamless1: target = exit"],
    );
    refuses(
        &[
            EXIT_OLD,
            LOBBY,
            "two = clone label:seamless1 --by 0,64,0",
            "set trigger_teleport[336,16,8..368,48,40] target=old",
            "set @two landmark=mark",
        ],
        &["line 1: renaming", "target = exit"],
    );
    // The way out it names.
    let (bench, _) = written(&["set label:exit1 name=old --with-refs", LOBBY]);
    assert!(bench.text().contains("\"target\" \"old\""));
}

#[test]
fn an_authors_own_line_mends_a_reference_an_earlier_line_cut() {
    for target in ["old", "hall"] {
        let mend = format!("set label:seamless1 target={target}");
        let (bench, _) = written(&[EXIT_OLD, LOBBY, &mend]);
        assert!(bench.text().contains(&format!("\"target\" \"{target}\"")));
    }
    written(&[EXIT_OLD, LOBBY, "remove label:seamless1"]);
}

// Regression: a name taken on a later line was judged by what the reference
// reached between two lines, not in the map as read.
#[test]
fn a_name_taken_after_its_owner_lost_it_writes_in_any_order() {
    let named = |name: &str| {
        format!(
            "add teleport_destination --origin 740,128,82 name={name} label=spare --into group#1"
        )
    };
    let take = "set label:spare name=exit";
    let (spare, exit) = (named("spare"), named("exit"));
    let mut texts = Vec::new();
    for lines in [
        &[&spare, EXIT_OLD, take][..],
        &[&spare, take, EXIT_OLD],
        &[EXIT_OLD, &spare, take],
        &[EXIT_OLD, &exit],
        &[&exit, EXIT_OLD],
    ] {
        let (bench, output) = written(lines);
        let said = redirects(&output).join("\n");
        let turned = "label:seamless1: target = exit now reaches label:spare";
        assert!(said.contains(turned), "{lines:?}: {said}");
        assert!(said.contains("it reached label:exit1 before"), "{said}");
        texts.push((bench.text(), said));
    }
    assert!(texts.windows(2).all(|two| two[0] == two[1]));

    // So does a copy of one the run removed, and one made anew at the same
    // address needs no word. A copy of one renamed hides no loss.
    let copy = "two = clone label:exit1 --by 0,0,32";
    let own = "set @two label=spare";
    let (_, output) = written(&[copy, own, "remove label:exit1"]);
    let said = redirects(&output).join("\n");
    assert!(
        said.contains("target = exit now reaches label:spare"),
        "{said}"
    );
    let anew = "add teleport_destination --origin 740,128,82 name=exit label=exit1 --into group#1";
    let (_, output) = written(&["remove label:exit1", anew]);
    assert_eq!(redirects(&output), [""; 0]);
    refuses(&[copy, own, EXIT_OLD], &["renaming `exit` to `old`"]);

    // An existing entity that takes the name from one that keeps it refuses,
    // whatever else came nearer in between.
    let near = "add teleport_destination --origin 740,128,82 name=mark label=mm --into group#3";
    let bench = Bench::new(REFERENCES);
    let own = "add teleport_destination --origin 744,128,82 name=own label=own --into group#3";
    ok(&bench.apply(own, &[]));
    let before = bench.text();
    let take = "set label:own name=mark";
    for lines in [&[take][..], &[near, take], &[take, near]] {
        let output = bench.apply(&lines.join("\n"), &[]);
        assert_refused_unchanged(
            &bench,
            &before,
            &output,
            &[
                "naming label:own `mark` takes map references from what they reached, label:mark1",
                "first `set label:mark1 name=<another> --with-refs`",
            ],
        );
    }
    // The way out it names.
    let first = "set label:mark1 name=own_mark --with-refs";
    ok(&bench.apply(&[first, near, take].join("\n"), &[]));
}

/// Each order of `lines`.
pub(super) fn orders<'l>(lines: &[&'l str]) -> Vec<Vec<&'l str>> {
    let Some((&first, rest)) = lines.split_first() else {
        return vec![Vec::new()];
    };
    let rest = orders(rest);
    rest.iter()
        .flat_map(|order| {
            (0..=order.len()).map(move |at| {
                let mut order = order.clone();
                order.insert(at, first);
                order
            })
        })
        .collect()
}

#[test]
fn lines_that_lead_to_one_map_get_one_verdict() {
    let loose = "add teleport_destination --origin 0,64,64 name=exit label=spare";
    let near = "add teleport_destination --origin 740,128,82 name=mark label=mm --into group#3";
    for (lines, code) in [
        // A new exit further out stands in for the old one.
        (&[EXIT_OLD, "remove label:exit0", loose][..], 0),
        // The author's own exit further out does not.
        (&[EXIT_OLD, "set label:hall0 _tags=a"], 1),
        (&[EXIT_OLD, "remove label:exit0"], 1),
        (&["remove label:exit1", loose], 1),
        // Moved together, or apart, the two are the author's affair.
        (&[EXIT_OLD, "put label:exit0 --into group#1"], 0),
        (&[EXIT_OLD, "put label:seamless1 --into group#2"], 0),
        (&[EXIT_OLD, "group label:exit0 --name lobby"], 1),
        (&[near, "remove label:mark1"], 0),
        (
            &[near, "set label:mark1 name=old", "set label:mark2 name=far"],
            1,
        ),
        (&[near, "set label:m0 message=hi --undeclared"], 0),
    ] {
        let mut told: Option<(String, Vec<String>)> = None;
        for order in orders(lines) {
            let bench = Bench::new(REFERENCES);
            let output = bench.apply(&order.join("\n"), &[]);
            assert_eq!(output.code, code, "{order:?}: {}", output.stderr);
            if code == 0 {
                let said = redirects(&output).into_iter().map(str::to_string);
                let now = (bench.text(), said.collect());
                let first = told.get_or_insert_with(|| now.clone());
                assert_eq!(*first, now, "{order:?}");
            }
        }
    }
}

/// What a line added and a later one took away leaves things as they were.
#[test]
fn a_name_a_line_gave_and_a_later_one_took_back_writes() {
    let near = "add teleport_destination --origin 740,128,82 name=mark label=mm --into group#3";
    let (_, output) = written(&[near, "set label:mm name=z"]);
    assert_eq!(redirects(&output), [""; 0]);
    let (_, output) = written(&[near, "remove label:mm"]);
    assert_eq!(redirects(&output), [""; 0]);
}

/// Whoever takes the name of a waypoint that went may turn a path back on
/// itself, which no build takes.
#[test]
fn a_path_turned_into_a_loop_is_a_warning() {
    let point = |at: usize, name: &str, next: &str| {
        let origin = format!("0 0 {}", at * 64);
        let keys = [
            ("classname", "kinematic_waypoint"),
            ("label", name),
            ("name", name),
            ("next", next),
            ("origin", &origin),
        ];
        entity(at, &keys, &[])
    };
    let keys = [
        ("classname", "kinematic_mover"),
        ("name", "lift"),
        ("path", "s1"),
    ];
    let text = map(&[
        worldspawn(&[]),
        entity(1, &keys, &[plain([0.0; 3], [16.0; 3])]),
        point(2, "s1", "s2"),
        point(3, "s2", "s3"),
        point(4, "s3", ""),
    ]);
    let lines = ["remove label:s3", "set label:s1 name=s3 --with-refs"];
    for lines in [lines, [lines[1], lines[0]]] {
        let output = Bench::new(&text).apply(&lines.join("\n"), &[]);
        ok(&output);
        let said = redirects(&output).join("\n");
        assert!(
            said.contains("warning: label:s2: next = s3 now reaches label:s1"),
            "{said}"
        );
        assert!(
            said.contains("in a loop, and the build refuses that"),
            "{said}"
        );
    }
    // One no mover takes builds.
    let idle = text.replace("\"path\" \"s1\"", "\"path\" \"s4\"");
    let output = Bench::new(&idle).apply(&lines.join("\n"), &[]);
    let said = redirects(&output).join("\n");
    assert!(!said.contains("in a loop"), "{said}");
}
