//! `render` as its acceptance rows read: what each view draws and how, as
//! the display list records it, and the SVG and PNG bytes a run writes.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;

use super::colour::{self, Rgb};
use super::project::Projection;
use super::{Drawn, Shape, Window, draw};
use crate::map::game_config::GameConfig;
use crate::map::index::Index;
use crate::map::output::{Output, json_string};
use crate::map::test_maps::{cuboid, entity, map, parse, plain, planes_brush, worldspawn};

pub(super) fn run(args: &[&str]) -> Output {
    crate::map::execute(args.iter().map(OsString::from).collect())
}

pub(super) fn json(output: &Output) -> serde_json::Value {
    serde_json::from_str(&output.stdout)
        .unwrap_or_else(|_| panic!("one JSON object on stdout: {output:?}"))
}

/// One drawn mark: the descriptor naming it, how it drew, and the average
/// of its polygon's pixel points.
#[derive(Debug)]
struct Seen {
    descriptor: String,
    drawn: Drawn,
    centre: [f64; 2],
}

/// What a view of the whole map draws, without marks.
fn seen(text: &str, projection: Projection) -> Vec<Seen> {
    let document = parse(text);
    let index = Index::build(&document);
    let window = Window::of(&index, &projection, None);
    let drawing = draw(&index, &projection, &window, None);
    drawing
        .records
        .iter()
        .map(|mark| {
            let Shape::Polygon { points, .. } = &drawing.shapes[mark.shape] else {
                panic!("a mark draws a polygon");
            };
            let count = points.len() as f64;
            let sum = points
                .iter()
                .fold([0.0, 0.0], |sum, p| [sum[0] + p[0], sum[1] + p[1]]);
            Seen {
                descriptor: index.descriptor(mark.object).to_string(),
                drawn: mark.drawn,
                centre: [sum[0] / count, sum[1] / count],
            }
        })
        .collect()
}

/// How the object `descriptor` names drew, once per mark.
fn how(seen: &[Seen], descriptor: &str) -> Vec<Drawn> {
    seen.iter()
        .filter(|mark| mark.descriptor == descriptor)
        .map(|mark| mark.drawn)
        .collect()
}

fn centre(seen: &[Seen], descriptor: &str) -> [f64; 2] {
    seen.iter()
        .find(|mark| mark.descriptor == descriptor)
        .unwrap_or_else(|| panic!("{descriptor} drew: {seen:?}"))
        .centre
}

fn filled(seen: &[Seen], descriptor: &str) -> Rgb {
    match how(seen, descriptor).as_slice() {
        [Drawn::Filled(colour)] => *colour,
        other => panic!("{descriptor} drew {other:?}, not one fill"),
    }
}

const BEYOND: Drawn = Drawn::Outlined(colour::BEYOND);
const SEE_THROUGH: Drawn = Drawn::Outlined(colour::SEE_THROUGH);
const REGION: Drawn = Drawn::Outlined(colour::REGION);

/// A brush with planes on four sides only: no closed solid.
fn open_brush() -> String {
    planes_brush(
        &[
            ([1.0, 0.0, 0.0], [516.0, 0.0, 0.0]),
            ([-1.0, 0.0, 0.0], [500.0, 0.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 16.0, 0.0]),
            ([0.0, -1.0, 0.0], [0.0, 0.0, 0.0]),
        ],
        "wall",
    )
}

fn textured(min: [f64; 3], max: [f64; 3], texture: &str) -> String {
    cuboid(min, max, [texture; 6])
}

#[test]
fn plan_fills_cut_outlines_below_skips_above() {
    let text = map(&[worldspawn(&[
        plain([0.0, 0.0, 0.0], [64.0, 64.0, 128.0]),
        plain([100.0, 0.0, 0.0], [164.0, 64.0, 32.0]),
        plain([200.0, 0.0, 96.0], [264.0, 64.0, 160.0]),
        // A top face on the cut lies below it; a bottom face, above.
        plain([300.0, 0.0, 48.0], [364.0, 64.0, 64.0]),
        plain([400.0, 0.0, 64.0], [464.0, 64.0, 80.0]),
        open_brush(),
    ])]);
    let seen = seen(&text, Projection::plan(64.0));
    filled(&seen, "brush[0,0,0..64,64,128]");
    assert_eq!(how(&seen, "brush[100,0,0..164,64,32]"), [BEYOND]);
    assert_eq!(how(&seen, "brush[300,0,48..364,64,64]"), [BEYOND]);
    assert!(how(&seen, "brush[200,0,96..264,64,160]").is_empty());
    assert!(how(&seen, "brush[400,0,64..464,64,80]").is_empty());
    assert_eq!(
        seen.len(),
        3,
        "the brush with no solid draws nothing: {seen:?}"
    );
}

