//! The lost-write record: what it reports after an editor save, a partial
//! save and a revert, and that one map keeps one record under any path.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::document::Document;
use super::lost_write::{
    Change, Loss, LostObject, ObjectText, WrittenObject, cache_root_from, lost, store,
};
use super::test_maps::{entity, map, parse, plain, worldspawn};

fn light(power: &str) -> String {
    entity(
        1,
        &[
            ("classname", "light"),
            ("origin", "0 0 0"),
            ("light", power),
        ],
        &[],
    )
}

fn info_null() -> String {
    entity(2, &[("classname", "info_null"), ("origin", "128 0 0")], &[])
}

fn brush_a() -> String {
    plain([0.0; 3], [64.0; 3])
}

fn brush_b() -> String {
    plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0])
}

/// Before the write: brush A, a light at 200, an `info_null`.
fn before() -> String {
    map(&[worldspawn(&[brush_a()]), light("200"), info_null()])
}

/// The write added brush B, set the light to 300 and removed the
/// `info_null`.
fn after() -> String {
    map(&[worldspawn(&[brush_a(), brush_b()]), light("300")])
}

fn entity_object(
    document: &Document,
    at: usize,
    change: Change,
    descriptor: &str,
) -> WrittenObject {
    let entity = &document.entities[at];
    WrittenObject {
        change,
        descriptor: descriptor.to_string(),
        object: ObjectText::Entity {
            keys: entity.properties.clone(),
            brushes: entity
                .brushes
                .iter()
                .map(|brush| document.brush_text(brush))
                .collect(),
        },
    }
}

fn brush_object(
    document: &Document,
    at: (usize, usize),
    change: Change,
    descriptor: &str,
) -> WrittenObject {
    let owner = &document.entities[at.0];
    WrittenObject {
        change,
        descriptor: descriptor.to_string(),
        object: ObjectText::Brush {
            owner_classname: owner.classname().to_string(),
            text: document.brush_text(&owner.brushes[at.1]),
        },
    }
}

