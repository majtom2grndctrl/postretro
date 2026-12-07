//! Descriptors and containers at the edges of their grammar: groups and
//! layers as TrenchBroom loads them, and descriptor spellings, quoting and
//! collisions.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::Index;
use super::descriptor::{Malformed, parse};
use crate::map::document::Document;
use crate::map::test_maps::{entity, map, parse as parse_map, plain, worldspawn};
use crate::map::view::containers::{ContainerKind, DropReason, Warning};
use crate::map::view::{Container, DEFAULT_LAYER, ObjectId};

fn select(index: &Index<'_>, text: &str) -> Vec<ObjectId> {
    let address = parse(text).unwrap_or_else(|error| panic!("{text}: {error:?}"));
    index
        .resolve(&address)
        .unwrap_or_else(|error| panic!("{text}: ambiguous {error:?}"))
}

fn round_trips(index: &Index<'_>) {
    for object in index.objects() {
        let text = index.descriptor(object);
        assert_eq!(
            select(index, text),
            [object],
            "`{text}` does not select {object:?} alone"
        );
    }
}

/// A group or layer entity holding one 8-unit box at `at`.
fn container(
    number: usize,
    kind: &str,
    id: &str,
    name: &str,
    extra: &[(&str, &str)],
    at: f64,
) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", kind),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[plain([at; 3], [at + 8.0; 3])])
}

fn group(number: usize, id: &str, name: &str, extra: &[(&str, &str)], at: f64) -> String {
    container(number, "_tb_group", id, name, extra, at)
}

fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", "light"), ("origin", origin)];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

fn group_named(index: &Index<'_>, source: usize) -> usize {
    index
        .view
        .groups
        .iter()
        .position(|group| group.source == source)
        .expect("a loaded group")
}

fn entity_at(index: &Index<'_>, source: usize) -> usize {
    index
        .view
        .entities
        .iter()
        .position(|entity| entity.source == source)
        .expect("an entity")
}

fn dropped(index: &Index<'_>) -> Vec<(ContainerKind, usize, DropReason)> {
    index
        .view
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            Warning::Dropped {
                kind,
                entity,
                reason,
                ..
            } => Some((*kind, *entity, reason.clone())),
            Warning::SharedId { .. } => None,
        })
        .collect()
}

fn shared_ids(index: &Index<'_>) -> Vec<String> {
    index
        .view
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            Warning::SharedId { id, .. } => Some(id.clone()),
            Warning::Dropped { .. } => None,
        })
        .collect()
}

fn dev_map(name: &str) -> Document {
    let path = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("cargo sets CARGO_MANIFEST_DIR for its test runs"),
    )
    .join("../../content/dev/maps")
    .join(name);
    Document::parse(std::fs::read_to_string(&path).expect("dev map reads")).expect("dev map parses")
}

/// Research pin R-7 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn faceless_plane_brush_descriptor_prints_solid_and_every_face_line() {
    use crate::map::geometry::{Plane, Solid};
    for (map_name, name) in [
        ("combat-demo.map", Some("ammo_pickup_volume")),
        ("kinematic-platform.map", None),
    ] {
        let document = dev_map(map_name);
        let index = Index::build(&document);
        let mut found = 0;
        for (brush_index, brush) in index.view.brushes.iter().enumerate() {
            let (entity, number) = brush.source;
            let source = &document.entities[entity];
            if name.is_some_and(|name| source.property("name") != Some(name)) {
                continue;
            }
            let faces = &source.brushes[number].faces;
            let planes: Vec<Plane> = faces
                .iter()
                .filter_map(|face| Plane::from_points(&face.points))
                .collect();
            if Solid::from_planes(planes).is_some() {
                continue;
            }
            let hull = brush.hull.as_ref().expect("the other planes bound a solid");
            assert!(hull.faces.len() < faces.len(), "a plane carries no face");
            let bounds =
                crate::map::view::Bounds::of_points(hull.vertices()).expect("a hull has vertices");
            let text = format!("brush[{}]", super::number::bounds(&bounds));
            assert!(
                index
                    .descriptor(ObjectId::Brush(brush_index))
                    .starts_with(&text)
            );
            assert_eq!(
                select(&index, index.descriptor(ObjectId::Brush(brush_index))),
                [ObjectId::Brush(brush_index)]
            );
            for face in brush.faces.clone() {
                assert_eq!(
                    select(&index, index.descriptor(ObjectId::Face(face))),
                    [ObjectId::Face(face)]
                );
            }
            found += 1;
        }
        assert!(found > 0, "{map_name} holds a brush with a faceless plane");
    }
}

