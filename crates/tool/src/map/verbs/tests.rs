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

/// Research pin R-12 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn measure_reports_distance_gap_and_summed_volume() {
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
    // Research pin R-28: a note in a group in a custom layer, 16 from a one-brush door,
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

/// Research pin R-23 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn stats_flags_a_fog_count_only_past_the_cap() {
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
            // Components joined by `/`: the host string uses `\` on Windows.
            let relative = file
                .strip_prefix(maps.directory.path())
                .expect("under the root")
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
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

/// Research pin R-5 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn show_over_a_directory_refuses_a_label_in_two_maps() {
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

/// Research pin R-6 (context/plans/done/E26--map-cli-read-surface/research.md).
#[cfg(unix)]
#[test]
fn directory_walk_skips_a_link_to_its_own_parent() {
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

/// Classnames the grammar cannot parse, and a brush entity of class `group`
/// tied by bounds with a group that prints `group[…]`.
fn hostile_classnames() -> String {
    let point = |n: usize, class: Option<&str>, x: f64| {
        let origin = format!("{x} 0 0");
        let mut keys = vec![("origin", origin.as_str())];
        keys.extend(class.map(|class| ("classname", class)));
        entity(n, &keys, &[])
    };
    let instance = |n: usize, id: &str| {
        entity(
            n,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "inst"),
                ("_tb_id", id),
                ("_tb_linked_group_id", "link"),
            ],
            &[],
        )
    };
    let child = |n: usize, id: &str, parent: &str, at: f64| {
        entity(
            n,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "a:b"),
                ("_tb_id", id),
                ("_tb_group", parent),
            ],
            &[plain([at; 3], [at + 8.0; 3])],
        )
    };
    map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        point(1, Some("info:thing"), 100.0),
        point(2, Some("a/b"), 110.0),
        point(3, Some("a(b)"), 120.0),
        point(4, Some("layer#3"), 130.0),
        point(5, Some(""), 140.0),
        point(6, None, 150.0),
        entity(
            7,
            &[("classname", "group")],
            &[plain([200.0; 3], [208.0; 3])],
        ),
        instance(8, "10"),
        child(9, "11", "10", 200.0),
        instance(10, "12"),
        child(11, "13", "12", 300.0),
        // A label whose `label:` form spells another entity's geometric
        // form falls through to its own geometric form.
        light(12, "8 8 8", &[("label", "foo@0,0,0")]),
        entity(13, &[("classname", "label:foo"), ("origin", "0 0 0")], &[]),
        // A chain: 14 falls through, and its geometric form then spells
        // 16's label, which falls through on the next round.
        entity(
            14,
            &[
                ("classname", "label:baz"),
                ("origin", "0 0 16"),
                ("label", "qux@0,0,32"),
            ],
            &[],
        ),
        entity(15, &[("classname", "label:qux"), ("origin", "0 0 32")], &[]),
        light(16, "8 8 24", &[("label", "baz@0,0,16")]),
        // A region two entities form has no other form: it ties with the
        // entity whose geometric form spells its descriptor.
        region_part(17, "r@0,0,48", -64.0),
        region_part(18, "r@0,0,48", -128.0),
        entity(19, &[("classname", "region:r"), ("origin", "0 0 48")], &[]),
        // A region whose name ends in `~N` spells a tied entity form: it
        // joins the tie of the shape before the suffix.
        region_part(20, "x@0,0,64~2", -192.0),
        region_part(21, "x@0,0,64~2", -256.0),
        entity(22, &[("classname", "region:x"), ("origin", "0 0 64")], &[]),
        entity(23, &[("classname", "region:x"), ("origin", "0 0 64")], &[]),
    ])
}

fn region_part(number: usize, name: &str, at: f64) -> String {
    entity(
        number,
        &[("classname", "map_region"), ("name", name)],
        &[plain([at; 3], [at + 32.0; 3])],
    )
}

