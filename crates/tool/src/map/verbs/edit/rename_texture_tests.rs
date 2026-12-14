//! `rename-texture` as a caller sees it: which maps it reads, which it
//! writes, the per-map report, and the refusals that write nothing in any
//! map.
//!
//! See: context/lib/testing_guide.md

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::Seams;
use super::tests::{Fixed, changed_lines, json};
use crate::map::editor::Detection;
use crate::map::output::Output;
use crate::map::save::batch::AFTER_PLAN;
use crate::map::test_maps::{cuboid, entity, map, plain, worldspawn};

/// A folder of maps with its own lost-write cache.
struct Tree {
    root: tempfile::TempDir,
    cache: tempfile::TempDir,
}

impl Tree {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().expect("a temp dir"),
            cache: tempfile::tempdir().expect("a temp dir"),
        }
    }

    fn path(&self, relative: &str) -> String {
        self.root.path().join(relative).display().to_string()
    }

    /// Write `text` at `relative`, folders made, and return its path.
    fn write(&self, relative: &str, text: &str) -> String {
        let path = self.root.path().join(relative);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder makes");
        fs::write(&path, text).expect("the map writes");
        path.display().to_string()
    }

    fn text(&self, relative: &str) -> String {
        fs::read_to_string(self.root.path().join(relative)).expect("the map reads")
    }

    /// Run `postretro map rename-texture <args>…`.
    fn run(&self, args: &[&str]) -> Output {
        let detector = Fixed(Detection::NotRunning);
        let seams = Seams {
            cache: Some(self.cache.path().to_path_buf()),
            detector: &detector,
            prl_build: None,
        };
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        crate::map::verbs::execute_with("rename-texture", args, &seams)
    }

    /// Each lost-write record in the cache: the map's canonical path to the
    /// record's text.
    fn records(&self) -> HashMap<PathBuf, String> {
        let Ok(entries) = fs::read_dir(self.cache.path().join("map-writes")) else {
            return HashMap::new();
        };
        entries
            .map(|entry| {
                let text = fs::read_to_string(entry.expect("an entry").path()).expect("a record");
                let record: serde_json::Value = serde_json::from_str(&text).expect("JSON");
                let map = PathBuf::from(record["map"].as_str().expect("the map"));
                (map, text)
            })
            .collect()
    }

    fn canonical(&self, relative: &str) -> PathBuf {
        fs::canonicalize(self.root.path().join(relative)).expect("the map exists")
    }
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// A map of one box at `x` whose faces carry `textures`.
fn one_box(x: f64, textures: [&str; 6]) -> String {
    map(&[worldspawn(&[cuboid(
        [x, 0.0, 0.0],
        [x + 64.0, 64.0, 64.0],
        textures,
    )])])
}

/// A map of one box at `x`, two of its faces named `name`.
fn holding(x: f64, name: &str) -> String {
    one_box(x, [name, "floor", "floor", "floor", "floor", name])
}

fn set_read_only(path: &str) {
    let mut permissions = fs::metadata(path).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions).expect("read-only");
}

/// Every changed line of `before` takes `new` for `old` and nothing else.
fn only_names_change(before: &str, after: &str, old: &[&str], new: &str) -> usize {
    let changed = changed_lines(before, after);
    for (was, now) in &changed {
        let name = old
            .iter()
            .find(|name| was.contains(&format!(" {name} ")))
            .unwrap_or_else(|| panic!("an old name in {was}"));
        assert_eq!(
            *now,
            was.replacen(&format!(" {name} "), &format!(" {new} "), 1),
            "only the name changes"
        );
    }
    changed.len()
}

/// The `files` entry of `report` for `file`.
fn entry<'a>(report: &'a serde_json::Value, file: &str) -> &'a serde_json::Value {
    report["files"]
        .as_array()
        .expect("files")
        .iter()
        .find(|entry| entry["file"] == file)
        .unwrap_or_else(|| panic!("{file} in {report}"))
}

