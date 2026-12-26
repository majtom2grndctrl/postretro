//! `clone` of linked instances and of what sits inside them.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::clone_tests::{listed, ok, refuses, values};
use super::face_carry_tests::in_mod;
use super::link_fixture::{
    Placed, assert_carried, assert_instances, mirror, quarter, rooms, turned, wedge,
};
use super::linked_inner_tests::{group, lamp, links};
use super::linked_tests::proves;
use super::tests::{Bench, json};
use crate::map::style::face_line;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

/// `text` with its lights as the compiler takes them, in a mod whose `wall`
/// texture has the fixture's size.
fn sized(text: &str) -> (tempfile::TempDir, Bench) {
    in_mod(&lit(text), &["wall"])
}

fn lit(text: &str) -> String {
    let class = "\"classname\" \"light\"\n";
    text.replace(class, &format!("{class}\"_falloff_range\" \"256\"\n"))
}

/// An unlinked, empty group `hall`: `members:hall` selects what is put in it.
fn hall(number: usize, id: &str) -> String {
    entity(
        number,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "hall"),
            ("_tb_id", id),
        ],
        &[],
    )
}

const LAMP: [(&str, &str); 1] = [("light", "16 8 40")];
const BLOCK: &str = "brush[0,0,0..64,32,16]";

fn block() -> [String; 1] {
    [plain([0.0; 3], [64.0, 32.0, 16.0])]
}

/// Every instance gains the copy, by the step turned into its
/// frame.
#[test]
fn clone_inside_a_link_lands_in_every_instance() {
    let placements = [quarter(), mirror()];
    let (_root, bench) = sized(&rooms(&block(), &LAMP, &placements, &[]));
    ok(&bench.run("clone", &[BLOCK, "--by", "8,0,24", "--count", "2"]));
    ok(&bench.run("clone", &["light@16,8,40", "--by", "0,16,0"]));
    let after = bench.text();
    assert_eq!(parse(&after).entities[1].brushes.len(), 3);
    assert_instances(&after, 2, &placements);
    let place = |placed: &Placed, y: f64| {
        let at = placed.point(DVec3::new(16.0, y, 40.0));
        format!("{} {} {}", at.x, at.y, at.z)
    };
    let mut origins = vec!["16 8 40".to_string(), "16 24 40".to_string()];
    for placed in &placements {
        origins.extend([place(placed, 8.0), place(placed, 24.0)]);
    }
    assert_eq!(values(&after, "light", "origin"), origins);
    let holders = values(&after, "light", "_tb_group");
    assert_eq!(holders, ["1", "1", "2", "2", "3", "3"]);
}

/// A member and its copy in another instance, both selected: the first in
/// the file leads, and each instance gains one copy.
#[test]
fn clone_of_a_member_and_its_counterpart_copies_each_once() {
    let (_root, bench) = sized(&rooms(&block(), &LAMP, &[quarter()], &[]));
    ok(&bench.run("clone", &["class:light", "--all", "--by", "0,16,0"]));
    let after = bench.text();
    assert_eq!(values(&after, "light", "origin").len(), 4, "{after}");
    assert_instances(&after, 2, &[quarter()]);
}

#[test]
fn clone_lands_beside_a_30_degree_instance() {
    let placements = [turned(30.0, DVec3::new(512.0, 0.0, 0.0))];
    let (_root, bench) = sized(&rooms(&block(), &LAMP, &placements, &[]));
    ok(&bench.run("clone", &[BLOCK, "--by", "8,0,24", "--count", "2"]));
    assert_instances(&bench.text(), 1, &placements);
}

#[test]
fn clone_refuses_to_nest_a_link() {
    let shelf = |id: &str, parent: Option<&str>| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "shelf"),
            ("_tb_id", id),
            ("_tb_linked_group_id", "shelf"),
        ];
        keys.extend(parent.map(|parent| ("_tb_group", parent)));
        entity(9, &keys, &[plain([256.0; 3], [272.0; 3])])
    };
    let text = rooms(
        &block(),
        &[],
        &[mirror()],
        &[
            shelf("8", Some("1")),
            shelf("9", Some("2")),
            shelf("10", None),
        ],
    );
    let bench = Bench::new(&text);
    for source in ["group#1", "group#8"] {
        refuses(&bench, &[source, "--by", "0,2048,0"], &["`link:shelf`"]);
    }
}