#[test]
fn section_and_elevation_follow_view_direction() {
    let text = map(&[worldspawn(&[
        plain([0.0, 0.0, 0.0], [32.0, 64.0, 64.0]),
        plain([48.0, 0.0, 0.0], [80.0, 64.0, 64.0]),
        plain([96.0, 0.0, 0.0], [128.0, 16.0, 64.0]),
        plain([96.0, 200.0, 0.0], [128.0, 216.0, 64.0]),
    ])]);
    let near = "brush[0,0,0..32,64,64]";
    let through = "brush[48,0,0..80,64,64]";
    let beyond_low_y = "brush[96,0,0..128,16,64]";
    let beyond_high_y = "brush[96,200,0..128,216,64]";

    let section = seen(&text, Projection::section(0, 64.0));
    filled(&section, through);
    assert!(how(&section, near).is_empty(), "near side: {section:?}");
    assert_eq!(how(&section, beyond_low_y), [BEYOND]);
    assert_eq!(how(&section, beyond_high_y), [BEYOND]);
    // Looking along +x, the viewer's right is -y: higher y lies left.
    assert!(centre(&section, beyond_high_y)[0] < centre(&section, beyond_low_y)[0]);
    // +z is up: image rows grow downward.
    let tall = seen(
        &map(&[worldspawn(&[
            plain([96.0, 0.0, 0.0], [128.0, 16.0, 16.0]),
            plain([96.0, 32.0, 100.0], [128.0, 48.0, 116.0]),
        ])]),
        Projection::section(0, 64.0),
    );
    assert!(
        centre(&tall, "brush[96,32,100..128,48,116]")[1]
            < centre(&tall, "brush[96,0,0..128,16,16]")[1]
    );

    // Looking along +y, the viewer's right is +x.
    let along_y = seen(&text, Projection::section(1, 8.0));
    assert!(centre(&along_y, through)[0] > centre(&along_y, near)[0]);
    assert!(how(&along_y, beyond_high_y) == [BEYOND]);

    let elevation = seen(&text, Projection::elevation(0, 1.0, 64.0));
    assert!(
        elevation
            .iter()
            .all(|mark| matches!(mark.drawn, Drawn::Outlined(_))),
        "elevation fills nothing: {elevation:?}"
    );
    assert!(how(&elevation, near).is_empty());
    for descriptor in [through, beyond_low_y, beyond_high_y] {
        assert_eq!(how(&elevation, descriptor), [BEYOND], "{descriptor}");
    }
    // Looking along -x from the same line, the sides trade places.
    let back = seen(&text, Projection::elevation(0, -1.0, 64.0));
    assert_eq!(how(&back, near), [BEYOND]);
    assert_eq!(how(&back, through), [BEYOND]);
    assert!(how(&back, beyond_low_y).is_empty() && how(&back, beyond_high_y).is_empty());
}

#[test]
fn transparent_tagged_classes_draw_as_outlines() {
    let config = GameConfig::get();
    assert!(config.is_transparent("fog_volume") && config.is_transparent("trigger_teleport"));
    assert!(!config.is_transparent("func_door"));
    let brush = |x: f64| plain([x, 0.0, 0.0], [x + 32.0, 32.0, 64.0]);
    let text = map(&[
        worldspawn(&[]),
        entity(1, &[("classname", "fog_volume")], &[brush(0.0)]),
        entity(2, &[("classname", "trigger_teleport")], &[brush(100.0)]),
        entity(3, &[("classname", "func_door")], &[brush(200.0)]),
    ]);
    let seen = seen(&text, Projection::plan(32.0));
    assert_eq!(how(&seen, "fog_volume[0,0,0..32,32,64]"), [SEE_THROUGH]);
    assert_eq!(
        how(&seen, "trigger_teleport[100,0,0..132,32,64]"),
        [SEE_THROUGH]
    );
    filled(&seen, "func_door[200,0,0..232,32,64]");
}

