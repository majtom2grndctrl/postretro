//! `map merge-brushes` as a caller meets it: exit status, stdout, stderr,
//! and what happens to the file.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::Path;

use serde_json::{Value, json};

use crate::map::output::Output;
use crate::map::test_maps::{map, plain, worldspawn};

fn execute(args: &[&str]) -> Output {
    crate::map::execute(args.iter().map(OsString::from).collect())
}

/// Two boxes that merge into one.
fn mergeable() -> String {
    map(&[worldspawn(&[
        plain([0.0; 3], [64.0; 3]),
        plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0]),
    ])])
}

fn write(directory: &Path, name: &str, contents: impl AsRef<[u8]>) -> String {
    let path = directory.join(name);
    std::fs::write(&path, contents).expect("the fixture writes");
    path.to_str().expect("utf-8 path").to_string()
}

/// Stdout as the one JSON object `--json` promises.
fn object(output: &Output) -> Value {
    assert_eq!(output.stdout.matches('\n').count(), 1, "{output:?}");
    let value: Value = serde_json::from_str(&output.stdout).expect("stdout is JSON");
    assert!(value.is_object(), "{output:?}");
    value
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .expect("the directory lists")
        .map(|entry| entry.expect("an entry").file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn json_reports_a_check_and_a_write() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = write(directory.path(), "level.map", mergeable());
    let report = |written: bool, before: u32, after: u32, merged: Value| {
        json!({
            "file": path,
            "written": written,
            "brushes_before": before,
            "brushes_after": after,
            "merged": merged,
            "linked_groups": {
                "requested": false,
                "link_ids": 0,
                "brushes": 0,
                "mergeable": 0,
                "irregular_brushes": 0,
            },
            "not_solid": 0,
        })
    };

    let check = execute(&["merge-brushes", &path, "--check", "--json"]);
    assert_eq!((check.code, check.stderr.as_str()), (1, ""));
    assert_eq!(
        object(&check),
        report(false, 2, 1, json!({"worldspawn": 1}))
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), mergeable());

    let done = execute(&["merge-brushes", "--json", &path]);
    assert_eq!((done.code, done.stderr.as_str()), (0, ""));
    assert_eq!(object(&done), report(true, 2, 1, json!({"worldspawn": 1})));

    let again = execute(&["merge-brushes", &path, "--json"]);
    assert_eq!(again.code, 0);
    assert_eq!(object(&again), report(false, 1, 1, json!({})));
}

#[test]
fn json_reports_bad_input_as_an_object_and_exits_two() {
    let directory = tempfile::tempdir().expect("tempdir");
    let broken = write(
        directory.path(),
        "broken.map",
        "{\n\"classname\" \"worldspawn\"\n{\npatchDef2\n}\n}\n",
    );
    let output = execute(&["merge-brushes", &broken, "--json"]);
    assert_eq!(output.code, 2);
    let value = object(&output);
    assert_eq!(value["file"], json!(broken));
    assert_eq!(value["error"]["kind"], "input");
    let message = value["error"]["message"].as_str().expect("a message");
    assert!(message.starts_with("line 4: "), "{message}");
    // People read the same failure on stderr, the path as typed, one prefix.
    assert_eq!(
        output.stderr,
        format!("postretro-tool map: {broken}: {message}\n")
    );

    let missing = directory.path().join("absent.map");
    let output = execute(&["merge-brushes", "--json", missing.to_str().unwrap()]);
    assert_eq!(output.code, 2);
    assert_eq!(object(&output)["error"]["kind"], "input");

    // Bad arguments name no file.
    for args in [
        &["merge-brushes", "--json"][..],
        &["merge-brushes", "--json", "--force", &broken],
        &["merge-brushes", "--json", &broken, &broken],
    ] {
        let output = execute(args);
        assert_eq!(output.code, 2, "{args:?}");
        let value = object(&output);
        assert_eq!(value["file"], Value::Null);
        assert_eq!(value["error"]["kind"], "input");
        assert_eq!(output.stderr.matches("--help").count(), 1, "{output:?}");
        assert!(!output.stderr.contains("USAGE"), "{output:?}");
    }
}

