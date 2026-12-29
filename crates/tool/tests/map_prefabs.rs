//! A map with prefab instances builds from its own text: the same level with
//! and without the prefab files, whatever state each instance is in. A
//! process test, since it holds the tool beside `prl-build`.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs · context/lib/testing_guide.md

use std::path::Path;
use std::process::{Command, Stdio};

#[path = "support/project.rs"]
mod project;
mod support;

use project::{Project, write_or_spawn};

const SPAWN: &str = "{\n\"classname\" \"player_spawn\"\n\"origin\" \"64 64 32\"\n}\n";

fn lamp(light: u32, x: u32) -> String {
    format!(
        "\"classname\" \"light\"\n\"origin\" \"{x} 0 48\"\n\"label\" \"bulb\"\n\
         \"light\" \"{light}\"\n\"_falloff_range\" \"128\"\n"
    )
}

/// Group `id`, an instance of `prefab` at `x`, holding a lamp.
fn instance(id: u32, prefab: &str, light: u32, x: u32) -> String {
    format!(
        "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\"_tb_name\" \"prefab:{prefab}\"\n\
         \"_tb_id\" \"{id}\"\n\"_tb_transformation\" \"1 0 0 {x} 0 1 0 64 0 0 1 0 0 0 0 1\"\n}}\n\
         {{\n{}\"_tb_group\" \"{id}\"\n}}\n",
        lamp(light, x).replace(" 0 48", " 64 48")
    )
}

fn built(project: &Project, output: &str) -> Vec<u8> {
    let output = project.root.path().join(output);
    let mut command = Command::new(support::prl_build());
    command
        .arg(project.map("hall"))
        .arg("-o")
        .arg(&output)
        .env("RUST_LOG", "error")
        .stdin(Stdio::null());
    let run = write_or_spawn(|| command.output()).expect("prl-build runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    std::fs::read(output).expect("a level")
}

#[test]
fn instances_build_alike_with_and_without_their_prefabs() {
    let project = Project::with(&["sealed"]);
    let sealed = std::fs::read_to_string(project.map("sealed")).expect("the map reads");
    let prefabs = project.root.path().join("prefabs");
    std::fs::create_dir_all(&prefabs).expect("a folder");
    let write = |path: &Path, text: &str| std::fs::write(path, text).expect("writes");
    let prefab = format!(
        "// Game: Postretro\n// Format: Standard\n\
         {{\n\"classname\" \"worldspawn\"\n}}\n{{\n{}}}\n",
        lamp(200, 0)
    );
    // The second name gives the version of a prefab whose lamp has light 210.
    let hall = [
        sealed,
        SPAWN.to_string(),
        instance(11, "lamp@a00000000", 200, 32),
        instance(12, "lamp@a5a7b04dc", 210, 64),
        instance(13, "lamp@a5a7b04dc", 220, 96),
        instance(14, "gone@a5a7b04dc", 200, 128),
    ]
    .concat();
    write(&prefabs.join("lamp.prefab.map"), &prefab);
    write(&project.map("hall"), &hall);
    let states = |project: &Project| -> Vec<String> {
        let (_, listed) = project.json("ls", "hall", &[]);
        let groups = listed["files"][0]["groups"].as_array().expect("groups");
        let instances = groups.iter().filter_map(|group| group.get("instance"));
        instances
            .map(|instance| instance["state"].as_str().expect("a state").to_string())
            .collect()
    };
    assert_eq!(
        states(&project),
        ["current", "outdated", "edited", "no usable prefab"]
    );
    let with = built(&project, "with.prl");

    std::fs::remove_dir_all(&prefabs).expect("removes");
    assert_eq!(states(&project), ["no usable prefab"; 4]);
    assert!(with == built(&project, "without.prl"), "one level");

    let (code, report) = project.json("leaks", "hall", &[]);
    assert_eq!(code, 0, "{report}");
}