/// Face verbs 5 (RT-3): over a directory, every face named the old name in
/// any case is renamed, the new name written as typed, and `--json` prints
/// one object with an entry per map.
#[test]
fn rename_texture_directory_case_aside_json() {
    let tree = Tree::new();
    let a = holding(0.0, "stone/kit_a_wall").replacen(" floor ", " STONE/Kit_A_Wall ", 1);
    let b = holding(0.0, "stone/kit_a_wall");
    let c = holding(0.0, "Stone/Kit_A_Wall");
    let a_path = tree.write("maps/a.map", &a);
    let b_path = tree.write("maps/b.map", &b);
    let c_path = tree.write("maps/deep/c.map", &c);

    let output = tree.run(&[
        "stone/kit_a_wall",
        "Stone/Kit_B_Wall",
        &tree.path("maps"),
        "--json",
    ]);
    ok(&output);
    let report = json(&output);
    assert_eq!(report["files"].as_array().expect("files").len(), 3);
    assert_eq!(report["old"], "stone/kit_a_wall");
    assert_eq!(report["new"], "Stone/Kit_B_Wall");
    for (path, faces) in [(&a_path, 3), (&b_path, 2), (&c_path, 2)] {
        let file = entry(&report, path);
        assert_eq!(file["written"], true, "{report}");
        assert_eq!(file["renamed"]["faces"], faces, "{report}");
        assert_eq!(file["renamed"]["texture"], "Stone/Kit_B_Wall", "{report}");
    }
    let from = &entry(&report, &a_path)["renamed"]["from"];
    assert_eq!(
        *from,
        serde_json::json!([
            {"texture": "STONE/Kit_A_Wall", "faces": 1},
            {"texture": "stone/kit_a_wall", "faces": 2},
        ])
    );

    let old = ["stone/kit_a_wall", "STONE/Kit_A_Wall", "Stone/Kit_A_Wall"];
    assert_eq!(
        only_names_change(&a, &tree.text("maps/a.map"), &old, "Stone/Kit_B_Wall"),
        3
    );
    assert_eq!(
        only_names_change(&b, &tree.text("maps/b.map"), &old, "Stone/Kit_B_Wall"),
        2
    );
    assert_eq!(
        only_names_change(&c, &tree.text("maps/deep/c.map"), &old, "Stone/Kit_B_Wall"),
        2
    );

    // The text report: each map, its counts by old name, its status.
    let again = tree.run(&["Stone/Kit_B_Wall", "stone/c", &tree.path("maps")]);
    ok(&again);
    for line in [
        format!("{a_path}: renamed 3 faces to stone/c; written"),
        "     3  Stone/Kit_B_Wall".to_string(),
        format!("{c_path}: renamed 2 faces to stone/c; written"),
        "Wrote 3 of 3 maps.".to_string(),
    ] {
        assert!(again.stdout.contains(&line), "`{line}` in {}", again.stdout);
    }
}

/// `vault`, a locked region around the box at the origin.
fn vault() -> String {
    entity(
        2,
        &[
            ("classname", "map_region"),
            ("name", "vault"),
            ("locked", "1"),
        ],
        &[plain([-8.0; 3], [72.0; 3])],
    )
}

