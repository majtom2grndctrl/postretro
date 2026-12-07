//! `refs`: key values, the data script and project scripts.
//!
//! See: context/lib/testing_guide.md

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::Path;

use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain};

fn run(args: &[&str]) -> Output {
    crate::map::execute(args.iter().map(OsString::from).collect())
}

fn json(output: &Output) -> serde_json::Value {
    assert_eq!(output.code, 0, "{output:?}");
    serde_json::from_str(&output.stdout).expect("one JSON object")
}

fn write(root: &Path, relative: &str, text: &str) -> String {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
    std::fs::write(&path, text).expect("a file writes");
    path.display().to_string()
}

fn project(root: &Path, mod_name: &str) {
    write(
        root,
        "postretro.toml",
        &format!("[package]\nname = \"test\"\nmod = \"{mod_name}\"\n"),
    );
}

fn door_map(data_script: &str) -> String {
    map(&[
        entity(
            0,
            &[("classname", "worldspawn"), ("data_script", data_script)],
            &[],
        ),
        entity(
            1,
            &[("classname", "trigger_volume"), ("target", "door_east")],
            &[plain([0.0; 3], [8.0; 3])],
        ),
        entity(
            2,
            &[
                ("classname", "light"),
                ("origin", "0 0 0"),
                ("_tags", "lamps door_east"),
            ],
            &[],
        ),
        entity(
            3,
            &[
                ("classname", "light"),
                ("origin", "8 0 0"),
                ("_tags", "door_east_lamp"),
            ],
            &[],
        ),
    ])
}

/// `(file name, line)` of each script match.
fn script_lines(found: &serde_json::Value) -> Vec<(String, u64)> {
    found["scripts"]
        .as_array()
        .expect("scripts")
        .iter()
        .map(|row| {
            let file = Path::new(row["file"].as_str().expect("a file"));
            (
                file.file_name()
                    .expect("a name")
                    .to_string_lossy()
                    .into_owned(),
                row["line"].as_u64().expect("a line"),
            )
        })
        .collect()
}

#[test]
fn refs_finds_keys_tags_and_script_whole_words() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let root = directory.path();
    project(root, "m");
    let file = write(
        root,
        "content/m/maps/a.map",
        &door_map("../scripts/data.ts"),
    );
    write(
        root,
        "content/m/scripts/data.ts",
        "const id = 'door_east';\nconst door = 1;\n",
    );
    let found = json(&run(&["refs", &file, "door_east", "--json"]));
    let keys: Vec<(&str, &str)> = found["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .map(|row| {
            (
                row["key"].as_str().expect("a key"),
                row["value"].as_str().expect("a value"),
            )
        })
        .collect();
    assert_eq!(
        keys,
        [("target", "door_east"), ("_tags", "lamps door_east")]
    );
    assert_eq!(script_lines(&found), [("data.ts".to_string(), 1)]);
    let door = json(&run(&["refs", &file, "door", "--json"]));
    assert_eq!(door["keys"], serde_json::json!([]));
    assert_eq!(script_lines(&door), [("data.ts".to_string(), 2)]);
}

#[test]
fn refs_without_project_scans_map_and_data_script() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let root = directory.path();
    let file = write(root, "maps/a.map", &door_map("../scripts/data.ts"));
    write(root, "scripts/data.ts", "open('door_east');\n");
    write(root, "scripts/other.ts", "open('door_east');\n");
    let found = json(&run(&["refs", &file, "door_east", "--json"]));
    assert_eq!(script_lines(&found), [("data.ts".to_string(), 1)]);
}

#[test]
fn refs_skips_js_shadowed_by_ts() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let root = directory.path();
    project(root, "m");
    let file = write(
        root,
        "content/m/maps/a.map",
        &door_map("../scripts/none.ts"),
    );
    for name in [
        "scripts/a.ts",
        "scripts/a.js",
        "scripts/b.js",
        "scripts/c.luau",
    ] {
        write(root, &format!("content/m/{name}"), "door_east();\n");
    }
    let found = json(&run(&["refs", &file, "door_east", "--json"]));
    let mut files: Vec<String> = script_lines(&found)
        .into_iter()
        .map(|(file, _)| file)
        .collect();
    files.sort();
    assert_eq!(files, ["a.ts", "b.js", "c.luau"]);
}

