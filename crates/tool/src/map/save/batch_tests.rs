//! The multi-map save: the pre-check on every changed map before the first
//! write, maps the run leaves unchanged never tested or written, and a
//! write that fails partway.
//!
//! See: context/lib/testing_guide.md

use std::fs;
use std::path::Path;

use super::batch::{Batch, Saved, Unsaved};
use crate::map::document::Document;
use crate::map::edit::Finished;
use crate::map::test_maps::{map, plain, worldspawn};

fn before() -> String {
    map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])])
}

/// `before` with every face renamed.
fn after() -> String {
    before().replace(" wall ", " stone ")
}

/// Write `before` at `folder/name` and add it to `batch`, planned to change
/// to `after` when `changes`.
fn add(batch: &mut Batch, folder: &Path, name: &str, changes: bool) -> String {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().expect("a folder")).expect("the folder makes");
    fs::write(&path, before()).expect("the map writes");
    let opened = super::open(&path).expect("the map opens");
    let read = Document::parse(opened.text.clone()).expect("the map parses");
    let planned = changes.then(|| Finished {
        text: after(),
        doc: Document::parse(after()).expect("the plan parses"),
    });
    let name = path.display().to_string();
    batch.add(name.clone(), opened, read, planned);
    name
}

fn text(path: &str) -> String {
    fs::read_to_string(path).expect("the map reads")
}

fn set_read_only(path: &str) {
    let mut permissions = fs::metadata(path).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions).expect("read-only");
}

/// RT-1: the second of three changed maps is read-only, so the pre-check
/// refuses before the first write and names it alone.
#[test]
fn batch_writes_nothing_when_a_changed_map_is_read_only() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let mut batch = Batch::new(None);
    let maps: Vec<String> = ["a.map", "b.map", "c.map"]
        .iter()
        .map(|name| add(&mut batch, folder.path(), name, true))
        .collect();
    set_read_only(&maps[1]);

    let refused = batch.save().expect_err("the read-only map refuses");
    assert_eq!(
        refused,
        [Unsaved {
            file: 1,
            message: "the file is read-only; nothing written".to_string()
        }]
    );
    for map in &maps {
        assert_eq!(text(map), before(), "{map} was written");
    }
}

/// RT-1: a map changed on disk after the run read it refuses every write.
#[test]
fn batch_writes_nothing_when_a_changed_map_changed_on_disk() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let mut batch = Batch::new(None);
    let maps: Vec<String> = ["a.map", "b.map", "c.map"]
        .iter()
        .map(|name| add(&mut batch, folder.path(), name, true))
        .collect();
    let saved_meanwhile = format!("{}// an editor save\n", before());
    fs::write(&maps[1], &saved_meanwhile).expect("the map writes");

    let refused = batch.save().expect_err("the changed map refuses");
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].file, 1);
    assert!(
        refused[0].message.contains("changed on disk"),
        "{refused:?}"
    );
    assert_eq!(text(&maps[0]), before());
    assert_eq!(text(&maps[1]), saved_meanwhile);
    assert_eq!(text(&maps[2]), before());
}

/// RT-4: a map the run does not change takes no save test and is not
/// written, read-only or not; a plan that prints the map's own text
/// changes nothing either.
#[test]
fn batch_tests_and_writes_only_the_maps_it_changes() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let mut batch = Batch::new(None);
    let a = add(&mut batch, folder.path(), "a.map", true);
    let b = add(&mut batch, folder.path(), "b.map", true);
    let c = add(&mut batch, folder.path(), "c.map", false);
    set_read_only(&c);
    let same = folder.path().join("d.map");
    fs::write(&same, before()).expect("the map writes");
    let opened = super::open(&same).expect("the map opens");
    let read = Document::parse(opened.text.clone()).expect("the map parses");
    let unchanged = Finished {
        text: before(),
        doc: read.clone(),
    };
    batch.add(same.display().to_string(), opened, read, Some(unchanged));

    let changes: Vec<bool> = batch.files().iter().map(|file| file.changes()).collect();
    assert_eq!(changes, [true, true, false, false]);
    assert_eq!(batch.check(), []);
    assert_eq!(
        batch.save().expect("the save runs"),
        Saved {
            written: vec![0, 1],
            failed: None
        }
    );
    assert_eq!(text(&a), after());
    assert_eq!(text(&b), after());
    assert_eq!(text(&c), before());
}

/// RT-6: a folder that refuses the temporary file passes the pre-check and
/// fails at its write; the maps before it stay written, the ones after it
/// are not tried, and the failure says only that map was left as it was.
#[cfg(unix)]
#[test]
fn batch_stops_at_a_failed_write_and_reports_the_maps_written() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().expect("a temp dir");
    let mut batch = Batch::new(None);
    let a = add(&mut batch, folder.path(), "one/a.map", true);
    let b = add(&mut batch, folder.path(), "two/b.map", true);
    let c = add(&mut batch, folder.path(), "three/c.map", true);
    let locked = folder.path().join("two");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).expect("chmod");
    // Root writes into any folder: nothing to observe then.
    let binds = fs::File::create_new(locked.join("probe")).is_err();

    if binds {
        assert_eq!(batch.check(), [], "the pre-check does not test the folder");
        let saved = batch.save().expect("the pre-check passes");
        assert_eq!(saved.written, [0]);
        let failed = saved.failed.expect("the second write fails");
        assert_eq!(failed.file, 1);
        assert!(failed.message.ends_with("; left as it was"), "{failed:?}");
        assert!(!failed.message.contains("nothing written"), "{failed:?}");
        assert_eq!(text(&a), after());
        assert_eq!(text(&b), before());
        assert_eq!(text(&c), before());
    }
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("chmod");
}
