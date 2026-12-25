// Which of a map's groups its level keeps, in what order, under which names.
// See: context/lib/build_pipeline.md §Map groups

use glam::DVec3;

use super::*;
use crate::name_scope::{Group, GroupTree};

/// Named groups with their parents, by position.
fn map(groups: &[(Option<&str>, Option<usize>)]) -> MemberGroups {
    MemberGroups::new(GroupTree::new(
        groups
            .iter()
            .map(|&(name, parent)| Group {
                name: name.map(str::to_owned),
                parent: parent.map(GroupId),
                ..Group::default()
            })
            .collect(),
    ))
}

/// Add one record to `table`, in `group`.
fn add(groups: &mut MemberGroups, table: AssemblyTable, group: Option<usize>) {
    let lengths = AssemblyTable::ALL.map(|each| {
        let length = groups.of_table(each).len();
        (each, length + usize::from(each == table))
    });
    groups.record_new(lengths, group.map(GroupId));
}

fn entity(classname: &str) -> MapEntityRecord {
    MapEntityRecord {
        classname: classname.to_owned(),
        origin: DVec3::ZERO,
        angles: [0.0; 3],
        key_values: Vec::new(),
        tags: Vec::new(),
    }
}

fn names(recorded: &RecordedGroups) -> Vec<(&str, Option<u32>)> {
    recorded
        .section
        .iter()
        .flat_map(|section| &section.assemblies)
        .map(|assembly| (assembly.name.as_str(), assembly.parent))
        .collect()
}

#[test]
fn a_map_whose_groups_hold_nothing_recorded_writes_no_section() {
    let mut groups = map(&[(Some("crates"), None), (None, Some(0))]);
    add(&mut groups, AssemblyTable::Movers, None);
    let recorded = recorded_groups(&groups, &[], &[]);
    assert!(recorded.section.is_none());
    assert_eq!(recorded.index_of(Some(GroupId(0))), None);
    assert_eq!(recorded.unreached_names(&groups.tree), ["crates"]);
}

#[test]
fn a_group_holding_only_fog_is_kept() {
    let mut groups = map(&[(Some("vent"), None)]);
    add(&mut groups, AssemblyTable::FogVolumes, Some(0));
    let recorded = recorded_groups(&groups, &[], &[]);
    assert_eq!(names(&recorded), [("vent", None)]);
    let section = recorded.section.unwrap();
    assert_eq!(section.group_of(AssemblyTable::FogVolumes, 0), Some(0));
}

// The level drops a bake-only light and one buried in solid. A light after it
// moves up, and a group that held nothing else goes with it.
#[test]
fn only_lights_the_level_keeps_count_and_at_the_place_it_keeps_them() {
    let mut groups = map(&[(Some("dropped"), None), (Some("kept"), None)]);
    add(&mut groups, AssemblyTable::Lights, Some(0));
    add(&mut groups, AssemblyTable::Lights, Some(1));
    let recorded = recorded_groups(&groups, &[], &[1]);
    assert_eq!(names(&recorded), [("kept", None)]);
    assert_eq!(recorded.index_of(Some(GroupId(0))), None);
    assert_eq!(recorded.index_of(Some(GroupId(1))), Some(0));
    let section = recorded.section.unwrap();
    assert_eq!(section.group_of(AssemblyTable::Lights, 0), Some(0));
    assert_eq!(section.group_of(AssemblyTable::Lights, 1), None);
}

#[test]
fn an_entity_no_script_can_ask_for_records_no_group() {
    let mut groups = map(&[(Some("trap"), None), (Some("decor"), None)]);
    add(&mut groups, AssemblyTable::MapEntities, Some(1));
    add(&mut groups, AssemblyTable::MapEntities, Some(0));
    let entities = [
        entity("prop_mesh"),
        entity(crate::script_light_membership::BILLBOARD_EMITTER_CLASSNAME),
    ];
    let recorded = recorded_groups(&groups, &entities, &[]);
    assert_eq!(names(&recorded), [("trap", None)]);
    let section = recorded.section.unwrap();
    assert_eq!(section.group_of(AssemblyTable::MapEntities, 0), None);
    assert_eq!(section.group_of(AssemblyTable::MapEntities, 1), Some(0));
}

// An editor may write a group before the one around it. The group around a kept
// one is kept too, though nothing recorded stands in it directly.
#[test]
fn a_parent_comes_before_its_children_and_an_unnamed_group_has_an_empty_name() {
    let mut groups = map(&[
        (Some("inner"), Some(2)),
        (Some("empty"), Some(2)),
        (None, None),
    ]);
    add(&mut groups, AssemblyTable::Movers, Some(0));
    add(&mut groups, AssemblyTable::Movers, None);
    let recorded = recorded_groups(&groups, &[], &[]);
    assert_eq!(names(&recorded), [("", None), ("inner", Some(0))]);
    let section = recorded.section.unwrap();
    assert_eq!(section.group_of(AssemblyTable::Movers, 0), Some(1));
    assert_eq!(section.group_of(AssemblyTable::Movers, 1), None);
}