/// Cut brushes of distinct textures that do not overlap, one below the
/// cut, a see-through volume, a region, a light and a note, none over
/// another's fill.
pub(super) fn mixed_map() -> String {
    map(&[
        worldspawn(&[
            textured([0.0, 0.0, 0.0], [64.0, 64.0, 64.0], "concrete/a"),
            textured([100.0, 0.0, 0.0], [164.0, 48.0, 64.0], "concrete/b"),
            textured([0.0, 100.0, 0.0], [40.0, 180.0, 64.0], "metal/plate"),
            textured([300.0, 300.0, 0.0], [340.0, 340.0, 8.0], "metal/plate"),
        ]),
        entity(
            1,
            &[("classname", "func_door"), ("name", "door_east")],
            &[textured([200.0, 0.0, 0.0], [216.0, 96.0, 64.0], "wood")],
        ),
        entity(
            2,
            &[("classname", "fog_volume")],
            &[plain([200.0, 200.0, 0.0], [260.0, 260.0, 64.0])],
        ),
        entity(
            3,
            &[("classname", "map_region"), ("name", "yard")],
            &[plain([400.0, 0.0, 0.0], [480.0, 80.0, 64.0])],
        ),
        entity(4, &[("classname", "light"), ("origin", "120 200 8")], &[]),
        entity(
            5,
            &[
                ("classname", "map_note"),
                ("origin", "120 300 8"),
                ("text", "x"),
            ],
            &[],
        ),
    ])
}

pub(super) struct Scratch {
    pub(super) directory: tempfile::TempDir,
}

impl Scratch {
    pub(super) fn new() -> Self {
        Self {
            directory: tempfile::tempdir().expect("a temp dir"),
        }
    }

    pub(super) fn path(&self, name: &str) -> String {
        self.directory.path().join(name).display().to_string()
    }

    pub(super) fn write(&self, name: &str, text: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, text).expect("a map writes");
        path
    }

    /// Run `render` writing `name`, and read back what it wrote.
    pub(super) fn render(&self, map: &str, name: &str, flags: &[&str]) -> Vec<u8> {
        let target = self.path(name);
        let mut args = vec!["render", map];
        args.extend_from_slice(flags);
        args.extend_from_slice(&["-o", &target]);
        let output = run(&args);
        assert_eq!(output.code, 0, "{output:?}");
        std::fs::read(&target).expect("render wrote its image")
    }
}

/// Every `<polygon>` the SVG fills: its points and fill colour.
pub(super) fn svg_fills(svg: &str) -> Vec<(Vec<[f64; 2]>, String)> {
    let attribute = |line: &str, name: &str| -> String {
        let start = line.find(&format!(" {name}=\"")).expect("the attribute") + name.len() + 3;
        line[start..]
            .split('"')
            .next()
            .expect("a closing quote")
            .to_string()
    };
    svg.lines()
        .filter(|line| line.starts_with("<polygon"))
        .filter(|line| attribute(line, "fill") != "none")
        .map(|line| {
            let points = attribute(line, "points")
                .split(' ')
                .map(|pair| {
                    let (x, y) = pair.split_once(',').expect("x,y");
                    [x.parse().expect("x"), y.parse().expect("y")]
                })
                .collect();
            (points, attribute(line, "fill"))
        })
        .collect()
}

/// RGB rows of a PNG, and its width.
pub(super) fn png_pixels(bytes: &[u8]) -> (Vec<u8>, usize) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .expect("a PNG");
    let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut pixels).expect("one frame");
    assert_eq!(info.color_type, png::ColorType::Rgb);
    (pixels, info.width as usize)
}

#[test]
fn png_centre_pixels_match_svg_fills() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &mixed_map());
    let plan = ["--plan", "32"];
    let svg = String::from_utf8(scratch.render(&file, "a.svg", &plan)).expect("UTF-8");
    let (pixels, width) = png_pixels(&scratch.render(&file, "a.png", &plan));
    let fills = svg_fills(&svg);
    // Three cut world brushes and the door fill; the light and note glyphs
    // fill too, and sit clear of every brush.
    assert_eq!(fills.len(), 6, "{svg}");
    for (points, fill) in &fills {
        let count = points.len() as f64;
        let x = points.iter().map(|p| p[0]).sum::<f64>() / count;
        let y = points.iter().map(|p| p[1]).sum::<f64>() / count;
        let at = (y.floor() as usize * width + x.floor() as usize) * 3;
        let pixel = Rgb(pixels[at], pixels[at + 1], pixels[at + 2]);
        assert_eq!(&pixel.hex(), fill, "centre {x},{y} of {points:?}");
    }
}

