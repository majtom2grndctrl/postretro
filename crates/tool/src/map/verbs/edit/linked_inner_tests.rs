//! Groups inside linked instances that follow the outer link, and instances
//! TrenchBroom's own turns placed.
//!
//! See: context/lib/testing_guide.md

use glam::{DMat3, DVec3};

use super::clone_tests::{ok, values};
use super::link_fixture::{about, rooms};
use super::linked_tests::{proves, refuses};
use super::tests::Bench;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

/// A group `name` at `x` inside group `parent`, on link `link`.
pub(super) fn group(id: &str, name: &str, link: &str, parent: Option<&str>, x: f64) -> String {
    let placement = format!("1 0 0 {x} 0 1 0 0 0 0 1 0 0 0 0 1");
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
        ("_tb_linked_group_id", link),
        ("_tb_transformation", placement.as_str()),
    ];
    if let Some(parent) = parent {
        keys.push(("_tb_group", parent));
    }
    let size = 128.0 / f64::from(id.len() as u32 + 1);
    entity(0, &keys, &[plain([x, 0.0, 0.0], [x + size, 64.0, 64.0])])
}

pub(super) fn lamp(parent: &str, x: f64) -> String {
    entity(
        0,
        &[
            ("classname", "light"),
            ("origin", &format!("{} 8 8", x + 8.0)),
            ("_falloff_range", "256"),
            ("light", "100"),
            ("_tb_group", parent),
        ],
        &[],
    )
}

/// Three copies of `room`, 512 apart, each with a shelf, and in it a jar
/// holding a lamp, on the link ids `inner` gives each copy's shelf and jar.
/// Groups `1`, `11` and `111` are the first copy's, `2`, `12` and `112` the
/// second's.
pub(super) fn nested(inner: [[&str; 2]; 3]) -> String {
    let mut entities = vec![worldspawn(&[])];
    for (copy, [shelf, jar]) in inner.into_iter().enumerate() {
        let x = 512.0 * copy as f64;
        let ids = [1, 11, 111].map(|id| (id + copy).to_string());
        entities.push(group(&ids[0], "room", "room", None, x));
        entities.push(group(&ids[1], "shelf", shelf, Some(&ids[0]), x));
        entities.push(group(&ids[2], "jar", jar, Some(&ids[1]), x));
        entities.push(lamp(&ids[2], x));
    }
    map(&entities)
}

pub(super) const SHARED: [[&str; 2]; 3] = [["shelf", "jar"]; 3];
const OWN: [[&str; 2]; 3] = [["a", "b"], ["c", "d"], ["e", "f"]];

pub(super) fn links(text: &str) -> Vec<String> {
    values(text, "func_group", "_tb_linked_group_id")
}

#[test]
fn inner_groups_follow_their_outer_link() {
    // As TrenchBroom saves them, and with an id of its own on each.
    for before in [nested(SHARED), nested(OWN)] {
        assert!(proves(&before));
        let bench = Bench::new(&before);
        ok(&bench.run("set", &["light@520,8,8", "light=200"]));
        assert_eq!(values(&bench.text(), "light", "light"), ["200"; 3]);

        ok(&bench.run("move", &["group#11", "0,0,32"]));
        let after = bench.text();
        assert_eq!(
            values(&after, "light", "origin"),
            ["8 8 40", "520 8 40", "1032 8 40"]
        );
        let heights: Vec<String> = values(&after, "func_group", "_tb_transformation")
            .iter()
            .map(|placement| placement.split(' ').nth(11).expect("a row").to_string())
            .collect();
        assert_eq!(heights, ["0", "32", "32"].repeat(3));
        assert!(proves(&after), "{after}");

        ok(&bench.run("remove", &["group#112"]));
        assert_eq!(values(&bench.text(), "func_group", "_tb_id").len(), 6);
    }
}

#[test]
fn a_copied_instance_keeps_the_ids_its_inner_groups_share() {
    let bench = Bench::new(&nested(SHARED));
    ok(&bench.run("clone", &["group#1", "--by", "0,512,0"]));
    let after = bench.text();
    for id in ["room", "shelf", "jar"] {
        let holders = links(&after).iter().filter(|link| *link == id).count();
        assert_eq!(holders, 4, "{id}: {after}");
    }
    ok(&bench.run("set", &["light@8,520,8", "light=200"]));
    assert_eq!(values(&bench.text(), "light", "light"), ["200"; 4]);
}

