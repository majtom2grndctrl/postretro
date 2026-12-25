use super::*;

/// A tree from each group's parent, by position.
fn tree(parents: &[Option<usize>]) -> GroupTree {
    GroupTree::new(
        parents
            .iter()
            .enumerate()
            .map(|(index, parent)| Group {
                label: format!("group {index}"),
                parent: parent.map(GroupId),
                ..Group::default()
            })
            .collect(),
    )
}

/// Members in the groups listed, all called `open`; a member's index is its
/// position.
fn open_in(tree: &GroupTree, groups: &[Option<usize>]) -> NameTable {
    let mut table = NameTable::default();
    for (member, group) in groups.iter().enumerate() {
        table.insert(tree, "open", group.map(GroupId), member);
    }
    table
}

#[test]
fn each_copy_finds_its_own_member() {
    let tree = tree(&[None, None]);
    let names = open_in(&tree, &[Some(0), Some(1)]);
    assert_eq!(
        names.closest(&tree, Some(GroupId(0)), "open"),
        Lookup::Found(0)
    );
    assert_eq!(
        names.closest(&tree, Some(GroupId(1)), "open"),
        Lookup::Found(1)
    );
}

#[test]
fn a_direct_member_wins_over_one_in_a_nested_group() {
    let tree = tree(&[None, Some(0)]);
    // An ungrouped lift beside a placed door, and a lift directly in a room
    // that holds a door group.
    assert_eq!(
        open_in(&tree, &[Some(0), None]).closest(&tree, None, "open"),
        Lookup::Found(1)
    );
    assert_eq!(
        open_in(&tree, &[Some(1), Some(0)]).closest(&tree, Some(GroupId(0)), "open"),
        Lookup::Found(1)
    );
}

#[test]
fn a_nested_member_wins_over_one_further_out() {
    let tree = tree(&[None, Some(0)]);
    let names = open_in(&tree, &[None, Some(1)]);
    assert_eq!(
        names.closest(&tree, Some(GroupId(0)), "open"),
        Lookup::Found(1)
    );
}

#[test]
fn a_name_the_group_lacks_is_found_further_out() {
    let tree = tree(&[None, Some(0), None]);
    let names = open_in(&tree, &[Some(2)]);
    assert_eq!(
        names.closest(&tree, Some(GroupId(1)), "open"),
        Lookup::Found(0)
    );
}

#[test]
fn equally_close_members_are_ambiguous_in_map_order() {
    let tree = tree(&[None, None, None]);
    let names = open_in(&tree, &[Some(1), Some(2), None, None]);
    assert_eq!(
        names.closest(&tree, None, "open"),
        Lookup::Ambiguous(vec![2, 3])
    );
    let nested = open_in(&tree, &[Some(1), Some(2)]);
    assert_eq!(
        nested.closest(&tree, Some(GroupId(0)), "open"),
        Lookup::Ambiguous(vec![0, 1])
    );
}

#[test]
fn an_unused_name_is_missing() {
    let tree = tree(&[None]);
    assert_eq!(
        open_in(&tree, &[Some(0)]).closest(&tree, None, "closed"),
        Lookup::Missing
    );
}

#[test]
fn groups_that_contain_each_other_stand_at_map_level() {
    // Two groups in a loop, and a third inside one of them.
    let tree = tree(&[Some(1), Some(0), Some(0)]);
    assert_eq!(tree.parent(GroupId(0)), None);
    assert_eq!(tree.parent(GroupId(1)), None);
    assert_eq!(tree.parent(GroupId(2)), Some(GroupId(0)));
}

/// Groups as `(name, link id, parent)`, blanks reading as absent.
fn named(groups: &[(&str, &str, Option<usize>)]) -> GroupTree {
    GroupTree::new(
        groups
            .iter()
            .map(|(name, link_id, parent)| Group {
                label: format!("`{name}`"),
                name: authored_group_name(name),
                link_id: (!link_id.is_empty()).then(|| (*link_id).to_owned()),
                parent: parent.map(GroupId),
            })
            .collect(),
    )
}

#[test]
fn a_group_name_is_what_the_author_typed() {
    for (raw, name) in [
        ("dart_trap", Some("dart_trap")),
        (" dart trap ", Some("dart trap")),
        ("prefab:dart_trap@a1b2c3d4e", Some("dart_trap")),
        ("prefab:dart_trap", Some("dart_trap")),
        ("prefab:dart_trap@", Some("dart_trap")),
        ("Unnamed", None),
        ("prefab:@a1b2c3d4e", None),
        ("  ", None),
    ] {
        assert_eq!(authored_group_name(raw).as_deref(), name, "`{raw}`");
    }
}

#[test]
fn copies_share_a_name_or_a_link_id() {
    let tree = named(&[
        ("door", "", None),
        ("door", "", None),
        ("prefab:door@1", "", None),
        ("prefab:door@2", "", None),
        ("Unnamed", "link", None),
        ("Unnamed", "link", None),
        ("renamed", "link", None),
        ("Unnamed", "", None),
        ("Unnamed", "other", None),
    ]);
    let copies = |a, b| tree.are_copies(GroupId(a), GroupId(b));
    assert!(
        copies(0, 1) && copies(0, 2) && copies(2, 3),
        "a shared name"
    );
    assert!(copies(4, 5) && copies(4, 6), "a shared link id");
    assert!(!copies(4, 7) && !copies(4, 8) && !copies(7, 8), "no name");
    assert!(!copies(0, 4) && !copies(0, 0));
}

#[test]
fn a_link_id_and_a_name_chain_groups_into_one_set() {
    let tree = named(&[
        ("door", "", None),
        ("gate", "link", None),
        ("door", "link", None),
    ]);
    assert!(tree.are_copies(GroupId(0), GroupId(1)));
}

#[test]
fn a_group_is_never_a_copy_of_one_it_sits_in() {
    let tree = named(&[
        ("room", "", None),
        ("room", "", Some(0)),
        ("room", "", None),
    ]);
    assert!(!tree.are_copies(GroupId(0), GroupId(1)));
    assert!(tree.are_copies(GroupId(1), GroupId(2)));
}

#[test]
fn a_reference_into_a_copy_of_an_outer_group_is_seen_from_an_inner_one() {
    // Two rooms, a door group in each, and a store.
    let tree = named(&[
        ("room", "", None),
        ("door", "", Some(0)),
        ("room", "", None),
        ("door", "", Some(2)),
        ("store", "", None),
    ]);
    let between = |from: usize, to: usize| {
        tree.copies_between(Some(GroupId(from)), Some(GroupId(to)))
            .map(|(from, to)| (from.0, to.0))
    };
    assert_eq!(
        between(1, 2),
        Some((0, 2)),
        "from a door into the other room"
    );
    assert_eq!(between(1, 3), Some((1, 3)), "the innermost pair");
    assert_eq!(between(1, 0), None, "outward to its own room");
    assert_eq!(between(1, 4), None, "to a group with no copy");
    assert_eq!(tree.copies_between(None, Some(GroupId(3))), None);
}