#[test]
fn render_reruns_write_identical_bytes() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &mixed_map());
    let marked = ["kind:entity", "--marks"];
    for (name, flags) in [
        ("plan.svg", vec!["--plan", "32"]),
        ("plan.png", vec!["--plan", "32"]),
        ("section.png", vec!["--section", "y=20"]),
        ("elevation.svg", vec!["--elevation", "-x=500"]),
    ] {
        for marks in [false, true] {
            let mut flags = flags.clone();
            if marks {
                flags.extend_from_slice(&marked);
            }
            let first = scratch.render(&file, name, &flags);
            let second = scratch.render(&file, name, &flags);
            assert!(first == second, "{name} {flags:?} differs between runs");
        }
    }
    // The legend, object list and colour key rerun alike, in text and JSON.
    let target = scratch.path("legend.png");
    for json in [false, true] {
        let mut args = vec!["render", &file, "kind:entity", "--marks", "--plan", "32"];
        args.extend_from_slice(&["-o", &target]);
        if json {
            args.push("--json");
        }
        let first = run(&args);
        assert_eq!(first.code, 0, "{first:?}");
        assert_eq!(first, run(&args));
    }
}

#[test]
fn texture_colours_distinct_and_many_objects_window() {
    let seen = seen(&mixed_map(), Projection::plan(32.0));
    let a = filled(&seen, "brush[0,0,0..64,64,64]");
    let b = filled(&seen, "brush[100,0,0..164,48,64]");
    assert_ne!(a, b, "two textures of one collection");
    assert_eq!(a, colour::of_name("concrete/a"));

    let scratch = Scratch::new();
    let mut entities = vec![worldspawn(&[plain(
        [-4096.0, -4096.0, -16.0],
        [4096.0, 4096.0, 0.0],
    )])];
    for at in 0..400 {
        let origin = format!("{} {} 8", (at % 20) * 32, (at / 20) * 32);
        entities.push(entity(
            at + 1,
            &[("classname", "light"), ("origin", &origin)],
            &[],
        ));
    }
    let file = scratch.write("many.map", &map(&entities));
    let target = scratch.path("many.png");
    let output = run(&[
        "render",
        &file,
        "class:light",
        "--plan",
        "16",
        "-o",
        &target,
        "--json",
    ]);
    assert_eq!(output.code, 0, "{output:?}");
    let value = json(&output);
    // The lights span 0..608 on x and y; the margin is 32.
    assert_eq!(value["window"]["x"], serde_json::json!([-32, 640]));
    assert_eq!(value["window"]["y"], serde_json::json!([-32, 640]));
    assert_eq!(value["glyphs"], 400);
}

#[test]
fn fill_texture_is_largest_face_area() {
    // Faces in -x, -y, -z, +z, +y, +x order.
    let slab = cuboid(
        [0.0, 0.0, 0.0],
        [256.0, 256.0, 16.0],
        ["metal", "metal", "concrete", "concrete", "metal", "metal"],
    );
    let tower = cuboid(
        [600.0, 0.0, 0.0],
        [664.0, 64.0, 256.0],
        ["metal", "metal", "concrete", "concrete", "metal", "metal"],
    );
    let text = map(&[worldspawn(&[
        slab,
        textured([300.0, 0.0, 0.0], [556.0, 256.0, 16.0], "concrete"),
        tower,
    ])]);
    let seen = seen(&text, Projection::plan(8.0));
    let slab = filled(&seen, "brush[0,0,0..256,256,16]");
    assert_eq!(slab, filled(&seen, "brush[300,0,0..556,256,16]"));
    assert_ne!(slab, colour::of_name("metal"));
    // Tall metal sides outweigh a small concrete top and bottom.
    assert_eq!(
        filled(&seen, "brush[600,0,0..664,64,256]"),
        colour::of_name("metal")
    );
}

#[test]
fn regions_draw_outline_with_name() {
    let text = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[("classname", "map_region"), ("name", "hall")],
            &[plain([0.0, 0.0, 0.0], [128.0, 128.0, 64.0])],
        ),
        entity(
            2,
            &[("classname", "map_region")],
            &[plain([200.0, 0.0, 0.0], [264.0, 64.0, 64.0])],
        ),
    ]);
    let seen = seen(&text, Projection::plan(32.0));
    assert_eq!(how(&seen, "region:hall"), [REGION]);
    assert_eq!(how(&seen, "map_region[200,0,0..264,64,64]"), [REGION]);

    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let svg = String::from_utf8(scratch.render(&file, "a.svg", &["--plan", "32"])).expect("UTF-8");
    let texts: Vec<&str> = svg
        .lines()
        .filter(|line| line.starts_with("<text"))
        .collect();
    assert_eq!(texts.len(), 1, "only the named region writes text: {svg}");
    assert!(texts[0].ends_with(">hall</text>"));
}