/// Research pin R-11 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn descriptor_spellings_of_one_object_select_the_same_object() {
    let document = parse_map(&map(&[
        worldspawn(&[plain([-0.0004, 0.0, 0.0], [16.5, 64.0, 64.0])]),
        light(1, "1024 512 304", &[]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        index.descriptor(ObjectId::Brush(0)),
        "brush[0,0,0..16.5,64,64]"
    );
    let light = select(&index, "light@1024,512,304");
    assert_eq!(light, [ObjectId::Entity(0)]);
    assert_eq!(select(&index, "light@1024.0,512,304.0004"), light);
    let top = select(&index, "brush[0,0,0..16.5,64,64]:+z");
    assert_eq!(top.len(), 1);
    assert_eq!(select(&index, "brush[0,0,0..16.5,64,64]:(0,0,1)"), top);
    assert_eq!(
        select(&index, "brush[0,0,0..16.5,64,64]:(0.00004,0,1)"),
        top
    );
    assert_eq!(index.descriptor(top[0]), "brush[0,0,0..16.5,64,64]:+z");
}

/// L1 instances 100 and 200, each holding an L2 instance named `fixture`
/// with a light labelled `lamp`; L3 instances 300 and 400 each holding two
/// lights labelled `twin`.
fn nested_links() -> String {
    map(&[
        worldspawn(&[]),
        group(1, "100", "room", &[("_tb_linked_group_id", "l1")], 0.0),
        group(
            2,
            "101",
            "fixture",
            &[("_tb_group", "100"), ("_tb_linked_group_id", "l2")],
            10.0,
        ),
        light(3, "12 12 12", &[("_tb_group", "101"), ("label", "lamp")]),
        group(4, "200", "room", &[("_tb_linked_group_id", "l1")], 100.0),
        group(
            5,
            "201",
            "fixture",
            &[("_tb_group", "200"), ("_tb_linked_group_id", "l2")],
            110.0,
        ),
        light(6, "112 112 112", &[("_tb_group", "201"), ("label", "lamp")]),
        group(7, "300", "bay", &[("_tb_linked_group_id", "l3")], 200.0),
        light(8, "201 201 201", &[("_tb_group", "300"), ("label", "twin")]),
        light(9, "202 202 202", &[("_tb_group", "300"), ("label", "twin")]),
        group(10, "400", "bay", &[("_tb_linked_group_id", "l3")], 300.0),
        light(
            11,
            "301 301 301",
            &[("_tb_group", "400"), ("label", "twin")],
        ),
        light(
            12,
            "302 302 302",
            &[("_tb_group", "400"), ("label", "twin")],
        ),
        light(13, "500 0 0", &[("name", "hall_light")]),
        light(14, "501 0 0", &[("name", "hall_light")]),
    ])
}

/// Research pin R-13 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn nested_linked_groups_print_labels_under_their_link_paths() {
    let document = parse_map(&nested_links());
    let index = Index::build(&document);
    assert_eq!(
        index.descriptor(ObjectId::Entity(entity_at(&index, 3))),
        "group#100/fixture/label:lamp"
    );
    assert_eq!(
        index.descriptor(ObjectId::Entity(entity_at(&index, 6))),
        "group#200/fixture/label:lamp"
    );
    for source in [8, 9, 11, 12] {
        assert!(
            index
                .descriptor(ObjectId::Entity(entity_at(&index, source)))
                .starts_with("light@")
        );
    }
    round_trips(&index);
}

#[test]
fn linked_label_prints_instance_scoped_descriptors() {
    let document = parse_map(&nested_links());
    let index = Index::build(&document);
    let lamps = [entity_at(&index, 3), entity_at(&index, 6)].map(ObjectId::Entity);
    // The bare form selects both, so a verb that needs one refuses.
    assert_eq!(select(&index, "label:lamp"), lamps);
    assert_eq!(select(&index, "group#100/fixture/label:lamp"), [lamps[0]]);
    assert_eq!(select(&index, "group#200/fixture/label:lamp"), [lamps[1]]);
    assert_eq!(select(&index, "group#200/label:lamp"), [lamps[1]]);
    // A name repeated outside any link prints the geometric form.
    assert_eq!(
        index.descriptor(ObjectId::Entity(entity_at(&index, 13))),
        "light@500,0,0"
    );
    assert_eq!(
        index.descriptor(ObjectId::Entity(entity_at(&index, 14))),
        "light@501,0,0"
    );
}

/// Research pin R-15 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn labelled_object_in_a_tie_prints_label_and_unlabelled_gets_ordinal() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        light(1, "8 8 8", &[("label", "lamp")]),
        light(2, "8 8 8", &[]),
    ]));
    let index = Index::build(&document);
    assert_eq!(index.descriptor(ObjectId::Entity(0)), "label:lamp");
    assert_eq!(index.descriptor(ObjectId::Entity(1)), "light@8,8,8~2");
    assert_eq!(select(&index, "light@8,8,8~2"), [ObjectId::Entity(1)]);
    assert_eq!(
        select(&index, "light@8,8,8"),
        [ObjectId::Entity(0), ObjectId::Entity(1)]
    );
}

