//! Each command line that the brief of a project with maps of its own holds
//! normative, run as written.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

use serde_json::Value;

use super::merging::stop;
use super::prefabs::told;
use super::{Project, words};
use crate::map::query::diff::tests::fixtures::{cube, group, light, map, ws};

const KEEP: &str = "maps/keep.map";

/// Two gates a script made, each with a lamp, and a loose light.
fn keep(loose: &str, more: bool) -> String {
    let gate = |id: &str, link: &str, x: f64| {
        let placed = format!("1 0 0 {x} 0 1 0 0 0 0 1 0 0 0 0 1");
        let keys = [
            ("_tb_linked_group_id", link),
            ("_tb_transformation", placed.as_str()),
        ];
        let lamp = [
            ("light", "300"),
            ("_falloff_range", "256"),
            ("_tb_group", id),
        ];
        [
            group(id, "prefab:gate@1", &keys, &[cube([x, 0.0, 0.0], 32.0)]),
            light([x + 16.0, 16.0, 64.0], &lamp),
        ]
    };
    let mut entities = vec![ws(&[cube([0.0, 256.0, 0.0], 64.0)])];
    entities.extend(gate("12", "gate_a", 0.0));
    entities.extend(gate("13", "gate_b", 128.0));
    let keys = [
        ("light", loose),
        ("_falloff_range", "256"),
        ("name", "lamp"),
    ];
    entities.push(light([32.0, 128.0, 64.0], &keys));
    if more {
        entities.push(light(
            [64.0, 128.0, 64.0],
            &[("light", "90"), ("_falloff_range", "64")],
        ));
    }
    map(&entities)
}

fn run(project: &Project, line: &str) -> String {
    let line = line.strip_prefix("postretro map ").expect("the whole line");
    told(project, &words(line), 0)
}

#[test]
fn the_lines_on_instances_selection_and_accept_run_as_written() {
    let project = Project::new();
    std::fs::write(project.mod_root().join(KEEP), keep("200", false)).expect("a map writes");
    run(
        &project,
        "postretro map extract maps/keep.map 'group#12' --adopt",
    );
    run(&project, "postretro map update-prefabs gate maps/");
    run(
        &project,
        "postretro map set maps/keep.map class:light 'not:members:prefab:*' --all 'light*=0.8'",
    );
    run(&project, "postretro map accept maps/keep.map");

    let found = run(&project, "postretro map ls maps/keep.map --json");
    let found: Value = serde_json::from_str(&found).expect("one JSON object");
    let groups = found["files"][0]["groups"].as_array().expect("groups");
    let states = groups.iter().map(|group| &group["instance"]["state"]);
    assert_eq!(states.collect::<Vec<_>>(), ["current"; 2]);
    let values = run(
        &project,
        "postretro map get maps/keep.map class:light light --all",
    );
    assert!(values.contains("300") && values.contains("160"), "{values}");
}

#[test]
fn the_lines_on_merging_run_as_written() {
    let base = keep("200", false);
    for (ours, line) in [
        (&base, "postretro map merge maps/keep.map"),
        (
            &keep("250", false),
            "postretro map merge maps/keep.map --prefer ours",
        ),
    ] {
        let project = Project::new();
        let theirs = match ours == &base {
            // Alone as it stands in `ours`, save for a comment.
            true => keep("200", true),
            false => keep("150", true),
        };
        let ours = ours.replacen("// entity 0\n", "// entity 0\n// ours\n", 1);
        stop(&project, KEEP, [&base, &ours, &theirs]);
        run(&project, line);
        let lights = run(&project, "postretro map find maps/keep.map class:light");
        assert_eq!(lights.lines().count(), 4, "{lights}");
    }
    let project = Project::new();
    for (file, text) in [
        ("base.map", &base),
        ("ours.map", &keep("250", false)),
        ("theirs.map", &keep("200", true)),
    ] {
        std::fs::write(project.root.path().join(file), text).expect("a map writes");
    }
    let here = project.root.path().display();
    let line = "postretro map merge base.map ours.map theirs.map -o merged.map";
    // The test's own folder is no place for the files.
    let from_here =
        line.split(' ').map(
            |word| match word.ends_with(".map") && !word.starts_with("merged") {
                true => format!("{here}/{word}"),
                false => word.to_string(),
            },
        );
    run(&project, &from_here.collect::<Vec<_>>().join(" "));
    let merged = std::fs::read_to_string(project.root.path().join("merged.map"));
    let merged = merged.expect("the map merge wrote");
    assert!(merged.contains("\"light\" \"250\"") && merged.contains("\"light\" \"90\""));
}
