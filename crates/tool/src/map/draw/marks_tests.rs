//! `render --marks` as its acceptance rows read: which selected objects
//! take a number, how numbers share labels, the legend in the output, the
//! window an `in:` term sets, and the ceiling.
//!
//! See: context/lib/testing_guide.md

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec2;
use serde_json::{Value, json as value};

use super::colour::{self, Rgb};
use super::project::Projection;
use super::tests::{Scratch, json, mixed_map, png_pixels, run, svg_fills};
use super::{Shape, Window, draw};
use crate::map::index::Index;
use crate::map::test_maps::{cuboid, entity, map, parse, plain, planes_brush, worldspawn};
use crate::map::view::ObjectId;

/// A render's `--json` report, its image written to `out.png`.
fn report(scratch: &Scratch, file: &str, words: &[&str]) -> Value {
    let target = scratch.path("out.png");
    let mut args = vec!["render", file];
    args.extend_from_slice(words);
    args.extend_from_slice(&["-o", &target, "--json"]);
    let output = run(&args);
    assert_eq!(output.code, 0, "{words:?}: {output:?}");
    json(&output)
}

/// `(number, descriptor)` of each marked object, in list order.
fn marks(report: &Value) -> Vec<(u64, String)> {
    report["objects"]
        .as_array()
        .expect("an object list")
        .iter()
        .filter_map(|object| {
            let number = object.get("mark")?.as_u64().expect("a number");
            Some((number, descriptor(object)))
        })
        .collect()
}

fn descriptor(object: &Value) -> String {
    object["descriptor"]
        .as_str()
        .expect("a descriptor")
        .to_string()
}

fn unmarked(report: &Value) -> Vec<String> {
    report["unmarked"]
        .as_array()
        .expect("an unmarked list")
        .iter()
        .map(|value| value.as_str().expect("a descriptor").to_string())
        .collect()
}

/// Descriptors of every drawn object, in list order.
fn drawn(report: &Value) -> Vec<String> {
    report["objects"]
        .as_array()
        .expect("an object list")
        .iter()
        .map(descriptor)
        .collect()
}

fn object<'r>(report: &'r Value, wanted: &str) -> &'r Value {
    report["objects"]
        .as_array()
        .expect("an object list")
        .iter()
        .find(|object| object["descriptor"] == wanted)
        .unwrap_or_else(|| panic!("{wanted} drew: {report}"))
}

fn pixel_box(object: &Value) -> [f64; 4] {
    let values: Vec<f64> = object["box"]
        .as_array()
        .expect("a box")
        .iter()
        .map(|value| value.as_f64().expect("a number"))
        .collect();
    values.try_into().expect("four numbers")
}

/// The words a `find` with these terms prints, in order.
fn found(file: &str, terms: &[&str]) -> Vec<String> {
    let mut args = vec!["find", file];
    args.extend_from_slice(terms);
    args.push("--json");
    let output = run(&args);
    assert_eq!(output.code, 0, "{output:?}");
    json(&output)["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(descriptor)
        .collect()
}

/// Each `<text>` element's text, and its box: left, top, right, bottom.
fn svg_texts(svg: &str) -> Vec<(String, [f64; 4])> {
    let attribute = |line: &str, name: &str| -> f64 {
        let start = line.find(&format!(" {name}=\"")).expect("the attribute") + name.len() + 3;
        line[start..]
            .split('"')
            .next()
            .expect("a closing quote")
            .parse()
            .expect("a number")
    };
    svg.lines()
        .filter(|line| line.starts_with("<text"))
        .map(|line| {
            let text = line
                .rsplit_once("</text>")
                .and_then(|(head, _)| head.rsplit_once('>'))
                .expect("text content")
                .1
                .to_string();
            let (x, baseline) = (attribute(line, "x"), attribute(line, "y"));
            let width = attribute(line, "textLength");
            (text, [x, baseline - 14.0, x + width, baseline])
        })
        .collect()
}

/// The texts that are mark labels: numbers joined by `/`.
fn labels(svg: &str) -> Vec<(String, [f64; 4])> {
    svg_texts(svg)
        .into_iter()
        .filter(|(text, _)| {
            text.split('/')
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        })
        .collect()
}

fn svg_size(svg: &str) -> (f64, f64) {
    let number = |name: &str| -> f64 {
        let start = svg.find(&format!(" {name}=\"")).expect("a size") + name.len() + 3;
        svg[start..]
            .split('"')
            .next()
            .expect("a quote")
            .parse()
            .expect("a number")
    };
    (number("width"), number("height"))
}

/// The object `descriptor` names.
fn id(index: &Index<'_>, descriptor: &str) -> ObjectId {
    index
        .objects()
        .find(|&object| index.descriptor(object) == descriptor)
        .unwrap_or_else(|| panic!("{descriptor} names an object"))
}

fn light(number: usize, at: [f64; 3]) -> String {
    let origin = format!("{} {} {}", at[0], at[1], at[2]);
    entity(number, &[("classname", "light"), ("origin", &origin)], &[])
}

fn region(number: usize, name: &str, min: [f64; 3], max: [f64; 3]) -> String {
    entity(
        number,
        &[("classname", "map_region"), ("name", name)],
        &[plain(min, max)],
    )
}

fn render_svg(scratch: &Scratch, file: &str, words: &[&str]) -> String {
    String::from_utf8(scratch.render(file, "out.svg", words)).expect("UTF-8")
}

/// E26's H3 scene: a region crowded with emitters, three lights selected.
fn crowded_region() -> String {
    let mut entities = vec![
        worldspawn(&[plain([0.0, 0.0, -16.0], [512.0, 512.0, 0.0])]),
        region(1, "west", [0.0, 0.0, -16.0], [512.0, 512.0, 256.0]),
        light(2, [64.0, 64.0, 96.0]),
        light(3, [256.0, 400.0, 96.0]),
        light(4, [448.0, 128.0, 96.0]),
    ];
    for at in 0..60 {
        let origin = format!("{} {} 128", 40 + (at % 10) * 48, 40 + (at / 10) * 80);
        entities.push(entity(
            5 + at,
            &[("classname", "billboard_emitter"), ("origin", &origin)],
            &[],
        ));
    }
    map(&entities)
}

#[test]
fn marks_number_only_the_selected_lights_among_many_emitters() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &crowded_region());
    let words = ["class:light", "in:west", "--plan", "32", "--marks"];
    let report = report(&scratch, &file, &words);
    assert_eq!(
        marks(&report),
        [
            (1, "light@64,64,96".to_string()),
            (2, "light@256,400,96".to_string()),
            (3, "light@448,128,96".to_string()),
        ]
    );
    let emitters = report["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .filter(|object| descriptor(object).starts_with("billboard_emitter@"))
        .inspect(|object| {
            assert_eq!(object["drawn"], "glyph");
            assert!(object.get("mark").is_none(), "{object}");
        })
        .count();
    assert_eq!(emitters, 60);
    let svg = render_svg(&scratch, &file, &words);
    let mut texts: Vec<String> = svg_texts(&svg).into_iter().map(|(text, _)| text).collect();
    texts.sort();
    assert_eq!(
        texts,
        ["1", "2", "3", "west"],
        "only marks and the region name"
    );
}