/// Research pin R-16 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn labels_holding_descriptor_syntax_print_as_label_descriptors() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        light(1, "0 0 0", &[("label", "lamp~2")]),
        light(2, "1 0 0", &[("label", "hall/east")]),
        light(3, "2 0 0", &[("label", "east door")]),
        light(4, "3 0 0", &[("label", "a:b")]),
        light(5, "4 0 0", &[("label", "lamp")]),
        entity(
            6,
            &[("classname", "func_door"), ("name", "x@y")],
            &[plain([16.0; 3], [32.0; 3])],
        ),
    ]));
    let index = Index::build(&document);
    let printed: Vec<String> = (0..6)
        .map(|e| index.descriptor(ObjectId::Entity(e)).to_string())
        .collect();
    assert_eq!(printed[0], "light@0,0,0");
    assert_eq!(printed[1], "light@1,0,0");
    assert_eq!(printed[2], "label:east door");
    assert_eq!(
        index.shell_descriptor(ObjectId::Entity(2)),
        "'label:east door'"
    );
    assert_eq!(printed[3], "label:a:b");
    assert_eq!(printed[4], "label:lamp");
    assert_eq!(printed[5], "name:x@y");
    round_trips(&index);
    let lamp = ObjectId::Entity(4);
    for object in index.objects().filter(|&object| object != lamp) {
        assert!(!select(&index, index.descriptor(object)).contains(&lamp));
    }
}

/// Research pin R-24 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn region_names_that_collide_with_entities_or_each_other_stay_selectable() {
    let region = |n: usize, name: &str, at: f64| {
        entity(
            n,
            &[("classname", "map_region"), ("name", name)],
            &[plain([at; 3], [at + 64.0; 3])],
        )
    };
    let document = parse_map(&map(&[
        worldspawn(&[]),
        region(1, "hall", 0.0),
        entity(
            2,
            &[("classname", "func_door"), ("name", "hall")],
            &[plain([8.0; 3], [16.0; 3])],
        ),
        region(3, "yard", 100.0),
        region(4, "yard", 200.0),
    ]));
    let index = Index::build(&document);
    assert_eq!(select(&index, "region:hall"), [ObjectId::Entity(0)]);
    assert_eq!(select(&index, "name:hall"), [ObjectId::Entity(1)]);
    let yard = index
        .meta
        .region_named("yard")
        .expect("one region named yard");
    assert_eq!(select(&index, "region:yard"), [ObjectId::Region(yard)]);
    assert_eq!(index.meta.regions[yard].entities, [2, 3]);
    assert_eq!(index.descriptor(ObjectId::Region(yard)), "region:yard");
    for yard in [2, 3] {
        let text = index.descriptor(ObjectId::Entity(yard));
        assert!(text.starts_with("map_region["), "{text}");
        assert_eq!(select(&index, text), [ObjectId::Entity(yard)]);
    }
}