/// Face verbs 6: one map holds the name inside a locked region, so no map
/// is written and that map is named; with `--force-lock` every map is
/// written and only that one is flagged.
#[test]
fn rename_texture_lock_refuses_everywhere() {
    let tree = Tree::new();
    let a = holding(0.0, "stone/a");
    let mut locked = holding(0.0, "stone/a");
    locked.push_str(&vault());
    let c = holding(0.0, "stone/a");
    tree.write("maps/a.map", &a);
    let b_path = tree.write("maps/b.map", &locked);
    tree.write("maps/c.map", &c);
    let maps = tree.path("maps");

    let output = tree.run(&["stone/a", "stone/b", &maps]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(output.stdout, "");
    assert!(
        output
            .stderr
            .contains("refused; nothing written in any map"),
        "{}",
        output.stderr
    );
    assert!(
        output.stderr.contains(&format!(
            "{b_path}: 'brush[0,0,0..64,64,64]' is in locked region `vault`"
        )),
        "{}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("is not under"),
        "a refused run writes no name, so warns of none: {}",
        output.stderr
    );
    assert_eq!(tree.text("maps/a.map"), a);
    assert_eq!(tree.text("maps/b.map"), locked);
    assert_eq!(tree.text("maps/c.map"), c);

    let json_refusal = json(&tree.run(&["stone/a", "stone/b", &maps, "--json"]));
    assert_eq!(json_refusal["error"]["kind"], "refused", "{json_refusal}");
    assert_eq!(
        json_refusal["error"]["files"],
        serde_json::json!([b_path]),
        "{json_refusal}"
    );

    let forced = tree.run(&["stone/a", "stone/b", &maps, "--force-lock", "--json"]);
    ok(&forced);
    let report = json(&forced);
    for file in report["files"].as_array().expect("files") {
        assert_eq!(file["written"], true, "{report}");
        let flagged = file["notes"].as_array().expect("notes").iter().any(|note| {
            note.as_str()
                .is_some_and(|note| note.contains("(--force-lock)"))
        });
        assert_eq!(flagged, file["file"] == b_path.as_str(), "{report}");
    }
    assert_eq!(tree.text("maps/b.map").matches(" stone/b ").count(), 2);
}

/// Face verbs 7 (RT-1): the second of three maps is read-only, or changed
/// on disk after the plan: no map is written, and the refusal names that
/// map alone.
#[test]
fn rename_texture_read_only_refuses_before_any_write() {
    let tree = Tree::new();
    let text = holding(0.0, "stone/a");
    tree.write("maps/a.map", &text);
    let b_path = tree.write("maps/b.map", &text);
    tree.write("maps/c.map", &text);
    let maps = tree.path("maps");
    let unchanged = |tree: &Tree| {
        for map in ["maps/a.map", "maps/c.map"] {
            assert_eq!(tree.text(map), text, "{map} was written");
        }
    };

    // Changed on disk between the plan and the first write.
    let saved = format!("{text}// an editor save\n");
    let (hook_path, hook_text) = (b_path.clone(), saved.clone());
    AFTER_PLAN.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            fs::write(&hook_path, &hook_text).expect("the map writes");
        }));
    });
    let output = tree.run(&["stone/a", "stone/b", &maps]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output
            .stderr
            .contains(&format!("{b_path}: the file changed on disk")),
        "{}",
        output.stderr
    );
    unchanged(&tree);
    assert_eq!(tree.text("maps/b.map"), saved);

    tree.write("maps/b.map", &text);
    set_read_only(&b_path);
    let output = tree.run(&["stone/a", "stone/b", &maps, "--json"]);
    assert_eq!(output.code, 1, "{output:?}");
    let report = json(&output);
    assert_eq!(report["error"]["files"], serde_json::json!([b_path]));
    assert!(
        report["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains(&format!("{b_path}: the file is read-only"))),
        "{report}"
    );
    for file in report["files"].as_array().expect("files") {
        assert_eq!(file["written"], false, "{report}");
    }
    unchanged(&tree);
    assert_eq!(tree.text("maps/b.map"), text);

    // A dry run writes nothing, so a read-only map does not refuse it.
    ok(&tree.run(&["stone/a", "stone/b", &maps, "--dry-run"]));
}

