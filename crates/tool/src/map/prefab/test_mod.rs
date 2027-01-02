//! A mod on disk for the prefab tests: `maps/` beside `prefabs/`, with the
//! textures the maps TrenchBroom saved use, and every verb run on it.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::PathBuf;

use serde_json::Value;

use super::tests::{saved, version_of};
use crate::map::editor::Detection;
use crate::map::output::Output;
use crate::map::verbs::edit::Seams;
use crate::map::verbs::edit::moves_tests::write_png;
use crate::map::verbs::edit::tests::Fixed;

pub(crate) struct Mod {
    root: tempfile::TempDir,
}

impl Mod {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().expect("a temp dir");
        for (texture, width, height) in [
            ("grid64", 64, 64),
            ("wide128x32", 128, 32),
            ("plate32", 32, 32),
        ] {
            let file = root.path().join(format!("textures/test/{texture}.png"));
            write_png(&file, width, height);
        }
        for folder in ["maps", "prefabs"] {
            std::fs::create_dir_all(root.path().join(folder)).expect("a folder");
        }
        Self { root }
    }

    /// `file` of the mod in the host's own separators, as a directory walk
    /// reports it, so a test can look for the path in what a verb prints.
    pub(crate) fn path(&self, file: &str) -> PathBuf {
        self.root.path().join(host_path(file))
    }

    pub(crate) fn write(&self, file: &str, text: &str) {
        std::fs::write(self.path(file), text).expect("writes");
    }

    pub(crate) fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.path(file)).expect("reads")
    }

    /// `postretro map <verb> <words>…`; a word that starts `maps/` or
    /// `prefabs/` is a path of the mod.
    pub(crate) fn run(&self, verb: &str, words: &[&str]) -> Output {
        let word = |word: &&str| -> OsString {
            if word.starts_with("maps/") || word.starts_with("prefabs/") {
                self.path(word).into()
            } else {
                word.into()
            }
        };
        let seams = Seams {
            cache: Some(self.root.path().join(".cache")),
            detector: &Fixed(Detection::NotRunning),
            // No test here asks the compiler anything.
            prl_build: Some(self.path("no-prl-build")),
            stops: Default::default(),
        };
        crate::map::verbs::execute_with(verb, words.iter().map(word).collect(), &seams)
    }

    /// [`Mod::run`] under `--json`: the exit status and the one object.
    pub(crate) fn json(&self, verb: &str, words: &[&str]) -> (i32, Value) {
        let output = self.run(verb, &[words, &["--json"]].concat());
        let value = serde_json::from_str(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}{}", output.stdout, output.stderr));
        (output.code, value)
    }

    /// What `ls` says of each instance of the map: its state and its link's.
    pub(crate) fn states(&self, file: &str) -> Vec<(String, String)> {
        let (_, listed) = self.json("ls", &[file]);
        let groups = listed["files"][0]["groups"].as_array().expect("groups");
        let instances = groups.iter().filter_map(|group| group.get("instance"));
        let word = |value: &Value| value.as_str().expect("a word").to_string();
        instances
            .map(|instance| (word(&instance["state"]), word(&instance["link_state"])))
            .collect()
    }

    /// The states of the copies, where each is its link's too.
    pub(crate) fn alike(&self, file: &str) -> Vec<String> {
        let states = self.states(file).into_iter();
        states
            .map(|(own, link)| {
                assert_eq!(own, link);
                own
            })
            .collect()
    }
}

/// `file`, written with `/`, in the host's own separators.
fn host_path(file: &str) -> PathBuf {
    file.split('/').collect()
}

/// `file` of a mod, such as `maps/hall.map`, as the end of a path a verb
/// prints. In a command the path is a shell word, which may end in a quote.
pub(crate) fn as_printed(file: &str) -> String {
    host_path(file).display().to_string()
}

/// The words of a command whose only quotes are single ones. A mod's path may
/// hold a space, as where a Windows user's name does, so no test splits at one.
pub(crate) fn command_words(command: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    for (at, part) in command.split('\'').enumerate() {
        if at % 2 == 1 {
            words.last_mut().expect("a word").push_str(part);
            continue;
        }
        for (at, part) in part.split(' ').enumerate() {
            if at > 0 {
                words.push(String::new());
            }
            words.last_mut().expect("a word").push_str(part);
        }
    }
    words
}

/// The map TrenchBroom saved as `name`, its made-up versions replaced by the
/// one `prefab` has.
pub(crate) fn saved_at(name: &str, prefab: &str) -> String {
    saved(name).replace("a1b2c3d4e", &version_of(prefab))
}