/// World brushes, a layer holding a brush and a light, a door, and a light:
/// worldspawn's brushes come first in the file, the layer's after it.
fn layered_map() -> String {
    map(&[
        worldspawn(&[
            plain([0.0, 0.0, 0.0], [32.0, 32.0, 64.0]),
            plain([64.0, 0.0, 0.0], [96.0, 32.0, 64.0]),
        ]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_layer"),
                ("_tb_name", "props"),
                ("_tb_id", "3"),
            ],
            &[plain([128.0, 0.0, 0.0], [160.0, 32.0, 64.0])],
        ),
        entity(
            2,
            &[
                ("classname", "light"),
                ("origin", "16 100 32"),
                ("_tb_layer", "3"),
            ],
            &[],
        ),
        entity(
            3,
            &[("classname", "func_door"), ("name", "door")],
            &[plain([200.0, 0.0, 0.0], [232.0, 32.0, 64.0])],
        ),
        light(4, [300.0, 100.0, 32.0]),
    ])
}

#[test]
fn marks_follow_find_order_and_descriptors_show_their_object() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &layered_map());
    let terms = ["bounds:-100,-100,-100..400,400,200"];
    let mut words = terms.to_vec();
    words.extend_from_slice(&["--plan", "32", "--marks"]);
    let report = report(&scratch, &file, &words);
    let marks = marks(&report);
    let marked: BTreeSet<&str> = marks.iter().map(|(_, d)| d.as_str()).collect();
    let mut expected: Vec<String> = found(&file, &terms)
        .into_iter()
        .filter(|descriptor| marked.contains(descriptor.as_str()))
        .collect();
    expected.dedup();
    assert_eq!(
        marks.iter().map(|(_, d)| d.clone()).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        marks.len(),
        6,
        "four brushes, the door, two lights less one"
    );
    for (place, (number, descriptor)) in marks.iter().enumerate() {
        assert_eq!(*number, place as u64 + 1);
        let shown = run(&["show", &file, descriptor, "--json"]);
        assert_eq!(shown.code, 0, "{descriptor}: {shown:?}");
        let objects = json(&shown)["objects"].clone();
        assert_eq!(objects.as_array().expect("objects").len(), 1);
        assert_eq!(objects[0]["descriptor"], descriptor.as_str());
    }
}

#[test]
fn undrawn_selected_objects_are_listed_unmarked() {
    let text = map(&[
        worldspawn(&[
            plain([0.0, 0.0, 0.0], [64.0, 64.0, 16.0]),
            plain([100.0, 0.0, 64.0], [164.0, 64.0, 96.0]),
        ]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "lamps"),
                ("_tb_id", "5"),
            ],
            &[],
        ),
        entity(
            2,
            &[
                ("classname", "light"),
                ("origin", "32 32 8"),
                ("_tb_group", "5"),
            ],
            &[],
        ),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let brushes = report(&scratch, &file, &["kind:brush", "--plan", "32", "--marks"]);
    assert_eq!(marks(&brushes), [(1, "brush[0,0,0..64,64,16]".to_string())]);
    assert_eq!(unmarked(&brushes), ["brush[100,0,64..164,64,96]"]);
    assert!(!drawn(&brushes).contains(&"brush[100,0,64..164,64,96]".to_string()));

    let faces = report(&scratch, &file, &["kind:face", "--plan", "32", "--marks"]);
    assert!(marks(&faces).is_empty(), "{faces}");
    assert_eq!(unmarked(&faces), found(&file, &["kind:face"]));
    assert!(unmarked(&faces).contains(&"brush[0,0,0..64,64,16]:+z".to_string()));

    let groups = report(&scratch, &file, &["kind:group", "--plan", "32", "--marks"]);
    assert!(marks(&groups).is_empty(), "{groups}");
    assert_eq!(unmarked(&groups), ["group#5"]);
}