/// Face verbs 8 (RT-2): a folder and a link to a map in it reach one map,
/// which is read, written and reported once.
#[cfg(unix)]
#[test]
fn rename_texture_dedupes_by_canonical_path() {
    let tree = Tree::new();
    let text = holding(0.0, "stone/a");
    let a_path = tree.write("maps/a.map", &text);
    fs::create_dir_all(tree.root.path().join("other")).expect("a folder");
    std::os::unix::fs::symlink(&a_path, tree.root.path().join("other/link.map")).expect("a link");

    let output = tree.run(&[
        "stone/a",
        "stone/b",
        &tree.path("maps"),
        &tree.path("other/link.map"),
        &tree.path("other"),
        "--json",
    ]);
    ok(&output);
    let report = json(&output);
    let files = report["files"].as_array().expect("files");
    assert_eq!(files.len(), 1, "{report}");
    assert_eq!(files[0]["file"], a_path.as_str());
    assert_eq!(files[0]["renamed"]["faces"], 2);
    assert_eq!(tree.text("maps/a.map").matches(" stone/b ").count(), 2);
    assert!(
        fs::symlink_metadata(tree.root.path().join("other/link.map"))
            .expect("the link")
            .file_type()
            .is_symlink(),
        "a link stays a link"
    );
}

/// A save replaces a folder entry, so two hard links to one map are two
/// maps: each is listed, written and renamed, as two runs would leave them.
/// Planned as one, the second would keep the old name.
#[cfg(unix)]
#[test]
fn rename_texture_renames_each_hard_link() {
    let tree = Tree::new();
    let text = holding(0.0, "stone/a");
    let a_path = tree.write("maps/a.map", &text);
    let b_path = tree.path("maps/b.map");
    fs::hard_link(&a_path, &b_path).expect("a hard link");

    let output = tree.run(&["stone/a", "stone/b", &tree.path("maps"), "--json"]);
    ok(&output);
    let report = json(&output);
    let files: Vec<(&str, bool)> = report["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| {
            (
                file["file"].as_str().expect("a file"),
                file["written"].as_bool().expect("written"),
            )
        })
        .collect();
    assert_eq!(
        files,
        [(a_path.as_str(), true), (b_path.as_str(), true)],
        "{report}"
    );
    for map in ["maps/a.map", "maps/b.map"] {
        assert_eq!(tree.text(map).matches(" stone/b ").count(), 2, "{map}");
    }
}

/// macOS reaches every file on the data volume under a second spelling,
/// `/System/Volumes/Data/…`, which no link resolves: one map named both
/// ways is read, written and reported once.
#[cfg(target_os = "macos")]
#[test]
fn rename_texture_dedupes_a_firmlinked_spelling() {
    let tree = Tree::new();
    let text = holding(0.0, "stone/a");
    tree.write("maps/a.map", &text);
    let real = tree.canonical("maps/a.map");
    let other = Path::new("/System/Volumes/Data").join(real.strip_prefix("/").expect("absolute"));
    if !other.exists() {
        return;
    }
    let real = real.display().to_string();
    let other = other.display().to_string();

    let output = tree.run(&["stone/a", "stone/b", &real, &other, "--json"]);
    ok(&output);
    let report = json(&output);
    let files = report["files"].as_array().expect("files");
    assert_eq!(files.len(), 1, "{report}");
    assert_eq!(files[0]["file"], real.as_str());
    assert_eq!(tree.text("maps/a.map").matches(" stone/b ").count(), 2);
}

/// Make `folder` refuse new files. `false` when the permission does not
/// bind, as for root: nothing to observe then.
#[cfg(unix)]
fn refuse_new_files(folder: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).expect("chmod");
    let binds = fs::File::create_new(folder.join("probe")).is_err();
    if !binds {
        allow_new_files(folder);
    }
    binds
}

#[cfg(unix)]
fn allow_new_files(folder: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).expect("chmod");
}

