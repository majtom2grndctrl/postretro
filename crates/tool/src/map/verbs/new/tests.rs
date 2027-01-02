//! `new` as a caller sees it: the bytes written, what refuses, and the
//! reports.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::map::editor::Detection;
use crate::map::output::Output;
use crate::map::verbs::edit::Seams;
use crate::map::verbs::edit::tests::{Fixed, json};

struct Folder {
    root: tempfile::TempDir,
}

impl Folder {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("a temp dir");
        std::fs::create_dir(root.path().join("maps")).expect("a maps folder");
        Self { root }
    }

    /// A folder that is a project with this `[trenchbroom]` table.
    fn project(table: &str) -> Self {
        let folder = Self::new();
        std::fs::write(
            folder.root.path().join("postretro.toml"),
            format!("[package]\nname = \"game\"\nmod = \"base\"\n[trenchbroom]\n{table}"),
        )
        .expect("the manifest writes");
        folder
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// Run `postretro map <verb> <name in this folder> <rest>…`.
    fn run(&self, verb: &str, name: &str, rest: &[&str]) -> Output {
        let mut args = vec![self.path(name).into_os_string()];
        args.extend(rest.iter().map(OsString::from));
        self.run_words(verb, args)
    }

    fn run_words(&self, verb: &str, args: Vec<OsString>) -> Output {
        let seams = Seams {
            cache: Some(self.path("cache")),
            detector: &Fixed(Detection::NotRunning),
            prl_build: None,
            stops: Default::default(),
        };
        crate::map::verbs::execute_with(verb, args, &seams)
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).expect("the map reads")
    }

    /// The names under `maps/`, sorted.
    fn maps(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.path("maps"))
            .expect("the folder reads")
            .map(|entry| {
                let name = entry.expect("an entry").file_name();
                name.to_string_lossy().into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

/// The empty map TrenchBroom 2026.2 saves, by `writeMapHeader`,
/// `createWorldNode` and `NodeWriter`, but for the generator's name.
fn saved(game: &str, format: &str, version: &str) -> String {
    format!(
        "// Game: {game}\n// Format: {format}\n// Generator: postretro {}\n// entity 0\n{{\n\
         {version}\"classname\" \"worldspawn\"\n}}\n",
        env!("CARGO_PKG_VERSION")
    )
}

#[test]
fn new_writes_what_trenchbroom_saves_for_an_empty_map() {
    let folder = Folder::new();
    let output = folder.run("new", "maps/hall.map", &[]);
    assert_eq!(output.code, 0, "{output:?}");
    let valve = saved("Postretro", "Valve", "\"mapversion\" \"220\"\n");
    assert_eq!(folder.text("maps/hall.map"), valve);
    let typed = folder.path("maps/hall.map").display().to_string();
    assert_eq!(
        output.stdout,
        format!("format: valve\ngame: Postretro\nWrote {typed}.\n")
    );
    assert_eq!(output.stderr, "");

    ok(&folder.run("new", "maps/named.map", &["--format", "valve"]));
    assert_eq!(folder.text("maps/named.map"), valve);

    let report = json(&folder.run("new", "maps/door.map", &["--format=standard", "--json"]));
    assert_eq!(
        folder.text("maps/door.map"),
        saved("Postretro", "Standard", "")
    );
    assert_eq!(
        report,
        serde_json::json!({
            "file": folder.path("maps/door.map").display().to_string(),
            "written": true,
            "dry_run": false,
            "format": "standard",
            "game": "Postretro",
            "notes": [],
            "warnings": [],
        })
    );
    assert_eq!(folder.maps(), ["door.map", "hall.map", "named.map"]);
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

#[test]
fn new_refuses_an_existing_path() {
    let folder = Folder::new();
    std::fs::write(folder.path("maps/hall.map"), "the author's").expect("a file writes");
    std::fs::create_dir(folder.path("maps/lamp.map")).expect("a folder");
    for name in ["maps/hall.map", "maps/lamp.map"] {
        for rest in [&[][..], &["--dry-run"]] {
            let output = folder.run("new", name, rest);
            assert_eq!(output.code, 1, "{name} {rest:?}: {output:?}");
            assert!(output.stderr.contains("already exists"), "{output:?}");
            assert_eq!(output.stdout, "");
        }
    }
    let refused = json(&folder.run("new", "maps/hall.map", &["--json"]));
    assert_eq!(refused["error"]["kind"], "refused", "{refused}");
    assert_eq!(folder.text("maps/hall.map"), "the author's");
    assert_eq!(folder.maps(), ["hall.map", "lamp.map"]);
}

#[test]
fn new_dry_run_reports_and_writes_nothing() {
    let folder = Folder::new();
    let output = folder.run("new", "maps/hall.map", &["--dry-run"]);
    ok(&output);
    let typed = folder.path("maps/hall.map").display().to_string();
    assert_eq!(
        output.stdout,
        format!("format: valve\ngame: Postretro\nDry run; {typed} was not written.\n")
    );
    let report = json(&folder.run("new", "maps/hall.map", &["--dry-run", "--json"]));
    assert_eq!(report["written"], false, "{report}");
    assert_eq!(report["dry_run"], true, "{report}");
    assert!(folder.maps().is_empty());
}

/// The project is the one above the new file, whatever the working
/// directory, and is found before the file exists.
#[test]
fn new_names_the_projects_game() {
    let folder = Folder::project("game = \"Neon Halls\"\n");
    ok(&folder.run("new", "maps/hall.map", &[]));
    assert!(
        folder
            .text("maps/hall.map")
            .starts_with("// Game: Neon Halls\n// Format: Valve\n")
    );
    let unnamed = Folder::project("");
    ok(&unnamed.run("new", "maps/hall.map", &[]));
    assert!(
        unnamed
            .text("maps/hall.map")
            .starts_with("// Game: Postretro\n")
    );
}

#[test]
fn new_refuses_a_manifest_that_does_not_read_or_a_game_no_header_holds() {
    for (table, says) in [
        ("game = 3\n", "`[trenchbroom] game`"),
        ("game = \"Neon\\nHalls\"\n", "holds a line break"),
    ] {
        let folder = Folder::project(table);
        for rest in [&[][..], &["--dry-run"]] {
            let output = folder.run("new", "maps/hall.map", rest);
            assert_eq!(output.code, 1, "{table}: {output:?}");
            assert!(
                output.stderr.contains(says) && output.stderr.contains("postretro.toml"),
                "{table}: {output:?}"
            );
        }
        assert!(folder.maps().is_empty(), "{table}");
    }
}

#[test]
fn new_takes_one_map_name_in_a_folder_that_exists() {
    let folder = Folder::new();
    for (name, rest, says) in [
        ("maps/hall", &[][..], "ends in `.map`"),
        ("maps/hall.MAP", &[], "ends in `.map`"),
        ("maps", &[], "ends in `.map`"),
        ("maps/hall.map/", &["--dry-run"], "ends in `.map`"),
        ("maps/hall.map", &["maps/door.map"], "takes one file"),
        (
            "maps/hall.map",
            &["--format", "quake3"],
            "valve or standard",
        ),
        ("maps/hall.map", &["--format"], "--format needs a value"),
        ("maps/hall.map", &["--all"], "unknown new option"),
        ("rooms/hall.map", &[], "there is no folder"),
        ("rooms/hall.map", &["--dry-run"], "there is no folder"),
    ] {
        let output = folder.run("new", name, rest);
        assert_eq!(output.code, 2, "{name} {rest:?}: {output:?}");
        assert!(output.stderr.contains(says), "{name} {rest:?}: {output:?}");
    }
    let bare = folder.run_words("new", Vec::new());
    assert_eq!(bare.code, 2, "{bare:?}");
    assert!(folder.maps().is_empty());
    assert!(!Path::new(&folder.path("rooms")).exists());
}

/// A map made again where one was deleted starts clean: the old map's last
/// write is not missing from it.
#[test]
fn a_new_map_owes_nothing_to_the_file_it_follows() {
    let folder = Folder::new();
    let lamp = ["player_spawn", "--origin", "0,0,32"];
    ok(&folder.run("new", "maps/hall.map", &[]));
    ok(&folder.run("add", "maps/hall.map", &lamp));
    // The write left a record: the map put back as it was reads as reverted.
    let edited = folder.text("maps/hall.map");
    std::fs::write(
        folder.path("maps/hall.map"),
        saved("Postretro", "Valve", ""),
    )
    .expect("the map writes");
    let reverted = folder.run("ls", "maps/hall.map", &[]);
    assert!(reverted.stderr.contains("reverted"), "{reverted:?}");

    std::fs::remove_file(folder.path("maps/hall.map")).expect("the map goes");
    let again = folder.run("new", "maps/hall.map", &[]);
    ok(&again);
    assert_eq!(again.stderr, "");
    let next = folder.run("add", "maps/hall.map", &lamp);
    ok(&next);
    assert_eq!(next.stderr, "");
    assert_eq!(folder.text("maps/hall.map"), edited);
}