#[test]
fn printed_descriptors_show_selects_exactly_that_object() {
    let maps = Maps::new();
    let file = maps.write("a.map", &hostile_classnames());
    let descriptors = |words: &[&str]| -> Vec<String> {
        let mut args = vec!["find", file.as_str()];
        args.extend_from_slice(words);
        args.push("--json");
        let found = json(&run(&args));
        found["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .map(|object| {
                object["descriptor"]
                    .as_str()
                    .expect("a descriptor")
                    .to_string()
            })
            .collect()
    };
    let mut every = descriptors(&[]);
    for printed in [
        "info:thing@100,0,0",
        "a/b@110,0,0",
        "a(b)@120,0,0",
        "layer#3@130,0,0",
        "@140,0,0",
        "@150,0,0",
        "group[200,200,200..208,208,208]~1",
        "group[200,200,200..208,208,208]~3",
        "light@8,8,8",
        "label:foo@0,0,0",
        "label:baz@0,0,16",
        "label:qux@0,0,32",
        "light@8,8,24",
        "region:r@0,0,48~1",
        "region:x@0,0,64~1",
        "region:x@0,0,64~2",
    ] {
        assert!(every.iter().any(|d| d == printed), "{printed}: {every:?}");
    }
    every.extend(descriptors(&["kind:face"]));
    // `find` lists no region several entities form; `show` reaches it.
    every.push("region:r@0,0,48~2".to_string());
    every.push("region:x@0,0,64~3".to_string());
    let mut unique = every.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), every.len(), "a descriptor printed twice");
    for descriptor in &every {
        let shown = run(&["show", &file, descriptor, "--json"]);
        assert_eq!(shown.code, 0, "{descriptor}: {shown:?}");
        let objects = json(&shown)["objects"].clone();
        assert_eq!(objects.as_array().map(Vec::len), Some(1), "{descriptor}");
        assert_eq!(objects[0]["descriptor"], descriptor.as_str());
    }
    // A tie typed in another spelling counts groups and entities together.
    let group = json(&run(&[
        "show",
        &file,
        "group[200.0,200,200..208,208,208]~3",
        "--json",
    ]));
    assert_eq!(group["objects"][0]["kind"], "group");
}

#[test]
fn measure_ambiguous_operand_refusal_omits_all() {
    let maps = Maps::new();
    let file = maps.write("a.map", &three_lights());
    let measured = run(&["measure", &file, "class:light"]);
    assert_eq!(measured.code, 1);
    assert!(measured.stderr.contains("name one"), "{}", measured.stderr);
    assert!(!measured.stderr.contains("--all"), "{}", measured.stderr);
    let shown = run(&["show", &file, "class:light"]);
    assert!(shown.stderr.contains("pass --all"), "{}", shown.stderr);
}

