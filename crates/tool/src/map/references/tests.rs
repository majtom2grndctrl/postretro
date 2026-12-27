//! What each reference reaches, on the tables `tests/map_references.rs`
//! holds compiled levels against.
//!
//! See: context/lib/testing_guide.md

use super::*;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

const MAP: &str = include_str!("../../../tests/fixtures/map/references.map");
const TABLE: &str = include_str!("../../../tests/fixtures/map/references.tsv");
const REFUSED: &str = include_str!("../../../tests/fixtures/map/references-refused.tsv");

fn rows(table: &str) -> impl Iterator<Item = Vec<&str>> {
    let lines = table.lines().filter(|line| !line.starts_with('#'));
    lines.map(|line| line.split('\t').collect())
}

fn label(document: &Document, id: NodeId) -> &str {
    let at = document.entity_position(id).expect("it is there");
    let label = document.entities[at].property("label");
    label.expect("each has a label")
}

fn labels(document: &Document, nodes: &[NodeId], between: &str) -> String {
    let labels: Vec<&str> = nodes.iter().map(|&node| label(document, node)).collect();
    labels.join(between)
}

/// What a reference reaches, as the tables write it.
fn reached(document: &Document, reach: &Reach) -> String {
    match reach {
        Reach::Missing => "-".to_string(),
        Reach::One(node) => label(document, *node).to_string(),
        Reach::Several(nodes) => labels(document, nodes, "|"),
        Reach::OtherCopy(node) => format!("!{}", label(document, *node)),
        Reach::All(nodes) if nodes.is_empty() => "-".to_string(),
        Reach::All(nodes) => labels(document, nodes, ","),
    }
}

fn references(document: &Document) -> References {
    References::of(document, &Definitions::of(None))
}

#[test]
fn references_match_the_table_the_compiler_is_held_to() {
    let document = parse(MAP);
    let mut found: Vec<String> = references(&document)
        .iter()
        .map(|held| {
            let id = &held.id;
            let mover = id
                .mover
                .map(|mover| format!("@{}", label(&document, mover)));
            format!(
                "{}\t{}\t{}{}\t{}",
                label(&document, id.from),
                id.key,
                id.token,
                mover.unwrap_or_default(),
                reached(&document, &held.reach)
            )
        })
        .collect();
    let mut table: Vec<String> = rows(TABLE).map(|row| row.join("\t")).collect();
    found.sort_unstable();
    table.sort_unstable();
    assert_eq!(found, table, "{}", found.join("\n"));
}

#[test]
fn a_reference_the_compiler_refuses_reaches_no_target() {
    for row in rows(REFUSED) {
        let [old, new, from, key, comes_to, _] = row[..] else {
            panic!("{row:?}");
        };
        let edited = MAP.replacen(&old.replace("\\n", "\n"), &new.replace("\\n", "\n"), 1);
        assert_ne!(edited, MAP, "{row:?}");
        let document = parse(&edited);
        let references = references(&document);
        let mut held = references
            .iter()
            .filter(|held| label(&document, held.id.from) == from && held.id.key == key);
        let held = held.next().expect("the reference");
        assert_eq!(reached(&document, &held.reach), comes_to, "{row:?}");
        assert!(held.reach.targets().is_empty(), "{row:?}");
    }
}

/// The member tag of a pool: a spawner by what it spawns, and a class of a
/// project's own, which may be an enemy. No light is one.
#[test]
fn a_member_tag_reaches_spawners_and_classes_of_a_projects_own() {
    let tagged = |number: usize, class: &str, key: &str| {
        let name = format!("{class}-{key}");
        let keys = [
            ("classname", class),
            ("origin", "0 0 0"),
            ("label", &name),
            (key, "pack x"),
        ];
        entity(number, &keys, &[])
    };
    let pool = [
        ("classname", "ai_attack_pool"),
        ("origin", "0 0 0"),
        ("member_tag", "pack"),
    ];
    let document = parse(&map(&[
        worldspawn(&[]),
        tagged(1, "entity_spawner", "spawned_tags"),
        tagged(2, "entity_spawner", "_tags"),
        tagged(3, "mod_grunt", "_tags"),
        tagged(4, "light", "_tags"),
        entity(5, &pool, &[]),
    ]));
    let references = references(&document);
    let held: Vec<&Reference> = references.iter().collect();
    let [held] = held[..] else {
        panic!("{held:?}");
    };
    assert_eq!(
        reached(&document, &held.reach),
        "entity_spawner-spawned_tags,mod_grunt-_tags"
    );
}

#[test]
fn a_light_its_group_gives_a_mover_is_a_reference_with_no_name() {
    let group = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "lift"),
        ("_tb_id", "1"),
    ];
    let lamp = |number: usize, class: &str| {
        let keys = [
            ("classname", class),
            ("origin", "0 0 0"),
            ("_falloff_range", "64"),
            ("_tb_group", "1"),
        ];
        entity(number, &keys, &[])
    };
    let mover = [
        ("classname", "kinematic_mover"),
        ("name", "cab"),
        ("label", "cab"),
        ("_tb_group", "1"),
    ];
    let document = parse(&map(&[
        worldspawn(&[]),
        entity(1, &group, &[]),
        lamp(2, "light_dynamic"),
        lamp(3, "light"),
        entity(4, &mover, &[plain([0.0; 3], [8.0; 3])]),
    ]));
    let references = references(&document);
    let held: Vec<&Reference> = references.iter().collect();
    let [held] = held[..] else {
        panic!("{held:?}");
    };
    assert_eq!((held.reads, held.id.token.as_str()), (Reads::Mover, ""));
    assert_eq!(reached(&document, &held.reach), "cab");
}

/// What one group's members get of an unscoped tag, at any depth.
#[test]
fn a_reference_limited_to_a_group_reaches_its_members_alone() {
    let document = parse(MAP);
    let marker = |name: &str| {
        let mut markers = document.entities.iter();
        let marker = markers.find(|entity| entity.property("_tb_id") == Some(name));
        marker.expect("a group").id
    };
    let references = references(&document);
    let of = |from: &str, key: &str| {
        let mut held = references.iter();
        held.find(|held| label(&document, held.id.from) == from && held.id.key == key)
            .expect("the reference")
    };
    let within = |held: &Reference, group: &str| {
        let members = members(&document, &[marker(group)]);
        labels(&document, &held.within(&members[0]), ",")
    };
    let all = of("loose_all", "target_tag");
    assert_eq!(within(all, "1"), "m1,trap3");
    assert_eq!(within(all, "2"), "m2");
    assert_eq!(within(all, "3"), "trap3");
    assert_eq!(within(all, "4"), "");
    let landmark = of("seamless1", "landmark");
    assert_eq!(within(landmark, "1"), "mark1");
    assert_eq!(within(landmark, "2"), "");
}

#[test]
fn a_seam_another_shares_its_name_with_still_answers_within_its_group() {
    let twice = MAP.replace("\"name\" \"seam2\"", "\"name\" \"seam0\"");
    let document = parse(&twice);
    let references = references(&document);
    let mut held = references.iter();
    let held = held.find(|held| label(&document, held.id.from) == "arrival");
    let held = held.expect("the reference");
    let Reach::Several(seams) = &held.reach else {
        panic!("{held:?}");
    };
    assert!(held.reach.targets().is_empty());
    let one = HashSet::from([seams[0]]);
    assert_eq!(held.within(&one), [seams[0]]);
}