#[test]
fn pixel_boxes_clip_to_the_image_and_labels_stay_inside() {
    let text = map(&[
        worldspawn(&[plain([-1000.0, -1000.0, -16.0], [128.0, 128.0, 8.0])]),
        light(1, [288.0, 100.0, 32.0]),
        light(2, [288.0, 288.0, 32.0]),
        light(3, [-32.0, -32.0, 32.0]),
    ]);
    let document = parse(&text);
    let index = Index::build(&document);
    let projection = Projection::plan(4.0);
    // -32..288 on both axes at 3.2 pixels a unit: the lights sit on the
    // window's right edge and its corners.
    let window = Window::around(DVec2::ZERO, DVec2::splat(256.0));
    assert_eq!((window.width, window.height), (1024, 1024));
    let selection = [
        "brush[-1000,-1000,-16..128,128,8]",
        "light@288,100,32",
        "light@288,288,32",
        "light@-32,-32,32",
    ]
    .map(|descriptor| id(&index, descriptor));
    let drawing = draw(&index, &projection, &window, Some(&selection));
    let boxes: BTreeMap<String, ([f64; 4], Option<usize>)> = drawing
        .objects
        .iter()
        .map(|shown| {
            (
                index.descriptor(shown.object).to_string(),
                (shown.pixels, shown.mark),
            )
        })
        .collect();
    let floor = "brush[-1000,-1000,-16..128,128,8]";
    assert_eq!(boxes[floor].0, [0.0, 512.0, 512.0, 1024.0]);
    assert_eq!(boxes["light@288,100,32"].0, [1019.0, 596.6, 1024.0, 606.6]);
    assert_eq!(boxes["light@288,288,32"].0, [1019.0, 0.0, 1024.0, 5.0]);
    assert_eq!(boxes["light@-32,-32,32"].0, [0.0, 1019.0, 5.0, 1024.0]);
    assert!(boxes.values().all(|(_, mark)| mark.is_some()), "{boxes:?}");

    let (width, height) = (f64::from(window.width), f64::from(window.height));
    let mut labels = 0;
    for shape in &drawing.shapes {
        match shape {
            Shape::Polygon {
                points,
                fill: Some(fill),
                ..
            } if *fill == colour::BACKGROUND => {
                labels += 1;
                for &[x, y] in points {
                    assert!((0.0..width).contains(&x) && (0.0..height).contains(&y));
                }
            }
            Shape::Text { at, .. } => {
                assert!(
                    at[0] >= 0.0 && at[1] >= 0.0 && at[1] + 14.0 <= height,
                    "{at:?}"
                );
            }
            Shape::Polygon { .. } => {}
        }
    }
    assert_eq!(labels, 4, "one label each");
}

#[test]
fn brush_entity_takes_one_mark_and_one_box() {
    let text = map(&[
        worldspawn(&[plain([-64.0, -64.0, -16.0], [300.0, 200.0, 0.0])]),
        entity(
            1,
            &[("classname", "func_door"), ("name", "door")],
            &[
                plain([0.0, 0.0, 0.0], [32.0, 32.0, 64.0]),
                plain([200.0, 100.0, 0.0], [232.0, 132.0, 16.0]),
            ],
        ),
    ]);
    let document = parse(&text);
    let index = Index::build(&document);
    let projection = Projection::plan(32.0);
    let door = id(&index, "name:door");
    let window = Window::of(&index, &projection, Some((&[door], &[])));
    let drawing = draw(&index, &projection, &window, Some(&[door]));
    let shown: Vec<_> = drawing
        .objects
        .iter()
        .filter(|shown| shown.object == door)
        .collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].mark, Some(1));
    assert!(matches!(shown[0].drawn, super::Drawn::Filled(_)));
    // The union of each brush's shown box: one cut, one beyond.
    let parts: Vec<[f64; 4]> = drawing
        .records
        .iter()
        .filter(|record| record.object == door)
        .map(|record| {
            let Shape::Polygon { points, fill, .. } = &drawing.shapes[record.shape] else {
                panic!("a brush draws a polygon");
            };
            window
                .shown(points, fill.is_some())
                .expect("each brush shows")
        })
        .collect();
    assert_eq!(parts.len(), 2);
    let union = parts.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |all, part| {
            [
                all[0].min(part[0]),
                all[1].min(part[1]),
                all[2].max(part[2]),
                all[3].max(part[3]),
            ]
        },
    );
    assert_eq!(shown[0].pixels, union);
    assert_eq!(drawing.marking.expect("marks").marked, [door]);
}

