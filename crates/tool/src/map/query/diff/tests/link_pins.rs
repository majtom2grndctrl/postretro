//! `diff` pins on what a changed link id reports.
//!
//! See: context/lib/testing_guide.md

use super::super::tests::diff;
use super::fixtures::*;

/// Groups `1`, `2`… named `room`, on the link ids `links` gives them.
fn rooms(links: &[&str]) -> String {
    let mut entities = vec![ws(&[])];
    for (at, link) in links.iter().enumerate() {
        let id = (at + 1).to_string();
        entities.push(group(&id, "room", &[("_tb_linked_group_id", link)], &[]));
    }
    map(&entities)
}

#[test]
fn diff_reports_a_group_taken_off_its_link_and_put_back() {
    let (linked, parted) = (rooms(&["room"; 3]), rooms(&["room", "own", "room"]));
    assert_eq!(
        diff(&linked, &parted),
        ["~ group#2 -> group#2: link[room:2->own:0]"]
    );
    assert_eq!(
        diff(&parted, &linked),
        ["~ group#2 -> group#2: link[own:0->room:2]"]
    );
}

#[test]
fn diff_ignores_link_ids_renewed_for_the_same_groups() {
    let before = rooms(&["room", "room", "alone"]);
    assert!(diff(&before, &rooms(&["new", "new", "fresh"])).is_empty());
}

#[test]
fn diff_reports_groups_whose_renewed_link_gained_a_copy() {
    assert_eq!(
        diff(&rooms(&["room"; 2]), &rooms(&["new"; 3])),
        [
            "~ group#1 -> group#1: link[room:1->new:2]",
            "~ group#2 -> group#2: link[room:1->new:2]",
            "+ group#3",
        ]
    );
}

/// TrenchBroom gives the groups inside linked copies the first copy's ids.
#[test]
fn diff_ignores_link_ids_shared_out_inside_linked_copies() {
    let build = |links: [&str; 2]| {
        let mut entities = vec![ws(&[])];
        for (outer, inner, link) in [("212", "213", links[0]), ("300", "301", links[1])] {
            entities.push(group(
                outer,
                "room",
                &[("_tb_linked_group_id", "room")],
                &[],
            ));
            let keys = [("_tb_linked_group_id", link), ("_tb_group", outer)];
            entities.push(group(inner, "fixture", &keys, &[]));
        }
        map(&entities)
    };
    let (own, shared) = (build(["a", "b"]), build(["a", "a"]));
    assert!(diff(&own, &shared).is_empty());
    assert!(diff(&shared, &own).is_empty());
}
