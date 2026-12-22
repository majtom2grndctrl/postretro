//! `postretro trenchbroom` as a caller meets it, and the strict manifest in
//! every command that reads one. A process test: exit statuses and the
//! streams are the contract.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn postretro(working_directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_postretro"))
        .current_dir(working_directory)
        .args(args)
        .output()
        .expect("the tool runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

const MAP: &str = "// entity 0\n{\n\"classname\" \"worldspawn\"\n}\n\
                   // entity 1\n{\n\"classname\" \"info_null\"\n\"target\" \"door\"\n}\n";

struct Project {
    _temp: tempfile::TempDir,
    root: PathBuf,
}

impl Project {
    fn new(extra: &str) -> Self {
        let temp = tempfile::tempdir().expect("temporary folder");
        let root = fs::canonicalize(temp.path()).unwrap();
        fs::create_dir_all(root.join("content/base/maps")).unwrap();
        fs::write(root.join("content/base/maps/a.map"), MAP).unwrap();
        fs::write(
            root.join("postretro.toml"),
            format!("[package]\nname = \"game\"\nmod = \"base\"\n{extra}"),
        )
        .unwrap();
        Self { _temp: temp, root }
    }
}

#[test]
fn help_lists_the_verb_group_and_usage_errors_exit_two() {
    let cwd = std::env::temp_dir();
    let help = postretro(&cwd, &["--help"]);
    assert!(
        text(&help.stderr).contains("postretro trenchbroom install"),
        "{}",
        text(&help.stderr)
    );

    for args in [
        &["trenchbroom"][..],
        &["trenchbroom", "frob"][..],
        &["trenchbroom", "install", "--frob"][..],
    ] {
        let output = postretro(&cwd, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            text(&output.stderr).contains("USAGE:"),
            "{args:?}: {}",
            text(&output.stderr)
        );
    }
    for args in [
        &["trenchbroom", "--help"][..],
        &["trenchbroom", "install", "--help"][..],
    ] {
        let output = postretro(&cwd, args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert!(
            text(&output.stdout).contains("postretro trenchbroom install"),
            "{args:?}"
        );
    }
}

/// A misspelled key refuses by name, with its close match, in every command
/// that reads the manifest: none falls back to a default without a word.
#[test]
fn every_command_reading_the_manifest_refuses_an_unknown_key_with_its_close_match() {
    for (extra, named, suggested) in [
        ("[trenchbroom]\ngmae = \"x\"\n", "`gmae`", "`game`"),
        (
            "[trenchbroom.face_default]\nscale = [2, 2]\n",
            "`[trenchbroom.face_default]`",
            "`[trenchbroom.face_defaults]`",
        ),
        (
            "[trenchbrom]\ngame = \"x\"\n",
            "`[trenchbrom]`",
            "`[trenchbroom]`",
        ),
        ("[package.extra]\n", "`[package.extra]`", ""),
    ] {
        let project = Project::new(extra);
        for args in [
            &[
                "trenchbroom",
                "install",
                "--install-root",
                ".",
                "--trenchbroom-dir",
                "tb",
            ][..],
            &["run", "--install-root", "."][..],
            &["map", "refs", "content/base/maps/a.map", "door"][..],
            &[
                "map",
                "rotate",
                "content/base/maps/a.map",
                "class:info_null",
                "90",
            ][..],
            &[
                "map",
                "mirror",
                "content/base/maps/a.map",
                "class:info_null",
                "x",
            ][..],
            &[
                "map",
                "clone",
                "content/base/maps/a.map",
                "class:info_null",
                "--by",
                "64,0,0",
            ][..],
        ] {
            let output = postretro(&project.root, args);
            let stderr = text(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{extra}{args:?}: {stderr}");
            assert!(stderr.contains(named), "{extra}{args:?}: {stderr}");
            assert!(
                stderr.contains(&format!("did you mean {suggested}?")) || suggested.is_empty(),
                "{stderr}"
            );
            let map = fs::read_to_string(project.root.join("content/base/maps/a.map")).unwrap();
            assert_eq!(map, MAP, "{extra}{args:?} writes nothing");
        }
    }
}

#[test]
fn an_unknown_package_key_refuses_with_its_close_match() {
    let project = Project::new("");
    fs::write(
        project.root.join("postretro.toml"),
        "[package]\nnaem = \"game\"\nmod = \"base\"\n",
    )
    .unwrap();
    let output = postretro(
        &project.root,
        &["map", "refs", "content/base/maps/a.map", "door"],
    );
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("unknown key `naem` in `[package]`; did you mean `name`?"),
        "{stderr}"
    );
}

// Research P8: no manifest found is a skip, as before; only a manifest that
// is found and does not read refuses.
#[test]
fn refs_on_a_map_outside_any_project_lists_its_refs() {
    let temp = tempfile::tempdir().expect("temporary folder");
    let map = temp.path().join("a.map");
    fs::write(&map, MAP).unwrap();
    let output = postretro(temp.path(), &["map", "refs", "a.map", "door"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout).contains("target"),
        "{}",
        text(&output.stdout)
    );
}
