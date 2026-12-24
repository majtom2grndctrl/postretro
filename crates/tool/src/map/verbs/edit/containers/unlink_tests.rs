//! `unlink`, on maps that hold what TrenchBroom's Separate and Duplicate
//! write.
//!
//! See: context/lib/testing_guide.md

use super::super::clone_tests::{ok, values};
use super::super::linked_inner_tests::{SHARED, group, lamp, links, nested};
use super::super::linked_tests::{proves, refuses};
use super::super::tests::{Bench, json};
use crate::map::test_maps::{map, worldspawn};

/// How many of `text`'s lights hold `light` 200.
fn lit(text: &str) -> usize {
    let lights = values(text, "light", "light");
    lights.iter().filter(|light| *light == "200").count()
}

/// `set` the light at `x` to 200, and count the lights that then hold it.
fn reached(bench: &Bench, x: f64) -> usize {
    let before = bench.text();
    ok(&bench.run("set", &[&format!("light@{x},8,8"), "light=200"]));
    let count = lit(&bench.text());
    bench.replace(&before);
    count
}

/// `count` copies of `room`, 512 apart, each with a lamp in it.
fn plain_rooms(count: usize) -> String {
    let mut entities = vec![worldspawn(&[])];
    for copy in 0..count {
        let (id, x) = ((copy + 1).to_string(), 512.0 * copy as f64);
        entities.push(group(&id, "room", "room", None, x));
        entities.push(lamp(&id, x));
    }
    map(&entities)
}

/// `nested(SHARED)` after Separate on its last `count` rooms: each takes a
/// link id of its own, and the groups inside keep theirs.
fn separated(count: usize) -> String {
    (3 - count..3).fold(nested(SHARED), |text, copy| {
        let held = format!(
            "\"_tb_id\" \"{}\"\n\"_tb_linked_group_id\" \"room\"",
            copy + 1
        );
        let own = held.replace("\"room\"", &format!("\"alone{copy}\""));
        assert!(text.contains(&held));
        text.replacen(&held, &own, 1)
    })
}

/// Two copies of `room`, each holding for every `(name, link)` of `inner` a
/// group with a lamp: groups `11`, `12`… in the first, `21`, `22`… in the
/// second.
fn two_rooms(inner: &[(&str, &str)]) -> String {
    let mut entities = vec![worldspawn(&[])];
    for copy in 0..2 {
        let (id, x) = ((copy + 1).to_string(), 512.0 * copy as f64);
        entities.push(group(&id, "room", "room", None, x));
        for (place, (name, link)) in inner.iter().enumerate() {
            let at = x + 32.0 * place as f64;
            let inner = format!("{id}{}", place + 1);
            entities.push(group(&inner, name, link, Some(&id), at));
            entities.push(lamp(&inner, at));
        }
    }
    map(&entities)
}

#[test]
fn unlink_parts_the_selected_copies() {
    let bench = Bench::new(&plain_rooms(4));
    ok(&bench.run("unlink", &["group#2", "group#3"]));
    let ids = links(&bench.text());
    assert_eq!(ids[0], "room");
    assert_eq!(ids[3], "room");
    assert_ne!(ids[1], ids[2]);
    assert!(!ids[1..3].contains(&"room".to_string()), "{ids:?}");
    assert_eq!(reached(&bench, 520.0), 1);
    assert_eq!(reached(&bench, 1032.0), 1);
    assert_eq!(reached(&bench, 8.0), 2);

    // Alone on its link already.
    let before = bench.text();
    let output = bench.run("unlink", &["group#2"]);
    ok(&output);
    assert_eq!(bench.text(), before);
    assert!(output.stdout.contains("nothing to unlink"), "{output:?}");
}

/// Per entry of a `--json` report that gives a link change: the group, and
/// how many others it followed and follows.
fn relinked(report: &serde_json::Value) -> Vec<(String, u64, u64)> {
    let entries = report["changed"].as_array().expect("a list").iter();
    entries
        .filter(|entry| !entry["link"].is_null())
        .map(|entry| {
            assert!(entry["readdressed"].is_null(), "{report}");
            let count = |key: &str| entry["link"][key].as_u64().expect("a count");
            let group = entry["new"].as_str().expect("a descriptor");
            (group.to_string(), count("followed"), count("follows"))
        })
        .collect()
}

