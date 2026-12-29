//! Every refusal over a link or a lock, reached by a run, and the way past
//! each names, walked.
//!
//! See: context/lib/testing_guide.md

use std::rc::Rc;

use glam::DVec3;

use super::clone_tests::ok;
use super::containers::samples;
use super::link_fixture::{quarter, rooms, turned};
use super::linked::Links;
use super::linked_inner_tests::{SHARED, group, lamp, nested};
use super::refs_scope_tests::linked_stops;
use super::tests::Bench;
use crate::map::blocked::Blocked;
use crate::map::fgd::Definitions;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};
use crate::map::view::View;

/// A run that refuses for one reason, and what its message sends the user to.
struct Case {
    text: String,
    verb: &'static str,
    args: Vec<&'static str>,
    past: Past,
}

enum Past {
    /// The `unlink` the message prints, then the same run again.
    Unlink,
    /// The same run with a flag the message names.
    With(&'static str),
    /// The same verb with other arguments, as the message describes.
    Instead(Vec<&'static str>),
    /// No command: the message says that only the author can.
    Author,
}

/// A locked region `vault`, an unlocked one `hall`, and a loose light in
/// the vault.
fn regions() -> String {
    let region = |name: &str, locked: &[(&str, &str)], x: f64| {
        let keys = [&[("classname", "map_region"), ("name", name)], locked].concat();
        entity(0, &keys, &[plain([x, 0.0, 0.0], [x + 128.0; 3])])
    };
    map(&[
        worldspawn(&[]),
        region("vault", &[("locked", "1")], 0.0),
        region("hall", &[], 512.0),
        entity(
            0,
            &[
                ("classname", "light"),
                ("origin", "8 8 8"),
                ("_falloff_range", "256"),
            ],
            &[],
        ),
    ])
}

/// `nested(SHARED)` after Separate on its third room.
fn separated() -> String {
    let held = "\"_tb_id\" \"3\"\n\"_tb_linked_group_id\" \"room\"";
    nested(SHARED).replacen(held, &held.replace("room", "alone"), 1)
}

/// Two linked rooms of one box and a light, the second placed by `placed`,
/// and a loose box.
fn pair(placed: super::link_fixture::Placed) -> String {
    let loose = [plain([0.0, 0.0, 256.0], [64.0, 32.0, 272.0])];
    rooms(
        &[plain([0.0; 3], [64.0, 32.0, 16.0])],
        &[("light", "16 8 40")],
        &[placed],
        &[],
    )
    .replacen(
        "\"classname\" \"worldspawn\"\n",
        &format!(
            "\"classname\" \"worldspawn\"\n// brush 0\n{{\n{}}}\n",
            loose[0]
        ),
        1,
    )
    .replace(
        "\"classname\" \"light\"\n",
        "\"classname\" \"light\"\n\"_falloff_range\" \"256\"\n",
    )
}

fn case(reason: &Blocked) -> Option<Case> {
    const BOX: &str = "brush[0,0,0..64,32,16]";
    const LOOSE: &str = "brush[0,0,256..64,32,272]";
    let thirty = || turned(30.0, DVec3::new(512.0, 0.0, 0.0));
    let along = || turned(0.0, DVec3::new(512.0, 0.0, 0.0));
    let (text, verb, args, past) = match reason {
        Blocked::LockedRegion { .. } => (regions(), "remove", vec!["region:vault"], Past::Author),
        Blocked::InsideLock { .. } => (
            regions(),
            "remove",
            vec!["class:light"],
            Past::With("--force-lock"),
        ),
        Blocked::IntoLockedRegion { .. } => (
            regions(),
            "brush box",
            vec![
                "0,0,512..8,8,520",
                "--texture",
                "wall",
                "--into",
                "region:vault",
            ],
            Past::Author,
        ),
        Blocked::CopiesLockedRegion { .. } => (
            regions(),
            "clone",
            vec!["region:vault", "--by", "0,1024,0"],
            Past::Author,
        ),
        Blocked::TakesLockedName { .. } => (
            regions(),
            "set",
            vec!["region:hall", "name=vault"],
            Past::Instead(vec!["region:hall", "name=foyer"]),
        ),
        Blocked::NestedLink { .. } => (
            separated(),
            "set",
            vec!["light@8,8,8", "light=200"],
            Past::Unlink,
        ),
        Blocked::UnprovedLink { .. } => (
            nested(SHARED).replace("\"origin\" \"520 8 8\"", "\"origin\" \"520 8 24\""),
            "set",
            vec!["light@8,8,8", "light=200"],
            Past::Unlink,
        ),
        // `a_link_that_holds_an_undeclared_class_says_so` walks the other way.
        Blocked::UnknownClass { .. } => (
            pair(quarter()).replace("\"light\"", "\"misc_thing\""),
            "push",
            vec!["brush[0,0,0..64,32,16]:+x", "16"],
            Past::Unlink,
        ),
        Blocked::RewritesOneCopy { .. } => (
            linked_stops(&[], &[("near", "9"), ("loose", "")]),
            "set",
            vec!["label:near", "name=lock", "--with-refs"],
            Past::Unlink,
        ),
        Blocked::OffAxes { .. } => (
            pair(thirty()),
            "clip",
            vec![BOX, "x=8", "--grid", "none"],
            Past::Unlink,
        ),
        Blocked::InexactLink { .. } => (
            pair(along()).replace("( 576 ", "( 576.00005 "),
            "clip",
            vec![BOX, "x=8", "--grid", "none"],
            Past::Unlink,
        ),
        Blocked::CopyNests { .. } => (
            separated(),
            "clone",
            vec!["group#1", "--by", "0,512,0"],
            Past::Unlink,
        ),
        Blocked::LinkedCopyNests { .. } => (
            map(&[
                worldspawn(&[]),
                group("1", "room", "room", None, 0.0),
                group("11", "lamp", "lamp", Some("1"), 0.0),
                lamp("11", 0.0),
                group("12", "lamp", "lamp", Some("1"), 64.0),
                lamp("12", 64.0),
            ]),
            "clone",
            vec!["group#1", "--by", "0,512,0", "--linked"],
            Past::Unlink,
        ),
        Blocked::LinkedCopyInside { .. } => (
            nested(SHARED),
            "clone",
            vec!["group#11", "--by", "0,0,128", "--linked"],
            Past::Instead(vec!["group#11", "--by", "0,0,128"]),
        ),
        Blocked::LeavesInstance { .. } => (
            pair(along()),
            "add",
            vec!["func_wall", BOX, "--undeclared"],
            Past::Unlink,
        ),
        Blocked::EntersInstance { .. } => (
            pair(along()),
            "add",
            vec!["func_wall", LOOSE, "--into", "group#1", "--undeclared"],
            Past::Unlink,
        ),
        Blocked::UnknownPlace { .. } => (
            pair(quarter()),
            "add",
            vec![
                "misc_thing",
                "--origin",
                "16,8,64",
                "--into",
                "group#1",
                "--undeclared",
            ],
            Past::Unlink,
        ),
        Blocked::UnknownFacing { .. } => (
            pair(quarter()),
            "add",
            vec![
                "func_wall",
                BOX,
                "angle=90",
                "--into",
                "group#1",
                "--undeclared",
            ],
            Past::Unlink,
        ),
        Blocked::CutsBothCopies { .. } => (
            pair(along()),
            "clip",
            vec!["kind:brush", "bounds:-8,-8,-8..600,40,40", "--all", "z=8"],
            Past::Instead(vec![BOX, "z=8"]),
        ),
        Blocked::CutterIsCopy { .. } => (
            pair(along()),
            "carve",
            vec![BOX, "--cutter", "brush[512,0,0..576,32,16]"],
            Past::Instead(vec![BOX, "--cutter", LOOSE]),
        ),
        Blocked::InsideInstance { .. } => (
            samples::rooms(),
            "put",
            vec!["group#1/label:ceiling", "--into", "layer:props"],
            Past::Unlink,
        ),
        Blocked::IntoInstance { .. } => (
            samples::rooms(),
            "put",
            vec!["label:loose", "--into", "group#3"],
            Past::Unlink,
        ),
        // No verb is known to do this: the run checks its own result.
        // `an_edit_that_parts_a_link_names_the_copy_to_unlink` covers it.
        Blocked::PartsLink { .. } => return None,
    };
    Some(Case {
        text,
        verb,
        args,
        past,
    })
}

fn run(bench: &Bench, verb: &str, args: &[&str]) -> crate::map::output::Output {
    match verb.split_once(' ') {
        Some((_, shape)) => bench.run_brush(shape, args),
        None => bench.run(verb, args),
    }
}

#[test]
fn every_blocked_reason_names_a_way_past_that_works() {
    // A field no message holds, to find each message's own words by.
    const FIELD: &str = "\u{1}";
    for reason in Blocked::each(FIELD) {
        let Some(case) = case(&reason) else {
            continue;
        };
        let bench = Bench::new(&case.text);
        let output = run(&bench, case.verb, &case.args);
        assert_eq!(output.code, 1, "{reason:?}: {output:?}");
        for words in reason.to_string().split(FIELD) {
            assert!(
                output.stderr.contains(words),
                "{reason:?} did not refuse: {}",
                output.stderr
            );
        }
        assert_eq!(bench.text(), case.text, "{reason:?} wrote");
        match case.past {
            Past::Unlink => {
                let named = output.stderr.split("`unlink ").nth(1).expect("an unlink");
                let named = named.split('`').next().expect("its end");
                // No name here holds a space, so a quote only wraps one.
                let groups: Vec<&str> = named
                    .split(' ')
                    .map(|name| name.trim_matches('\''))
                    .collect();
                ok(&bench.run("unlink", &groups));
                ok(&run(&bench, case.verb, &case.args));
            }
            Past::With(flag) => {
                assert!(output.stderr.contains(flag), "{reason:?}: {output:?}");
                ok(&run(&bench, case.verb, &[&case.args[..], &[flag]].concat()));
            }
            Past::Instead(args) => ok(&run(&bench, case.verb, &args)),
            Past::Author => {
                assert!(
                    output.stderr.contains("only the author can"),
                    "{reason:?}: {output:?}"
                );
            }
        }
    }
}

#[test]
fn an_edit_that_parts_a_link_names_the_copy_to_unlink() {
    let before = parse(&pair(turned(0.0, DVec3::new(512.0, 0.0, 0.0))));
    let view = View::of(&before);
    let links = Links::of(
        &view,
        &Rc::new(Definitions::of(None)),
        |object| match object {
            crate::map::view::ObjectId::Group(group) => format!("group#{}", group + 1),
            _ => String::new(),
        },
    );
    links.touch_instance(&before, 1).expect("the link proves");
    assert!(links.parted(&before).is_empty());
    let mut after = before.clone();
    let lamp = after
        .entities
        .iter_mut()
        .rfind(|e| e.classname() == "light");
    lamp.expect("a light")
        .edit()
        .set_property("origin", "0 0 0");
    let parted = links.parted(&after);
    assert_eq!(parted.len(), 1);
    assert!(parted[0].contains("`unlink group#2`"), "{parted:?}");
}