/// The nested group goes inside the instance's copy, once,
/// though both are selected.
#[test]
fn clone_of_an_instance_brings_its_plain_group() {
    let nested = |number: usize, id: &str, parent: &str, link: &str, at: f64| {
        entity(
            number,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "shelf"),
                ("_tb_id", id),
                ("_tb_linked_group_id", link),
                ("_tb_group", parent),
            ],
            &[plain([at, 0.0, 16.0], [at + 16.0, 16.0, 32.0])],
        )
    };
    let first = "\"_tb_id\" \"1\"\n";
    let text = rooms(
        &block(),
        &[],
        &[turned(0.0, DVec3::new(512.0, 0.0, 0.0))],
        &[
            nested(3, "8", "1", "a", 0.0),
            nested(4, "9", "2", "b", 512.0),
            hall(5, "3"),
        ],
    )
    .replace(first, &format!("{first}\"_tb_group\" \"3\"\n"));
    assert!(proves(&text));
    let (_root, bench) = sized(&text);
    let args = ["kind:group", "members:hall", "--all"];
    ok(&bench.run("clone", &[&args[..], &["--by", "0,512,0"]].concat()));
    let after = bench.text();
    let ids = values(&after, "func_group", "_tb_id");
    assert_eq!(ids, ["1", "2", "8", "9", "3", "11", "10"], "{after}");
    let parents = values(&after, "func_group", "_tb_group");
    assert_eq!(parents, ["3", "-", "1", "2", "-", "3", "11"]);
    let links = values(&after, "func_group", "_tb_linked_group_id");
    assert_eq!(links[5], "room");
    assert!(!["a", "b"].contains(&links[6].as_str()));
    assert!(proves(&after), "{after}");

    // The plain group alone lands in every instance.
    let (_root, bench) = sized(&text);
    ok(&bench.run("clone", &["group#8", "--by", "0,0,64"]));
    let after = bench.text();
    let parents = values(&after, "func_group", "_tb_group");
    assert_eq!(parents, ["3", "-", "1", "1", "2", "2", "-"], "{after}");
    assert!(proves(&after), "{after}");
}

/// The copy in another instance is the one that lands in the
/// locked region.
#[test]
fn clone_into_a_locked_counterpart_refuses() {
    let vault = entity(
        5,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([400.0, -100.0, -100.0], [600.0, 100.0, 100.0])],
    );
    let (_root, bench) = sized(&rooms(&block(), &LAMP, &[quarter()], &[vault]));
    let args = ["light@16,8,40", "--by", "0,16,0"];
    refuses(&bench, &args, &["copy 1 of ", "locked region `vault`"]);
    let output = bench.run("clone", &[&args[..], &["--force-lock"]].concat());
    ok(&output);
    let flagged = output.stdout.matches("vault").count();
    assert_eq!(flagged, 1, "{output:?}");
    assert_eq!(values(&bench.text(), "light", "origin").len(), 4);
}

#[test]
fn clone_of_a_linked_instance_stays_linked() {
    let placements = [quarter(), mirror()];
    let (_root, bench) = sized(&rooms(&block(), &LAMP, &placements, &[]));
    let args = ["group#2", "--by", "0,1024,0", "--count", "2", "--json"];
    let output = bench.run("clone", &args);
    ok(&output);
    let after = bench.text();
    let links = values(&after, "func_group", "_tb_linked_group_id");
    assert_eq!(links, ["room"; 5], "{after}");
    assert!(proves(&after), "{after}");
    // Entities 7.. are the copies, each a group and its light.
    for (copy, y) in [(7, 1024.0), (9, 2048.0)] {
        assert_carried(&after, 3, copy, turned(0.0, DVec3::new(0.0, y, 0.0)));
    }
    let matrices = values(&after, "func_group", "_tb_transformation");
    assert_eq!(matrices[3], "0 -1 0 512 1 0 0 1024 0 0 1 0 0 0 0 1");
    let added = listed(&output, "added");
    assert!(added.contains(&"group#4".to_string()), "{added:?}");
}