/// Research pin R-35 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn descriptors_with_shell_metacharacters_survive_quoting_as_one_word() {
    let document = parse_map(&map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        light(1, "0 0 0", &[("label", "it's")]),
        light(2, "1 0 0", &[("label", "lamp*")]),
        light(3, "2 0 0", &[("label", "$x")]),
    ]));
    let index = Index::build(&document);
    let objects = [
        ObjectId::Entity(0),
        ObjectId::Entity(1),
        ObjectId::Entity(2),
        ObjectId::Brush(0),
        ObjectId::Face(3),
    ];
    // Files each glob would match, in the directory the shell runs in.
    let directory = tempfile::tempdir().expect("a temp dir");
    for name in ["label:lampshade", "brush0", "brush[0", "b"] {
        std::fs::write(directory.path().join(name), "").expect("a glob bait file");
    }
    for object in objects {
        let plain = index.descriptor(object);
        let quoted = index.shell_descriptor(object);
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("printf '%s\\n' {quoted}"))
            .current_dir(directory.path())
            .output()
            .expect("sh runs");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{plain}\n"),
            "{quoted}"
        );
        assert_eq!(select(&index, plain), [object]);
    }
    assert_eq!(index.descriptor(ObjectId::Entity(0)), "label:it's");
}

/// Research pin R-39 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn empty_label_and_name_values_print_geometry_descriptors() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        light(1, "0 0 0", &[("label", "")]),
        entity(
            2,
            &[("classname", "func_door"), ("name", "")],
            &[plain([16.0; 3], [32.0; 3])],
        ),
        entity(
            3,
            &[("classname", "map_region"), ("name", "")],
            &[plain([64.0; 3], [96.0; 3])],
        ),
    ]));
    let index = Index::build(&document);
    assert_eq!(index.descriptor(ObjectId::Entity(0)), "light@0,0,0");
    assert_eq!(
        index.descriptor(ObjectId::Entity(1)),
        "func_door[16,16,16..32,32,32]"
    );
    assert_eq!(
        index.descriptor(ObjectId::Entity(2)),
        "map_region[64,64,64..96,96,96]"
    );
    for object in index.objects() {
        let text = index.descriptor(object);
        assert!(
            !text.ends_with("label:") && !text.ends_with("name:"),
            "{text}"
        );
    }
    round_trips(&index);
}

/// Linked instances 212 and 300, each holding `fixture`, which holds
/// `bulb`, which holds a light; nested ids from `ids`.
fn renumbered(ids: [&str; 4]) -> String {
    let [fixture_a, bulb_a, fixture_b, bulb_b] = ids;
    map(&[
        worldspawn(&[]),
        group(1, "212", "room", &[("_tb_linked_group_id", "room")], 0.0),
        group(
            2,
            fixture_a,
            "fixture",
            &[("_tb_group", "212"), ("_tb_linked_group_id", "f")],
            10.0,
        ),
        group(
            3,
            bulb_a,
            "bulb",
            &[("_tb_group", fixture_a), ("_tb_linked_group_id", "b")],
            20.0,
        ),
        light(4, "24 24 24", &[("_tb_group", bulb_a), ("label", "lamp")]),
        group(5, "300", "room", &[("_tb_linked_group_id", "room")], 100.0),
        group(
            6,
            fixture_b,
            "fixture",
            &[("_tb_group", "300"), ("_tb_linked_group_id", "f")],
            110.0,
        ),
        group(
            7,
            bulb_b,
            "bulb",
            &[("_tb_group", fixture_b), ("_tb_linked_group_id", "b")],
            120.0,
        ),
        light(
            8,
            "124 124 124",
            &[("_tb_group", bulb_b), ("label", "lamp")],
        ),
    ])
}

