//! Which ids link on their own, and which belong to an outer link.
//!
//! See: context/lib/testing_guide.md

use super::nesting::{Held, links};

/// Groups as (link id, position of the group around it).
fn linking(groups: &[(&str, Option<usize>)]) -> Vec<String> {
    let groups: Vec<Held> = groups
        .iter()
        .map(|&(link, parent)| Held {
            link: (!link.is_empty()).then_some(link),
            parent,
        })
        .collect();
    links(&groups).into_iter().map(str::to_string).collect()
}

#[test]
fn an_id_on_one_group_links_nothing() {
    assert!(linking(&[("a", None), ("b", Some(0)), ("", None)]).is_empty());
}

#[test]
fn an_id_held_once_in_every_outer_copy_belongs_to_the_outer_link() {
    // A shelf in each room, and a jar in each shelf.
    let rooms = [
        ("room", None),
        ("shelf", Some(0)),
        ("jar", Some(1)),
        ("room", None),
        ("shelf", Some(3)),
        ("jar", Some(4)),
    ];
    assert_eq!(linking(&rooms), ["room"]);
}

#[test]
fn an_id_held_elsewhere_or_twice_in_a_copy_links_on_its_own() {
    let one_outside = [
        ("room", None),
        ("shelf", Some(0)),
        ("room", None),
        ("shelf", Some(2)),
        ("shelf", None),
    ];
    assert_eq!(linking(&one_outside), ["room", "shelf"]);
    let twice = [
        ("room", None),
        ("shelf", Some(0)),
        ("shelf", Some(0)),
        ("room", None),
        ("shelf", Some(3)),
        ("shelf", Some(3)),
    ];
    assert_eq!(linking(&twice), ["room", "shelf"]);
    // As many shelves as rooms, both in one room.
    let both_in_one = [
        ("room", None),
        ("shelf", Some(0)),
        ("shelf", Some(0)),
        ("room", None),
    ];
    assert_eq!(linking(&both_in_one), ["room", "shelf"]);
}

#[test]
fn an_id_at_another_place_in_a_copy_links_on_its_own() {
    let crossed = [
        ("room", None),
        ("shelf", Some(0)),
        ("bracket", Some(0)),
        ("room", None),
        ("bracket", Some(3)),
        ("shelf", Some(3)),
    ];
    assert_eq!(linking(&crossed), ["bracket", "room", "shelf"]);
}

#[test]
fn inner_groups_of_groups_that_do_not_link_are_a_link() {
    // As TrenchBroom's Separate leaves the shelves of one of two rooms.
    let separated = [
        ("room", None),
        ("shelf", Some(0)),
        ("room of its own", None),
        ("shelf", Some(2)),
    ];
    assert_eq!(linking(&separated), ["shelf"]);
}

#[test]
fn a_loop_of_parents_ends() {
    assert_eq!(linking(&[("a", Some(1)), ("a", Some(0))]), ["a"]);
}