/// Every instance gains the members' copies, the instance's
/// own copies among them, whichever stands first in the file.
#[test]
fn clone_of_instance_and_member_reaches_the_new_instance() {
    let hall = hall(5, "9");
    // Steps that put no two copies in one place; see the next test.
    for (placed, step) in [(quarter(), "0,2048,0"), (mirror(), "1024,2048,0")] {
        for whole in ["1", "2"] {
            // `members:????`, for `hall` and `room` but not the default
            // layer, holds the instance in `hall` whole, and the other one's
            // light and brush.
            let id = format!("\"_tb_id\" \"{whole}\"\n");
            let text = rooms(&block(), &LAMP, &[placed], std::slice::from_ref(&hall))
                .replace(&id, &format!("{id}\"_tb_group\" \"9\"\n"));
            assert!(proves(&text));
            let (_root, bench) = sized(&text);
            let args = ["members:????", "--all", "--by", step, "--count", "2"];
            ok(&bench.run("clone", &args));
            let after = bench.text();
            assert!(proves(&after), "{after}");
            let document = parse(&after);
            let rooms: Vec<_> = document
                .entities
                .iter()
                .filter(|entity| entity.property("_tb_linked_group_id") == Some("room"))
                .collect();
            assert_eq!(rooms.len(), 4, "{after}");
            for room in rooms {
                assert_eq!(room.brushes.len(), 3, "{after}");
                let id = room.property("_tb_id").expect("an id");
                let lights = values(&after, "light", "_tb_group");
                assert_eq!(
                    lights.iter().filter(|held| *held == id).count(),
                    3,
                    "{after}"
                );
            }
        }
    }
}

/// Where the member's step is the instance's too, the member's copy in the
/// instance and the member in the instance's copy are one object twice.
#[test]
fn clone_of_instance_and_member_by_one_step_refuses_the_stack() {
    let hall = hall(5, "9");
    let id = "\"_tb_id\" \"2\"\n";
    let text = rooms(&block(), &LAMP, &[quarter()], &[hall])
        .replace(id, &format!("{id}\"_tb_group\" \"9\"\n"));
    let (_root, bench) = sized(&text);
    let args = ["members:????", "--all", "--by", "0,0,512"];
    let says = ["copy 1 of light@504,16,40", "in copy 1 of 'group#2'"];
    refuses(&bench, &args, &says);
}

// Regression: an instance chosen whole and a member of another landed in two
// passes, so the member's copy never took its source's faces.
#[test]
fn a_member_copied_beside_a_whole_instance_gives_its_copy_its_faces() {
    let placed = turned(30.0, DVec3::new(1024.0, 0.5, 0.0));
    let brushes = [block()[0].clone(), wedge()];
    let text = rooms(&brushes, &[], &[placed], &[hall(3, "9")]);
    let textures = ["wall", "kit/a", "kit/b"];
    let step = ["--all", "--grid", "none", "--by", "0.1,0.3,512"];
    let (_root, alone) = in_mod(&text, &textures);
    let source = "brush[128,-16,8..224,48,56]";
    ok(&alone.run("clone", &[&[source][..], &step].concat()));
    // `members:????` holds the second instance whole and the first's brushes.
    let id = "\"_tb_id\" \"2\"\n";
    let held = text.replace(id, &format!("{id}\"_tb_group\" \"9\"\n"));
    let (_root, both) = in_mod(&held, &textures);
    ok(&both.run("clone", &[&["members:????"][..], &step].concat()));
    let copy = |bench: &Bench| {
        let document = parse(&bench.text());
        let last = document.entities[2].brushes.last().expect("a brush");
        last.faces
            .iter()
            .map(|face| face_line(face, "\n"))
            .collect::<Vec<_>>()
    };
    assert_eq!(copy(&both), copy(&alone));
    assert!(proves(&both.text()));
}

/// A room with a shelf in it, in that a jar, and in that a lamp, each group
/// on a link id of its own.
fn one_room() -> String {
    map(&[
        worldspawn(&[]),
        group("1", "room", "room", None, 0.0),
        group("11", "shelf", "shelf", Some("1"), 0.0),
        group("111", "jar", "jar", Some("11"), 0.0),
        lamp("111", 0.0),
    ])
}

/// How many of `text`'s lights hold `light` 200.
fn bright(text: &str) -> usize {
    let lights = values(text, "light", "light");
    lights.iter().filter(|light| *light == "200").count()
}

