//! R-4: `postretro map changes` reads the map's version from the repository
//! that holds the map, wherever the tool runs from. A process test, since a
//! unit test cannot change the working directory safely.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};
use std::process::Command;

const BRUSH: &str = "( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) wall 0 0 0 1 1\n\
( 16 0 0 ) ( 16 0 1 ) ( 16 1 0 ) wall 0 0 0 1 1\n\
( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) wall 0 0 0 1 1\n\
( 0 16 0 ) ( 1 16 0 ) ( 0 16 1 ) wall 0 0 0 1 1\n\
( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) wall 0 0 0 1 1\n\
( 0 0 16 ) ( 0 1 16 ) ( 1 0 16 ) wall 0 0 0 1 1\n";

fn map_text(light_x: u32) -> String {
    format!(
        "// entity 0\n{{\n\"classname\" \"worldspawn\"\n// brush 0\n{{\n{BRUSH}}}\n}}\n\
         // entity 1\n{{\n\"classname\" \"light\"\n\"origin\" \"{light_x} 4 4\"\n}}\n"
    )
}

/// Run git in `folder`, isolated from the machine's configuration.
fn git(folder: &Path, config: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap_or_else(|error| panic!("this test needs `git` on PATH: {error}"));
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository at `root` holding `files`, committed.
fn repository(root: &Path, config: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(root).expect("a folder");
    git(root, config, &["init", "-q"]);
    for (relative, text) in files {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }
    git(root, config, &["add", "-A"]);
    git(root, config, &["commit", "-q", "-m", "one"]);
}

fn changes(cwd: &Path, map: &Path, config: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_postretro"))
        .current_dir(cwd)
        .args(["map", "changes"])
        .arg(map)
        .arg("--json")
        .env("GIT_CONFIG_GLOBAL", config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .expect("the postretro binary runs");
    assert_eq!(
        output.status.code(),
        Some(0),
        "from {}: {}{}",
        cwd.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("one JSON object")
}

#[test]
fn pin_r4_changes_on_one_tracked_map_from_four_places() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let config = folder.path().join("gitconfig");
    std::fs::write(&config, "").expect("an empty git config");
    let repo: PathBuf = folder.path().join("repo");
    repository(&repo, &config, &[("content/dev/maps/x.map", &map_text(4))]);
    // Another repository holding a different file at the same path, so a
    // lookup in the wrong repository reads the wrong blob.
    let other = folder.path().join("other");
    repository(
        &other,
        &config,
        &[("content/dev/maps/x.map", &map_text(900))],
    );
    let outside = folder.path().join("outside");
    std::fs::create_dir_all(&outside).expect("a folder");
    std::fs::write(repo.join("content/dev/maps/x.map"), map_text(40)).expect("an edit");

    let absolute = repo.join("content/dev/maps/x.map");
    let places: [(&Path, PathBuf); 4] = [
        (&repo, PathBuf::from("content/dev/maps/x.map")),
        (&repo.join("content/dev"), PathBuf::from("maps/x.map")),
        (&outside, absolute.clone()),
        (&other, absolute.clone()),
    ];
    for (cwd, map) in &places {
        let value = changes(cwd, map, &config);
        let regions = value["regions"].as_array().expect("regions");
        assert_eq!(regions.len(), 1, "from {}: {value}", cwd.display());
        let group = &regions[0];
        assert_eq!(
            group["added"],
            serde_json::json!([]),
            "from {}: {value}",
            cwd.display()
        );
        assert_eq!(
            group["removed"],
            serde_json::json!([]),
            "from {}: {value}",
            cwd.display()
        );
        let changed = group["changed"].as_array().expect("changed");
        assert_eq!(changed.len(), 1, "from {}: {value}", cwd.display());
        assert_eq!(
            changed[0]["old"],
            "light@4,4,4",
            "from {}: {value}",
            cwd.display()
        );
        assert_eq!(changed[0]["new"], "light@40,4,4");
    }
}