/// Research pin R-9 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn refs_prints_a_data_script_under_the_mod_root_once() {
    let repository = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("cargo sets CARGO_MANIFEST_DIR for its test runs"),
    )
    .join("../..");
    let file = repository.join("content/dev/maps/closet-reveal.map");
    let script = repository.join("content/dev/scripts/closet-reveal.ts");
    let text = std::fs::read_to_string(&script).expect("the dev data script");
    // A word from the script's first identifier-bearing line.
    let word = text
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .find(|word| word.len() > 5 && word.chars().next().is_some_and(char::is_alphabetic))
        .expect("a word")
        .to_string();
    let found = json(&run(&[
        "refs",
        &file.display().to_string(),
        &word,
        "--json",
    ]));
    let rows: Vec<(String, u64)> = found["scripts"]
        .as_array()
        .expect("scripts")
        .iter()
        .map(|row| {
            (
                row["file"].as_str().expect("a file").to_string(),
                row["line"].as_u64().expect("a line"),
            )
        })
        .collect();
    let unique: HashSet<&(String, u64)> = rows.iter().collect();
    assert_eq!(unique.len(), rows.len(), "a script match printed twice");
    assert!(
        rows.iter()
            .any(|(path, _)| path.ends_with("closet-reveal.ts"))
    );
}

/// Research pin R-10 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn refs_scans_the_maps_project_not_the_working_directorys() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let a = directory.path().join("a");
    let b = directory.path().join("b");
    project(&a, "m");
    project(&b, "m");
    let file = write(&a, "content/m/maps/x.map", &door_map("../scripts/none.ts"));
    write(&a, "content/m/scripts/mine.ts", "door_east;\n");
    write(&b, "content/m/scripts/theirs.ts", "door_east;\n");
    let found = json(&run(&["refs", &file, "door_east", "--json"]));
    assert_eq!(script_lines(&found), [("mine.ts".to_string(), 1)]);
}

/// Research pin R-22 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn refs_over_a_directory_scans_the_scripts_of_its_one_project() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let root = directory.path();
    project(root, "m");
    write(
        root,
        "content/m/maps/a.map",
        &door_map("../scripts/shared.ts"),
    );
    write(
        root,
        "content/m/maps/b.map",
        &door_map("../scripts/shared.ts"),
    );
    write(
        root,
        "content/m/scripts/shared.ts",
        "door_east;\nx;\ndoor_east;\n",
    );
    let maps = root.join("content/m/maps").display().to_string();
    let found = json(&run(&["refs", &maps, "door_east", "--json"]));
    assert_eq!(
        script_lines(&found),
        [("shared.ts".to_string(), 1), ("shared.ts".to_string(), 3)]
    );
    let files: Vec<String> = found["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .map(|row| {
            Path::new(row["file"].as_str().expect("a file"))
                .file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(files, ["a.map", "a.map", "b.map", "b.map"]);
}

#[test]
fn whole_word_matching() {
    use crate::map::query::refs::{holds_token, holds_word};
    assert!(holds_word("open(door)", "door"));
    assert!(!holds_word("open(door_east)", "door"));
    assert!(!holds_word("trapdoor", "door"));
    assert!(holds_word("a door_east b", "door_east"));
    assert!(holds_token("lamps door_east", "door_east"));
    assert!(!holds_token("door_east_lamp", "door_east"));
}

#[test]
fn refs_empty_name_exits_as_a_usage_error() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let file = write(directory.path(), "a.map", &door_map(""));
    let refused = run(&["refs", &file, ""]);
    assert_eq!(refused.code, 2, "{refused:?}");
    let refused = run(&["refs", &file, "", "--json"]);
    assert_eq!(refused.code, 2);
    let error: serde_json::Value = serde_json::from_str(&refused.stdout).expect("one JSON object");
    assert_eq!(error["error"]["kind"], "input");
}

#[test]
fn refs_dropped_group_row_names_its_container() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let group = |n: usize, name: &str, extra: &[(&str, &str)]| {
        let mut keys = vec![
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", name),
            ("_tb_id", "3"),
        ];
        keys.extend_from_slice(extra);
        entity(n, &keys, &[])
    };
    let file = write(
        directory.path(),
        "a.map",
        &map(&[
            entity(0, &[("classname", "worldspawn")], &[]),
            group(1, "kept", &[]),
            group(2, "x", &[("_tags", "door_east")]),
        ]),
    );
    let text = run(&["refs", &file, "door_east"]);
    assert_eq!(text.code, 0, "{text:?}");
    assert_eq!(
        text.stdout,
        "dropped group \"x\" (_tb_id \"3\"): _tags = door_east\n"
    );
    let found = json(&run(&["refs", &file, "door_east", "--json"]));
    assert_eq!(found["keys"][0]["descriptor"], serde_json::Value::Null);
}
