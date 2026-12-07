//! The read verbs as a caller sees them: exit status, stdout and stderr.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::PathBuf;

use crate::map::output::Output;
use crate::map::test_maps::{cuboid, entity, map, plain, worldspawn};

fn run(args: &[&str]) -> Output {
    crate::map::execute(args.iter().map(OsString::from).collect())
}

fn json(output: &Output) -> serde_json::Value {
    let mut values =
        serde_json::Deserializer::from_str(&output.stdout).into_iter::<serde_json::Value>();
    let value = values
        .next()
        .unwrap_or_else(|| panic!("no JSON on stdout: {output:?}"))
        .expect("stdout is JSON");
    assert!(
        values.next().is_none(),
        "exactly one JSON value: {}",
        output.stdout
    );
    value
}

fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", "light"), ("origin", origin)];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

struct Maps {
    directory: tempfile::TempDir,
}

impl Maps {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().expect("a temp dir"),
        }
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.directory.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a folder");
        }
        std::fs::write(&path, text).expect("a map writes");
        path.display().to_string()
    }

    fn root(&self) -> String {
        self.directory.path().display().to_string()
    }
}

fn three_lights() -> String {
    map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        light(1, "0 0 0", &[("_color", "255 0 0")]),
        light(2, "8 0 0", &[("_color", "0 255 0")]),
        light(3, "16 0 0", &[]),
    ])
}

#[test]
fn ambiguous_show_and_get_refuse_and_all_succeeds() {
    let maps = Maps::new();
    let file = maps.write("a.map", &three_lights());
    for verb in [
        vec!["show", &file, "class:light"],
        vec!["get", &file, "class:light", "_color"],
    ] {
        let refused = run(&verb);
        assert_eq!(refused.code, 1, "{verb:?}");
        assert!(refused.stderr.contains("light@0,0,0") && refused.stderr.contains("light@16,0,0"));
        let mut with_json = verb.clone();
        with_json.push("--json");
        let refused = json(&run(&with_json));
        assert_eq!(refused["error"]["kind"], "refused");
        assert_eq!(
            refused["error"]["candidates"].as_array().map(Vec::len),
            Some(3)
        );
    }
    let shown = run(&["show", &file, "class:light", "--all", "--json"]);
    assert_eq!(shown.code, 0);
    assert_eq!(json(&shown)["objects"].as_array().map(Vec::len), Some(3));
}