#[test]
fn ambiguous_in_find_refusal_names_regions() {
    let maps = Maps::new();
    let region = |n: usize| {
        entity(
            n,
            &[("classname", "map_region")],
            &[plain([0.0; 3], [64.0; 3])],
        )
    };
    let file = maps.write(
        "a.map",
        &map(&[
            worldspawn(&[]),
            region(1),
            region(2),
            light(3, "32 32 32", &[]),
        ]),
    );
    let refused = run(&["find", &file, "in:map_region[0,0,0..64,64,64]"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.stderr.contains("several regions"),
        "{}",
        refused.stderr
    );
    assert!(!refused.stderr.contains("groups"), "{}", refused.stderr);
    assert!(
        refused.stderr.contains("map_region[0,0,0..64,64,64]~1")
            && refused.stderr.contains("map_region[0,0,0..64,64,64]~2"),
        "{}",
        refused.stderr
    );
    let one = json(&run(&[
        "find",
        &file,
        "in:map_region[0,0,0..64,64,64]~2",
        "class:light",
        "--json",
    ]));
    assert_eq!(one["objects"][0]["descriptor"], "light@32,32,32");
}

#[test]
fn textures_unknown_texture_prints_suggestions() {
    let maps = Maps::new();
    let file = maps.write(
        "a.map",
        &map(&[worldspawn(&[cuboid(
            [0.0; 3],
            [8.0; 3],
            ["concrete/wall"; 6],
        )])]),
    );
    let text = run(&["textures", &file, "texture:concrete/wal"]);
    assert_eq!((text.code, text.stdout.as_str()), (0, ""));
    assert!(
        text.stderr.contains("did you mean `concrete/wall`"),
        "{}",
        text.stderr
    );
    let suggested = json(&run(&["textures", &file, "texture:concrete/wal", "--json"]));
    assert_eq!(suggested["textures"], serde_json::json!([]));
    assert!(
        suggested["suggestions"][0]
            .as_str()
            .is_some_and(|line| line.contains("concrete/wall"))
    );
}

#[test]
fn wildcard_label_names_the_glob_form() {
    let maps = Maps::new();
    let file = maps.write(
        "a.map",
        &map(&[
            worldspawn(&[]),
            entity(
                1,
                &[
                    ("classname", "func_group"),
                    ("_tb_type", "_tb_group"),
                    ("_tb_name", "hall"),
                    ("_tb_id", "212"),
                ],
                &[plain([0.0; 3], [8.0; 3])],
            ),
            light(2, "0 0 0", &[("label", "hall_1"), ("_tb_group", "212")]),
            light(3, "8 0 0", &[("label", "hall_2")]),
            light(4, "16 0 0", &[("label", "attic")]),
        ]),
    );
    let names = "so select 'key:label=hall_*'";
    for verb in ["find", "textures"] {
        let text = run(&[verb, &file, "label:hall_*"]);
        assert_eq!((text.code, text.stdout.as_str()), (0, ""), "{verb}");
        assert!(text.stderr.contains(names), "{verb}: {}", text.stderr);
        let listed = run(&[verb, &file, "label:hall_*", "--json"]);
        assert_eq!(listed.code, 0, "{verb}");
        let listed = json(&listed);
        let suggestions = listed["suggestions"].as_array().expect("suggestions");
        assert_eq!(suggestions.len(), 1, "{verb}: {listed}");
        assert!(
            suggestions[0]
                .as_str()
                .is_some_and(|line| line.contains(names)),
            "{verb}: {listed}"
        );
    }
    for verb in [
        vec!["show", &file, "label:hall_*"],
        vec!["get", &file, "label:hall_*", "light"],
        vec!["measure", &file, "label:hall_*"],
    ] {
        let refused = run(&verb);
        assert_eq!(refused.code, 1, "{verb:?}");
        assert!(refused.stderr.contains(names), "{}", refused.stderr);
    }

    // The term named, and the same inside a group scope, selects the labels.
    let descriptors = |term: &str| -> Vec<String> {
        run(&["find", &file, term])
            .stdout
            .lines()
            .map(str::to_string)
            .collect()
    };
    assert_eq!(
        descriptors("key:label=hall_*"),
        ["label:hall_1", "label:hall_2"]
    );
    let scoped = run(&["find", &file, "group#212/label:hall_*"]);
    assert_eq!((scoped.code, scoped.stdout.as_str()), (0, ""));
    assert!(
        scoped.stderr.contains("'group#212/key:label=hall_*'"),
        "{}",
        scoped.stderr
    );
    assert_eq!(descriptors("group#212/key:label=hall_*"), ["label:hall_1"]);
}

/// Over a directory the glob form is named only when no map holds the label
/// as typed.
#[test]
fn wildcard_label_held_in_any_map_of_a_directory_names_no_glob() {
    let maps = Maps::new();
    let lamp = |label: &str| map(&[worldspawn(&[]), light(1, "0 0 0", &[("label", label)])]);
    maps.write("a.map", &lamp("lamp_red"));
    maps.write("b.map", &lamp("lamp_blue"));
    let none = run(&["find", &maps.root(), "label:lamp*"]);
    assert_eq!((none.code, none.stdout.as_str()), (0, ""));
    assert_eq!(
        none.stderr.matches("key:label=lamp*").count(),
        1,
        "{}",
        none.stderr
    );

    maps.write("c.map", &lamp("lamp*"));
    let held = run(&["find", &maps.root(), "label:lamp*"]);
    assert_eq!((held.code, held.stderr.as_str()), (0, ""));
    assert_eq!(held.stdout.lines().count(), 1, "{}", held.stdout);
    assert!(
        held.stdout.contains("c.map: 'label:lamp*'"),
        "{}",
        held.stdout
    );
}

#[test]
fn get_missing_key_quotes_descriptor_as_one_shell_word() {
    let maps = Maps::new();
    let file = maps.write(
        "a.map",
        &map(&[
            worldspawn(&[]),
            light(1, "0 0 0", &[("label", "lamp one"), ("_color", "1 1 1")]),
            light(2, "8 0 0", &[("label", "lamp two")]),
        ]),
    );
    let one = run(&["get", &file, "label:lamp two", "_color"]);
    assert_eq!(one.code, 1);
    assert!(
        one.stderr.contains("'label:lamp two' has no key `_color`"),
        "{}",
        one.stderr
    );
    let all = run(&["get", &file, "class:light", "_color", "--all"]);
    assert_eq!(all.code, 1);
    assert!(
        all.stderr.contains("'label:lamp two' has no key `_color`"),
        "{}",
        all.stderr
    );
}

/// The fixture every golden file reads, and the cases each verb pins.
/// `changes` needs a repository; its golden is pinned in `changes_tests`.
pub(super) const GOLDEN_MAP: &str = "tests/fixtures/map/golden.map";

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

/// Compare `stdout` with the golden file `<name>.json`, or write it under
/// `UPDATE_GOLDEN`.
pub(super) fn assert_golden(name: &str, stdout: &str) {
    let path = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("cargo sets CARGO_MANIFEST_DIR for its test runs"),
    )
    .join("tests/fixtures/map/golden")
    .join(format!("{name}.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, stdout).expect("a golden writes");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{}: missing; run with UPDATE_GOLDEN=1", path.display()));
    assert_eq!(stdout, expected, "{name} drifted from its golden file");
}