#[test]
fn brush_selection_marks_its_entity_once() {
    let glass = |min: [f64; 3], max: [f64; 3]| cuboid(min, max, ["glass"; 6]);
    let text = map(&[
        worldspawn(&[glass([0.0, 0.0, 0.0], [32.0, 32.0, 64.0])]),
        light(1, [100.0, 100.0, 32.0]),
        entity(
            2,
            &[("classname", "func_door"), ("name", "door_a")],
            &[
                glass([64.0, 0.0, 0.0], [96.0, 32.0, 64.0]),
                plain([64.0, 40.0, 0.0], [96.0, 56.0, 64.0]),
                glass([64.0, 64.0, 0.0], [96.0, 96.0, 64.0]),
            ],
        ),
        entity(
            3,
            &[("classname", "func_door"), ("name", "door_b")],
            &[glass([128.0, 0.0, 0.0], [160.0, 32.0, 64.0])],
        ),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    assert_eq!(found(&file, &["texture:glass"]).len(), 4, "four brushes");
    let report = report(
        &scratch,
        &file,
        &["texture:glass", "--plan", "32", "--marks"],
    );
    assert_eq!(
        marks(&report),
        [
            (1, "brush[0,0,0..32,32,64]".to_string()),
            (2, "name:door_a".to_string()),
            (3, "name:door_b".to_string()),
        ]
    );
    assert!(unmarked(&report).is_empty(), "{report}");
}

#[test]
fn regions_take_no_mark_but_keep_their_name() {
    let text = map(&[
        worldspawn(&[]),
        region(1, "hall", [0.0, 0.0, 0.0], [128.0, 128.0, 64.0]),
        light(2, [32.0, 32.0, 32.0]),
        region(3, "yard", [200.0, 0.0, 0.0], [264.0, 64.0, 64.0]),
        region(4, "yard", [300.0, 0.0, 0.0], [364.0, 64.0, 64.0]),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let hall = ["bounds:-1,-1,-1..129,129,65", "--plan", "32", "--marks"];
    let hall_report = report(&scratch, &file, &hall);
    assert_eq!(marks(&hall_report), [(1, "light@32,32,32".to_string())]);
    let unmarked_hall = unmarked(&hall_report);
    assert!(
        unmarked_hall.contains(&"region:hall".to_string()),
        "{hall_report}"
    );
    assert!(
        unmarked_hall.contains(&"brush[0,0,0..128,128,64]".to_string()),
        "{hall_report}"
    );
    assert_eq!(object(&hall_report, "region:hall")["drawn"], "outlined");
    let svg = render_svg(&scratch, &file, &hall);
    assert!(svg_texts(&svg).iter().any(|(text, _)| text == "hall"));

    for terms in [["class:map_region"], ["region:yard"]] {
        let mut words = terms.to_vec();
        words.extend_from_slice(&["--plan", "32", "--marks"]);
        let report = report(&scratch, &file, &words);
        assert!(marks(&report).is_empty(), "{terms:?}: {report}");
        assert_eq!(unmarked(&report), found(&file, &terms), "{terms:?}");
    }
}

#[test]
fn brush_entity_marks_through_any_selected_brush() {
    let text = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[("classname", "func_door"), ("name", "door")],
            &[
                cuboid([0.0, 0.0, 0.0], [32.0, 32.0, 64.0], ["doorface"; 6]),
                // Over the first, so a window on it alone shows the first.
                cuboid([0.0, 0.0, 100.0], [32.0, 32.0, 164.0], ["doortop"; 6]),
            ],
        ),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    for terms in [["kind:brush"], ["texture:doortop"]] {
        let mut words = terms.to_vec();
        words.extend_from_slice(&["--plan", "32", "--marks"]);
        let report = report(&scratch, &file, &words);
        assert_eq!(marks(&report), [(1, "name:door".to_string())], "{terms:?}");
        assert!(unmarked(&report).is_empty(), "{terms:?}: {report}");
    }
}

#[test]
fn brush_whose_box_meets_the_window_but_shows_no_pixel_is_not_drawn() {
    // A prism past the window's top-right corner: x + y >= 580, its box
    // reaching back to x = 284, inside the window's 288.
    let angled = planes_brush(
        &[
            ([1.0, 0.0, 0.0], [296.0, 0.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 296.0, 0.0]),
            ([-1.0, -1.0, 0.0], [290.0, 290.0, 0.0]),
            ([0.0, 0.0, 1.0], [0.0, 0.0, 64.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
        ],
        "wall",
    );
    let text = map(&[worldspawn(&[
        plain([0.0, 0.0, 0.0], [32.0, 32.0, 64.0]),
        angled,
    ])]);
    let document = parse(&text);
    let index = Index::build(&document);
    let projection = Projection::plan(32.0);
    let window = Window::around(DVec2::ZERO, DVec2::splat(256.0));
    let (square, angled) = (id(&index, "brush[0,0,0..32,32,64]"), ObjectId::Brush(1));
    assert_eq!(square, ObjectId::Brush(0));
    let bounds = index.view.brushes[1].bounds;
    assert!(window.meets(bounds.min.truncate(), bounds.max.truncate()));
    let selection = [square, angled];
    let drawing = draw(&index, &projection, &window, Some(&selection));
    let marking = drawing.marking.expect("marks");
    assert_eq!(marking.marked, [square]);
    assert_eq!(marking.unmarked, [angled]);
    assert!(drawing.objects.iter().all(|shown| shown.object != angled));
    assert!(
        drawing.records.iter().all(|record| record.object != angled),
        "nothing of it is painted"
    );
}

#[test]
fn stacked_lights_share_one_label() {
    let text = map(&[
        worldspawn(&[plain([0.0, 0.0, -16.0], [512.0, 512.0, 0.0])]),
        light(1, [100.0, 100.0, 32.0]),
        light(2, [100.0, 100.0, 200.0]),
        light(3, [300.0, 300.0, 32.0]),
        light(4, [300.0, 300.0, 100.0]),
        light(5, [300.0, 300.0, 250.0]),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let words = ["class:light", "--plan", "64", "--marks"];
    let report = report(&scratch, &file, &words);
    assert_eq!(
        marks(&report),
        [
            (1, "light@100,100,32".to_string()),
            (2, "light@100,100,200".to_string()),
            (3, "light@300,300,32".to_string()),
            (4, "light@300,300,100".to_string()),
            (5, "light@300,300,250".to_string()),
        ]
    );
    let svg = render_svg(&scratch, &file, &words);
    let mut texts: Vec<String> = labels(&svg).into_iter().map(|(text, _)| text).collect();
    texts.sort();
    assert_eq!(texts, ["1/2", "3/4/5"], "each stack drawn once");
}

#[test]
fn stacked_marks_share_a_label_at_the_edge_and_for_brushes() {
    let text = map(&[
        worldspawn(&[plain([0.0, 0.0, -16.0], [512.0, 512.0, 0.0])]),
        region(1, "r", [0.0, 0.0, -16.0], [512.0, 512.0, 256.0]),
        light(2, [512.0, 256.0, 32.0]),
        light(3, [512.0, 256.0, 96.0]),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let words = ["class:light", "in:r", "--plan", "64", "--marks"];
    assert_eq!(marks(&report(&scratch, &file, &words)).len(), 2);
    let svg = render_svg(&scratch, &file, &words);
    let (width, height) = svg_size(&svg);
    let edge = labels(&svg);
    assert_eq!(edge.len(), 1, "{svg}");
    let (text, [left, top, right, bottom]) = &edge[0];
    assert_eq!(text, "1/2");
    assert!(*left >= 0.0 && *top >= 0.0 && *right <= width && *bottom <= height);

    let brushes = map(&[worldspawn(&[
        plain([0.0, 0.0, 0.0], [64.0, 64.0, 16.0]),
        plain([0.0, 0.0, 20.0], [64.0, 64.0, 30.0]),
    ])]);
    let file = scratch.write("b.map", &brushes);
    let words = ["kind:brush", "--plan", "40", "--marks"];
    assert_eq!(marks(&report(&scratch, &file, &words)).len(), 2);
    let svg = render_svg(&scratch, &file, &words);
    let texts: Vec<String> = labels(&svg).into_iter().map(|(text, _)| text).collect();
    assert_eq!(texts, ["1/2"]);
}

#[test]
fn window_with_in_holds_the_whole_region() {
    let text = map(&[
        worldspawn(&[plain([0.0, 0.0, -16.0], [512.0, 512.0, 0.0])]),
        region(1, "r", [0.0, 0.0, -16.0], [512.0, 512.0, 128.0]),
        light(2, [16.0, 16.0, 32.0]),
        light(3, [32.0, 16.0, 32.0]),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let window = |terms: &[&str]| {
        let mut words = terms.to_vec();
        words.extend_from_slice(&["--plan", "32"]);
        report(&scratch, &file, &words)["window"].clone()
    };
    let whole = value!({"x": [-32, 544], "y": [-32, 544]});
    assert_eq!(window(&["in:r"]), whole);
    assert_eq!(window(&["class:light", "in:r"]), whole);
    // Without `in:`, E26's window: the lights' bounds and a 32-unit margin.
    assert_eq!(
        window(&["class:light"]),
        value!({"x": [-16, 64], "y": [-16, 48]})
    );
}

#[test]
fn marks_need_a_selection_and_descriptors_is_gone() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &mixed_map());
    let target = scratch.path("a.png");
    for words in [
        vec!["--plan", "32", "--marks"],
        vec!["kind:entity", "--plan", "32", "--descriptors"],
        vec!["--plan", "32", "--descriptors"],
    ] {
        let mut args = vec!["render", &file];
        args.extend_from_slice(&words);
        args.extend_from_slice(&["-o", &target, "--json"]);
        let output = run(&args);
        assert_eq!(output.code, 2, "{words:?}: {output:?}");
        assert_eq!(json(&output)["error"]["kind"], "input");
    }
    assert!(!std::path::Path::new(&target).exists());
}

/// A region holding `lights` lights, `cut` world brushes the plan at 32
/// cuts, and `above` world brushes wholly above it.
fn crowded(lights: usize, cut: usize, above: usize) -> String {
    let mut brushes = Vec::new();
    for at in 0..cut {
        let (x, y) = ((at % 10) as f64 * 96.0, (at / 10) as f64 * 96.0 + 512.0);
        brushes.push(plain([x, y, 0.0], [x + 32.0, y + 32.0, 64.0]));
    }
    for at in 0..above {
        let x = at as f64 * 96.0;
        brushes.push(plain([x, 900.0, 100.0], [x + 32.0, 932.0, 120.0]));
    }
    let mut entities = vec![
        worldspawn(&brushes),
        region(1, "r", [0.0, 0.0, -16.0], [1024.0, 1024.0, 128.0]),
    ];
    for at in 0..lights {
        let (x, y) = (
            (at % 10) as f64 * 96.0 + 16.0,
            (at / 10) as f64 * 96.0 + 16.0,
        );
        entities.push(light(2 + at, [x, y, 32.0]));
    }
    map(&entities)
}

#[test]
fn marks_over_the_ceiling_refuse_with_counts() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &crowded(40, 25, 0));
    let target = scratch.path("kept.png");
    std::fs::write(&target, b"an earlier image").expect("a file");
    let args = |json: bool| {
        let mut args = vec!["render", &file, "in:r", "--plan", "32", "--marks", "-o"];
        args.push(&target);
        if json {
            args.push("--json");
        }
        run(&args)
    };
    let text = args(false);
    assert_eq!(text.code, 1, "{text:?}");
    for phrase in [
        "65 marks",
        "ceiling of 64",
        "light 40",
        "brush 25",
        "class:",
        "bounds:",
        "or a smaller in:",
    ] {
        assert!(text.stderr.contains(phrase), "{phrase}: {}", text.stderr);
    }
    let refused = args(true);
    assert_eq!(refused.code, 1);
    let error = &json(&refused)["error"];
    assert_eq!(error["kind"], "refused");
    assert_eq!(error["counts"], value!({"light": 40, "brush": 25}));
    let sum: u64 = error["counts"]
        .as_object()
        .expect("counts")
        .values()
        .map(|count| count.as_u64().expect("a count"))
        .sum();
    assert_eq!(sum, 65);
    assert_eq!(
        std::fs::read(&target).expect("the file"),
        b"an earlier image",
        "no image written"
    );
}

#[test]
fn marks_at_the_ceiling_render() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &crowded(40, 24, 2));
    let report = report(&scratch, &file, &["in:r", "--plan", "32", "--marks"]);
    assert_eq!(marks(&report).len(), 64);
    let unmarked = unmarked(&report);
    for above in [
        "brush[0,900,100..32,932,120]",
        "brush[96,900,100..128,932,120]",
    ] {
        assert!(
            unmarked.contains(&above.to_string()),
            "{above}: {unmarked:?}"
        );
    }

    let over = scratch.write("b.map", &crowded(40, 25, 0));
    let unmarked_report = report_plain(&scratch, &over);
    // Every light, every brush, and the region's outline.
    assert_eq!(drawn(&unmarked_report).len(), 66);
    assert!(marks(&unmarked_report).is_empty());
}

fn report_plain(scratch: &Scratch, file: &str) -> Value {
    report(scratch, file, &["in:r", "--plan", "32"])
}

#[test]
fn marks_with_nothing_drawn_list_every_selected_object() {
    let text = map(&[worldspawn(&[
        plain([0.0, 0.0, 100.0], [32.0, 32.0, 164.0]),
        plain([64.0, 0.0, 100.0], [96.0, 32.0, 164.0]),
    ])]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let report = report(&scratch, &file, &["kind:brush", "--plan", "32", "--marks"]);
    assert!(marks(&report).is_empty());
    assert!(drawn(&report).is_empty());
    assert_eq!(unmarked(&report), found(&file, &["kind:brush"]));
}

#[test]
fn png_and_svg_show_the_same_marks_and_fills() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &mixed_map());
    let words = ["kind:entity", "--plan", "32", "--marks"];
    let report = report(&scratch, &file, &words);
    let numbers: BTreeSet<String> = marks(&report)
        .iter()
        .map(|(number, _)| number.to_string())
        .collect();
    assert_eq!(numbers.len(), 4, "door, fog, light and note: {report}");
    let svg = render_svg(&scratch, &file, &words);
    let labels = labels(&svg);
    let shown: BTreeSet<String> = labels
        .iter()
        .flat_map(|(text, _)| text.split('/').map(str::to_string))
        .collect();
    assert_eq!(shown, numbers);

    let (pixels, width) = png_pixels(&scratch.render(&file, "out.png", &words));
    let at = |x: usize, y: usize| {
        let at = (y * width + x) * 3;
        Rgb(pixels[at], pixels[at + 1], pixels[at + 2])
    };
    for (text, [left, top, right, bottom]) in &labels {
        let inked = (top.round() as usize..bottom.round() as usize)
            .flat_map(|y| (left.round() as usize..right.round() as usize).map(move |x| (x, y)))
            .filter(|&(x, y)| at(x, y) == colour::TEXT)
            .count();
        assert!(inked > 0, "label {text} has no text pixels");
    }
    // Label boxes fill with the background; the brushes' fills must show
    // their colour at their centres, wherever no label covers it.
    let boxes: Vec<[f64; 4]> = svg_fills(&svg)
        .into_iter()
        .filter(|(_, fill)| *fill == colour::BACKGROUND.hex())
        .map(|(points, _)| [points[0][0], points[0][1], points[2][0], points[2][1]])
        .collect();
    assert_eq!(boxes.len(), labels.len());
    let mut checked = 0;
    for (points, fill) in svg_fills(&svg) {
        if fill == colour::BACKGROUND.hex() {
            continue;
        }
        let count = points.len() as f64;
        let x = points.iter().map(|p| p[0]).sum::<f64>() / count;
        let y = points.iter().map(|p| p[1]).sum::<f64>() / count;
        let covered = boxes
            .iter()
            .any(|b| x >= b[0] - 1.0 && x <= b[2] + 1.0 && y >= b[1] - 1.0 && y <= b[3] + 1.0);
        if covered {
            continue;
        }
        checked += 1;
        assert_eq!(at(x as usize, y as usize).hex(), fill, "centre {x},{y}");
    }
    // The door's label covers its centre; the world brushes and glyphs
    // stay clear.
    assert!(checked >= 3, "fills checked: {checked}");
}

#[test]
fn object_list_is_the_same_with_and_without_marks() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &mixed_map());
    let plain_report = report(&scratch, &file, &["kind:entity", "--plan", "32"]);
    let marked = report(&scratch, &file, &["kind:entity", "--plan", "32", "--marks"]);
    assert!(plain_report.get("unmarked").is_none());
    let objects = plain_report["objects"].as_array().expect("objects");
    assert!(objects.iter().all(|object| object.get("mark").is_none()));
    let mut stripped = marked["objects"].clone();
    for object in stripped.as_array_mut().expect("objects") {
        object.as_object_mut().expect("an object").remove("mark");
    }
    assert_eq!(&stripped, &plain_report["objects"]);
    let descriptors = drawn(&plain_report);
    let unique: BTreeSet<&String> = descriptors.iter().collect();
    assert_eq!(unique.len(), descriptors.len(), "each object once");
    for object in objects {
        let [left, top, right, bottom] = pixel_box(object);
        assert!(left <= right && top <= bottom, "{object}");
    }
}

/// Research pin R-1 (context/plans/in-progress/E26--map-cli-render-marks/research.md).
#[test]
fn object_list_follows_find_order() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &layered_map());
    let report = report(
        &scratch,
        &file,
        &["bounds:-100,-100,-100..400,400,200", "--plan", "32"],
    );
    let drawn = drawn(&report);
    let listed: BTreeSet<&String> = drawn.iter().collect();
    let in_find_order: Vec<String> = found(&file, &[])
        .into_iter()
        .filter(|descriptor| listed.contains(descriptor))
        .collect();
    assert_eq!(drawn, in_find_order);
    // Worldspawn's brushes first, the layer's brush and light after them.
    assert_eq!(drawn[0], "brush[0,0,0..32,32,64]");
    assert_eq!(drawn[2], "brush[128,0,0..160,32,64]");
}