#[test]
fn no_match_exit_statuses_per_verb() {
    let maps = Maps::new();
    let file = maps.write("a.map", &three_lights());
    let none = run(&["find", &file, "class:door", "--json"]);
    assert_eq!(none.code, 0);
    assert_eq!(json(&none)["objects"], serde_json::json!([]));
    assert_eq!(run(&["show", &file, "class:door"]).code, 1);
    assert_eq!(run(&["measure", &file, "class:door"]).code, 1);
    assert_eq!(
        run(&["measure", &file, "light@0,0,0", "--", "class:door"]).code,
        1
    );
    let image = format!("{}/a.svg", maps.root());
    assert_eq!(
        run(&["render", &file, "class:door", "--plan", "0", "-o", &image]).code,
        1
    );
    for verb in ["find", "show"] {
        let malformed = run(&[verb, &file, "kind:wall", "--json"]);
        assert_eq!(malformed.code, 2, "{verb}");
        assert_eq!(json(&malformed)["error"]["kind"], "input");
    }
    let malformed = run(&[
        "render",
        &file,
        "kind:wall",
        "--plan",
        "0",
        "-o",
        &image,
        "--json",
    ]);
    assert_eq!(malformed.code, 2);
    assert!(
        json(&malformed)["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("kind:wall"))
    );
    assert!(!std::path::Path::new(&image).exists());
}

#[test]
fn get_missing_key_suggests_and_get_all_names_lacking() {
    let maps = Maps::new();
    let file = maps.write("a.map", &three_lights());
    let missing = run(&["get", &file, "light@0,0,0", "_colr"]);
    assert_eq!(missing.code, 1);
    assert!(missing.stderr.contains("`_color`"), "{}", missing.stderr);
    let all = run(&["get", &file, "class:light", "_color", "--all", "--json"]);
    assert_eq!(all.code, 1);
    let all = json(&all);
    assert_eq!(all["values"].as_array().map(Vec::len), Some(2));
    assert_eq!(all["lacking"][0]["descriptor"], "light@16,0,0");
    let one = run(&["get", &file, "light@8,0,0", "_color"]);
    assert_eq!((one.code, one.stdout.as_str()), (0, "0 255 0\n"));
}

#[test]
fn measure_reports_both_operands_and_refuses_ambiguous() {
    let maps = Maps::new();
    let file = maps.write("a.map", &three_lights());
    let both = json(&run(&[
        "measure",
        &file,
        "light@0,0,0",
        "--",
        "light@16,0,0",
        "--json",
    ]));
    assert_eq!(both["a"]["descriptor"], "light@0,0,0");
    assert_eq!(both["b"]["descriptor"], "light@16,0,0");
    assert_eq!(both["distance"], serde_json::json!(16));
    let ambiguous = run(&["measure", &file, "light@0,0,0", "--", "class:light"]);
    assert_eq!(ambiguous.code, 1);
}

#[test]
fn pin_r12_distance_gap_and_summed_volume() {
    let maps = Maps::new();
    let file = maps.write(
        "a.map",
        &map(&[
            worldspawn(&[
                plain([0.0; 3], [64.0; 3]),
                plain([96.0, 0.0, 0.0], [160.0, 64.0, 64.0]),
            ]),
            entity(
                1,
                &[("classname", "func_door"), ("name", "door")],
                &[
                    plain([200.0, 0.0, 0.0], [264.0, 64.0, 64.0]),
                    plain([232.0, 0.0, 0.0], [296.0, 64.0, 64.0]),
                ],
            ),
        ]),
    );
    let measured = json(&run(&[
        "measure",
        &file,
        "brush[0,0,0..64,64,64]",
        "--",
        "brush[96,0,0..160,64,64]",
        "--json",
    ]));
    assert_eq!(measured["distance"], serde_json::json!(96));
    assert_eq!(measured["gap"], serde_json::json!([32, -64, -64]));
    let door = json(&run(&["measure", &file, "name:door", "--json"]));
    assert_eq!(door["a"]["volume"], serde_json::json!(524_288));
}

#[test]
fn notes_list_text_regions_and_nearest() {
    let maps = Maps::new();
    // R-28: a note in a group in a custom layer, 16 from a one-brush door,
    // 32 from a light, 48 from a world crate, 64 from a second light.
    let file = maps.write(
        "a.map",
        &map(&[
            worldspawn(&[plain([148.0, -8.0, -8.0], [164.0, 8.0, 8.0])]),
            entity(
                1,
                &[
                    ("classname", "func_group"),
                    ("_tb_type", "_tb_layer"),
                    ("_tb_name", "notes"),
                    ("_tb_id", "3"),
                ],
                &[],
            ),
            entity(
                2,
                &[
                    ("classname", "func_group"),
                    ("_tb_type", "_tb_group"),
                    ("_tb_name", "memo"),
                    ("_tb_id", "9"),
                    ("_tb_layer", "3"),
                ],
                &[],
            ),
            entity(
                3,
                &[
                    ("classname", "map_note"),
                    ("origin", "100 0 0"),
                    ("text", "widen this"),
                    ("_tb_group", "9"),
                ],
                &[],
            ),
            entity(
                4,
                &[("classname", "func_door")],
                &[plain([116.0, -8.0, -8.0], [132.0, 8.0, 8.0])],
            ),
            light(5, "100 32 0", &[]),
            light(6, "100 -64 0", &[]),
            entity(
                7,
                &[("classname", "map_region"), ("name", "hall")],
                &[plain([0.0, -100.0, -100.0], [200.0, 100.0, 100.0])],
            ),
        ]),
    );
    let notes = json(&run(&["notes", &file, "--json"]));
    let note = &notes["notes"][0];
    assert_eq!(note["text"], "widen this");
    assert_eq!(note["regions"], serde_json::json!(["region:hall"]));
    let nearest: Vec<&str> = note["nearest"]
        .as_array()
        .expect("nearest")
        .iter()
        .map(|near| near["descriptor"].as_str().expect("a descriptor"))
        .collect();
    assert_eq!(
        nearest,
        [
            "func_door[116,-8,-8..132,8,8]",
            "light@100,32,0",
            "brush[148,-8,-8..164,8,8]"
        ]
    );
}

#[test]
fn textures_count_faces_once_per_name() {
    let maps = Maps::new();
    let spaced = cuboid([0.0; 3], [8.0; 3], ["\"old wall\""; 6]);
    let file = maps.write(
        "a.map",
        &map(&[worldspawn(&[
            spaced,
            cuboid(
                [16.0; 3],
                [24.0; 3],
                [
                    "\"old wall\"",
                    "\"old wall\"",
                    "floor",
                    "floor",
                    "trim",
                    "trim",
                ],
            ),
        ])]),
    );
    let textures = json(&run(&["textures", &file, "--json"]));
    let rows: Vec<(String, u64)> = textures["textures"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            (
                row["texture"].as_str().expect("a name").to_string(),
                row["faces"].as_u64().expect("a count"),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("floor".to_string(), 2),
            ("old wall".to_string(), 8),
            ("trim".to_string(), 2)
        ]
    );
}

#[test]
fn pin_r23_fog_count_at_and_past_the_cap() {
    let cap = postretro_level_format::fog_volumes::MAX_FOG_VOLUMES;
    let fog = |count: usize| {
        let mut entities = vec![worldspawn(&[])];
        for index in 0..count {
            let class = ["fog_volume", "fog_lamp", "fog_tube"][index % 3];
            let at = index as f64 * 20.0;
            let brushes = if class == "fog_volume" {
                vec![plain([at; 3], [at + 8.0; 3])]
            } else {
                vec![]
            };
            entities.push(entity(
                index + 1,
                &[("classname", class), ("origin", "0 0 0")],
                &brushes,
            ));
        }
        map(&entities)
    };
    let maps = Maps::new();
    for (count, over) in [(cap, false), (cap + 1, true)] {
        let file = maps.write(&format!("fog{count}.map"), &fog(count));
        let stats = json(&run(&["stats", &file, "--json"]));
        assert_eq!(
            stats["files"][0]["fog_volumes"]["count"],
            serde_json::json!(count)
        );
        assert_eq!(
            stats["files"][0]["fog_volumes"]["over_cap"],
            serde_json::json!(over)
        );
    }
}

#[test]
fn directory_walk_orders_by_path_and_refuses_unreadable() {
    let maps = Maps::new();
    maps.write("b.map", &map(&[worldspawn(&[]), light(1, "0 0 0", &[])]));
    maps.write(
        "a/z.map",
        &map(&[
            worldspawn(&[]),
            light(1, "1 0 0", &[]),
            light(2, "2 0 0", &[]),
        ]),
    );
    maps.write("a.map", &map(&[worldspawn(&[]), light(1, "3 0 0", &[])]));
    let found = json(&run(&["find", &maps.root(), "class:light", "--json"]));
    let rows: Vec<(String, String)> = found["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|row| {
            let file = PathBuf::from(row["file"].as_str().expect("a file"));
            let relative = file
                .strip_prefix(maps.directory.path())
                .expect("under the root")
                .display()
                .to_string();
            (
                relative,
                row["descriptor"]
                    .as_str()
                    .expect("a descriptor")
                    .to_string(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("a/z.map".to_string(), "light@1,0,0".to_string()),
            ("a/z.map".to_string(), "light@2,0,0".to_string()),
            ("a.map".to_string(), "light@3,0,0".to_string()),
            ("b.map".to_string(), "light@0,0,0".to_string()),
        ]
    );
    let broken = maps.write("c.map", "{\n\"classname\" \"worldspawn\"\n");
    let refused = run(&["find", &maps.root(), "class:light", "--json"]);
    assert_eq!(refused.code, 2);
    let refused = json(&refused);
    assert_eq!(refused["file"], serde_json::json!(broken));
    assert!(refused.get("objects").is_none(), "no partial result");
}

#[test]
fn single_map_verbs_exit_two_on_directory() {
    let maps = Maps::new();
    maps.write("a.map", &three_lights());
    let refused = run(&["measure", &maps.root(), "light@0,0,0", "--json"]);
    assert_eq!(refused.code, 2);
    assert_eq!(json(&refused)["error"]["kind"], "input");
    let a = format!("{}/a.map", maps.root());
    let image = format!("{}/a.svg", maps.root());
    for args in [
        vec!["diff", &maps.root(), &a, "--json"],
        vec!["diff", &a, &maps.root(), "--json"],
        vec!["changes", &maps.root(), "--json"],
        vec![
            "render",
            &maps.root(),
            "--plan",
            "0",
            "-o",
            &image,
            "--json",
        ],
    ] {
        let refused = run(&args);
        assert_eq!(refused.code, 2, "{args:?}");
        assert_eq!(json(&refused)["error"]["kind"], "input", "{args:?}");
    }
    assert!(!std::path::Path::new(&image).exists());
}

#[test]
fn walk_skips_autosave_and_empty_directory_results() {
    let maps = Maps::new();
    maps.write("a.map", &three_lights());
    maps.write("autosave/a.1.map", "not a map");
    assert_eq!(run(&["find", &maps.root(), "class:light"]).code, 0);
    let empty = Maps::new();
    std::fs::create_dir_all(empty.directory.path().join("autosave")).expect("a folder");
    empty.write("autosave/x.map", "not a map");
    let none = run(&["find", &empty.root(), "--json"]);
    assert_eq!(none.code, 0);
    assert_eq!(json(&none)["objects"], serde_json::json!([]));
    assert_eq!(run(&["show", &empty.root(), "worldspawn"]).code, 1);
}

#[test]
fn pin_r5_one_label_in_two_maps_of_a_walk() {
    let maps = Maps::new();
    let lamp = map(&[worldspawn(&[]), light(1, "0 0 0", &[("label", "lamp")])]);
    let a = maps.write("a.map", &lamp);
    maps.write("b.map", &lamp);
    let shown = run(&["show", &maps.root(), "label:lamp"]);
    assert_eq!(shown.code, 1);
    assert!(
        shown.stderr.contains("a.map: label:lamp") && shown.stderr.contains("b.map: label:lamp")
    );
    let found = json(&run(&["find", &maps.root(), "label:lamp", "--json"]));
    assert_eq!(found["objects"].as_array().map(Vec::len), Some(2));
    assert_eq!(run(&["show", &a, "label:lamp"]).code, 0);
}

#[cfg(unix)]
#[test]
fn pin_r6_walk_meets_a_link_to_its_own_parent() {
    let maps = Maps::new();
    maps.write("a.map", &three_lights());
    std::os::unix::fs::symlink(maps.directory.path(), maps.directory.path().join("loop"))
        .expect("a link");
    let found = json(&run(&["find", &maps.root(), "worldspawn", "--json"]));
    assert_eq!(found["objects"].as_array().map(Vec::len), Some(1));
}

#[test]
fn ls_and_show_warn_of_container_drops_and_shared_ids() {
    let group = |n: usize, id: &str, name: &str| {
        entity(
            n,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", name),
                ("_tb_id", id),
            ],
            &[plain([n as f64 * 20.0; 3], [n as f64 * 20.0 + 8.0; 3])],
        )
    };
    let maps = Maps::new();
    let file = maps.write(
        "a.map",
        &map(&[
            worldspawn(&[]),
            group(1, "5", "crate"),
            group(2, "5", "lamp"),
            light(3, "4 4 4", &[("_tb_group", "5")]),
        ]),
    );
    let listed = json(&run(&["ls", &file, "--json"]));
    let warnings = listed["files"][0]["warnings"]
        .as_array()
        .expect("warnings")
        .clone();
    assert_eq!(warnings.len(), 2);
    assert!(
        warnings[0]
            .as_str()
            .expect("text")
            .contains("TrenchBroom drops it")
    );
    assert!(
        warnings[1]
            .as_str()
            .expect("text")
            .contains("the compiler attaches no member")
    );
    let shown = json(&run(&["show", &file, "group#5", "--json"]));
    assert_eq!(
        shown["objects"][0]["warnings"].as_array().map(Vec::len),
        Some(2)
    );
}

#[test]
fn ls_flags_unnamed_regions_and_reports_locks() {
    let maps = Maps::new();
    let region = |n: usize, keys: &[(&str, &str)], at: f64| {
        let mut all = vec![("classname", "map_region")];
        all.extend_from_slice(keys);
        entity(n, &all, &[plain([at; 3], [at + 64.0; 3])])
    };
    let file = maps.write(
        "a.map",
        &map(&[
            worldspawn(&[]),
            region(1, &[("name", "hall"), ("locked", "1")], 0.0),
            region(2, &[("name", "")], 100.0),
            region(3, &[], 200.0),
        ]),
    );
    let regions = json(&run(&["ls", &file, "--json"]))["files"][0]["regions"].clone();
    assert_eq!(regions[0]["descriptor"], "region:hall");
    assert_eq!(regions[0]["locked"], true);
    assert_eq!(regions[1]["unnamed"], true);
    assert_eq!(
        regions[1]["descriptor"],
        "map_region[100,100,100..164,164,164]"
    );
    assert_eq!(regions[2]["unnamed"], true);
    assert_eq!(regions[2]["locked"], false);
    let shown = json(&run(&["show", &file, "region:hall", "--json"]));
    assert_eq!(shown["objects"][0]["locked"], true);
    let open = json(&run(&[
        "show",
        &file,
        "map_region[200,200,200..264,264,264]",
        "--json",
    ]));
    assert_eq!(open["objects"][0]["locked"], false);
}

#[test]
fn find_exit_statuses_for_suggestions_malformed_terms_and_ambiguous_steps() {
    let maps = Maps::new();
    let file = maps.write("a.map", &three_lights());
    let suggested = run(&["find", &file, "class:ligth"]);
    assert_eq!((suggested.code, suggested.stdout.as_str()), (0, ""));
    assert!(
        suggested.stderr.contains("did you mean `light`"),
        "{}",
        suggested.stderr
    );
    let group = |n: usize, id: &str, name: &str, parent: Option<&str>| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", name),
            ("_tb_id", id),
        ];
        if let Some(parent) = parent {
            keys.push(("_tb_group", parent));
        }
        entity(
            n,
            &keys,
            &[plain([n as f64 * 20.0; 3], [n as f64 * 20.0 + 8.0; 3])],
        )
    };
    let nested = maps.write(
        "b.map",
        &map(&[
            worldspawn(&[]),
            group(1, "212", "room", None),
            group(2, "213", "fixture", Some("212")),
            group(3, "214", "fixture", Some("212")),
            group(4, "215", "x~2", Some("212")),
        ]),
    );
    for verb in ["find", "show"] {
        let ambiguous = run(&[verb, &nested, "group#212/fixture"]);
        assert_eq!(ambiguous.code, 1, "{verb}");
        assert!(ambiguous.stderr.contains("group#213") && ambiguous.stderr.contains("group#214"));
    }
    assert_eq!(run(&["find", &nested, "group#212/x~2"]).code, 2);
}

