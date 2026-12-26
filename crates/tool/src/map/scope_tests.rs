//! Which entities a brush edit may touch, and how linked groups resolve.
//!
//! See: context/lib/testing_guide.md

use super::scope::{Scope, Selection};
use super::test_maps::{entity, map, parse, plain, worldspawn};

fn group(number: usize, id: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[plain([0.0; 3], [8.0; 3])])
}

fn scopes(entities: &[String]) -> Selection {
    Selection::of(&parse(&map(entities)))
}

#[test]
fn world_brushwork_is_in_scope_and_brush_entities_are_not() {
    let selection = scopes(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_layer"),
                ("_tb_id", "1"),
            ],
            &[],
        ),
        group(2, "2", &[("_tb_layer", "1")]),
        group(3, "3", &[("_tb_group", "2")]),
        entity(4, &[("classname", "func_group")], &[]),
        entity(
            5,
            &[("classname", "trigger_volume"), ("_tb_group", "2")],
            &[],
        ),
        entity(6, &[("classname", "fog_volume")], &[]),
        entity(7, &[("classname", "light")], &[]),
    ]);
    assert_eq!(
        selection.scopes,
        [
            Scope::World,
            Scope::World,
            Scope::World,
            Scope::World,
            Scope::World,
            Scope::Other,
            Scope::Other,
            Scope::Other
        ]
    );
    assert!(selection.link_sets.is_empty());
}

#[test]
fn a_link_set_gathers_each_instance_with_its_nested_groups() {
    let selection = scopes(&[
        worldspawn(&[]),
        group(1, "1", &[("_tb_linked_group_id", "pillar")]),
        group(2, "2", &[("_tb_group", "1")]),
        group(3, "3", &[("_tb_linked_group_id", "pillar")]),
        group(4, "4", &[("_tb_group", "3")]),
        group(5, "5", &[("_tb_linked_group_id", "arch")]),
        // A brush entity inside a linked group is never a member.
        entity(6, &[("classname", "fog_volume"), ("_tb_group", "1")], &[]),
    ]);
    // Sets sort by link id.
    assert_eq!(selection.link_sets.len(), 2);
    assert_eq!(selection.link_sets[0].link_id, "arch");
    assert_eq!(selection.link_sets[0].instances, [vec![5]]);
    assert_eq!(selection.link_sets[1].link_id, "pillar");
    assert_eq!(selection.link_sets[1].instances, [vec![1, 2], vec![3, 4]]);
    assert_eq!(
        selection.scopes,
        [
            Scope::World,
            Scope::Linked(1),
            Scope::Linked(1),
            Scope::Linked(1),
            Scope::Linked(1),
            Scope::Linked(0),
            Scope::Other
        ]
    );
}

#[test]
fn a_group_inside_another_goes_with_it_whatever_id_it_holds() {
    let inner = |number: usize, id: &str, parent: &str, link: &str| {
        let keys = [("_tb_group", parent), ("_tb_linked_group_id", link)];
        group(number, id, &keys)
    };
    let selection = scopes(&[
        worldspawn(&[]),
        // One id in each copy of the outer link: it follows that link.
        group(1, "1", &[("_tb_linked_group_id", "outer")]),
        inner(2, "2", "1", "inner"),
        group(3, "3", &[("_tb_linked_group_id", "outer")]),
        inner(4, "4", "3", "inner"),
        // An id of its own on each, as TrenchBroom writes them.
        group(5, "5", &[("_tb_linked_group_id", "hall")]),
        inner(6, "6", "5", "shelf"),
    ]);
    assert_eq!(selection.link_sets.len(), 2);
    assert_eq!(selection.link_sets[0].link_id, "hall");
    assert_eq!(selection.link_sets[0].instances, [vec![5, 6]]);
    assert_eq!(selection.link_sets[1].link_id, "outer");
    assert_eq!(selection.link_sets[1].instances, [vec![1, 2], vec![3, 4]]);
}

#[test]
fn nested_links_spoil_their_ids_everywhere() {
    let selection = scopes(&[
        worldspawn(&[]),
        group(1, "1", &[("_tb_linked_group_id", "outer")]),
        group(
            2,
            "2",
            &[("_tb_group", "1"), ("_tb_linked_group_id", "inner")],
        ),
        // Free-standing instances of both ids: merging these alone would
        // part them from the nested copies.
        group(3, "3", &[("_tb_linked_group_id", "inner")]),
        group(4, "4", &[("_tb_linked_group_id", "outer")]),
        group(5, "5", &[("_tb_linked_group_id", "clean")]),
    ]);
    assert_eq!(
        selection.scopes,
        [
            Scope::World,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Linked(0)
        ]
    );
    assert_eq!(selection.link_sets.len(), 1);
    assert_eq!(selection.link_sets[0].link_id, "clean");
}

#[test]
fn an_ambiguous_or_looping_parent_is_never_edited() {
    let selection = scopes(&[
        worldspawn(&[]),
        group(1, "7", &[("_tb_linked_group_id", "a")]),
        group(2, "7", &[]),
        group(3, "3", &[("_tb_group", "7")]),
        group(4, "4", &[("_tb_group", "5")]),
        group(5, "5", &[("_tb_group", "4")]),
        // A parent the file lacks is no parent.
        group(6, "6", &[("_tb_group", "99")]),
    ]);
    assert_eq!(
        selection.scopes,
        [
            Scope::World,
            Scope::Linked(0),
            Scope::World,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::World
        ]
    );
}

#[test]
fn a_link_met_on_an_unresolved_chain_is_spoiled_everywhere() {
    let selection = scopes(&[
        worldspawn(&[]),
        group(1, "7", &[]),
        group(2, "7", &[]),
        // Linked, under a parent id two groups claim.
        group(3, "3", &[("_tb_group", "7"), ("_tb_linked_group_id", "a")]),
        group(4, "4", &[("_tb_linked_group_id", "a")]),
        // Linked, in a parent loop.
        group(5, "5", &[("_tb_group", "6"), ("_tb_linked_group_id", "b")]),
        group(6, "6", &[("_tb_group", "5")]),
        group(7, "8", &[("_tb_linked_group_id", "b")]),
        // A linked ancestor reached before the chain fails.
        group(8, "9", &[("_tb_group", "7"), ("_tb_linked_group_id", "c")]),
        group(9, "10", &[("_tb_group", "9")]),
        group(10, "11", &[("_tb_linked_group_id", "c")]),
        group(11, "12", &[("_tb_linked_group_id", "clean")]),
    ]);
    assert_eq!(
        selection.scopes,
        [
            Scope::World,
            Scope::World,
            Scope::World,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Tangled,
            Scope::Linked(0),
        ]
    );
    assert_eq!(selection.link_sets.len(), 1);
    assert_eq!(selection.link_sets[0].link_id, "clean");
}