#[test]
fn unlink_reports_the_copy_it_parts_and_no_other() {
    let bench = Bench::new(&plain_rooms(3));
    let dry = bench.run("unlink", &["group#2", "--dry-run"]);
    ok(&dry);
    let output = bench.run("unlink", &["group#2", "--json"]);
    ok(&output);
    let new = links(&bench.text())[1].clone();
    let report = json(&output);
    assert_eq!(
        report["changed"],
        serde_json::json!([{
            "kind": "group",
            "old": "group#2",
            "new": "group#2",
            "link": {"from": "room", "to": new.as_str(), "followed": 2, "follows": 0},
        }])
    );
    let text = format!(
        "changed: 'group#2' -> 'group#2'\n  link:\n    from: room\n    to: {new}\n    \
         followed: 2\n    follows: 0\n"
    );
    assert!(dry.stdout.starts_with(&text), "{dry:?}");
}

#[test]
fn unlink_reports_the_groups_inside_that_were_cut_with_it() {
    let bench = Bench::new(&nested(SHARED));
    let output = bench.run("unlink", &["group#3", "--json"]);
    ok(&output);
    let cut = |group: &str| (group.to_string(), 2, 0);
    assert_eq!(
        relinked(&json(&output)),
        [cut("group#3"), cut("group#13"), cut("group#113")]
    );
}

#[test]
fn unlink_warns_when_a_later_save_puts_the_link_back() {
    let before = plain_rooms(3);
    let bench = Bench::new(&before);
    ok(&bench.run("unlink", &["group#2"]));
    let written = bench.text();
    let new = links(&written)[1].clone();
    let link = |id: &str| format!("\"_tb_linked_group_id\" \"{id}\"");
    let named = |name: &str| format!("\"_tb_name\" \"{name}\"\n\"_tb_id\" \"2\"");
    assert!(written.contains(&named("room")));

    // Saved as written, on renewed ids, and with the group renamed.
    for saved in [
        format!("{written}// a comment an editor would drop\n"),
        written
            .replace(&link("room"), &link("kept"))
            .replace(&link(&new), &link("parted")),
        written.replace(&named("room"), &named("annex")),
    ] {
        assert_ne!(saved, written);
        bench.replace(&saved);
        let output = bench.run("ls", &[]);
        assert!(!output.stderr.contains("warning"), "{}", output.stderr);
    }

    bench.replace(&before);
    let output = bench.run("ls", &[]);
    assert!(
        output.stderr.contains("missing or reverted")
            && output.stderr.contains("changed: 'group#2'\n"),
        "{}",
        output.stderr
    );
}

#[test]
fn unlink_of_every_copy_leaves_none_linked() {
    let bench = Bench::new(&nested(SHARED));
    ok(&bench.run("unlink", &["link:room", "--all"]));
    let mut ids = links(&bench.text());
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 9, "{ids:?}");
}

#[test]
fn unlink_refuses_what_is_no_group_and_names_the_one_around_it() {
    let bench = Bench::new(&plain_rooms(2));
    refuses(&bench, "unlink", &["light@8,8,8"], &["group#1", "not one"]);
}

/// Whichever copy it is run on, the separated room's shelf comes apart from
/// the two left behind, which still follow each other.
#[test]
fn unlink_after_separate_frees_the_copy_and_those_left_behind() {
    for light in ["light@8,8,8", "light@520,8,8", "light@1032,8,8"] {
        let bench = Bench::new(&separated(1));
        refuses(&bench, "set", &[light, "light=200"], &["`unlink 'group#"]);
    }
    for shelf in ["group#11", "group#12", "group#13"] {
        let bench = Bench::new(&separated(1));
        ok(&bench.run("unlink", &[shelf]));
        assert_eq!(reached(&bench, 1032.0), 1, "{shelf}");
        assert_eq!(reached(&bench, 8.0), 2, "{shelf}");
        assert_eq!(reached(&bench, 520.0), 2, "{shelf}");
        assert!(proves(&bench.text()), "{shelf}");
    }
}

/// With every room on its own the shelves are a link like any other, so the
/// edit writes, and the report lists each light it reached.
#[test]
fn groups_separate_leaves_linked_take_edits() {
    let bench = Bench::new(&separated(3));
    let output = bench.run("set", &["light@8,8,8", "light=200"]);
    ok(&output);
    assert_eq!(lit(&bench.text()), 3);
    for x in [8, 520, 1032] {
        assert!(
            output.stdout.contains(&format!("light@{x},8,8")),
            "{output:?}"
        );
    }
}

