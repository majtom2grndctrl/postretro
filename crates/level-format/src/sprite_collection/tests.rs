// Tests: finding and listing sprite collections on a real directory tree, and
// the content address over their frames.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// A texture root of its own, removed on drop. Each file holds its own path.
struct TextureRoot(PathBuf);

impl TextureRoot {
    fn new(files: &[&str]) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "postretro_sprite_collection_{}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&root).expect("fixture root must be created");
        let root = Self(root);
        for file in files {
            root.write(file, file.as_bytes());
        }
        root
    }

    fn write(&self, file: &str, contents: &[u8]) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).expect("fixture folder must be created");
        fs::write(path, contents).expect("fixture file must be written");
    }

    fn find(&self, name: &str) -> Option<SpriteCollection> {
        find_sprite_collection(&[&self.0], name)
    }

    /// Paths under this root, `/` between folders.
    fn relative(&self, paths: &[PathBuf]) -> Vec<String> {
        paths
            .iter()
            .map(|path| {
                path.strip_prefix(&self.0)
                    .expect("the path is under this root")
                    .to_str()
                    .unwrap()
                    .replace('\\', "/")
            })
            .collect()
    }

    /// Whether the disk holds names that differ by case alone.
    fn keeps_case(&self) -> bool {
        self.write("case_probe", b"");
        !self.0.join("CASE_PROBE").exists()
    }
}

