//! `group`, as a caller sees it: the text it writes, what goes along, and
//! where the group stands. The expected maps are written out in the key and
//! entity order of TrenchBroom 2026.2's `NodeSerializer` and `NodeWriter`.
//!
//! See: context/lib/testing_guide.md

use super::super::tests::{Bench, json};
use super::samples::{
    assert_notes, crate_at, door, group, lamp, layer, link_of, misused, named, notes, ok, refuses,
};
use crate::map::test_maps::{map, parse, worldspawn};

/// Three crates and a lamp in the default layer, group `bench` with a stool
/// lamp, and layer `props` with a crate and the door.
fn hall() -> String {
    map(&[
        worldspawn(&[
            crate_at(0.0, 0.0),
            crate_at(128.0, 0.0),
            crate_at(256.0, 0.0),
        ]),
        lamp(1, "bulb", "136 8 96", &[]),
        group(
            2,
            ["bench", "1", "bench-link"],
            &[],
            &[crate_at(0.0, 128.0)],
        ),
        lamp(3, "stool", "8 136 96", &[("_tb_group", "1")]),
        layer(4, ["props", "2", "0"], &[crate_at(0.0, 256.0)]),
        door(5, &[("_tb_layer", "2")]),
    ])
}

/// Whether `id` has the form TrenchBroom gives a link id, a version 4 UUID.
fn is_uuid(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
        && id.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
        && parts[2].starts_with('4')
        && parts[3].starts_with(['8', '9', 'a', 'b'])
}

#[test]
fn container_verbs_write_trenchbrooms_keys_in_order() {
    // `bench`'s stool, edited by hand, is unrelated: it keeps its bytes.
    let by_hand = |text: String| text.replace("\"label\" \"stool\"", "\"label\"   \"stool\"");
    let bench = Bench::new(&by_hand(hall()));
    ok(&bench.run("layer", &["--name", "lighting"]));
    ok(&bench.run(
        "group",
        &[
            "brush[128,0,0..192,64,64]",
            "label:bulb",
            "--name",
            "wall_lamp",
        ],
    ));
    let link = link_of(&bench.text(), "wall_lamp");
    assert!(is_uuid(&link), "{link}");
    let (crates, bench_group, stool) = (
        worldspawn(&[crate_at(0.0, 0.0), crate_at(256.0, 0.0)]),
        group(
            1,
            ["bench", "1", "bench-link"],
            &[],
            &[crate_at(0.0, 128.0)],
        ),
        lamp(2, "stool", "8 136 96", &[("_tb_group", "1")]),
    );
    let props = |number| {
        [
            layer(number, ["props", "2", "0"], &[crate_at(0.0, 256.0)]),
            door(number + 1, &[("_tb_layer", "2")]),
        ]
        .concat()
    };
    assert_eq!(
        bench.text(),
        by_hand(map(&[
            crates.clone(),
            bench_group.clone(),
            stool.clone(),
            group(3, ["wall_lamp", "4", &link], &[], &[crate_at(128.0, 0.0)]),
            lamp(4, "bulb", "136 8 96", &[("_tb_group", "4")]),
            props(5),
            layer(7, ["lighting", "3", "1"], &[]),
        ]))
    );

    ok(&bench.run("put", &["group:wall_lamp", "--into", "layer:lighting"]));
    let put = by_hand(map(&[
        crates.clone(),
        bench_group.clone(),
        stool.clone(),
        props(3),
        layer(5, ["lighting", "3", "1"], &[]),
        group(
            6,
            ["wall_lamp", "4", &link],
            &[("_tb_layer", "3")],
            &[crate_at(128.0, 0.0)],
        ),
        lamp(7, "bulb", "136 8 96", &[("_tb_group", "4")]),
    ]));
    assert_eq!(bench.text(), put);

    ok(&bench.run("ungroup", &["group:wall_lamp"]));
    assert_eq!(
        bench.text(),
        by_hand(map(&[
            crates,
            bench_group,
            stool,
            props(3),
            layer(5, ["lighting", "3", "1"], &[crate_at(128.0, 0.0)]),
            lamp(6, "bulb", "136 8 96", &[("_tb_layer", "3")]),
        ]))
    );
}