#[test]
fn without_json_a_failure_prints_nothing_on_stdout() {
    let directory = tempfile::tempdir().expect("tempdir");
    let empty = write(directory.path(), "empty.map", "// nothing yet\n");
    let output = execute(&["merge-brushes", &empty]);
    assert_eq!(output.code, 2);
    assert_eq!(output.stdout, "");
    assert_eq!(
        output.stderr,
        format!("postretro-tool map: {empty}: the file holds no entity; not a map\n")
    );
}

#[test]
fn files_that_are_not_editable_maps_exit_two_and_say_why() {
    let directory = tempfile::tempdir().expect("tempdir");
    let world = "{\n\"classname\" \"worldspawn\"\n}\n";
    let cases: [(&str, Vec<u8>, &str); 6] = [
        ("empty.map", Vec::new(), "no entity"),
        ("comments.map", b"// Game: Generic\n".to_vec(), "no entity"),
        (
            "mac.map",
            world.replace('\n', "\r").into_bytes(),
            "bare carriage returns",
        ),
        (
            "bom.map",
            format!("\u{feff}{world}").into_bytes(),
            "line 1: the file starts with a byte-order mark",
        ),
        (
            "twice.map",
            b"{\n\"classname\" \"worldspawn\"\n\"classname\" \"light\"\n}\n".to_vec(),
            "line 3: the key \"classname\" appears twice",
        ),
        ("latin.map", vec![b'{', 0xe9, b'}'], "not UTF-8"),
    ];
    for (name, contents, expected) in cases {
        let path = write(directory.path(), name, &contents);
        let output = execute(&["merge-brushes", &path]);
        assert_eq!(output.code, 2, "{name}");
        assert!(
            output.stderr.contains(expected),
            "{name}: {}",
            output.stderr
        );
        assert_eq!(std::fs::read(&path).unwrap(), contents, "{name}");
    }
}

#[test]
fn help_prints_the_usage_and_exits_zero() {
    let help = execute(&["--help"]);
    assert_eq!(help.code, 0);
    assert!(help.stdout.contains("USAGE:"));
    assert_eq!(help.stderr, "");
    for args in [
        &["merge-brushes", "--help"][..],
        &["merge-brushes", "-h"],
        &["merge-brushes", "level.map", "--json", "--help"],
        &["help"],
    ] {
        assert_eq!(execute(args), help, "{args:?}");
    }
}

#[test]
fn a_refusal_exits_one_with_a_json_object_when_asked() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = write(directory.path(), "level.map", mergeable());
    // Another process's temporary file sits where this run's would go.
    let squatter = format!(".level.map.{}.tmp", std::process::id());
    write(directory.path(), &squatter, "not ours");

    let output = execute(&["merge-brushes", &path, "--json"]);
    assert_eq!(output.code, 1);
    let value = object(&output);
    assert_eq!(value["file"], json!(path));
    assert_eq!(value["error"]["kind"], "refused");
    let message = value["error"]["message"].as_str().expect("a message");
    assert!(message.ends_with("nothing written"), "{message}");
    assert_eq!(
        output.stderr,
        format!("postretro-tool map: {path}: {message}\n")
    );

    // The map is untouched, and so is the file this run did not create.
    assert_eq!(std::fs::read_to_string(&path).unwrap(), mergeable());
    assert_eq!(names(directory.path()), [squatter.as_str(), "level.map"]);
    let squatter = directory.path().join(squatter);
    assert_eq!(std::fs::read_to_string(squatter).unwrap(), "not ours");
}

#[cfg(unix)]
#[test]
fn a_read_only_map_is_refused_and_left_as_it_was() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("tempdir");
    let path = write(directory.path(), "level.map", mergeable());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).expect("chmod");

    // Looking is allowed.
    assert_eq!(execute(&["merge-brushes", &path, "--check"]).code, 1);

    let output = execute(&["merge-brushes", &path]);
    assert_eq!(output.code, 1);
    assert_eq!(output.stdout, "");
    assert_eq!(
        output.stderr,
        format!("postretro-tool map: {path}: the file is read-only; nothing written\n")
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), mergeable());
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o444);
    assert_eq!(names(directory.path()), ["level.map"]);
}
