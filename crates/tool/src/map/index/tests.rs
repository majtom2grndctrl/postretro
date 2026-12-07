//! Descriptors: every object prints one that selects it again, and a
//! TrenchBroom save's reordering changes none but `~N`.
//!
//! See: context/lib/testing_guide.md

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::descriptor::{Address, parse};
use super::{Index, number};
use crate::map::document::Document;
use crate::map::test_maps::{entity, map, parse as parse_map, plain, planes_brush, worldspawn};
use crate::map::view::ObjectId;

fn dev_maps() -> Vec<PathBuf> {
    let root = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("cargo sets CARGO_MANIFEST_DIR for its test runs"),
    )
    .join("../../content/dev/maps");
    let mut maps = Vec::new();
    let mut pending = vec![root];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("dev maps are readable") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "autosave") {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "map") {
                maps.push(path);
            }
        }
    }
    maps.sort();
    assert!(maps.len() > 50, "found only {} dev maps", maps.len());
    maps
}

fn read(path: &Path) -> Document {
    let text = std::fs::read_to_string(path).expect("a dev map reads");
    Document::parse(text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn select(index: &Index<'_>, text: &str) -> Vec<ObjectId> {
    let address = parse(text).unwrap_or_else(|error| panic!("{text}: {error:?}"));
    index
        .resolve(&address)
        .unwrap_or_else(|error| panic!("{text}: ambiguous {error:?}"))
}

#[test]
fn descriptors_select_every_object_in_every_dev_map() {
    let mut checked = 0;
    for path in dev_maps() {
        let document = read(&path);
        let index = Index::build(&document);
        for object in index.objects() {
            let text = index.descriptor(object);
            assert_eq!(
                select(&index, text),
                [object],
                "{}: `{text}` does not select {object:?} alone",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 10_000, "only {checked} objects checked");
}

/// A tiny deterministic shuffle, so a failure reproduces.
struct Shuffle(u64);

impl Shuffle {
    fn next(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    fn permutation(&mut self, length: usize) -> Vec<usize> {
        let mut order: Vec<usize> = (0..length).collect();
        for index in (1..length).rev() {
            order.swap(index, self.next(index + 1));
        }
        order
    }
}

/// `document` rewritten as a TrenchBroom save might reorder it: worldspawn
/// first, other entities and every entity's brushes shuffled, `// brush N`
/// renumbered. Returns the text and, per new entity, its old index and its
/// brushes' old indices.
fn reordered(document: &Document, seed: u64) -> (String, Vec<(usize, Vec<usize>)>) {
    let mut shuffle = Shuffle(seed | 1);
    let text = document.text();
    let worldspawn = document
        .entities
        .iter()
        .position(|entity| entity.classname() == "worldspawn");
    let others: Vec<usize> = (0..document.entities.len())
        .filter(|&index| Some(index) != worldspawn)
        .collect();
    let order: Vec<usize> = worldspawn
        .into_iter()
        .chain(
            shuffle
                .permutation(others.len())
                .into_iter()
                .map(|at| others[at]),
        )
        .collect();
    let mut out = String::from("// Game: Generic\n");
    let mut origin = Vec::new();
    for (number, &old) in order.iter().enumerate() {
        let entity = &document.entities[old];
        out.push_str(&format!("// entity {number}\n{{\n"));
        for (key, value) in &entity.properties {
            out.push_str(&format!("\"{key}\" \"{value}\"\n"));
        }
        let brushes = shuffle.permutation(entity.brushes.len());
        for (position, &brush) in brushes.iter().enumerate() {
            out.push_str(&format!("// brush {position}\n"));
            out.push_str(&text[entity.brushes[brush].block.clone()]);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str("}\n");
        origin.push((old, brushes));
    }
    (out, origin)
}

fn without_ties(descriptor: &str) -> String {
    let mut out = String::new();
    let mut characters = descriptor.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '~' && characters.peek().is_some_and(char::is_ascii_digit) {
            while characters.peek().is_some_and(char::is_ascii_digit) {
                characters.next();
            }
        } else {
            out.push(character);
        }
    }
    out
}

#[test]
fn trenchbroom_reorder_changes_no_descriptor_but_tie_suffixes() {
    for (seed, path) in dev_maps().iter().enumerate() {
        let before = read(path);
        let (text, origin) = reordered(&before, 0x9e37_79b9 + seed as u64);
        let after = Document::parse(text).expect("a reordered map parses");
        let (old, new) = (Index::build(&before), Index::build(&after));

        // Old document entity index → new, and old (entity, brush) → new.
        let mut entity_map = HashMap::new();
        let mut brush_map = HashMap::new();
        for (new_entity, (old_entity, brushes)) in origin.iter().enumerate() {
            entity_map.insert(*old_entity, new_entity);
            for (new_brush, &old_brush) in brushes.iter().enumerate() {
                brush_map.insert((*old_entity, old_brush), (new_entity, new_brush));
            }
        }
        let find_brush = |source: (usize, usize)| {
            new.view
                .brushes
                .iter()
                .position(|brush| brush.source == source)
                .expect("every brush survives a reorder")
        };
        let counterpart = |object: ObjectId| -> ObjectId {
            match object {
                ObjectId::Worldspawn => ObjectId::Worldspawn,
                ObjectId::Entity(index) => {
                    let source = entity_map[&old.view.entities[index].source];
                    ObjectId::Entity(
                        new.view
                            .entities
                            .iter()
                            .position(|e| e.source == source)
                            .unwrap(),
                    )
                }
                ObjectId::Group(index) => {
                    let source = entity_map[&old.view.groups[index].source];
                    ObjectId::Group(
                        new.view
                            .groups
                            .iter()
                            .position(|g| g.source == source)
                            .unwrap(),
                    )
                }
                ObjectId::Layer(0) => ObjectId::Layer(0),
                ObjectId::Layer(index) => {
                    let source = old.view.layers[index].source.map(|s| entity_map[&s]);
                    ObjectId::Layer(
                        new.view
                            .layers
                            .iter()
                            .position(|l| l.source == source)
                            .unwrap(),
                    )
                }
                ObjectId::Brush(index) => {
                    ObjectId::Brush(find_brush(brush_map[&old.view.brushes[index].source]))
                }
                ObjectId::Region(index) => {
                    let name = old.meta.regions[index]
                        .name
                        .as_deref()
                        .expect("shared by name");
                    ObjectId::Region(new.meta.region_named(name).expect("the region survives"))
                }
                ObjectId::Face(index) => {
                    let face = &old.view.faces[index];
                    let brush = find_brush(brush_map[&old.view.brushes[face.brush].source]);
                    ObjectId::Face(new.view.brushes[brush].faces.start + face.line)
                }
            }
        };
        for object in old.objects() {
            let moved = counterpart(object);
            assert_eq!(
                without_ties(old.descriptor(object)),
                without_ties(new.descriptor(moved)),
                "{}: {object:?} readdressed by a reorder",
                path.display()
            );
        }
    }
}

#[test]
fn tied_brushes_print_suffixes_and_bare_form_is_refused() {
    let document = parse_map(&map(&[worldspawn(&[
        plain([0.0; 3], [64.0; 3]),
        plain([0.0; 3], [64.0; 3]),
    ])]));
    let index = Index::build(&document);
    let bare = "brush[0,0,0..64,64,64]";
    assert_eq!(index.descriptor(ObjectId::Brush(0)), format!("{bare}~1"));
    assert_eq!(index.descriptor(ObjectId::Brush(1)), format!("{bare}~2"));
    assert_eq!(select(&index, &format!("{bare}~1")), [ObjectId::Brush(0)]);
    assert_eq!(select(&index, &format!("{bare}~2")), [ObjectId::Brush(1)]);
    assert_eq!(
        select(&index, bare),
        [ObjectId::Brush(0), ObjectId::Brush(1)]
    );
    // Faces in cuboid order -x, -y, -z, +z, +y, +x: the top is the fourth.
    assert_eq!(index.descriptor(ObjectId::Face(3)), format!("{bare}~1:+z"));
    assert_eq!(select(&index, &format!("{bare}~1:+z")), [ObjectId::Face(3)]);
    assert_eq!(
        select(&index, &format!("{bare}:+z")),
        [ObjectId::Face(3), ObjectId::Face(9)]
    );
}

#[test]
fn identity_forms_print_by_precedence() {
    let light = |n: usize, at: &str, extra: &[(&str, &str)]| {
        let mut keys = vec![("classname", "light"), ("origin", at)];
        keys.extend_from_slice(extra);
        entity(n, &keys, &[])
    };
    let text = map(&[
        worldspawn(&[]),
        light(1, "0 0 0", &[("label", "lamp"), ("name", "hall_light")]),
        light(2, "8 0 0", &[("name", "porch_light")]),
        entity(
            3,
            &[("classname", "map_region"), ("name", "hall")],
            &[plain([0.0; 3], [64.0; 3])],
        ),
        entity(
            4,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "crate"),
                ("_tb_id", "9"),
                ("label", "crate_group"),
            ],
            &[plain([100.0; 3], [116.0; 3])],
        ),
        light(5, "16 0 0", &[]),
    ]);
    let document = parse_map(&text);
    let index = Index::build(&document);
    assert_eq!(index.descriptor(ObjectId::Entity(0)), "label:lamp");
    assert_eq!(index.descriptor(ObjectId::Entity(1)), "name:porch_light");
    assert_eq!(index.descriptor(ObjectId::Entity(2)), "region:hall");
    assert_eq!(index.descriptor(ObjectId::Entity(3)), "light@16,0,0");
    assert_eq!(index.descriptor(ObjectId::Group(0)), "group#9");
    assert_eq!(index.descriptor(ObjectId::Layer(0)), "layer#default");
    assert!(select(&index, "label:crate_group").is_empty());
    assert_eq!(select(&index, "name:hall_light"), [ObjectId::Entity(0)]);
    assert_eq!(select(&index, "light@0,0,0"), [ObjectId::Entity(0)]);
}

#[test]
fn brush_without_solid_prints_face_point_bounds() {
    // Two faces facing up and down at one height: flat, no solid.
    let flat = planes_brush(
        &[
            ([0.0, 0.0, 1.0], [0.0, 0.0, 8.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 8.0]),
            ([1.0, 0.0, 0.0], [32.0, 0.0, 8.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 8.0]),
            ([0.0, 1.0, 0.0], [0.0, 32.0, 8.0]),
            ([0.0, -1.0, 0.0], [0.0, 0.0, 8.0]),
        ],
        "wall",
    );
    let document = parse_map(&map(&[worldspawn(&[flat])]));
    let index = Index::build(&document);
    let brush = &index.view.brushes[0];
    assert!(brush.hull.is_none());
    let faces = &document.entities[0].brushes[0].faces;
    let expected = crate::map::view::Bounds::of_points(faces.iter().flat_map(|face| face.points))
        .expect("faces have points");
    let text = format!("brush[{}]", number::bounds(&expected));
    assert_eq!(index.descriptor(ObjectId::Brush(0)), text);
    assert_eq!(select(&index, &text), [ObjectId::Brush(0)]);
}

fn group(number: usize, id: &str, name: &str, extra: &[(&str, &str)], at: f64) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[plain([at; 3], [at + 8.0; 3])])
}

#[test]
fn group_addresses_print_and_select_alone() {
    let text = map(&[
        worldspawn(&[]),
        group(1, "7", "crate", &[("_tb_linked_group_id", "solo")], 0.0),
        group(
            2,
            "8",
            "lid",
            &[("_tb_group", "7"), ("_tb_linked_group_id", "lid")],
            10.0,
        ),
        group(3, "212", "room", &[("_tb_linked_group_id", "room")], 20.0),
        group(
            4,
            "213",
            "fixture",
            &[("_tb_group", "212"), ("_tb_linked_group_id", "f")],
            30.0,
        ),
        group(5, "300", "room", &[("_tb_linked_group_id", "room")], 40.0),
        group(
            6,
            "301",
            "fixture",
            &[("_tb_group", "300"), ("_tb_linked_group_id", "f")],
            50.0,
        ),
        group(
            7,
            "302",
            "door:north",
            &[("_tb_group", "300"), ("_tb_linked_group_id", "d")],
            60.0,
        ),
    ]);
    let document = parse_map(&text);
    let index = Index::build(&document);
    let printed: Vec<&str> = (0..7)
        .map(|g| index.descriptor(ObjectId::Group(g)))
        .collect();
    assert_eq!(
        printed[..6],
        [
            "group#7",
            "group#8",
            "group#212",
            "group#212/fixture",
            "group#300",
            "group#300/fixture",
        ]
    );
    assert_eq!(printed[6], "group[60,60,60..68,68,68]");
    for (group, descriptor) in printed.iter().enumerate() {
        assert_eq!(select(&index, descriptor), [ObjectId::Group(group)]);
    }
    assert_eq!(select(&index, "group#213"), [ObjectId::Group(3)]);
}

#[test]
fn oblique_normal_prints_four_decimals_and_parses_five() {
    // A wedge: a box 0..64 cut by a 45° slope rising toward -x.
    let wedge = planes_brush(
        &[
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 64.0, 0.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
            ([1.0, 0.0, 1.0], [64.0, 0.0, 0.0]),
        ],
        "wall",
    );
    let document = parse_map(&map(&[worldspawn(&[wedge])]));
    let index = Index::build(&document);
    let brush = index.descriptor(ObjectId::Brush(0)).to_string();
    assert_eq!(brush, "brush[0,0,0..64,64,64]");
    assert_eq!(
        index.descriptor(ObjectId::Face(4)),
        format!("{brush}:(0.7071,0,0.7071)")
    );
    assert_eq!(
        select(&index, &format!("{brush}:(0.70711,0,0.70711)")),
        [ObjectId::Face(4)]
    );
}

#[test]
fn numbers_print_one_spelling() {
    assert_eq!(number::coordinate(-0.0004), "0");
    assert_eq!(number::coordinate(16.5), "16.5");
    assert_eq!(number::coordinate(-3.25), "-3.25");
    assert_eq!(number::coordinate(1024.0), "1024");
    assert_eq!(number::coordinate(0.0005), "0.001");
    assert_eq!(number::normal(glam::DVec3::new(0.00004, 0.0, 1.0)), "+z");
    assert_eq!(number::normal(glam::DVec3::NEG_Y), "-y");
    assert_eq!(
        parse("light@1024.0,512,304.0004"),
        Ok(Address::Shape {
            text: "light@1024,512,304".to_string(),
            tie: None
        })
    );
}