#[test]
fn unlink_of_a_room_cuts_the_links_inside_at_its_edge() {
    let lamps = [("lamp", "lamp"); 4];
    let bench = Bench::new(&two_rooms(&lamps));
    let output = bench.run("unlink", &["group#1"]);
    ok(&output);
    assert!(output.stdout.contains("`link:lamp` was cut"), "{output:?}");
    let ids = links(&bench.text());
    let (first, second) = ids.split_at(5);
    assert!(first[1..].iter().all(|id| *id == first[1]), "{ids:?}");
    assert!(second[1..].iter().all(|id| id == "lamp"), "{ids:?}");
    assert!(!second.contains(&first[0]) && !second.contains(&first[1]));
    for x in [8.0, 520.0] {
        assert_eq!(reached(&bench, x), 4);
    }
}

#[test]
fn unlink_cuts_an_inner_link_where_the_group_itself_shares_none() {
    // What Separate leaves: the last room is on a link of its own, and its
    // shelf and jar still follow the others'.
    for (map, room, x) in [
        (separated(1), "group#3", 1032.0),
        (separated(2), "group#2", 520.0),
    ] {
        let bench = Bench::new(&map);
        let output = bench.run("unlink", &[room]);
        ok(&output);
        assert!(output.stdout.contains("was cut at"), "{output:?}");
        assert!(!output.stdout.contains("nothing to unlink"), "{output:?}");
        assert_eq!(reached(&bench, x), 1);
        assert_eq!(reached(&bench, 8.0), 2);
    }
}

#[test]
fn unlink_of_a_group_that_follows_its_room_cuts_what_it_holds_outside() {
    // The shelves follow the rooms by place, on ids of their own; the jars
    // in them share a link with one outside.
    let mut text = nested([["one", "jar"], ["two", "jar"], ["three", "jar"]]);
    text.push_str(&group("9", "jar", "jar", None, 2048.0));
    text.push_str(&lamp("9", 2048.0));
    let bench = Bench::new(&text);
    let output = bench.run("unlink", &["group#11"]);
    ok(&output);
    assert!(output.stdout.contains("`link:jar` was cut"), "{output:?}");
    assert!(output.stdout.contains("only follows"), "{output:?}");
    assert!(!output.stdout.contains("unlinked with it"), "{output:?}");
    assert_eq!(reached(&bench, 8.0), 3);
    assert_eq!(reached(&bench, 2056.0), 1);
}

#[test]
fn unlink_cuts_inner_ids_that_differ_from_copy_to_copy() {
    let mut text = nested([["shelf", "one"], ["shelf", "two"], ["shelf", "two"]]);
    text.push_str(&group("9", "jar", "two", None, 2048.0));
    text.push_str(&lamp("9", 2048.0));
    let bench = Bench::new(&text);
    ok(&bench.run("unlink", &["group#11"]));
    assert_eq!(reached(&bench, 8.0), 3);
    assert_eq!(reached(&bench, 2056.0), 1);
}

#[test]
fn unlink_parts_a_group_whose_place_in_another_copy_is_linked_outside() {
    let mut text = nested([["one", "jar"], ["two", "jar"], ["two", "jar"]]);
    text.push_str(&group("9", "shelf", "two", None, 2048.0));
    text.push_str(&lamp("9", 2048.0));
    let bench = Bench::new(&text);
    let output = bench.run("unlink", &["group#11"]);
    ok(&output);
    assert!(!output.stdout.contains("left as it is"), "{output:?}");
    assert!(!links(&bench.text()).iter().take(9).any(|id| id == "two"));
    assert_eq!(reached(&bench, 8.0), 3);
    assert_eq!(reached(&bench, 2056.0), 1);
}

