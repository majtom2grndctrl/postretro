//! What an edit verb's selection takes: containers or what they hold,
//! several descriptors at once, and faces by their direction.
//!
//! See: context/lib/testing_guide.md

use super::tests::{Bench, assert_refused_unchanged, changed_lines, json, light};
use crate::map::output::Output;
use crate::map::test_maps::{cuboid, entity, map, plain, planes_brush, worldspawn};

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn container(number: usize, kind: &str, name: &str, id: &str, keys: &[(&str, &str)]) -> String {
    let mut all = vec![
        ("classname", "func_group"),
        ("_tb_type", kind),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    all.extend_from_slice(keys);
    entity(number, &all, &[])
}

/// The old and new descriptors under `list`, as the report's `key` gives.
fn listed(output: &Output, list: &str, key: &str) -> Vec<String> {
    json(output)[list]
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| entry[key].as_str().expect("a descriptor").to_string())
        .collect()
}

/// Layer `props` holds group `lamp`, which holds a light.
fn lamp() -> String {
    map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        container(1, "_tb_layer", "props", "3", &[]),
        container(2, "_tb_group", "lamp", "4", &[("_tb_layer", "3")]),
        light(3, "0 0 128", &[("light", "100"), ("_tb_group", "4")]),
    ])
}

#[test]
fn an_edit_takes_the_group_by_name_and_its_members_by_members() {
    let before = lamp();
    let bench = Bench::new(&before);
    let cloned = bench.run("clone", &["group:lamp", "--by", "0,128,0", "--json"]);
    ok(&cloned);
    assert_eq!(json(&cloned)["added"][0]["source"], "group#4", "{cloned:?}");

    let bench = Bench::new(&before);
    let refused = bench.run("set", &["group:lamp", "class:light", "light=200"]);
    let says = ["nothing matches `group:lamp class:light`", "members:lamp"];
    assert_refused_unchanged(&bench, &before, &refused, &says);
    ok(&bench.run("set", &["members:lamp", "class:light", "light=200"]));
    let line = |light: &str| format!("\"light\" \"{light}\"");
    assert_eq!(
        changed_lines(&before, &bench.text()),
        [(line("100"), line("200"))]
    );
}

#[test]
fn into_takes_a_group_or_a_layer_by_name() {
    let bench = Bench::new(&lamp());
    let add = |into: &str| {
        bench.run(
            "add",
            &[
                "light",
                "--origin",
                "8,8,96",
                "_falloff_range=64",
                "--into",
                into,
                "--json",
            ],
        )
    };
    ok(&add("group:lamp"));
    ok(&add("layer:props"));
    let after = bench.text();
    assert_eq!(after.matches("\"_tb_group\" \"4\"").count(), 2, "{after}");
    assert_eq!(after.matches("\"_tb_layer\" \"3\"").count(), 2, "{after}");
}

#[test]
fn descriptors_that_each_name_one_object_need_no_all() {
    let (first, second) = ("brush[0,0,0..64,64,64]", "brush[128,0,0..192,64,64]");
    let before = map(&[
        worldspawn(&[
            plain([0.0; 3], [64.0; 3]),
            cuboid([128.0, 0.0, 0.0], [192.0, 64.0, 64.0], ["floor"; 6]),
            plain([256.0, 0.0, 0.0], [320.0, 64.0, 64.0]),
        ]),
        light(1, "0 0 128", &[("label", "lamp")]),
        light(2, "64 0 128", &[("label", "lamp")]),
    ]);
    let removed = |rest: &[&str]| {
        let bench = Bench::new(&before);
        let output = bench.run("remove", &[rest, &["--json"]].concat());
        ok(&output);
        listed(&output, "removed", "old")
    };
    assert_eq!(removed(&[second, first]), [first, second]);
    assert_eq!(removed(&[first, second, "texture:floor"]), [second]);
    assert_eq!(removed(&[first, first]), [first]);

    let bench = Bench::new(&before);
    let refused = |rest: &[&str], says: &[&str]| {
        let output = bench.run("remove", rest);
        assert_refused_unchanged(&bench, &before, &output, says);
        output
    };
    // The mistyped descriptor is named alone, with or without --all.
    let typo = "brush[128,0,0..192,64,65]";
    for rest in [&[first, typo][..], &[first, typo, "--all"]] {
        let output = refused(rest, &[&format!("nothing matches `{typo}`")]);
        assert!(!output.stderr.contains(first), "{output:?}");
    }
    refused(
        &[first, "label:lmp"],
        &["nothing matches `label:lmp`", "did you mean `lamp`?"],
    );
    // One that names several still needs the flag, beside others too.
    refused(&["label:lamp"], &["matches 2 objects", "--all"]);
    refused(&[first, "label:lamp"], &["matches 3 objects", "--all"]);
    assert_eq!(removed(&[first, "label:lamp", "--all"]).len(), 3);
    // Filters name nothing one by one.
    refused(&["class:light"], &["matches 2 objects", "--all"]);
}

#[test]
fn a_push_by_region_and_normal_moves_only_the_faces_that_way() {
    let slope = planes_brush(
        &[
            ([-1.0, 0.0, 0.0], [128.0, 0.0, 0.0]),
            ([0.0, -1.0, 0.0], [0.0; 3]),
            ([0.0, 1.0, 0.0], [0.0, 64.0, 0.0]),
            ([0.0, 0.0, -1.0], [0.0; 3]),
            ([1.0, 0.0, 1.0], [192.0, 0.0, 0.0]),
        ],
        "wall",
    );
    let bench = Bench::new(&map(&[
        worldspawn(&[
            plain([0.0; 3], [64.0; 3]),
            slope,
            plain([1024.0; 3], [1088.0; 3]),
        ]),
        entity(
            1,
            &[("classname", "map_region"), ("name", "hall")],
            &[plain([-8.0; 3], [256.0; 3])],
        ),
    ]));
    let output = bench.run("push", &["in:hall", "normal:+z", "16", "--all", "--json"]);
    ok(&output);
    assert_eq!(
        listed(&output, "changed", "new"),
        ["brush[0,0,0..64,64,80]"]
    );
}