/// Research pin R-40 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn sibling_sync_renumbering_keeps_descriptors_unchanged() {
    let before = parse_map(&renumbered(["213", "214", "301", "302"]));
    let after = parse_map(&renumbered(["913", "914", "801", "802"]));
    let (old, new) = (Index::build(&before), Index::build(&after));
    let printed = |index: &Index<'_>| -> Vec<String> {
        index
            .view
            .objects()
            .map(|object| index.descriptor(object).to_string())
            .collect()
    };
    assert_eq!(printed(&old), printed(&new));
    assert!(printed(&old).contains(&"group#212/fixture/bulb".to_string()));
    assert!(printed(&old).contains(&"group#300/fixture/bulb/label:lamp".to_string()));
    round_trips(&new);
}

/// Research pin R-41 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn one_id_on_two_groups_keeps_first_and_drops_the_duplicate() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "5", "crate", &[], 0.0),
        group(2, "5", "lamp", &[], 32.0),
        light(3, "4 4 4", &[("_tb_group", "5")]),
    ]));
    let index = Index::build(&document);
    assert_eq!(index.view.groups.len(), 1);
    assert_eq!(index.descriptor(ObjectId::Group(0)), "group#5");
    assert_eq!(index.view.entities[0].container, Container::Group(0));
    let second = index
        .view
        .brushes
        .iter()
        .find(|brush| brush.source.0 == 2)
        .expect("its brush");
    assert_eq!(second.container, DEFAULT_LAYER);
    assert_eq!(
        dropped(&index),
        [(ContainerKind::Group, 2, DropReason::DuplicateId(5))]
    );
    assert_eq!(shared_ids(&index), ["5"]);
}

/// Linked instances 212 and 300, each holding directly the given groups,
/// each with one light; `light_label` labels every light.
fn instances_holding(names: &[&str], light_label: Option<&str>) -> String {
    let mut entities = vec![worldspawn(&[])];
    let mut number = 1;
    let mut id = 1000;
    for (outer, offset) in [("212", 0.0), ("300", 1000.0)] {
        entities.push(group(
            number,
            outer,
            "room",
            &[("_tb_linked_group_id", "room")],
            offset,
        ));
        number += 1;
        for (slot, name) in names.iter().enumerate() {
            let at = offset + 20.0 * (slot as f64 + 1.0);
            let id_text = id.to_string();
            let link = format!("link{slot}");
            entities.push(group(
                number,
                &id_text,
                name,
                &[("_tb_group", outer), ("_tb_linked_group_id", &link)],
                at,
            ));
            number += 1;
            let origin = format!("{} {} {}", at + 2.0, at + 2.0, at + 2.0);
            let mut keys = vec![("_tb_group", id_text.as_str())];
            if let Some(label) = light_label {
                keys.push(("label", label));
            }
            entities.push(light(number, &origin, &keys));
            number += 1;
            id += 1;
        }
    }
    map(&entities)
}

/// Research pin R-43 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn group_path_step_beside_a_filter_resolves_as_path_step() {
    let document = parse_map(&instances_holding(
        &["fixture", "door:north", "lamp*", "lamp_a"],
        None,
    ));
    let index = Index::build(&document);
    let fixture = group_named(&index, 2);
    assert_eq!(
        index.descriptor(ObjectId::Group(fixture)),
        "group#212/fixture"
    );
    assert_eq!(
        select(&index, "group#212/fixture"),
        [ObjectId::Group(fixture)]
    );
    let star = group_named(&index, 6);
    assert_eq!(index.descriptor(ObjectId::Group(star)), "group#212/lamp*");
    assert_eq!(
        index.shell_descriptor(ObjectId::Group(star)),
        "'group#212/lamp*'"
    );
    assert_eq!(select(&index, "group#212/lamp*"), [ObjectId::Group(star)]);
    let door = group_named(&index, 4);
    assert!(
        index
            .descriptor(ObjectId::Group(door))
            .starts_with("group[")
    );
    assert!(matches!(parse("group#212/door:north"), Err(Malformed(_))));
    round_trips(&index);
}