/// A map file on disk and a cache root, both temporary.
struct Fixture {
    _folder: tempfile::TempDir,
    map: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let map = folder.path().join("a.map");
        let root = folder.path().join("cache");
        fs::write(&map, after()).expect("the map writes");
        Self {
            _folder: folder,
            map,
            root,
        }
    }

    /// Record the write `before()` → `after()`.
    fn store_write(&self) {
        let (old, new) = (parse(&before()), parse(&after()));
        store(
            &self.root,
            &self.map,
            &new,
            vec![
                brush_object(&new, (0, 1), Change::Added, "brush[64,0,0 128,64,64]"),
                entity_object(&new, 1, Change::Changed, "light@0,0,0"),
                entity_object(&old, 2, Change::Removed, "info_null@128,0,0"),
            ],
        );
    }

    /// The loss a run reports when the file holds `text`.
    fn lost_with(&self, text: &str) -> Option<Loss> {
        fs::write(&self.map, text).expect("the map writes");
        lost(&self.root, &self.map, &parse(text), text)
    }

    fn records(&self) -> Vec<PathBuf> {
        match fs::read_dir(self.root.join("map-writes")) {
            Ok(entries) => entries
                .map(|entry| entry.expect("an entry").path())
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

fn changes(loss: &Loss) -> Vec<(Change, &str)> {
    loss.objects
        .iter()
        .map(|object| (object.change, object.descriptor.as_str()))
        .collect()
}

#[test]
fn lost_write_reports_nothing_while_the_file_is_as_written() {
    let fixture = Fixture::new();
    fixture.store_write();
    assert_eq!(fixture.lost_with(&after()), None);
}

// O4: an editor save renumbers comments, reorders entities, keys and faces,
// rewrites number text, and the author edits other objects.
#[test]
fn lost_write_reports_nothing_when_an_editor_save_kept_the_write() {
    let fixture = Fixture::new();
    fixture.store_write();
    let reordered_light = entity(
        3,
        &[
            ("light", "300"),
            ("classname", "light"),
            ("origin", "0 0 0"),
        ],
        &[],
    );
    let b = brush_b();
    let faces: Vec<&str> = b.lines().rev().collect();
    let b_reordered = format!("{}\n", faces.join("\n")).replace("( 64 0 0 )", "( 64.0 0 -0 )");
    let saved = map(&[
        worldspawn(&[
            plain([0.0, 0.0, 128.0], [64.0, 64.0, 192.0]),
            b_reordered,
            brush_a(),
        ]),
        entity(
            1,
            &[("classname", "info_player_start"), ("origin", "8 8 8")],
            &[],
        ),
        reordered_light,
    ]);
    assert_ne!(saved, after());
    assert_eq!(fixture.lost_with(&saved), None);
}

// O5: the save kept the light's new value and dropped brush B.
#[test]
fn lost_write_lists_only_the_edits_a_save_dropped() {
    let fixture = Fixture::new();
    fixture.store_write();
    let saved = map(&[worldspawn(&[brush_a()]), light("300")]);
    let loss = fixture.lost_with(&saved).expect("brush B is lost");
    assert_eq!(
        loss.objects,
        vec![LostObject {
            change: Change::Added,
            descriptor: "brush[64,0,0 128,64,64]".to_string(),
            owner_classname: Some("worldspawn".to_string()),
        }]
    );
    assert!(!loss.reverted);
    let warning = loss.warning("maps/a.map");
    assert!(
        warning.starts_with("postretro map: maps/a.map: warning: part of the last write"),
        "{warning}"
    );
    assert!(warning.contains("missing or reverted"), "{warning}");
    assert!(
        warning.contains("\n  added: 'brush[64,0,0 128,64,64]' in worldspawn\n"),
        "{warning}"
    );
}

// O11: a checkout to before the write loses every object, and the warning
// repeats on each run until a write replaces the record.
#[test]
fn lost_write_reports_a_reverted_file_on_every_run() {
    let fixture = Fixture::new();
    fixture.store_write();
    for _ in 0..2 {
        let loss = fixture.lost_with(&before()).expect("the write is lost");
        assert!(loss.reverted);
        assert_eq!(
            changes(&loss),
            vec![
                (Change::Added, "brush[64,0,0 128,64,64]"),
                (Change::Changed, "light@0,0,0"),
                (Change::Removed, "info_null@128,0,0"),
            ]
        );
        let warning = loss.warning("a.map");
        assert!(warning.contains("missing or reverted"), "{warning}");
        assert!(warning.contains("information, not an error"), "{warning}");
        assert!(
            warning.contains("\n  removed: info_null@128,0,0\n"),
            "{warning}"
        );
    }
    assert_eq!(fixture.records().len(), 1);
}

#[test]
fn lost_write_reports_a_removed_entity_that_came_back() {
    let fixture = Fixture::new();
    fixture.store_write();
    let saved = map(&[
        worldspawn(&[brush_a(), brush_b()]),
        light("300"),
        info_null(),
    ]);
    let loss = fixture.lost_with(&saved).expect("the info_null is back");
    assert_eq!(changes(&loss), vec![(Change::Removed, "info_null@128,0,0")]);
    assert!(!loss.reverted);
}

// Removing one of two stacked duplicate brushes leaves an equal twin; the
// twin is not the removed brush come back.
#[test]
fn lost_write_counts_equal_twins_of_a_removed_brush() {
    let fixture = Fixture::new();
    let old = parse(&map(&[worldspawn(&[brush_a(), brush_a()])]));
    let new = parse(&map(&[worldspawn(&[brush_a()])]));
    store(
        &fixture.root,
        &fixture.map,
        &new,
        vec![brush_object(
            &old,
            (0, 1),
            Change::Removed,
            "brush[0,0,0 64,64,64]~2",
        )],
    );
    let saved = format!("{}// saved again\n", new.print());
    assert_eq!(fixture.lost_with(&saved), None);
    let doubled = old.print();
    let loss = fixture.lost_with(&doubled).expect("the twin is back");
    assert_eq!(
        changes(&loss),
        vec![(Change::Removed, "brush[0,0,0 64,64,64]~2")]
    );
}

#[test]
fn lost_write_second_store_replaces_the_record() {
    let fixture = Fixture::new();
    fixture.store_write();
    // A later write leaves the reverted text as its own result.
    let reverted = parse(&before());
    store(
        &fixture.root,
        &fixture.map,
        &reverted,
        vec![entity_object(&reverted, 1, Change::Changed, "light@0,0,0")],
    );
    assert_eq!(fixture.records().len(), 1);
    assert_eq!(fixture.lost_with(&before()), None);
    let loss = fixture
        .lost_with(&after())
        .expect("the second write is lost");
    assert_eq!(changes(&loss), vec![(Change::Changed, "light@0,0,0")]);
}

#[cfg(unix)]
#[test]
fn lost_write_symlink_and_relative_path_share_one_record() {
    let fixture = Fixture::new();
    fixture.store_write();
    let link = fixture.map.with_file_name("link.map");
    std::os::unix::fs::symlink(&fixture.map, &link).expect("the link is made");
    let text = before();
    fs::write(&fixture.map, &text).expect("the map writes");
    let through_link = lost(&fixture.root, &link, &parse(&text), &text);
    assert!(through_link.is_some_and(|loss| loss.reverted));

    // `..` past the root stays at the root, so climbing out of the working
    // directory by its depth reaches `/` from anywhere.
    let working = std::env::current_dir().expect("a working directory");
    let mut relative: PathBuf = working.components().skip(1).map(|_| "..").collect();
    relative.push(fixture.map.strip_prefix("/").expect("an absolute path"));
    assert!(relative.is_relative());
    let new = parse(&after());
    store(
        &fixture.root,
        &relative,
        &new,
        vec![entity_object(&new, 1, Change::Changed, "light@0,0,0")],
    );
    assert_eq!(fixture.records().len(), 1);
    let loss = lost(&fixture.root, &link, &parse(&text), &text).expect("the relative write");
    assert_eq!(changes(&loss), vec![(Change::Changed, "light@0,0,0")]);
}

#[test]
fn lost_write_corrupt_or_unwritable_record_reads_as_none() {
    let fixture = Fixture::new();
    fixture.store_write();
    let [record]: [PathBuf; 1] = fixture.records().try_into().expect("one record");
    fs::write(&record, "{\"version\":1,\"map\":").expect("the record is overwritten");
    assert_eq!(fixture.lost_with(&before()), None);

    // A cache root that is a file: nothing stores, nothing panics.
    let blocked = fixture.map.with_file_name("blocked");
    fs::write(&blocked, "").expect("the file writes");
    let new = parse(&after());
    store(
        &blocked,
        &fixture.map,
        &new,
        vec![entity_object(&new, 1, Change::Changed, "light@0,0,0")],
    );
    assert_eq!(
        lost(&blocked, &fixture.map, &parse(&before()), &before()),
        None
    );
}

#[test]
fn lost_write_missing_map_stores_and_reports_nothing() {
    let fixture = Fixture::new();
    let missing = fixture.map.with_file_name("missing.map");
    let new = parse(&after());
    store(&fixture.root, &missing, &new, Vec::new());
    assert!(fixture.records().is_empty());
    assert_eq!(lost(&fixture.root, &missing, &new, &after()), None);
}

#[test]
fn cache_root_prefers_the_override_else_the_user_cache() {
    assert_eq!(
        cache_root_from(Some(OsString::from("/tmp/cache"))),
        Some(PathBuf::from("/tmp/cache"))
    );
    if let Some(root) = cache_root_from(Some(OsString::new())) {
        assert_eq!(root.file_name(), Some(Path::new("postretro").as_os_str()));
    }
}