/// Face verbs 9 (RT-6): the second map's folder refuses the temporary
/// file. The first map is written, the report says so, and the run exits 1.
#[cfg(unix)]
#[test]
fn rename_texture_io_failure_reports_written_maps() {
    let tree = Tree::new();
    let text = holding(0.0, "stone/a");
    let a_path = tree.write("one/a.map", &text);
    let b_path = tree.write("two/b.map", &text);
    let c_path = tree.write("three/c.map", &text);
    let two = tree.root.path().join("two");
    if !refuse_new_files(&two) {
        return;
    }
    let paths = [&a_path, &b_path, &c_path].map(|path| path.as_str());
    let mut args = vec!["stone/a", "stone/b"];
    args.extend(paths);

    let output = tree.run(&args);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output
            .stdout
            .contains(&format!("{a_path}: renamed 2 faces to stone/b; written")),
        "{}",
        output.stdout
    );
    assert!(
        output.stdout.contains(&format!(
            "{b_path}: renamed 2 faces to stone/b; not written"
        )),
        "{}",
        output.stdout
    );
    assert!(
        output.stderr.contains(&format!(
            "stopped after writing 1 of 3 changed maps: {a_path}"
        )),
        "{}",
        output.stderr
    );
    // Only the failed map was left as it was: the run wrote the first.
    assert!(
        output.stderr.contains(&format!("{b_path}: "))
            && output.stderr.contains("; left as it was; "),
        "{}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("nothing written"),
        "{}",
        output.stderr
    );
    assert_eq!(tree.text("one/a.map").matches(" stone/b ").count(), 2);
    assert_eq!(tree.text("two/b.map"), text);
    assert_eq!(tree.text("three/c.map"), text);

    // The same failure under --json, after reverting the first map.
    tree.write("one/a.map", &text);
    args.push("--json");
    let output = tree.run(&args);
    assert_eq!(output.code, 1, "{output:?}");
    let report = json(&output);
    let written: Vec<bool> = report["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["written"].as_bool().expect("written"))
        .collect();
    assert_eq!(written, [true, false, false], "{report}");
    assert_eq!(report["error"]["files"], serde_json::json!([b_path]));
    // A failed write refuses, as in every edit verb.
    assert_eq!(report["error"]["kind"], "refused", "{report}");
    allow_new_files(&two);
}

/// Face verbs 10 (RT-4): the third map is read-only and holds no match: it
/// is read, reported unchanged and never written, and the run exits 0.
#[test]
fn rename_texture_unmatched_read_only_map_is_not_written() {
    let tree = Tree::new();
    let text = holding(0.0, "stone/a");
    let other = holding(0.0, "metal/a");
    tree.write("maps/a.map", &text);
    tree.write("maps/b.map", &text);
    let c_path = tree.write("maps/c.map", &other);
    set_read_only(&c_path);

    let output = tree.run(&["stone/a", "stone/b", &tree.path("maps")]);
    ok(&output);
    assert!(
        output.stdout.contains(&format!("{c_path}: unchanged")),
        "{}",
        output.stdout
    );
    assert!(
        output.stdout.contains("Wrote 2 of 3 maps."),
        "{}",
        output.stdout
    );
    assert_eq!(tree.text("maps/a.map").matches(" stone/b ").count(), 2);
    assert_eq!(tree.text("maps/b.map").matches(" stone/b ").count(), 2);
    assert_eq!(tree.text("maps/c.map"), other);
}

/// Face verbs 11 (RT-5): over three maps, the second holding a lost earlier
/// write and the third's folder refusing the write: the run warns naming
/// the second map, records a write for the first two, and leaves the
/// third's earlier record as it was.
#[cfg(unix)]
#[test]
fn rename_texture_lost_write_and_records() {
    let tree = Tree::new();
    let text = one_box(
        0.0,
        ["stone/a", "stone/a", "floor", "floor", "stone/a", "trim"],
    );
    let a_path = tree.write("one/a.map", &text);
    let b_path = tree.write("two/b.map", &text);
    let c_path = tree.write("three/c.map", &text);

    // An earlier write to the second and third maps; then an editor save
    // that drops it from the second.
    ok(&tree.run(&["trim", "trim/b", &b_path, &c_path]));
    tree.write("two/b.map", &text);
    let earlier = tree.records();
    assert_eq!(earlier.len(), 2, "{earlier:?}");

    let three = tree.root.path().join("three");
    if !refuse_new_files(&three) {
        return;
    }
    let output = tree.run(&["stone/a", "stone/b", &a_path, &b_path, &c_path, "--json"]);
    allow_new_files(&three);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains(&format!(
            "postretro map: {b_path}: warning: the last write by postretro map is missing or reverted"
        )),
        "{}",
        output.stderr
    );
    for quiet in [&a_path, &c_path] {
        assert!(
            !output.stderr.contains(&format!("{quiet}: warning")),
            "{quiet} warns: {}",
            output.stderr
        );
    }
    let report = json(&output);
    let b_warnings = entry(&report, &b_path)["warnings"]
        .as_array()
        .expect("warnings");
    assert!(
        b_warnings[0]
            .as_str()
            .is_some_and(|warning| warning.contains("\n  changed: ")),
        "{report}"
    );

    let records = tree.records();
    assert_eq!(records.len(), 3, "{records:?}");
    assert!(records.contains_key(&tree.canonical("one/a.map")));
    let b = tree.canonical("two/b.map");
    assert_ne!(
        records[&b], earlier[&b],
        "the second map's record is replaced"
    );
    let c = tree.canonical("three/c.map");
    assert_eq!(records[&c], earlier[&c], "the third map keeps its record");
}