/// Two groups with no link id in one copy were linked to nothing there, so
/// cutting their places does not link them to each other.
#[test]
fn unlink_links_no_groups_that_held_no_id() {
    let mut text = map(&[worldspawn(&[])]);
    for (room, x) in [("1", 0.0), ("2", 512.0)] {
        let id = |part: &str| format!("{room}{part}");
        text.push_str(&group(&id("0"), "room", "room", None, x));
        text.push_str(&group(&id("1"), "wing", "wing", Some(&id("0")), x));
        for (part, inner, at) in [("2", "4", x), ("3", "5", x + 32.0)] {
            let shelf = group(&id(part), "shelf", "shelf", Some(&id("1")), at);
            text.push_str(&match room {
                "1" => shelf.replace("\"_tb_linked_group_id\" \"shelf\"\n", ""),
                _ => shelf,
            });
            text.push_str(&group(&id(inner), "jar", &id(inner), Some(&id(part)), at));
            text.push_str(&lamp(&id(inner), at));
        }
    }
    text.push_str(&group("9", "shelf", "shelf", None, 2048.0));
    text.push_str(&lamp("9", 2048.0));
    let bench = Bench::new(&text);
    ok(&bench.run("unlink", &["group#11", "group#14"]));
    for x in [8.0, 40.0] {
        assert_eq!(reached(&bench, x), 2, "{x}");
    }
    assert_eq!(reached(&bench, 2056.0), 1);
}

#[test]
fn unlink_of_a_shelf_and_its_room_says_only_what_it_did() {
    let bench = Bench::new(&two_rooms(&[("shelf", "shelf")]));
    let output = bench.run("unlink", &["group#11", "group#1"]);
    ok(&output);
    assert!(!output.stdout.contains("left as it is"), "{output:?}");
    assert_eq!(reached(&bench, 8.0), 1);
}

#[test]
fn unlink_lands_in_every_outer_copy() {
    let before = two_rooms(&[("shelf", "shelf"), ("shelf", "shelf")]);
    let bench = Bench::new(&before);
    refuses(&bench, "set", &["light@8,8,8", "light=200"], &["`unlink "]);
    let output = bench.run("unlink", &["group#22"]);
    ok(&output);
    assert!(output.stdout.contains("each of its 2 copies"), "{output:?}");
    let ids = links(&bench.text());
    assert_eq!([&ids[0], &ids[1]], ["room", "shelf"]);
    assert_eq!(ids[..3], ids[3..]);
    assert_ne!(ids[2], "shelf");
    for x in [8.0, 40.0, 520.0, 552.0] {
        assert_eq!(reached(&bench, x), 2, "{x}");
    }
}

#[test]
fn unlink_clears_two_nested_links_in_either_order() {
    let inner = [
        ("shelf", "shelf"),
        ("bracket", "bracket"),
        ("shelf", "shelf"),
        ("bracket", "bracket"),
    ];
    for [first, second] in [["group#13", "group#24"], ["group#14", "group#23"]] {
        let bench = Bench::new(&two_rooms(&inner));
        ok(&bench.run("unlink", &[first]));
        refuses(&bench, "set", &["light@8,8,8", "light=200"], &["`unlink "]);
        ok(&bench.run("unlink", &[second]));
        for x in [8.0, 40.0, 72.0, 104.0] {
            assert_eq!(reached(&bench, x), 2, "{first}, {second}: {x}");
        }
    }
}

#[test]
fn a_group_that_only_follows_a_linked_room_is_left_and_the_room_named() {
    for link in [["shelf"; 2], ["own", "other"]] {
        let before = two_rooms(&[("shelf", "shelf")]).replacen(
            "\"_tb_id\" \"21\"\n\"_tb_linked_group_id\" \"shelf\"",
            &format!("\"_tb_id\" \"21\"\n\"_tb_linked_group_id\" \"{}\"", link[1]),
            1,
        );
        let bench = Bench::new(&before);
        let output = bench.run("unlink", &["group#11"]);
        ok(&output);
        assert_eq!(bench.text(), before);
        assert!(
            output.stdout.contains("linked group 'group#1'"),
            "{output:?}"
        );
    }
}

#[test]
fn unlink_keeps_locks() {
    let region = crate::map::test_maps::entity(
        9,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[crate::map::test_maps::plain(
            [500.0, -8.0, -8.0],
            [640.0, 80.0, 80.0],
        )],
    );
    let bench = Bench::new(&format!("{}{region}", plain_rooms(2)));
    refuses(&bench, "unlink", &["group#2"], &["locked region `vault`"]);
    ok(&bench.run("unlink", &["group#2", "--force-lock"]));
    assert_eq!(reached(&bench, 8.0), 1);
}