#[test]
fn colour_key_names_each_glyph_class_once() {
    let text = map(&[
        worldspawn(&[plain([0.0, 0.0, -16.0], [512.0, 512.0, 0.0])]),
        light(1, [64.0, 64.0, 32.0]),
        light(2, [192.0, 64.0, 32.0]),
        entity(
            3,
            &[("classname", "billboard_emitter"), ("origin", "64 256 32")],
            &[],
        ),
        entity(
            4,
            &[
                ("classname", "map_note"),
                ("origin", "256 256 32"),
                ("text", "x"),
            ],
            &[],
        ),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let words = ["kind:entity", "--plan", "32"];
    let report = report(&scratch, &file, &words);
    let key: Vec<(String, String)> = report["colours"]
        .as_array()
        .expect("a key")
        .iter()
        .map(|entry| {
            (
                entry["class"].as_str().expect("a class").to_string(),
                entry["colour"].as_str().expect("a colour").to_string(),
            )
        })
        .collect();
    assert_eq!(
        key,
        [
            (
                "billboard_emitter".to_string(),
                colour::of_name("billboard_emitter").hex()
            ),
            ("light".to_string(), colour::of_name("light").hex()),
            ("map_note".to_string(), colour::NOTE.hex()),
        ]
    );
    assert_eq!(object(&report, "map_note@256,256,32")["drawn"], "note");
    let (pixels, width) = png_pixels(&scratch.render(&file, "key.png", &words));
    for (descriptor, class) in [
        ("light@64,64,32", "light"),
        ("billboard_emitter@64,256,32", "billboard_emitter"),
        ("map_note@256,256,32", "map_note"),
    ] {
        let [left, top, right, bottom] = pixel_box(object(&report, descriptor));
        let (x, y) = (
            ((left + right) / 2.0) as usize,
            ((top + bottom) / 2.0) as usize,
        );
        let at = (y * width + x) * 3;
        let pixel = Rgb(pixels[at], pixels[at + 1], pixels[at + 2]).hex();
        let expected = &key.iter().find(|(name, _)| name == class).expect("keyed").1;
        assert_eq!(&pixel, expected, "{descriptor}");
    }
}

#[test]
fn render_text_prints_marks_unmarked_and_key() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &crowded_region());
    let target = scratch.path("a.png");
    let output = run(&[
        "render",
        &file,
        "in:west",
        "class:light",
        "--plan",
        "32",
        "--marks",
        "-o",
        &target,
    ]);
    assert_eq!(output.code, 0, "{output:?}");
    let stdout = &output.stdout;
    let marks_at =
        stdout.find("marks:\n  1 light@64,64,96\n  2 light@256,400,96\n  3 light@448,128,96\n");
    let unmarked_at = stdout.find("unmarked: none\n");
    let key_at = stdout.find(&format!(
        "colours:\n  {} billboard_emitter\n  {} light\n",
        colour::of_name("billboard_emitter").hex(),
        colour::of_name("light").hex()
    ));
    assert!(
        matches!((marks_at, unmarked_at, key_at), (Some(a), Some(b), Some(c)) if a < b && b < c),
        "{stdout}"
    );
    assert!(
        !stdout.contains("billboard_emitter@"),
        "no full object list"
    );
    assert!(!stdout.contains("objects"), "{stdout}");
}