/// Face verbs 12: a new name TrenchBroom does not find warns once, with
/// close matches, and is written. Once per textures folder: maps in
/// another content root warn again, under their first changed map.
#[test]
fn rename_texture_unfound_warns_once() {
    let tree = Tree::new();
    tree.write("game/textures/stone/kit_b_wall.png", "");
    let text = holding(0.0, "stone/a");
    let first = tree.write("game/maps/a.map", &text);
    tree.write("game/maps/b.map", &text);
    tree.write("game/maps/c.map", &holding(0.0, "metal/a"));

    let output = tree.run(&[
        "stone/a",
        "stone/kit_b_wal",
        &tree.path("game/maps"),
        "--json",
    ]);
    ok(&output);
    let warning = "texture `stone/kit_b_wal` is not under the map's textures folder; \
                   did you mean `stone/kit_b_wall`?; written as typed";
    assert_eq!(
        output.stderr,
        format!("postretro map: {first}: {warning}\n"),
        "warns once"
    );
    let report = json(&output);
    let warnings: Vec<&str> = report["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| file["warnings"].as_array().expect("warnings"))
        .map(|warning| warning.as_str().expect("a string"))
        .collect();
    assert_eq!(warnings, [warning], "{report}");
    assert_eq!(
        tree.text("game/maps/b.map")
            .matches(" stone/kit_b_wal ")
            .count(),
        2
    );

    // A second content root reads its own textures folder.
    let other = tree.write("mod/maps/d.map", &text);
    tree.write("game/maps/a.map", &text);
    let output = tree.run(&[
        "stone/a",
        "stone/kit_b_wal",
        &tree.path("game/maps"),
        &tree.path("mod/maps"),
    ]);
    ok(&output);
    assert_eq!(
        output.stderr.matches("is not under").count(),
        2,
        "{}",
        output.stderr
    );
    assert!(
        output
            .stderr
            .contains(&format!("postretro map: {other}: texture")),
        "{}",
        output.stderr
    );
}

/// Face verbs 13: a run that matches no face refuses with close matches;
/// old byte-equal to new, `--resolve`, and a new name holding whitespace
/// other than a space or a tab are bad arguments; old and new differing
/// only in case rename.
#[test]
fn rename_texture_argument_refusals() {
    let tree = Tree::new();
    let text = holding(0.0, "stone/kit_a_wall");
    tree.write("maps/a.map", &text);
    tree.write("maps/b.map", &holding(0.0, "metal/plate"));
    let maps = tree.path("maps");

    let output = tree.run(&["stone/kit_a_wal", "stone/b", &maps]);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(
        output.stderr.contains(
            "no face in 2 maps is named `stone/kit_a_wal`, case aside; \
             did you mean `stone/kit_a_wall`?"
        ),
        "{}",
        output.stderr
    );
    assert_eq!(tree.text("maps/a.map"), text);
    let report = json(&tree.run(&["stone/kit_a_wal", "stone/b", &maps, "--json"]));
    assert_eq!(report["error"]["kind"], "refused", "{report}");

    for args in [
        vec!["stone/kit_a_wall", "stone/kit_a_wall", maps.as_str()],
        vec![
            "stone/a",
            "stone/b",
            maps.as_str(),
            "--resolve",
            "label:note",
        ],
        vec!["stone/a", "stone/b"],
        vec!["stone/a", "stone/b", maps.as_str(), "--all"],
        vec!["stone/kit_a_wall", "stone/b\u{a0}c", maps.as_str()],
        vec!["stone/kit_a_wall", "stone/b\u{3000}c", maps.as_str()],
    ] {
        let output = tree.run(&args);
        assert_eq!(output.code, 2, "{args:?}: {output:?}");
        assert_eq!(tree.text("maps/a.map"), text, "{args:?} wrote");
    }
    let report = json(&tree.run(&["x", "x", &maps, "--json"]));
    assert_eq!(report["error"]["kind"], "input", "{report}");

    // Case only: a face already holding the new name is left as it is.
    let mixed = text.replacen(" stone/kit_a_wall ", " STONE/KIT_A_WALL ", 1);
    tree.write("maps/a.map", &mixed);
    let output = tree.run(&["stone/kit_a_wall", "STONE/KIT_A_WALL", &maps, "--json"]);
    ok(&output);
    let report = json(&output);
    let a = &report["files"][0];
    assert_eq!(a["renamed"]["faces"], 1, "{report}");
    assert!(
        a["notes"][0]
            .as_str()
            .is_some_and(|note| note.contains("1 face already holds `STONE/KIT_A_WALL`")),
        "{report}"
    );
    assert_eq!(
        tree.text("maps/a.map")
            .matches(" STONE/KIT_A_WALL ")
            .count(),
        2
    );
}

/// A quarter turn about z, then 512 along x.
const TURNED: &str = "0 -1 0 512 1 0 0 0 0 0 1 0 0 0 0 1";
/// Mirrored across x, then -512 along x.
const MIRRORED: &str = "-1 0 0 -512 0 1 0 0 0 0 1 0 0 0 0 1";

fn instance(number: usize, id: &str, transform: Option<&str>, brush: String) -> String {
    let mut keys = vec![
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", "room"),
        ("_tb_id", id),
        ("_tb_linked_group_id", "room"),
    ];
    if let Some(transform) = transform {
        keys.push(("_tb_transformation", transform));
    }
    entity(number, &keys, &[brush])
}

/// Linked groups 4 (LK-3, LK-7): over a link with a turned and a mirrored
/// instance, every instance's faces rename in place and only their names
/// change; over a link whose instances are not copies, every instance
/// renames and nothing refuses.
#[test]
fn rename_texture_in_linked_instances_in_place() {
    let tree = Tree::new();
    let rooms = map(&[
        worldspawn(&[]),
        instance(1, "1", None, plain([0.0; 3], [64.0, 32.0, 16.0])),
        instance(
            2,
            "2",
            Some(TURNED),
            plain([480.0, 0.0, 0.0], [512.0, 64.0, 16.0]),
        ),
        instance(
            3,
            "3",
            Some(MIRRORED),
            plain([-576.0, 0.0, 0.0], [-512.0, 32.0, 16.0]),
        ),
    ]);
    let unproved = map(&[
        worldspawn(&[]),
        instance(1, "1", None, plain([0.0; 3], [64.0, 32.0, 16.0])),
        instance(2, "2", None, plain([256.0, 0.0, 0.0], [384.0, 32.0, 16.0])),
    ]);
    tree.write("maps/rooms.map", &rooms);
    tree.write("maps/unproved.map", &unproved);

    let output = tree.run(&["WALL", "stone/b", &tree.path("maps"), "--json"]);
    ok(&output);
    assert_eq!(
        only_names_change(&rooms, &tree.text("maps/rooms.map"), &["wall"], "stone/b"),
        18
    );
    assert_eq!(
        only_names_change(
            &unproved,
            &tree.text("maps/unproved.map"),
            &["wall"],
            "stone/b"
        ),
        12
    );
}