#[test]
fn render_with_selection_needs_a_match_and_writes_only_its_image() {
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &mixed_map());
    let target = scratch.path("none.svg");
    let refused = run(&[
        "render",
        &file,
        "class:door",
        "--plan",
        "32",
        "-o",
        &target,
        "--json",
    ]);
    assert_eq!(refused.code, 1);
    assert_eq!(json(&refused)["error"]["kind"], "refused");
    assert!(!std::path::Path::new(&target).exists());
    for flags in [
        vec!["--plan", "32"],
        vec!["--plan", "32", "--section", "x=0", "-o", &target],
        vec!["--section", "z=0", "-o", &target],
        vec!["--elevation", "x=0", "-o", &target],
        vec!["--plan", "high", "-o", &target],
        vec!["--plan", "32", "-o", "a.gif"],
    ] {
        let mut args = vec!["render", &file];
        args.extend_from_slice(&flags);
        args.push("--json");
        let output = run(&args);
        assert_eq!(output.code, 2, "{flags:?}");
        assert_eq!(json(&output)["error"]["kind"], "input", "{flags:?}");
    }
    assert!(!std::path::Path::new(&target).exists());
    let before: Vec<_> = std::fs::read_dir(scratch.directory.path())
        .expect("a folder")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    scratch.render(&file, "only.png", &["--plan", "32"]);
    let mut after: Vec<_> = std::fs::read_dir(scratch.directory.path())
        .expect("a folder")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    after.retain(|name| !before.contains(name));
    assert_eq!(after, ["only.png"]);
}

/// Research pin R-21 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn render_in_region_windows_the_view_on_the_regions_objects() {
    let wall = |min: [f64; 3], max: [f64; 3]| plain(min, max);
    let text = map(&[
        worldspawn(&[
            wall([-16.0, -16.0, 0.0], [0.0, 272.0, 128.0]),
            wall([256.0, -16.0, 0.0], [272.0, 272.0, 128.0]),
            wall([0.0, -16.0, 0.0], [256.0, 0.0, 128.0]),
            wall([0.0, 256.0, 0.0], [256.0, 272.0, 128.0]),
            // The pillar, and a room elsewhere in the map.
            wall([112.0, 112.0, 0.0], [144.0, 144.0, 128.0]),
            wall([2000.0, 2000.0, 0.0], [2064.0, 2064.0, 128.0]),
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
                ("origin", "64 64 96"),
                ("_tb_group", "5"),
            ],
            &[],
        ),
        entity(
            3,
            &[
                ("classname", "light"),
                ("origin", "192 64 96"),
                ("_tb_group", "5"),
            ],
            &[],
        ),
        entity(
            4,
            &[("classname", "map_region"), ("name", "room")],
            &[plain([-32.0, -32.0, -8.0], [288.0, 288.0, 136.0])],
        ),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let window = |terms: &[&str]| {
        let target = scratch.path("a.png");
        let mut args = vec!["render", &file];
        args.extend_from_slice(terms);
        args.extend_from_slice(&["--plan", "64", "-o", &target, "--json"]);
        let output = run(&args);
        assert_eq!(output.code, 0, "{output:?}");
        json(&output)["window"].clone()
    };
    // The region spans -32..288; the margin is 32. It holds the whole
    // region, not only what the selection matched in it.
    let room = serde_json::json!({"x": [-64, 320], "y": [-64, 320]});
    assert_eq!(window(&["in:room"]), room);
    assert_eq!(window(&["class:light", "in:room"]), room);
    let whole = window(&[]);
    assert!(
        whole["x"][1].as_f64().expect("a number") > 2064.0,
        "{whole}"
    );
}

/// Research pin R-26 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn render_with_face_lines_reversed_writes_identical_bytes() {
    // Faces in -x, -y, -z, +z, +y, +x order: a concrete top on metal, and
    // a cube whose concrete and metal areas tie.
    let brushes = [
        cuboid(
            [0.0, 0.0, 0.0],
            [256.0, 256.0, 16.0],
            ["metal", "metal", "metal", "concrete", "metal", "metal"],
        ),
        cuboid(
            [300.0, 0.0, 0.0],
            [364.0, 64.0, 64.0],
            [
                "metal", "concrete", "metal", "concrete", "metal", "concrete",
            ],
        ),
    ];
    let reversed: Vec<String> = brushes
        .iter()
        .map(|lines| {
            let mut lines: Vec<&str> = lines.lines().collect();
            lines.reverse();
            lines.iter().map(|line| format!("{line}\n")).collect()
        })
        .collect();
    let scratch = Scratch::new();
    let forward = scratch.write("forward.map", &map(&[worldspawn(&brushes)]));
    let backward = scratch.write("backward.map", &map(&[worldspawn(&reversed)]));
    assert_ne!(
        std::fs::read(&forward).expect("a map"),
        std::fs::read(&backward).expect("a map")
    );
    for (name, flags) in [
        ("plan.svg", vec!["kind:brush", "--plan", "8", "--marks"]),
        ("plan.png", vec!["kind:brush", "--plan", "8", "--marks"]),
        ("section.png", vec!["--section", "x=332"]),
    ] {
        let a = scratch.render(&forward, &format!("a-{name}"), &flags);
        let b = scratch.render(&backward, &format!("b-{name}"), &flags);
        assert!(a == b, "{name} differs when face lines are reversed");
    }
}

