use std::rc::Rc;

use postretro_level_format::light_membership::LightTable;

use super::*;

fn group(name: &str, parent: Option<u32>) -> AssemblyRecord {
    AssemblyRecord {
        name: name.to_owned(),
        parent,
    }
}

fn plate(tag: &str, map_group: Option<u32>) -> MapMember {
    MapMember {
        kind: MapMemberKind::TriggerVolume,
        tags: vec![tag.to_owned()],
        position: [0.0; 3],
        spawned_tags: Vec::new(),
        map_group,
    }
}

/// A trap in the open, and one in a room that has a plate of its own.
fn world() -> BuildWorld {
    let mut table = LightTable::new(Vec::new()).with_map_members(vec![
        plate("plate", Some(0)),
        plate("plate", Some(1)),
        plate("spare", Some(2)),
        plate("plate", None),
    ]);
    table.map_groups = vec![
        group("dart_trap", None),
        group("room", None),
        group("dart_trap", Some(1)),
        group("", None),
    ];
    table.unreached_groups = vec!["crates".to_owned()];
    BuildWorld::new(&table).unwrap()
}

fn plates(world: &BuildWorld, tag: Option<&str>, map_group: Option<u32>) -> Vec<u32> {
    let stubs = Rc::new(RefCell::new(BTreeSet::new()));
    let found = world.query("trigger_volume", tag, map_group, &stubs);
    let found = found.unwrap();
    assert!(stubs.borrow().is_empty(), "answered, not stubbed");
    let id = |member: &JsonValue| member["id"].as_u64().unwrap() as u32 - MAP_MEMBER_ID_BASE;
    found.as_array().unwrap().iter().map(id).collect()
}

#[test]
fn a_member_query_keeps_to_its_map_group_and_the_groups_inside_it() {
    let world = world();
    assert_eq!(plates(&world, None, None), [0, 1, 2, 3]);
    assert_eq!(plates(&world, None, Some(0)), [0]);
    assert_eq!(plates(&world, None, Some(1)), [1, 2]);
    assert_eq!(plates(&world, None, Some(2)), [2]);
    assert_eq!(plates(&world, Some("plate"), Some(1)), [1]);
}

#[test]
fn map_groups_are_found_by_name_in_map_order() {
    let world = world();
    assert_eq!(
        world.groups_named("dart_trap"),
        json!([{ "id": 0 }, { "id": 2 }])
    );
    for name in ["dart_traps", "crates", "Unnamed", ""] {
        assert_eq!(world.groups_named(name), json!([]), "`{name}`");
    }
}

#[test]
fn a_name_that_finds_nothing_says_whether_a_group_has_it() {
    let world = world();
    assert!(
        world
            .nothing_named("crates")
            .contains("holds nothing a level script can reach")
    );
    assert!(
        world
            .nothing_named("dart_traps")
            .ends_with("no map group has the name")
    );
    assert!(world.nothing_named("Unnamed").contains("with no name"));
    assert!(
        world
            .nothing_named("prefab:dart_trap@1")
            .contains("without `prefab:`")
    );
}