#[test]
fn clone_linked_copies_follow_each_other() {
    let bench = Bench::new(&one_room());
    let row = ["group#1", "--by", "0,512,0", "--count", "2", "--linked"];
    ok(&bench.run("clone", &row));
    let linked = bench.text();
    assert_eq!(links(&linked), ["room", "shelf", "jar"].repeat(3));
    ok(&bench.run("set", &["light@8,520,8", "light=200"]));
    assert_eq!(bright(&bench.text()), 3);

    // An inner group moves in every copy, its placement with it.
    ok(&bench.run("move", &["group#11", "0,0,32"]));
    let after = bench.text();
    let heights: Vec<String> = values(&after, "func_group", "_tb_transformation")
        .iter()
        .map(|placement| placement.split(' ').nth(11).expect("a row").to_string())
        .collect();
    assert_eq!(heights, ["0", "32", "32"].repeat(3));
    assert!(proves(&after), "{after}");

    // A plain clone of a linked copy joins the link, inner groups included.
    bench.replace(&linked);
    ok(&bench.run("clone", &["group#1", "--by", "512,0,0"]));
    ok(&bench.run("set", &["light@520,8,8", "light=200"]));
    assert_eq!(bright(&bench.text()), 4);

    // One of an inner group adds one to every copy, on one new link.
    bench.replace(&linked);
    let output = bench.run("clone", &["group#11", "--by", "0,0,128"]);
    ok(&output);
    assert!(!output.stdout.contains("not linked"), "{output:?}");
    ok(&bench.run("set", &["light@8,8,136", "light=200"]));
    let after = bench.text();
    assert_eq!(values(&after, "light", "light").len(), 6);
    assert_eq!(bright(&after), 3);
}

#[test]
fn clone_without_linked_says_the_copies_do_not_follow() {
    let bench = Bench::new(&one_room());
    let output = bench.run("clone", &["group#1", "--by", "0,512,0", "--count", "2"]);
    ok(&output);
    assert!(output.stdout.contains("not linked"), "{output:?}");
    assert!(output.stdout.contains("--linked"), "{output:?}");
    ok(&bench.run("set", &["light@8,520,8", "light=200"]));
    assert_eq!(bright(&bench.text()), 1);
}

/// An older map's group may hold no link id: the source gains the one its
/// copies take.
#[test]
fn clone_linked_gives_a_source_without_a_link_id_one() {
    let bare = ["room", "shelf", "jar"]
        .iter()
        .fold(one_room(), |text, id| {
            text.replace(&format!("\"_tb_linked_group_id\" \"{id}\"\n"), "")
        });
    let bench = Bench::new(&bare);
    let args = ["group#1", "--by", "0,512,0", "--linked", "--json"];
    let output = bench.run("clone", &args);
    ok(&output);
    let changed = json(&output)["changed"].clone();
    let gained: Vec<&str> = changed
        .as_array()
        .expect("a list")
        .iter()
        .filter(|entry| entry["link"]["from"].is_null() && entry["link"]["follows"] == 1)
        .filter_map(|entry| entry["new"].as_str())
        .collect();
    let expected = ["group#1", "group#1/shelf", "group#1/shelf/jar"];
    assert_eq!(gained, expected, "{changed}");

    // A save from before the clone takes the source's id away again.
    let linked = bench.text();
    bench.replace(&bare);
    let output = bench.run("ls", &[]);
    assert!(
        output.stderr.contains("looks saved or checked out")
            && output.stderr.contains("changed: 'group#1'\n"),
        "{output:?}"
    );
    bench.replace(&linked);
    ok(&bench.run("set", &["light@8,520,8", "light=200"]));
    assert_eq!(bright(&bench.text()), 2);
}

#[test]
fn clone_linked_takes_whole_groups_only() {
    let bench = Bench::new(&one_room());
    let brush = "brush[0,0,0..64,64,64]";
    let args = ["light@8,8,8", "--by", "0,512,0", "--linked"];
    refuses(&bench, &args, &["whole groups"]);
    let loose = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let args = [brush, "--by", "0,512,0", "--linked"];
    refuses(&Bench::new(&loose), &args, &["whole groups"]);
}

#[test]
fn clone_linked_refuses_part_of_a_wider_link() {
    // The room is on no link, and holds one of two linked shelves.
    let wider = map(&[
        worldspawn(&[]),
        group("1", "room", "room", None, 0.0),
        group("11", "shelf", "shelf", Some("1"), 0.0),
        group("2", "shelf", "shelf", None, 1024.0),
    ]);
    // Four lamps on one link, all inside.
    let mut lamps = vec![worldspawn(&[]), group("1", "room", "room", None, 0.0)];
    for place in 1..5 {
        let id = format!("1{place}");
        lamps.push(group(
            &id,
            "lamp",
            "lamp",
            Some("1"),
            32.0 * f64::from(place),
        ));
    }
    for (text, link) in [(wider, "`link:shelf`"), (map(&lamps), "`link:lamp`")] {
        let bench = Bench::new(&text);
        let args = ["group#1", "--by", "0,512,0", "--linked"];
        refuses(&bench, &args, &[link, "`unlink "]);
        ok(&bench.run("clone", &args[..3]));
    }
}