#[test]
fn json_goldens_per_verb() {
    for (name, mut args) in golden_cases() {
        args.push("--json");
        let output = run(&args);
        json(&output);
        assert_golden(name, &output.stdout);
    }
}

#[test]
fn read_verbs_take_several_descriptors_and_name_the_one_that_finds_nothing() {
    let maps = Maps::new();
    let file = maps.write("a.map", &three_lights());
    let (red, green, bare) = ("light@0,0,0", "light@8,0,0", "light@16,0,0");
    let shown = json(&run(&["show", &file, red, green, "--json"]));
    assert_eq!(shown["objects"].as_array().map(Vec::len), Some(2));
    // Each value keeps its object's name, though no --all was typed.
    let got = run(&["get", &file, green, red, "_color"]);
    assert_eq!(got.code, 0, "{got:?}");
    assert_eq!(got.stdout, format!("{red}: 255 0 0\n{green}: 0 255 0\n"));
    let got = run(&["get", &file, red, bare, "_color"]);
    assert_eq!(got.code, 1, "{got:?}");
    assert!(got.stderr.contains(bare), "{got:?}");
    // `measure` takes one object a side, however they are named.
    assert_eq!(run(&["measure", &file, red, green]).code, 1);

    let typo = "light@8,0,1";
    let image = format!("{}/a.svg", maps.root());
    for args in [
        &["show", &file, red, typo][..],
        &["render", &file, red, typo, "--plan", "0", "-o", &image],
    ] {
        let refused = run(args);
        assert_eq!(refused.code, 1, "{refused:?}");
        let says = format!("nothing matches `{typo}`");
        assert!(refused.stderr.contains(&says), "{refused:?}");
    }
    // `find` and `textures` refuse nothing, and say why they are empty.
    let found = json(&run(&["find", &file, red, typo, "--json"]));
    assert_eq!(found["objects"], serde_json::json!([]));
    let said = found["suggestions"][0].as_str().expect("a suggestion");
    assert!(said.contains(&format!("`{typo}`")), "{said}");
    let textures = run(&["textures", &file, "brush[0,0,0..64,64,64]", typo]);
    assert_eq!(textures.stdout, "");
    assert!(textures.stderr.contains(typo), "{textures:?}");
}

#[test]
fn descriptors_over_a_directory_each_look_in_every_map() {
    let maps = Maps::new();
    let lit = |at: &str, name: &str| {
        let keys = [
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", name),
            ("_tb_id", "1"),
        ];
        map(&[
            worldspawn(&[]),
            light(1, at, &[("_tb_group", "1")]),
            entity(2, &keys, &[]),
        ])
    };
    maps.write("a.map", &lit("0 0 0", "lamp"));
    maps.write("b.map", &lit("8 0 0", "shelf"));
    let root = maps.root();
    // Each map lacks one of the two; neither is mistyped.
    let shown = run(&["show", &root, "light@0,0,0", "light@8,0,0", "--json"]);
    assert_eq!(shown.code, 0, "{shown:?}");
    assert_eq!(json(&shown)["objects"].as_array().map(Vec::len), Some(2));
    // A descriptor each map prints names two objects.
    assert_eq!(run(&["show", &root, "group#1"]).code, 1);
    // The way out is said though one map has no such group at all.
    let refused = run(&["show", &root, "group:lamp", "class:light"]);
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains("members:lamp"), "{refused:?}");
}