#[test]
fn a_copied_inner_group_takes_one_id_in_every_instance() {
    for before in [nested(SHARED), nested(OWN)] {
        let bench = Bench::new(&before);
        ok(&bench.run("clone", &["group#11", "--by", "0,0,128", "--count", "2"]));
        let after = bench.text();
        let added: Vec<String> = links(&after)
            .into_iter()
            .filter(|link| !before.contains(&format!("\"{link}\"")))
            .collect();
        // A shelf and a jar in each of three rooms, twice.
        assert_eq!(added.len(), 12, "{after}");
        for id in &added {
            assert_eq!(added.iter().filter(|other| *other == id).count(), 3);
        }
        assert!(proves(&after), "{after}");
        ok(&bench.run("set", &["light@520,8,264", "light=200"]));
        let lit = values(&bench.text(), "light", "light");
        assert_eq!(lit.iter().filter(|light| *light == "200").count(), 3);
    }
}

#[test]
fn an_inner_group_linked_outside_its_outer_copies_still_nests() {
    // The third room was separated: its shelf follows the others still.
    let before = nested(SHARED).replacen(
        "\"_tb_id\" \"3\"\n\"_tb_linked_group_id\" \"room\"",
        "\"_tb_id\" \"3\"\n\"_tb_linked_group_id\" \"alone\"",
        1,
    );
    let bench = Bench::new(&before);
    for light in ["light@8,8,8", "light@520,8,8", "light@1032,8,8"] {
        refuses(&bench, "set", &[light, "light=200"], &["nests"]);
    }
}

#[test]
fn copies_that_hold_a_member_in_different_groups_are_no_copies() {
    // Read as one flat list the two rooms match; TrenchBroom compares level
    // by level, and unlinks them on load.
    let room = |id: &str, x: f64, jar_in: &str| {
        let inner = |place: &str| format!("{id}{place}");
        [
            group(id, "room", "room", None, x),
            group(&inner("1"), "shelf", "shelf", Some(id), x),
            group(&inner("2"), "box", "box", Some(id), x),
            group(&inner("3"), "jar", "jar", Some(&inner(jar_in)), x),
            lamp(&inner("3"), x),
        ]
    };
    for (jar_in, proved) in [("1", true), ("2", false)] {
        let mut entities = vec![worldspawn(&[])];
        entities.extend(room("1", 0.0, "1"));
        entities.extend(room("2", 512.0, jar_in));
        let text = map(&entities);
        assert_eq!(proves(&text), proved, "{jar_in}");
        if !proved {
            refuses(
                &Bench::new(&text),
                "set",
                &["light@8,8,8", "light=200"],
                &["unlink"],
            );
        }
    }
}

/// A box TrenchBroom drew, its faces stated by points one unit apart, and
/// the same turned 45 degrees about a point 577 units away: the corner the
/// turn lands 0.0009 from a whole number snaps to it and tilts its faces.
pub(in crate::map::verbs) fn turned_far() -> String {
    let pivot = DVec3::new(-408.0, -408.0, 0.0);
    let placed = about(DMat3::from_rotation_z(45f64.to_radians()), pivot);
    rooms(
        &[plain([0.0; 3], [64.0; 3])],
        &[("light", "32 32 80")],
        &[placed],
        &[],
    )
    .replace(
        "\"classname\" \"light\"\n",
        "\"classname\" \"light\"\n\"_falloff_range\" \"256\"\n",
    )
}

#[test]
fn a_copy_trenchbroom_turned_still_takes_edits() {
    let before = turned_far();
    let turned = &parse(&before).entities[3].brushes[0];
    assert!(
        turned.faces.iter().any(|face| face.points[0].y == 169.0),
        "the fixture's corner snapped"
    );
    let bench = Bench::new(&before);
    ok(&bench.run("set", &["light@32,32,80", "light=200"]));
    assert_eq!(values(&bench.text(), "light", "light"), ["200"; 2]);

    // Both ways up, whichever copy comes first.
    assert!(proves(&before));
}

#[test]
fn a_copy_with_one_corner_moved_is_no_copy() {
    // One stated point, an eighth of a unit off its plane.
    let before = turned_far().replacen("( 0 0 0 ) ( 0 1 0 )", "( 0.125 0 0 ) ( 0 1 0 )", 1);
    assert_ne!(before, turned_far());
    let bench = Bench::new(&before);
    refuses(
        &bench,
        "set",
        &["light@32,32,80", "light=200"],
        &["not proved copies"],
    );
}