/// Research pin R-44 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn only_groups_in_linked_instances_print_path_descriptors() {
    let full = |with_300: bool| {
        let mut entities = vec![
            worldspawn(&[]),
            group(1, "7", "shelf", &[("_tb_linked_group_id", "solo")], 0.0),
            group(
                2,
                "8",
                "crate",
                &[("_tb_group", "7"), ("_tb_linked_group_id", "crate")],
                10.0,
            ),
            group(3, "212", "room", &[("_tb_linked_group_id", "room")], 100.0),
            group(
                4,
                "213",
                "fixture",
                &[("_tb_group", "212"), ("_tb_linked_group_id", "f")],
                110.0,
            ),
        ];
        if with_300 {
            entities.push(group(
                5,
                "300",
                "room",
                &[("_tb_linked_group_id", "room")],
                200.0,
            ));
            entities.push(group(
                6,
                "301",
                "fixture",
                &[("_tb_group", "300"), ("_tb_linked_group_id", "f")],
                210.0,
            ));
        }
        map(&entities)
    };
    let a = parse_map(&full(true));
    let index = Index::build(&a);
    assert_eq!(
        index.descriptor(ObjectId::Group(group_named(&index, 2))),
        "group#8"
    );
    assert_eq!(
        index.descriptor(ObjectId::Group(group_named(&index, 4))),
        "group#212/fixture"
    );
    assert_eq!(
        index.descriptor(ObjectId::Group(group_named(&index, 6))),
        "group#300/fixture"
    );
    let b = parse_map(&full(false));
    let index = Index::build(&b);
    let fixture = ObjectId::Group(group_named(&index, 4));
    assert_eq!(index.descriptor(fixture), "group#213");
    assert_eq!(select(&index, "group#212/fixture"), [fixture]);
}

/// Research pin R-45 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn group_names_a_path_step_cannot_hold_fall_back_to_bracket_descriptors() {
    let names = [
        "fixture", "fixture", " hall", "a#b", "x~2", "p@q", "w[1]", "n/s",
    ];
    let document = parse_map(&instances_holding(&names, Some("lamp")));
    let index = Index::build(&document);
    for group in 0..index.view.groups.len() {
        if index.view.groups[group].linked_root.is_some() {
            let text = index.descriptor(ObjectId::Group(group));
            assert!(text.starts_with("group["), "{text}");
        }
    }
    for entity in 0..index.view.entities.len() {
        assert!(
            index
                .descriptor(ObjectId::Entity(entity))
                .starts_with("light@")
        );
    }
    round_trips(&index);
    let fixtures = [group_named(&index, 2), group_named(&index, 4)].map(ObjectId::Group);
    let address = parse("group#212/fixture").expect("a path");
    assert_eq!(
        index.resolve(&address),
        Err(super::Ambiguous {
            several: super::Several::Groups,
            objects: fixtures.to_vec(),
        })
    );
}

/// Research pin R-46 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn duplicate_ids_across_groups_and_layers_drop_the_later_container() {
    let layer =
        |n: usize, id: &str, name: &str, at: f64| container(n, "_tb_layer", id, name, &[], at);
    let first = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "5", "crate", &[], 0.0),
        layer(2, "5", "walls", 32.0),
        light(3, "4 4 4", &[("_tb_group", "5")]),
        entity(
            4,
            &[("classname", "func_door"), ("_tb_layer", "5")],
            &[plain([64.0; 3], [72.0; 3])],
        ),
    ]));
    let index = Index::build(&first);
    assert_eq!(index.view.entities[0].container, Container::Group(0));
    assert_eq!(index.view.entities[1].container, Container::Layer(1));
    assert!(dropped(&index).is_empty());
    assert_eq!(shared_ids(&index), ["5"]);

    let second = parse_map(&map(&[
        worldspawn(&[]),
        layer(1, "3", "walls", 0.0),
        layer(2, "3", "props", 32.0),
        light(3, "4 4 4", &[("_tb_layer", "3")]),
    ]));
    let index = Index::build(&second);
    assert_eq!(index.view.layers.len(), 2);
    assert_eq!(index.descriptor(ObjectId::Layer(1)), "layer#3");
    assert_eq!(index.view.entities[0].container, Container::Layer(1));
    let props = index
        .view
        .brushes
        .iter()
        .find(|brush| brush.source.0 == 2)
        .expect("its brush");
    assert_eq!(props.container, DEFAULT_LAYER);
    assert_eq!(
        dropped(&index),
        [(ContainerKind::Layer, 2, DropReason::DuplicateId(3))]
    );
    assert_eq!(shared_ids(&index), ["3"]);
}

