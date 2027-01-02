//! Finds a workspace binary for a test that runs it, without recompiling what
//! a full `cargo test` already built. Dev-dependency only.
//! See: `context/lib/testing_guide.md`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};

/// The up-to-date workspace binary `bin`, in the test's own profile and target
/// directory. Cargo decides whether it is current: after a full `cargo test`
/// build this is a check of well under a second, and after a narrower one it
/// compiles what is missing or stale.
///
/// Asked once per process and `bin`; concurrent callers wait for the answer.
pub fn built_binary(bin: &'static str) -> PathBuf {
    static BUILT: Mutex<BTreeMap<&str, PathBuf>> = Mutex::new(BTreeMap::new());
    BUILT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(bin)
        .or_insert_with(|| build(bin))
        .clone()
}

/// Cargo's arguments for `bin`, reporting its path as JSON on stdout.
///
/// `cargo build -p <package> --bin <bin>` enables fewer features than
/// `cargo test`, so it compiles about a hundred crates a second time. These
/// arguments select the whole workspace in test mode, which enables the same
/// features, then narrow to one small integration test of the package that owns
/// `bin`: Cargo builds a package's binaries for its integration tests. A program
/// only tests run is an example, which they name itself. The two builds share
/// every artifact only while `[profile.dev.build-override]` sets `debug`.
pub fn cargo_args(bin: &str) -> [&'static str; 6] {
    let (kind, target) = match bin {
        "prl-build" => ("--test", "reach_verify_env"),
        "scripts-build" => ("--test", "dep_json_cli"),
        "postretro" => ("--test", "map_new"),
        "stand-in-encoder" => ("--example", "stand-in-encoder"),
        _ => panic!("no target is named for {bin}"),
    };
    [
        "test",
        "--workspace",
        "--no-run",
        kind,
        target,
        "--message-format=json-render-diagnostics",
    ]
}

fn build(bin: &str) -> PathBuf {
    let test = std::env::current_exe().expect("the path of this test");
    let profile_folder = profile_folder(&test)
        .unwrap_or_else(|| panic!("no Cargo profile folder above {}", test.display()));
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        // Cargo and rustup read their configuration from the working directory.
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(cargo_args(bin))
        .args(profile_args(profile_folder))
        .arg("--target-dir")
        .arg(profile_folder.parent().expect("the target folder"))
        .output()
        .expect("cargo runs");
    assert!(
        output.status.success(),
        "cargo could not build {bin}:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    executable(&String::from_utf8_lossy(&output.stdout), bin)
        .unwrap_or_else(|| panic!("cargo named no {bin} executable"))
}

/// The folder Cargo wrote `test` under for its profile, as `target/debug`:
/// `deps` or `build` inside it holds the test executables.
fn profile_folder(test: &Path) -> Option<&Path> {
    test.ancestors()
        .find(|folder| {
            folder
                .file_name()
                .is_some_and(|name| name == "deps" || name == "build")
        })?
        .parent()
}

/// Cargo's arguments for the profile whose output folder is `folder`.
fn profile_args(folder: &Path) -> Vec<String> {
    match folder.file_name().and_then(|name| name.to_str()) {
        Some("debug") | None => Vec::new(),
        Some(profile) => vec!["--profile".to_owned(), profile.to_owned()],
    }
}

/// The path in `messages`, Cargo's JSON lines, of the executable `bin`.
fn executable(messages: &str, bin: &str) -> Option<PathBuf> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["target"]["name"] == bin)
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_folder_is_found_from_either_test_executable_layout() {
        for test in [
            "/w/target/debug/deps/user-0123",
            "/w/target/debug/build/user/0123/out/user-0123",
        ] {
            assert_eq!(
                profile_folder(Path::new(test)),
                Some(Path::new("/w/target/debug"))
            );
        }
        assert_eq!(profile_folder(Path::new("/w/bin/user")), None);
    }

    #[test]
    fn binary_is_asked_for_in_the_profile_of_the_running_test() {
        assert!(profile_args(Path::new("/w/target/debug")).is_empty());
        assert_eq!(
            profile_args(Path::new("/w/target/release")),
            ["--profile", "release"]
        );
    }

    #[test]
    fn executable_is_read_from_the_message_naming_the_binary() {
        let messages = r#"{"reason":"compiler-artifact","target":{"name":"tool"},"executable":null}
not json
{"reason":"compiler-artifact","target":{"name":"other"},"executable":"/w/target/debug/other"}
{"reason":"compiler-artifact","target":{"name":"tool"},"executable":"/w/target/debug/tool"}
{"reason":"build-finished","success":true}"#;
        assert_eq!(
            executable(messages, "tool"),
            Some(PathBuf::from("/w/target/debug/tool"))
        );
        assert_eq!(executable(messages, "absent"), None);
    }
}
