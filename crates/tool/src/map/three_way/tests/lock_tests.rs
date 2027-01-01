//! What one side does in a region the other locks.
//!
//! See: context/lib/testing_guide.md

use super::bench::{Trio, edited, trio};
use super::instance_tests::{Gates, MOVE};
use super::loose_tests::hall;
use crate::map::prefab::test_mod::Mod;
use crate::map::three_way::{Locked, Outcome, Who};

/// A region over the lamp at 64 64 96, as far as `to`, and a locked one over
/// nothing. A pillar stands beside each lamp, and a lamp and a pillar where
/// no region is.
fn regions(locked: &str, to: u32) -> String {
    let brush = format!("r = brush box 32,32,64..{to},96,128 --texture test/grid64");
    edited(
        &Mod::new(),
        &hall(),
        &[
            &brush,
            "add map_region @r name=nook",
            "s = brush box 32,600,64..96,696,128 --texture test/grid64",
            "add map_region @s name=vault",
            "brush box 40,40,64..48,48,80 --texture test/grid64",
            "brush box 424,40,64..432,48,80 --texture test/grid64",
            "brush box 700,40,64..708,48,80 --texture test/grid64",
            "add light --origin 700,64,96 light=5 _falloff_range=256",
        ],
    )
    .replace("\"name\" \"vault\"", "\"name\" \"vault\"\n\"locked\" \"1\"")
    .replace("\"name\" \"nook\"", &format!("\"name\" \"nook\"\n{locked}"))
}

const OPEN: &str = "\"note\" \"1\"";
const LOCKED: &str = "\"locked\" \"1\"";

#[track_caller]
fn locked(trio: &Trio) -> Vec<Locked> {
    match trio.outcome(None) {
        Outcome::Merged(merged) => merged.locked,
        Outcome::Conflicts(conflicts, _) => panic!("{conflicts:#?}"),
    }
}

/// What a side can do near the lamp at `x`: to a light or a brush there, and
/// to one that it takes there.
fn work(x: i32) -> Vec<String> {
    let light = "light=5 _falloff_range=256";
    let lamp = format!("light@{x},64,96");
    let pillar = format!("'brush[{},40,64..{},48,80]'", x - 24, x - 16);
    let to = format!("{x},72,100..{},80,110", x + 8);
    vec![
        format!("set {lamp} light=7"),
        format!("remove {lamp}"),
        format!("move {lamp} 0,0,200"),
        format!("move light@700,64,96 {},0,0", x + 16 - 700),
        format!("add light --origin {},70,100 {light}", x + 6),
        format!("brush box {to} --texture test/grid64"),
        format!("remove {pillar}"),
        format!("move {pillar} 0,0,200"),
        format!("move 'brush[700,40,64..708,48,80]' {},0,0", x - 8 - 700),
    ]
}

#[test]
fn work_in_the_space_the_other_side_newly_locks_is_told() {
    for (base, closed, x) in [
        (regions(OPEN, 96), regions(LOCKED, 96), 64),
        // A locked region that widens.
        (regions(LOCKED, 96), regions(LOCKED, 496), 448),
    ] {
        for theirs in work(x) {
            let text = edited(&Mod::new(), &base, &[&theirs]);
            let trio = Trio::texts(Mod::new(), &base, &closed, &text);
            for (trio, by) in [(&trio, Who::Ours), (&trio.swapped(), Who::Theirs)] {
                let found = locked(trio);
                assert_eq!(found.len(), 1, "{theirs}: {found:#?}");
                assert_eq!(found[0].by, Some(by));
                assert_eq!(found[0].hits[0].region, "nook");
            }
        }
    }
    let apart = trio(&regions(LOCKED, 96), &["set light@448,64,96 light=7"], &[]);
    assert!(locked(&apart).is_empty());
}

/// One side moves a gate beside the region, and the other updates it to a
/// version whose lintel lands in there.
#[test]
fn what_the_merge_alone_carries_into_a_locked_region_is_told() {
    let gates = Gates::new();
    let nook = [
        "r = brush box -40,760,100..40,840,140 --texture test/grid64",
        "add map_region @r name=nook",
    ];
    let base = edited(&Mod::new(), &gates.base, &nook);
    let gates = Gates {
        base: base.replace("\"name\" \"nook\"", &format!("\"name\" \"nook\"\n{LOCKED}")),
        prefabs: gates.prefabs,
    };
    let second = &gates.prefabs[1];
    let trio = gates.merge(
        second,
        &gates.side(None, &MOVE),
        &gates.side(Some(second), &[]),
    );
    for trio in [&trio.swapped(), &trio] {
        let found = locked(trio);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].by, None);
        assert_eq!(found[0].hits[0].region, "nook");
    }
}