/// Research pin R-49 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn groups_trenchbroom_will_not_load_are_dropped_and_members_fall_to_default_layer() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "3", "", &[], 0.0),
        light(2, "4 4 4", &[("_tb_group", "3")]),
        group(3, "0", "zero", &[], 32.0),
        group(4, "05", "first", &[], 64.0),
        group(5, "5", "second", &[], 96.0),
    ]));
    let index = Index::build(&document);
    assert_eq!(index.view.groups.len(), 1);
    assert_eq!(index.descriptor(ObjectId::Group(0)), "group#5");
    assert_eq!(index.view.groups[0].source, 4);
    assert_eq!(index.view.entities[0].container, DEFAULT_LAYER);
    for source in [1, 3, 5] {
        let brush = index
            .view
            .brushes
            .iter()
            .find(|brush| brush.source.0 == source)
            .expect("its brush");
        assert_eq!(brush.container, DEFAULT_LAYER, "entity {source}");
    }
    assert_eq!(
        dropped(&index),
        [
            (ContainerKind::Group, 1, DropReason::BlankName),
            (ContainerKind::Group, 3, DropReason::BadId),
            (ContainerKind::Group, 5, DropReason::DuplicateId(5)),
        ]
    );
    // `05` and `5` differ as trimmed text, so the compiler sees no clash.
    assert!(shared_ids(&index).is_empty());
}

/// Research pin R-54 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn dropped_group_before_a_duplicate_id_leaves_the_later_group_loaded() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "5", "", &[], 0.0),
        group(2, "5", "crate", &[], 32.0),
        light(3, "36 36 36", &[("_tb_group", "5")]),
    ]));
    let index = Index::build(&document);
    assert_eq!(index.view.groups.len(), 1);
    assert_eq!(index.view.groups[0].source, 2);
    assert_eq!(index.descriptor(ObjectId::Group(0)), "group#5");
    assert_eq!(index.view.entities[0].container, Container::Group(0));
    let a = index
        .view
        .brushes
        .iter()
        .find(|brush| brush.source.0 == 1)
        .expect("brush A");
    let b = index
        .view
        .brushes
        .iter()
        .find(|brush| brush.source.0 == 2)
        .expect("brush B");
    assert_eq!(
        (a.container, b.container),
        (DEFAULT_LAYER, Container::Group(0))
    );
    assert_eq!(
        dropped(&index),
        [(ContainerKind::Group, 1, DropReason::BlankName)]
    );
    assert_eq!(shared_ids(&index), ["5"]);
}

/// Research pin R-56 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn shared_id_warning_names_the_id_and_the_compiler_outcome() {
    // The shared-id, duplicate-id and unloadable-group tests assert it; the
    // warning's text names the shared id and what the compiler does.
    let warning = Warning::SharedId {
        id: "5".to_string(),
        entities: vec![1, 2],
    };
    assert_eq!(
        warning.to_string(),
        "2 groups and layers share _tb_id \"5\"; the compiler attaches no member to any of them"
    );
}

/// Research pin R-59 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn group_ids_print_as_trenchbroom_parses_them() {
    let document = parse_map(&map(&[
        worldspawn(&[]),
        group(1, "05", "a", &[], 0.0),
        group(2, "+7", "b", &[], 32.0),
        group(3, "8x", "c", &[], 64.0),
    ]));
    let index = Index::build(&document);
    let printed: Vec<&str> = (0..3)
        .map(|g| index.descriptor(ObjectId::Group(g)))
        .collect();
    assert_eq!(printed, ["group#5", "group#7", "group#8"]);
    assert_eq!(select(&index, "group#05"), [ObjectId::Group(0)]);
}