/// TrenchBroom writes the container's key before the protected ones, and a
/// moved group's after its transformation.
#[test]
fn the_containers_key_goes_where_trenchbroom_writes_it() {
    let place = ("_tb_transformation", "1 0 0 64 0 1 0 0 0 0 1 0 0 0 0 1");
    let protected = ("_tb_protected_properties", "light");
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        lamp(1, "bulb", "8 8 96", &[protected]),
        group(2, ["kit", "1", "kit-link"], &[place], &[crate_at(0.0, 0.0)]),
    ]));
    let args = ["label:bulb", "group#1", "--name", "set"];
    ok(&bench.run("group", &args));
    let link = link_of(&bench.text(), "set");
    assert_eq!(
        bench.text(),
        map(&[
            worldspawn(&[]),
            group(1, ["set", "2", &link], &[], &[]),
            lamp(2, "bulb", "8 8 96", &[("_tb_group", "2"), protected]),
            group(
                3,
                ["kit", "1", "kit-link"],
                &[place, ("_tb_group", "2")],
                &[crate_at(0.0, 0.0)]
            ),
        ])
    );
}

#[test]
fn an_empty_group_fills_through_into() {
    let bench = Bench::new(&hall());
    let output = bench.run("group", &["--name", "sconce", "--json"]);
    ok(&output);
    assert_eq!(json(&output)["added"][0]["new"], "group#3");
    let link = link_of(&bench.text(), "sconce");
    // Last in the default layer, before the layers.
    let empty = group(4, ["sconce", "3", &link], &[], &[]);
    assert!(bench.text().contains(&empty), "{}", bench.text());

    ok(&bench.run_brush(
        "box",
        &[
            "600,0,0..632,32,32",
            "--texture",
            "trim",
            "--into",
            "group:sconce",
        ],
    ));
    let light = [
        "light",
        "--origin",
        "616,16,48",
        "_falloff_range=128",
        "label=flame",
        "--into",
        "group:sconce",
    ];
    ok(&bench.run("add", &light));
    let text = bench.text();
    let document = parse(&text);
    assert_eq!(named(&document, "sconce").brushes.len(), 1, "{text}");
    let flames = |text: &str| -> Vec<(Option<String>, Option<String>)> {
        parse(text)
            .entities
            .iter()
            .filter(|entity| entity.property("label") == Some("flame"))
            .map(|entity| {
                let value = |key: &str| entity.property(key).map(str::to_string);
                (value("origin"), value("_tb_group"))
            })
            .collect()
    };
    let flame = |origin: &str, id: &str| (Some(origin.to_string()), Some(id.to_string()));
    assert_eq!(flames(&text), [flame("616 16 48", "3")]);

    ok(&bench.run("clone", &["group:sconce", "--by", "0,128,0"]));
    let text = bench.text();
    assert_eq!(
        flames(&text),
        [flame("616 16 48", "3"), flame("616 144 48", "4")]
    );
    let found = bench.run("find", &["brush[600,128,0..632,160,32]"]);
    assert_eq!(found.code, 0, "{found:?}");
    assert!(found.stdout.contains("brush[600,128,0"), "{found:?}");
}

#[test]
fn an_empty_group_stands_in_the_container_into_names() {
    let bench = Bench::new(&hall());
    ok(&bench.run("group", &["--name", "a", "--into", "layer:props"]));
    ok(&bench.run("group", &["--name", "b", "--into", "group:bench"]));
    let document = parse(&bench.text());
    assert_eq!(named(&document, "a").property("_tb_layer"), Some("2"));
    assert_eq!(named(&document, "b").property("_tb_group"), Some("1"));
}