#[test]
fn a_key_of_a_door_in_a_newly_locked_region_is_told_and_a_groups_name() {
    let base = edited(
        &Mod::new(),
        &hall(),
        &[
            "g = group --name frame",
            "b = brush box 64,0,0..96,16,96 --texture test/grid64 --into @g",
            "add kinematic_mover @b name=gate --into @g",
            "r = brush box 32,0,32..96,96,128 --texture test/grid64",
            "add map_region @r name=nook",
        ],
    );
    let closed = base.replace("\"name\" \"nook\"", "\"name\" \"nook\"\n\"locked\" \"1\"");
    let set = edited(&Mod::new(), &base, &["set name:gate speed=50"]);
    let named = base.replace("\"frame\"", "\"gateway\"");
    for theirs in [set, named] {
        let trio = Trio::texts(Mod::new(), &base, &closed, &theirs);
        assert_eq!(locked(&trio).len(), 1);
        assert_eq!(locked(&trio.swapped()).len(), 1);
    }
}

// Regression: a group in a region one side newly locked was taken off its
// link by the other, and the merge wrote it and said nothing.
#[test]
fn a_group_taken_off_its_link_in_a_newly_locked_region_is_told() {
    let base = edited(
        &Mod::new(),
        &hall(),
        &[
            "g = group --name post",
            "brush box 64,0,64..72,8,80 --texture test/grid64 --into @g",
            "clone @g --linked --by 64,0,0 --count 1",
            "r = brush box 32,0,32..96,96,128 --texture test/grid64",
            "add map_region @r name=nook",
        ],
    );
    let closed = base.replace("\"name\" \"nook\"", "\"name\" \"nook\"\n\"locked\" \"1\"");
    let group = |x: i32| super::link_tests::named(&base, "post", x);
    for (x, count) in [(64, 1), (128, 0)] {
        let apart = edited(&Mod::new(), &base, &[&format!("unlink {}", group(x))]);
        let trio = Trio::texts(Mod::new(), &base, &closed, &apart);
        for trio in [&trio, &trio.swapped()] {
            assert_eq!(locked(trio).len(), count, "{x}: {:#?}", locked(trio));
        }
    }
}

#[test]
fn only_the_space_a_region_gains_is_new() {
    let base = regions(LOCKED, 96);
    let inside = base.replace("\"light\" \"300\"", "\"light\" \"200\"");
    let trio = Trio::texts(Mod::new(), &base, &base, &inside);
    assert!(locked(&trio).is_empty());
}

/// Both sides made the slab longer, each at its own end, and it was in the
/// region all along.
#[test]
fn what_stood_in_a_locked_region_is_not_carried_into_it() {
    let base = edited(
        &Mod::new(),
        &regions(OPEN, 96),
        &[
            "a = brush box 40,80,64..88,88,80 --texture test/grid64",
            "add kinematic_mover @a name=slab",
        ],
    )
    .replace(OPEN, LOCKED);
    let trio = trio(
        &base,
        &["brush box -200,80,64..-190,88,80 --texture test/grid64 --into name:slab"],
        &["brush box 600,80,64..610,88,80 --texture test/grid64 --into name:slab"],
    );
    for trio in [&trio, &trio.swapped()] {
        assert!(locked(trio).is_empty(), "{:#?}", locked(trio));
    }
}

/// A refusal writes nothing, so it lists what a settled conflict would drop.
#[test]
fn a_refusal_over_a_lock_lists_what_a_preference_settled() {
    let base = regions(OPEN, 96);
    let ours = edited(
        &Mod::new(),
        &regions(LOCKED, 96),
        &["set light@448,64,96 light=1"],
    );
    let theirs = edited(
        &Mod::new(),
        &base,
        &["set light@448,64,96 light=2", "set light@64,64,96 light=7"],
    );
    let trio = Trio::texts(Mod::new(), &base, &ours, &theirs);
    let Outcome::Merged(merged) = trio.outcome(Some(Who::Ours)) else {
        panic!("it is settled");
    };
    assert!(!merged.report.locked.is_empty());
    let lacking = &merged.report.lacking.text;
    for lamp in ["light@448,64,96", "light@64,64,96"] {
        assert!(lacking.contains(lamp), "{lacking}");
    }
}
