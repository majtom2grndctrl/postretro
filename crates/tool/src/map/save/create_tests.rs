//! Creating a map file: whole, or not at all, and never over another.
//!
//! See: context/lib/testing_guide.md

use std::fs;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use super::create::{Uncreated, check, create, create_with};

const TEXT: &str = "// Game: Postretro\n";

fn folder() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("a temp dir");
    let map = folder.path().join("hall.map");
    (folder, map)
}

/// The names in `folder`, sorted: a leftover temporary file shows here.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("the folder reads")
        .map(|entry| {
            let name = entry.expect("an entry").file_name();
            name.to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn create_writes_the_whole_file_and_leaves_nothing_beside_it() {
    let (folder, map) = folder();
    assert_eq!(create(&map, TEXT), Ok(()));
    assert_eq!(fs::read_to_string(&map).expect("the map"), TEXT);
    assert_eq!(names(folder.path()), ["hall.map"]);
}

#[test]
fn create_keeps_a_file_that_took_the_name_after_the_check() {
    let (folder, map) = folder();
    let raced = create_with(&map, TEXT, |from, to| {
        fs::write(to, "another program's").expect("the other file writes");
        fs::hard_link(from, to)
    });
    assert_eq!(raced, Err(Uncreated::Exists));
    assert_eq!(
        fs::read_to_string(&map).expect("the file"),
        "another program's"
    );
    assert_eq!(names(folder.path()), ["hall.map"]);
}

#[test]
fn create_without_hard_links_writes_the_file_and_still_replaces_none() {
    let (folder, map) = folder();
    let unlinked = |_: &Path, _: &Path| Err(Error::from(ErrorKind::Unsupported));
    assert_eq!(create_with(&map, TEXT, unlinked), Ok(()));
    assert_eq!(fs::read_to_string(&map).expect("the map"), TEXT);
    assert_eq!(names(folder.path()), ["hall.map"]);

    let raced = folder.path().join("door.map");
    let result = create_with(&raced, TEXT, |_, to| {
        fs::write(to, "another program's").expect("the other file writes");
        Err(Error::from(ErrorKind::Unsupported))
    });
    assert_eq!(result, Err(Uncreated::Exists));
    assert_eq!(
        fs::read_to_string(&raced).expect("the file"),
        "another program's"
    );
    assert_eq!(names(folder.path()), ["door.map", "hall.map"]);
}

#[test]
fn check_tells_a_taken_name_from_a_missing_folder() {
    let (folder, map) = folder();
    assert_eq!(check(&map), Ok(()));
    let nested = map.join("lamp.map");
    let none = folder.path().join("none");
    assert_eq!(
        check(&none.join("lamp.map")),
        Err(Uncreated::NoFolder(none))
    );
    fs::write(&map, TEXT).expect("the map writes");
    assert_eq!(check(&map), Err(Uncreated::Exists));
    assert_eq!(check(&nested), Err(Uncreated::NoFolder(map)));
    // A folder holds the name as a file does.
    assert_eq!(check(folder.path()), Err(Uncreated::Exists));
}

/// A link that leads nowhere is still the author's: writing through it would
/// make a file somewhere else.
#[cfg(unix)]
#[test]
fn create_refuses_a_link_that_leads_nowhere() {
    let (folder, map) = folder();
    std::os::unix::fs::symlink(folder.path().join("gone.map"), &map).expect("a link");
    assert_eq!(create(&map, TEXT), Err(Uncreated::Exists));
    assert_eq!(names(folder.path()), ["hall.map"]);
}
