//! Gates on what the docs and the other binaries say about the install:
//! every documented command runs from a bundle, no doc keeps the manual
//! copy, and only this tool reads `[trenchbroom]`.
//!
//! See: context/lib/build_pipeline.md §SDK bundle · §The project marker

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::editor_process::{Detection, Detector};

use super::apply::SystemLinker;
use super::install::{Seams, execute};

struct Quiet;

impl Detector for Quiet {
    fn detect(&self) -> Detection {
        Detection::NotRunning
    }
}

/// The workspace root, read at run time: the tool's sources may not bake a
/// path in at compile time.
fn workspace() -> PathBuf {
    PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it for tests"))
        .join("../..")
}

fn doc(name: &str) -> String {
    fs::read_to_string(workspace().join("docs").join(name)).expect("the doc reads")
}

/// The fenced blocks of `language` in `text`.
fn blocks(text: &str, language: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        match &mut current {
            Some(block) if trimmed.starts_with("```") => {
                found.push(std::mem::take(block));
                current = None;
            }
            Some(block) => {
                block.push_str(trimmed);
                block.push('\n');
            }
            None if trimmed == format!("```{language}") => current = Some(String::new()),
            None => {}
        }
    }
    found
}

/// The section of `text` under `heading`, up to the next heading of its
/// level or above.
fn section<'a>(text: &'a str, heading: &str) -> &'a str {
    let start = text.find(heading).expect("the heading is there");
    let level = heading
        .chars()
        .take_while(|character| *character == '#')
        .count();
    let body = &text[start + heading.len()..];
    let end = body
        .lines()
        .filter(|line| {
            let hashes = line
                .chars()
                .take_while(|character| *character == '#')
                .count();
            hashes > 0 && hashes <= level && line[hashes..].starts_with(' ')
        })
        .find_map(|line| body.find(line))
        .unwrap_or(body.len());
    &body[..end]
}

/// Each `bin/postretro trenchbroom` command in the level design doc runs, as
/// written, against a bundle-shaped install and a project carrying the
/// documented `[trenchbroom]` table.
#[test]
fn docs_level_design_trenchbroom_commands_run_from_a_bundle() {
    let text = doc("level_design.md");
    let setup = section(&text, "### Setting Up TrenchBroom");
    let commands: Vec<String> = blocks(setup, "bash")
        .iter()
        .flat_map(|block| block.lines().map(str::to_string).collect::<Vec<_>>())
        .filter(|line| line.starts_with("bin/postretro trenchbroom"))
        .collect();
    assert!(commands.len() >= 2, "{commands:?}");
    let table = blocks(setup, "toml")
        .into_iter()
        .find(|block| block.contains("[trenchbroom]"))
        .expect("the doc shows the table");

    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let sdk = root.join("bundle/sdk/TrenchBroom");
    fs::create_dir_all(sdk.join("assets")).unwrap();
    for name in ["GameConfig.cfg", "postretro.fgd"] {
        fs::copy(
            workspace().join("sdk/TrenchBroom").join(name),
            sdk.join(name),
        )
        .unwrap();
    }
    let project = root.join("game");
    fs::create_dir_all(project.join("content/base")).unwrap();
    fs::write(
        project.join("postretro.toml"),
        format!("[package]\nname = \"game\"\nmod = \"base\"\n{table}"),
    )
    .unwrap();
    for entry in toml::from_str::<toml::Table>(&table).unwrap()["trenchbroom"]["definitions"]
        .as_array()
        .unwrap()
    {
        let path = project.join(entry.as_str().unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "// the project's classes\n").unwrap();
    }

    for command in &commands {
        assert!(
            !command.contains("cargo") && !command.contains("content/dev"),
            "{command}"
        );
        let words: Vec<&str> = command.split_whitespace().collect();
        assert_eq!(
            &words[..3],
            ["bin/postretro", "trenchbroom", "install"],
            "{command}"
        );
        let mut args: Vec<OsString> = words[3..].iter().map(OsString::from).collect();
        args.extend(
            ["--install-root", "../bundle", "--trenchbroom-dir", "../tb"]
                .iter()
                .map(OsString::from),
        );
        let output = execute(
            &args,
            &project,
            &Seams {
                detector: &Quiet,
                linker: &SystemLinker,
                before_step: &|_| Ok(()),
            },
        )
        .unwrap_or_else(|error| panic!("{command}: {error}"));
        assert_eq!(output.code, 0, "{command}: {output:?}");
    }
}

#[test]
fn docs_name_the_install_command_and_keep_no_manual_copy() {
    let modding = doc("modding.md");
    assert!(
        modding.contains("bin/postretro trenchbroom install"),
        "modding.md names the command"
    );
    for manual in ["into TrenchBroom's games folder", "set its game path"] {
        assert!(
            !modding.contains(manual),
            "modding.md still says {manual:?}"
        );
    }

    let changelog = doc("changelog.md");
    // The whole file: a release renames `## Unreleased`, so the entries move
    // under a version heading and stay there.
    for entry in ["postretro trenchbroom install", "`postretro.toml` refuses"] {
        assert!(changelog.contains(entry), "changelog.md names {entry:?}");
    }

    let external = doc("external-projects.md");
    assert!(
        no_manual_copy(&external),
        "external-projects.md copies sdk/TrenchBroom/"
    );
    assert!(
        external.contains("trenchbroom install"),
        "external-projects.md names the command"
    );
}

/// Whether `text` names no copy of the SDK's TrenchBroom game: no line, or
/// sentence across a wrapped line, pairs `sdk/TrenchBroom/` with a copy.
pub(super) fn no_manual_copy(text: &str) -> bool {
    let flat = text.replace('\n', " ");
    !flat.split(". ").any(|sentence| {
        let lower = sentence.to_ascii_lowercase();
        (lower.contains("sdk/trenchbroom/") || lower.contains("trenchbroom game"))
            && (lower.contains("copy") || lower.contains("copying"))
    })
}

/// The engine learns nothing about `postretro.toml`, and the compiler reads
/// no editor settings: only this tool reads `[trenchbroom]`.
#[test]
fn engine_and_compiler_read_no_trenchbroom_table() {
    let mut offenders = Vec::new();
    for crate_dir in ["crates/postretro/src", "crates/level-compiler/src"] {
        scan(&workspace().join(crate_dir), &mut offenders);
    }
    assert!(offenders.is_empty(), "{offenders:?}");
}

fn scan(directory: &Path, offenders: &mut Vec<String>) {
    for entry in fs::read_dir(directory).expect("the crate's sources list") {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path, offenders);
            continue;
        }
        if path.extension().and_then(|extension| extension.to_str()) != Some("rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            if ["\"trenchbroom\"", "[trenchbroom", "face_defaults"]
                .iter()
                .any(|needle| line.contains(needle))
            {
                let relative: Vec<String> = path
                    .strip_prefix(workspace())
                    .unwrap_or(&path)
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect();
                offenders.push(format!("{}:{}", relative.join("/"), number + 1));
            }
        }
    }
}