#[test]
fn one_brush_of_an_entity_brings_it_whole() {
    let leaf = "brush[0,512,0..64,528,128]";
    let whole = ["goes whole, with its 2 brushes", leaf];

    let bench = Bench::new(&hall());
    let output = bench.run("group", &[leaf, "--name", "gate", "--json"]);
    ok(&output);
    assert_notes(&output, &whole);
    let link = link_of(&bench.text(), "gate");
    // The door's layer holds the group.
    let gate = [
        group(5, ["gate", "3", &link], &[("_tb_layer", "2")], &[]),
        door(6, &[("_tb_group", "3")]),
    ];
    let text = bench.text();
    assert!(text.ends_with(&gate.concat()), "{text}");

    let bench = Bench::new(&hall());
    let output = bench.run("put", &[leaf, "--into", "group:bench", "--json"]);
    ok(&output);
    assert_notes(&output, &whole);
    assert!(
        bench.text().contains(&door(4, &[("_tb_group", "1")])),
        "{}",
        bench.text()
    );

    // Both leaves, or the door itself, take it once.
    let other = "brush[64,512,0..128,528,128]";
    let output = Bench::new(&hall()).run("group", &[leaf, other, "--name", "g", "--json"]);
    ok(&output);
    assert_eq!(notes(&output).len(), 1, "{output:?}");
    let output = Bench::new(&hall()).run("group", &["name:door", "--name", "g", "--json"]);
    ok(&output);
    assert_eq!(notes(&output), [""; 0]);
}

/// The first is the first in the file, whatever order the selection names.
#[test]
fn objects_from_two_containers_go_to_the_firsts_or_to_into() {
    let grouped = |args: &[&str]| {
        let bench = Bench::new(&hall());
        ok(&bench.run("group", &[args, &["--name", "set"]].concat()));
        let text = bench.text();
        let document = parse(&text);
        let set = named(&document, "set");
        let id = set.property("_tb_id").expect("an id").to_string();
        for label in ["stool", "door"] {
            let held = document
                .entities
                .iter()
                .find(|entity| {
                    entity.property("label") == Some(label)
                        || entity.property("name") == Some(label)
                })
                .expect("the object");
            assert_eq!(held.property("_tb_group"), Some(id.as_str()), "{text}");
            assert_eq!(held.property("_tb_layer"), None, "{text}");
        }
        let value = |key: &str| set.property(key).map(str::to_string);
        (value("_tb_group"), value("_tb_layer"))
    };
    let in_bench = (Some("1".to_string()), None);
    assert_eq!(grouped(&["label:stool", "name:door"]), in_bench);
    assert_eq!(grouped(&["name:door", "label:stool"]), in_bench);
    assert_eq!(
        grouped(&["label:stool", "name:door", "--into", "layer:props"]),
        (None, Some("2".to_string()))
    );
    assert_eq!(
        grouped(&["label:stool", "name:door", "--into", "layer#default"]),
        (None, None)
    );
}

#[test]
fn group_refuses_what_no_group_holds() {
    let bench = Bench::new(&hall());
    let says = "nothing holds a layer";
    refuses(&bench, "group", &["layer:props", "--name", "g"], &[says]);
    refuses(
        &bench,
        "group",
        &["worldspawn", "--name", "g"],
        &["worldspawn stays where it is"],
    );
    refuses(
        &bench,
        "group",
        &["brush[0,0,0..64,64,64]:+z", "--name", "g"],
        &["is a face; name its brush"],
    );
    refuses(
        &bench,
        "group",
        &["label:bulb", "--name", "g", "--into", "name:door"],
        &["--into takes a group or a layer"],
    );
    refuses(
        &bench,
        "group",
        &["group:bench", "--name", "g", "--into", "group:bench"],
        &["cannot go into itself"],
    );
    // `set` sends the keys that say what holds an object here.
    let ways = ["`group`, `layer`, `put` or `ungroup`"];
    refuses(&bench, "set", &["label:bulb", "_tb_group=1"], &ways);
    misused(&bench, "group", &["label:bulb"], "group needs --name");
    misused(
        &bench,
        "group",
        &["label:bulb", "--name", ""],
        "--name is blank",
    );
}
