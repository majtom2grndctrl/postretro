//! A project of the compiler's leak fixtures, and `postretro map` run on it.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

use serde_json::Value;

use crate::support::{postretro, prl_build};

/// Every write of an executable and every start of a child goes through here,
/// one at a time. A child started mid-write inherits the write handle until it
/// execs, and running the new file meanwhile fails with "text file busy".
/// `prl_build`'s cargo needs no turn: every test waits for it before writing.
pub fn write_or_spawn<T>(work: impl FnOnce() -> T) -> T {
    static TURN: Mutex<()> = Mutex::new(());
    let _guard = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    work()
}

/// A project folder holding the named fixtures under `maps/`.
pub struct Project {
    pub root: tempfile::TempDir,
}

impl Project {
    pub fn with(fixtures: &[&str]) -> Self {
        prl_build();
        let root = tempfile::tempdir().expect("a temp dir");
        std::fs::create_dir_all(root.path().join("maps")).expect("a maps folder");
        let project = Self { root };
        for name in fixtures {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../level-compiler/tests/fixtures/leaks/{name}.map"));
            std::fs::copy(source, project.map(name)).expect("the fixture copies");
        }
        project
    }

    /// Map `name`, joined one part at a time: the spelling a directory walk
    /// reports, so a test can compare it with a printed path on any host.
    pub fn map(&self, name: &str) -> PathBuf {
        self.root.path().join("maps").join(format!("{name}.map"))
    }

    /// `postretro map <verb> <maps/name.map> <rest>…`.
    pub fn run(&self, verb: &str, name: &str, rest: &[&str]) -> Output {
        self.run_with(postretro(), verb, name, rest)
    }

    pub fn run_with(&self, binary: &Path, verb: &str, name: &str, rest: &[&str]) -> Output {
        let mut command = Command::new(binary);
        command
            .args(["map", verb])
            .arg(self.map(name))
            .args(rest)
            .current_dir(self.root.path())
            .env("POSTRETRO_MAP_CACHE_DIR", self.root.path().join(".cache"))
            // A caller's filter must not hide what a verb reads in the log.
            .env("RUST_LOG", "error")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Only the start takes a turn, so the runs themselves still overlap.
        write_or_spawn(|| command.spawn())
            .and_then(|child| child.wait_with_output())
            .expect("postretro runs")
    }

    /// [`Project::run`] under `--json`: the exit status and the one object.
    pub fn json(&self, verb: &str, name: &str, rest: &[&str]) -> (i32, Value) {
        let output = self.run(verb, name, &[rest, &["--json"]].concat());
        (
            output.status.code().expect("an exit status"),
            json_of(&output),
        )
    }
}

pub fn json_of(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "one JSON object ({error}):\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}