/// Research pin R-29 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn render_region_window_ignores_a_spanning_floor() {
    let text = map(&[
        worldspawn(&[
            plain([-4096.0, -4096.0, -16.0], [4096.0, 4096.0, 0.0]),
            plain([0.0, 0.0, 0.0], [16.0, 256.0, 128.0]),
            plain([240.0, 0.0, 0.0], [256.0, 256.0, 128.0]),
        ]),
        entity(
            1,
            &[("classname", "map_region"), ("name", "room")],
            &[plain([0.0, 0.0, -8.0], [256.0, 256.0, 128.0])],
        ),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let found = run(&["find", &file, "in:room", "--json"]);
    assert!(
        found.stdout.contains("brush[-4096,-4096,-16..4096,4096,0]"),
        "the floor is in the region: {found:?}"
    );
    let target = scratch.path("a.png");
    let output = run(&[
        "render", &file, "in:room", "--plan", "64", "-o", &target, "--json",
    ]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(
        json(&output)["window"],
        serde_json::json!({"x": [-32, 288], "y": [-32, 288]})
    );
}

#[test]
fn render_with_two_in_terms_windows_both_regions_in_any_order() {
    // A floor spanning two regions that share a wall at x=512: the window
    // used to follow the last `in:` term, or shrink to the wall.
    let text = map(&[
        worldspawn(&[plain([0.0, 0.0, -16.0], [1024.0, 256.0, 0.0])]),
        entity(
            1,
            &[("classname", "map_region"), ("name", "west")],
            &[plain([0.0, 0.0, -16.0], [512.0, 256.0, 128.0])],
        ),
        entity(
            2,
            &[("classname", "map_region"), ("name", "east")],
            &[plain([512.0, 0.0, -16.0], [1024.0, 256.0, 128.0])],
        ),
    ]);
    let scratch = Scratch::new();
    let file = scratch.write("a.map", &text);
    let target = scratch.path("a.png");
    let window = |terms: &[&str]| {
        let mut args = vec!["render", &file];
        args.extend_from_slice(terms);
        args.extend_from_slice(&["--plan", "64", "-o", &target, "--json"]);
        let output = run(&args);
        assert_eq!(output.code, 0, "{output:?}");
        json(&output)["window"].clone()
    };
    let both = window(&["in:west", "in:east"]);
    assert_eq!(both, window(&["in:east", "in:west"]));
    assert_eq!(both["x"], serde_json::json!([-51.2, 1075.2]));
    // Whatever the selection matches inside them.
    assert_eq!(both, window(&["kind:brush", "in:east", "in:west"]));
}

#[test]
fn render_json_matches_its_golden() {
    let root = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("cargo sets CARGO_MANIFEST_DIR for its test runs"),
    );
    let scratch = Scratch::new();
    let target = scratch.path("hall.png");
    let output = run(&[
        "render",
        "tests/fixtures/map/golden.map",
        "class:light",
        "in:hall",
        "--plan",
        "16",
        "--marks",
        "-o",
        &target,
        "--json",
    ]);
    assert_eq!(output.code, 0, "{output:?}");
    // The output path is a temp folder's; the golden names it `<out>`.
    let stdout = output.stdout.replace(&json_string(&target), "\"<out>\"");
    let path = root.join("tests/fixtures/map/golden/render.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &stdout).expect("a golden writes");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{}: missing; run with UPDATE_GOLDEN=1", path.display()));
    assert_eq!(stdout, expected, "render drifted from its golden file");
}