#[test]
fn svg_text_is_only_labels_and_region_names() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &mixed_map());
    let without = render_svg(&scratch, &file, &["kind:entity", "--plan", "32"]);
    let texts: Vec<String> = svg_texts(&without).into_iter().map(|(t, _)| t).collect();
    assert_eq!(texts, ["yard"]);
    let with = render_svg(&scratch, &file, &["kind:entity", "--plan", "32", "--marks"]);
    let texts: Vec<String> = svg_texts(&with).into_iter().map(|(t, _)| t).collect();
    let labels: Vec<String> = labels(&with).into_iter().map(|(t, _)| t).collect();
    assert!(!labels.is_empty());
    for text in &texts {
        assert!(labels.contains(text) || text == "yard", "{text}");
    }
    assert!(texts.contains(&"yard".to_string()));
}

// Regression: a brush grazing an image corner with a sliver of area counted
// as drawn and took a mark while the raster painted none of it.
#[test]
fn brush_grazing_an_image_corner_with_no_pixel_is_not_drawn() {
    // In pixels, the cut polygon past the top-left corner leaves only the
    // triangle (0,0), (0.1,0), (0,0.1) inside the image: no pixel centre,
    // and no outline sample.
    let graze = planes_brush(
        &[
            ([1.0, -1.0, 0.0], [-319.96875, 0.0, 0.0]),
            ([-1.0, 0.0, 0.0], [-100.0, 0.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 350.0, 0.0]),
            ([0.0, 0.0, 1.0], [0.0, 0.0, 64.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
        ],
        "wall",
    );
    let text = map(&[worldspawn(&[graze])]);
    let document = parse(&text);
    let index = Index::build(&document);
    let projection = Projection::plan(32.0);
    let window = Window::around(DVec2::ZERO, DVec2::splat(256.0));
    let drawing = draw(&index, &projection, &window, Some(&[ObjectId::Brush(0)]));
    let marking = drawing.marking.clone().expect("marks");
    assert!(marking.marked.is_empty(), "{drawing:?}");
    assert_eq!(marking.unmarked, [ObjectId::Brush(0)]);
    assert!(drawing.objects.is_empty());
    let (pixels, _) = png_pixels(&super::png::encode(&drawing).expect("a PNG"));
    let background = [
        colour::BACKGROUND.0,
        colour::BACKGROUND.1,
        colour::BACKGROUND.2,
    ];
    assert!(
        pixels.chunks(3).all(|pixel| pixel == background),
        "nothing is painted"
    );
}

#[test]
fn a_stack_too_wide_for_one_line_wraps_inside_the_image() {
    let mut entities = vec![worldspawn(&[plain([0.0, 0.0, -16.0], [64.0, 64.0, 0.0])])];
    for at in 0..60 {
        entities.push(light(1 + at, [32.0, 32.0, 8.0 + at as f64]));
    }
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &map(&entities));
    let words = ["class:light", "--plan", "4", "--marks"];
    assert_eq!(marks(&report(&scratch, &file, &words)).len(), 60);
    let svg = render_svg(&scratch, &file, &words);
    let (width, height) = svg_size(&svg);
    let texts = svg_texts(&svg);
    assert!(texts.len() > 1, "the label wraps: {svg}");
    let joined: String = texts.iter().map(|(text, _)| text.as_str()).collect();
    let expected: Vec<String> = (1..=60).map(|number| number.to_string()).collect();
    assert_eq!(joined, expected.join("/"));
    for (text, [left, top, right, bottom]) in &texts {
        assert!(
            *left >= 0.0 && *top >= 0.0 && *right <= width && *bottom <= height,
            "{text} at {left},{top}..{right},{bottom}"
        );
    }
}

#[test]
fn outline_around_the_whole_image_is_not_drawn() {
    // A slab below the cut, wider than the window on every side: its outline
    // lies outside the image and an outline paints no interior.
    let text = map(&[worldspawn(&[plain(
        [-1000.0, -1000.0, 0.0],
        [1000.0, 1000.0, 16.0],
    )])]);
    let document = parse(&text);
    let index = Index::build(&document);
    let projection = Projection::plan(32.0);
    let window = Window::around(DVec2::ZERO, DVec2::splat(256.0));
    let drawing = draw(&index, &projection, &window, Some(&[ObjectId::Brush(0)]));
    let marking = drawing.marking.clone().expect("marks");
    assert!(marking.marked.is_empty(), "{drawing:?}");
    assert_eq!(marking.unmarked, [ObjectId::Brush(0)]);
    assert!(drawing.objects.is_empty());
}