impl AsRef<Path> for TextureRoot {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TextureRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names(listing: &SpriteRootListing) -> Vec<&str> {
    listing
        .collections
        .iter()
        .map(|collection| collection.name.as_str())
        .collect()
}

#[test]
fn frames_sort_by_number_then_name_and_split_by_slot() {
    // `_1` and `_01` share a number: the directory's own order must not count.
    let root = TextureRoot::new(&[
        "smoke/smoke_10.png",
        "smoke/smoke_1.png",
        "smoke/smoke_01.png",
        "smoke/smoke_01_spec.png",
        "smoke/smoke_01_normal.png",
        "smoke/smoke_x.png",
        "smoke/notes.txt",
        "smoke/other_00.png",
    ]);

    let smoke = root.find("smoke").unwrap();

    assert_eq!(
        root.relative(&smoke.diffuse),
        [
            "smoke/smoke_01.png",
            "smoke/smoke_1.png",
            "smoke/smoke_10.png"
        ]
    );
    assert_eq!(root.relative(&smoke.spec), ["smoke/smoke_01_spec.png"]);
    assert_eq!(root.relative(&smoke.normal), ["smoke/smoke_01_normal.png"]);
    assert!(smoke.clashes.is_empty());
}

#[test]
fn a_nested_collection_is_named_by_its_folder_and_stays_apart_from_its_namesake() {
    let root = TextureRoot::new(&[
        "gore/drop/drop_00.png",
        "oil/drop/drop_00.png",
        // Named for its whole path, which is no frame of `gore/drop`.
        "gore/drop/gore_drop_01.png",
    ]);

    let gore = root.find("gore/drop").unwrap();
    let oil = root.find("oil/drop").unwrap();

    assert_eq!(root.relative(&gore.diffuse), ["gore/drop/drop_00.png"]);
    assert_eq!(root.relative(&oil.diffuse), ["oil/drop/drop_00.png"]);
    assert_eq!(root.find("drop"), None);
    assert_eq!(names(&list_sprite_root(&root.0)), ["gore/drop", "oil/drop"]);
}

#[test]
fn letter_case_counts_in_neither_the_name_nor_the_disk() {
    let root = TextureRoot::new(&["Gore/Blood_Drop/BLOOD_drop_00.PNG"]);

    for name in ["gore/blood_drop", "GORE/Blood_Drop", "gore\\blood_drop"] {
        let found = root.find(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.name, "gore/blood_drop");
        assert_eq!(
            root.relative(&found.diffuse),
            ["Gore/Blood_Drop/BLOOD_drop_00.PNG"]
        );
    }
    assert_eq!(names(&list_sprite_root(&root.0)), ["gore/blood_drop"]);
}

#[test]
fn names_that_differ_by_case_alone_have_one_winner_and_are_reported() {
    let root = TextureRoot::new(&[]);
    if !root.keeps_case() {
        eprintln!("skipped: this disk cannot hold two names that differ by case alone");
        return;
    }
    for file in [
        "smoke/smoke_00.png",
        "smoke/Smoke_00.png",
        "Gore/chip/chip_00.png",
        "gore/blood/blood_00.png",
    ] {
        root.write(file, file.as_bytes());
    }

    let smoke = root.find("smoke").unwrap();
    assert_eq!(root.relative(&smoke.diffuse), ["smoke/Smoke_00.png"]);
    assert_eq!(
        smoke.clashes,
        [CaseClash {
            used: root.0.join("smoke/Smoke_00.png"),
            ignored: root.0.join("smoke/smoke_00.png"),
        }]
    );

    // The build's listing and the runtime's search pass over the same folder.
    let listing = list_sprite_root(&root.0);
    assert_eq!(names(&listing), ["gore/chip", "smoke"]);
    assert_eq!(
        listing.folder_clashes,
        [CaseClash {
            used: root.0.join("Gore"),
            ignored: root.0.join("gore"),
        }]
    );
    assert_eq!(root.find("gore/blood"), None);
}

#[test]
fn an_earlier_roots_collection_replaces_a_later_ones_whole() {
    let game = TextureRoot::new(&["Impact/Chip/chip_00.png"]);
    let engine = TextureRoot::new(&[
        "impact/chip/chip_00.png",
        "impact/chip/chip_01.png",
        "impact/chip/chip_00_normal.png",
        "impact/dust/dust_00.png",
    ]);

    let chip = find_sprite_collection(&[&game, &engine], "impact/chip").unwrap();
    assert_eq!(game.relative(&chip.diffuse), ["Impact/Chip/chip_00.png"]);
    assert!(chip.normal.is_empty(), "no map comes from the other root");

    let dust = find_sprite_collection(&[&game, &engine], "impact/dust").unwrap();
    assert_eq!(engine.relative(&dust.diffuse), ["impact/dust/dust_00.png"]);
}

#[test]
fn a_folder_without_a_matching_frame_replaces_nothing() {
    let game = TextureRoot::new(&["impact/chip/chips_00.png", "impact/chip/chip_00_normal.png"]);
    let engine = TextureRoot::new(&["impact/chip/chip_00.png"]);

    let chip = find_sprite_collection(&[&game, &engine], "impact/chip").unwrap();
    assert_eq!(engine.relative(&chip.diffuse), ["impact/chip/chip_00.png"]);
}

#[test]
fn a_name_never_leaves_its_texture_root() {
    let root = TextureRoot::new(&["inner/smoke/smoke_00.png", "smoke/smoke_00.png"]);
    let inner = root.0.join("inner");
    let outside = root.0.join("smoke");

    for name in [
        "../smoke",
        "./smoke",
        "/smoke",
        "smoke/",
        "",
        outside.to_str().unwrap(),
    ] {
        assert_eq!(find_sprite_collection(&[&inner], name), None, "{name:?}");
    }
}

#[test]
fn a_name_that_finds_nothing_names_the_nearest_collection_of_any_root() {
    let game = TextureRoot::new(&["gore/blood_drop/blood_drop_00.png"]);
    let engine = TextureRoot::new(&["impact/chip/chip_00.png", "impact/dust/dust_00.png"]);
    let roots = [&game, &engine];
    let nearest = |name: &str| match sprite_name_fault(&roots, name) {
        Some(SpriteNameFault::NoFolder { nearest }) => nearest.unwrap(),
        other => panic!("{name}: {other:?}"),
    };

    assert_eq!(sprite_name_fault(&roots, "Impact/Chip"), None);
    assert_eq!(nearest("impact/chp"), "impact/chip");
    assert_eq!(nearest("gore/Blood_Dorp"), "gore/blood_drop");
    // The folder's own name is right and its parent is missing.
    assert_eq!(nearest("dust"), "impact/dust");

    let none = sprite_name_fault(&[Path::new("no/such/root")], "smoke");
    assert_eq!(none, Some(SpriteNameFault::NoFolder { nearest: None }));
}

#[test]
fn a_folder_whose_frames_do_not_match_is_named_with_the_frame_it_lacks() {
    let root = TextureRoot::new(&["gore/blood_drop/drop_00.png"]);

    let fault = sprite_name_fault(&[&root], "gore/blood_drop").unwrap();

    assert_eq!(
        fault,
        SpriteNameFault::NoFrames {
            folder: root.0.join("gore").join("blood_drop"),
            frame: "blood_drop_00.png".to_string(),
        }
    );
    assert!(fault.to_string().contains("blood_drop_00.png"));
}

#[test]
fn the_address_changes_with_a_companions_bytes_and_with_a_frames_slot() {
    let root = TextureRoot::new(&["smoke/smoke_00.png", "smoke/smoke_01.png"]);
    let key = || root.find("smoke").unwrap().filename_key();
    let two_frames = key();

    fs::rename(
        root.0.join("smoke/smoke_01.png"),
        root.0.join("smoke/smoke_01_spec.png"),
    )
    .unwrap();
    let one_with_spec = key();
    assert_ne!(two_frames, one_with_spec);

    root.write("smoke/smoke_01_spec.png", b"another spec");
    assert_ne!(one_with_spec, key());
}