/// The fixture every golden file reads, and the cases each verb pins.
const GOLDEN_MAP: &str = "tests/fixtures/map/golden.map";

fn golden_cases() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        ("ls", vec!["ls", GOLDEN_MAP]),
        ("find", vec!["find", GOLDEN_MAP, "class:light"]),
        ("find-suggests", vec!["find", GOLDEN_MAP, "class:ligth"]),
        ("find-malformed", vec!["find", GOLDEN_MAP, "kind:wall"]),
        (
            "show-entity",
            vec!["show", GOLDEN_MAP, "label:east_door_lamp"],
        ),
        (
            "show-brush",
            vec!["show", GOLDEN_MAP, "brush[200,200,0..232,232,32]"],
        ),
        (
            "show-face",
            vec!["show", GOLDEN_MAP, "brush[200,200,0..232,232,32]:+z"],
        ),
        ("show-group", vec!["show", GOLDEN_MAP, "group#9"]),
        ("show-layer", vec!["show", GOLDEN_MAP, "layer#3"]),
        ("show-worldspawn", vec!["show", GOLDEN_MAP, "worldspawn"]),
        ("show-region", vec!["show", GOLDEN_MAP, "region:hall"]),
        ("show-ambiguous", vec!["show", GOLDEN_MAP, "class:light"]),
        ("get", vec!["get", GOLDEN_MAP, "light@128,64,96", "_color"]),
        (
            "get-all",
            vec!["get", GOLDEN_MAP, "class:light", "_color", "--all"],
        ),
        ("textures", vec!["textures", GOLDEN_MAP]),
        ("stats", vec!["stats", GOLDEN_MAP]),
        (
            "measure",
            vec![
                "measure",
                GOLDEN_MAP,
                "region:hall",
                "--",
                "label:east_door_lamp",
            ],
        ),
        ("notes", vec!["notes", GOLDEN_MAP]),
        ("refs", vec!["refs", GOLDEN_MAP, "door_east"]),
        (
            "diff",
            vec!["diff", GOLDEN_MAP, "tests/fixtures/map/golden-edited.map"],
        ),
    ]
}

#[test]
fn json_goldens_per_verb() {
    let root = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("cargo sets CARGO_MANIFEST_DIR for its test runs"),
    );
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    for (name, mut args) in golden_cases() {
        args.push("--json");
        let output = run(&args);
        json(&output);
        let path = root
            .join("tests/fixtures/map/golden")
            .join(format!("{name}.json"));
        if update {
            std::fs::write(&path, &output.stdout).expect("a golden writes");
            continue;
        }
        let expected = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("{}: missing; run with UPDATE_GOLDEN=1", path.display()));
        assert_eq!(
            output.stdout, expected,
            "{name} drifted from its golden file"
        );
    }
}
