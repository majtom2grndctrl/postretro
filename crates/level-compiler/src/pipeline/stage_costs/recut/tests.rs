// The brush record behind the re-partition line: a brush's content digest survives every
// re-save that changes no content and moves with every content edit, and a build reads the
// nearest earlier build's record before it files its own.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use super::*;
use crate::reflection_probes::placement_test_fixtures::parse_inline;

/// A box brush's side lines, −x, +x, −y, +y, −z, +z, each plane's points
/// rotated `rotate` places, the top textured `top`.
fn box_sides(min: [i32; 3], max: [i32; 3], top: &str, rotate: usize) -> Vec<String> {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    let planes = [
        ([x0, 0, 0], [x0, 1, 0], [x0, 0, 1], "wall"),
        ([x1, 0, 0], [x1, 0, 1], [x1, 1, 0], "wall"),
        ([0, y0, 0], [0, y0, 1], [1, y0, 0], "wall"),
        ([0, y1, 0], [1, y1, 0], [0, y1, 1], "wall"),
        ([0, 0, z0], [1, 0, z0], [0, 1, z0], "wall"),
        ([0, 0, z1], [0, 1, z1], [1, 0, z1], top),
    ];
    planes
        .iter()
        .map(|&(a, b, c, texture)| {
            let mut points = [a, b, c];
            points.rotate_left(rotate % 3);
            let [a, b, c] = points.map(|[x, y, z]| format!("( {x} {y} {z} )"));
            format!("{a} {b} {c} {texture} 0 0 0 1 1")
        })
        .collect()
}

fn brush(sides: &[String]) -> String {
    format!("{{\n{}\n}}", sides.join("\n"))
}

/// A sealed room's six brushes, a crate at `crate_min`, and a `func_group`
/// holding a pillar whose `_note` key is `note`.
struct Room {
    crate_min: [i32; 3],
    crate_top: &'static str,
    rotate: usize,
    reverse_sides: bool,
    reverse_brushes: bool,
    note: &'static str,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            crate_min: [32, 32, 0],
            crate_top: "wall",
            rotate: 0,
            reverse_sides: false,
            reverse_brushes: false,
            note: "a",
        }
    }
}

impl Room {
    fn text(&self) -> String {
        let [cx, cy, cz] = self.crate_min;
        let mut brushes: Vec<Vec<String>> = vec![
            box_sides([-144, -144, -16], [144, 144, 0], "wall", self.rotate),
            box_sides([-144, -144, 128], [144, 144, 144], "wall", self.rotate),
            box_sides([-144, -144, 0], [-128, 144, 128], "wall", self.rotate),
            box_sides([128, -144, 0], [144, 144, 128], "wall", self.rotate),
            box_sides([-128, -144, 0], [128, -128, 128], "wall", self.rotate),
            box_sides([-128, 128, 0], [128, 144, 128], "wall", self.rotate),
            box_sides(
                [cx, cy, cz],
                [cx + 32, cy + 32, cz + 32],
                self.crate_top,
                self.rotate,
            ),
        ];
        if self.reverse_sides {
            brushes.iter_mut().for_each(|sides| sides.reverse());
        }
        if self.reverse_brushes {
            brushes.reverse();
        }
        let world: Vec<String> = brushes.iter().map(|sides| brush(sides)).collect();
        let pillar = brush(&box_sides([-64, -64, 0], [-48, -48, 96], "wall", 0));
        format!(
            "{{\n\"classname\" \"worldspawn\"\n{}\n}}\n\
             {{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\"_tb_id\" \"1\"\n\
             \"_note\" \"{}\"\n{pillar}\n}}\n\
             {{\n\"classname\" \"player_spawn\"\n\"origin\" \"0 0 32\"\n}}\n",
            world.join("\n"),
            self.note
        )
    }

    fn digests(&self) -> Vec<u128> {
        let mut digests = brush_digests(&parse_inline(&self.text()));
        digests.sort_unstable();
        digests
    }
}

// L6's re-saves change no brush content: rotating every plane's points,
// writing each brush's sides in reverse, and writing the brushes in reverse
// keep every brush's digest.
#[test]
fn a_resave_that_changes_no_content_keeps_every_brush_digest() {
    let base = Room::default().digests();
    assert_eq!(base.len(), 8, "seven world brushes and the pillar");
    for (case, room) in [
        (
            "plane points rotated",
            Room {
                rotate: 1,
                ..Room::default()
            },
        ),
        (
            "sides reversed",
            Room {
                reverse_sides: true,
                ..Room::default()
            },
        ),
        (
            "brushes reversed",
            Room {
                reverse_brushes: true,
                ..Room::default()
            },
        ),
    ] {
        assert_eq!(room.digests(), base, "{case}");
    }
}

// A moved brush, a retextured side and an edit to the owning entity's keys
// each change exactly the one brush they touch.
#[test]
fn a_content_edit_changes_only_its_own_brush_digest() {
    let base = Room::default().digests();
    for (case, room) in [
        (
            "crate moved",
            Room {
                crate_min: [32, 32, 16],
                ..Room::default()
            },
        ),
        (
            "crate top retextured",
            Room {
                crate_top: "floor",
                ..Room::default()
            },
        ),
        (
            "group key edited",
            Room {
                note: "b",
                ..Room::default()
            },
        ),
    ] {
        let edited = room.digests();
        let kept = edited.iter().filter(|d| base.contains(d)).count();
        assert_eq!(kept, base.len() - 1, "{case}: one brush changes");
    }
}

/// A build of `room` over the cache at `<root>/cache`: it reads the nearest
/// earlier record, then files its own when `succeeds`, as the pipeline does
/// at build success.
fn build(root: &std::path::Path, room: &Room, succeeds: bool) -> Option<BrushEdits> {
    build_text(root, &room.text(), succeeds)
}

/// [`build`] of a map's text.
fn build_text(root: &std::path::Path, text: &str, succeeds: bool) -> Option<BrushEdits> {
    let input = root.join("recut.map");
    std::fs::write(&input, b"// map").unwrap();
    let cache = StageCache::open_for_build(root.join("cache"), &input, u64::MAX).unwrap();
    let sources = brush_sources(Some(&cache), &parse_inline(text));
    if succeeds {
        sources.file(&cache);
    }
    sources.edits().cloned()
}

fn crate_moved() -> Room {
    Room {
        crate_min: [32, 32, 16],
        ..Room::default()
    }
}

// A build reads the nearest earlier build's record before it files its own:
// the first build has none, a re-save names no brush edited, a crate move
// names the crate alone, and a corrupt record reads as none.
#[test]
fn a_build_reads_the_last_builds_record_and_names_only_edited_brushes() {
    let root = tempfile::tempdir().expect("root");
    let edits = |room: &Room| build(root.path(), room, true);

    assert!(
        brush_sources(None, &parse_inline(&Room::default().text()))
            .edits()
            .is_none()
    );
    assert_eq!(edits(&Room::default()), None, "no earlier record");
    let resaved = edits(&Room {
        rotate: 2,
        reverse_sides: true,
        ..Room::default()
    })
    .expect("the base build's record");
    assert!((0..8).all(|brush| !resaved.edited(brush)), "{resaved:?}");

    let moved = crate_moved();
    let map = parse_inline(&moved.text());
    let crate_index = map
        .brush_source_labels
        .iter()
        .position(|label| label == "entity 0 'worldspawn' brush 6")
        .expect("the crate's label") as u32;
    let crate_moved = edits(&moved).expect("a record");
    for brush in 0..8 {
        assert_eq!(
            crate_moved.edited(brush),
            brush == crate_index,
            "brush {brush}"
        );
    }
    assert!(
        crate_moved.edited(8),
        "an index past the table reads as edited"
    );

    // Every record file corrupted: no baseline serves.
    let cache_dir = root.path().join("cache");
    for entry in std::fs::read_dir(&cache_dir).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::write(entry.path(), b"not a record").unwrap();
        }
    }
    assert_eq!(edits(&moved), None, "a corrupt record reads as none");
}

// A build that fails after reading the record files none: the next build
// still names its edits against the last build that succeeded.
#[test]
fn a_failed_build_leaves_the_last_successful_record_nearest() {
    let root = tempfile::tempdir().expect("root");
    assert_eq!(build(root.path(), &Room::default(), true), None);
    let moved = crate_moved();
    let failed = build(root.path(), &moved, false).expect("the base build's record");
    let retried = build(root.path(), &moved, true).expect("still the base build's record");
    assert_eq!(retried, failed, "the failed build filed nothing");
    assert!(
        (0..8).any(|brush| retried.edited(brush)),
        "the crate still reads as edited: {retried:?}"
    );
    let after = build(root.path(), &moved, true).expect("the retried build's record");
    assert!((0..8).all(|brush| !after.edited(brush)), "{after:?}");
}

// A record file under this build's key in an older entry format (`PRC2`)
// is no record: filing rewrites it, so the next build reads it back.
#[test]
fn a_record_in_an_older_entry_format_is_rewritten() {
    let root = tempfile::tempdir().expect("root");
    let room = Room::default();
    assert_eq!(build(root.path(), &room, true), None);
    let key = CacheKey::new(
        BRUSH_SOURCES_STAGE,
        BRUSH_SOURCES_VERSION,
        &encode(&brush_digests(&parse_inline(&room.text()))),
    );
    let path = root.path().join("cache").join(key.as_filename());
    let mut stale = b"PRC2".to_vec();
    stale.extend_from_slice(&[0; 40]);
    std::fs::write(&path, stale).expect("an older-format record");

    assert_eq!(
        build(root.path(), &room, true),
        None,
        "the older-format record serves no baseline"
    );
    let next = build(root.path(), &room, true).expect("the rewritten record serves");
    assert!((0..8).all(|brush| !next.edited(brush)), "{next:?}");
}

/// One TrenchBroom group marker holding one box brush.
fn group(keys: &[(&str, &str)], min: [i32; 3], max: [i32; 3]) -> String {
    let keys: String = keys
        .iter()
        .map(|(key, value)| format!("\"{key}\" \"{value}\"\n"))
        .collect();
    format!(
        "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n{keys}{}\n}}\n",
        brush(&box_sides(min, max, "wall", 0))
    )
}

/// The base room plus two instances of one linked group, `booth`, each
/// holding a brush, a nested `fixture` group with a brush, and inside that a
/// nested group named `lamp_name` with a brush. `a` and `b` are the `_tb_id`s
/// of the second instance's `fixture` and lamp group, as a sync renumbers
/// them; every member's `_tb_group` names them.
fn linked_room(a: &str, b: &str, lamp_name: &str) -> String {
    let instance = |outer: &str, fixture: &str, lamp: &str, y: i32| {
        [
            group(
                &[
                    ("_tb_name", "booth"),
                    ("_tb_id", outer),
                    ("_tb_linked_group_id", "{link-1}"),
                ],
                [0, y, 0],
                [16, y + 16, 16],
            ),
            group(
                &[
                    ("_tb_name", "fixture"),
                    ("_tb_id", fixture),
                    ("_tb_group", outer),
                ],
                [0, y, 32],
                [16, y + 16, 48],
            ),
            group(
                &[
                    ("_tb_name", lamp_name),
                    ("_tb_id", lamp),
                    ("_tb_group", fixture),
                ],
                [0, y, 64],
                [16, y + 16, 80],
            ),
        ]
        .concat()
    };
    format!(
        "{}{}{}",
        Room::default().text(),
        instance("10", "11", "12", -96),
        instance("20", a, b, 80)
    )
}

// A linked-group sync gives every group nested in the other instances a new
// `_tb_id` and rewrites its members' `_tb_group` to match. Geometry, keys and
// membership are unchanged, so every brush digest is too, and a build after
// the sync names no brush edited: the Build Summary prints no `changed
// brush:` line for it.
#[test]
fn a_linked_group_sync_keeps_every_brush_digest() {
    let before = linked_room("21", "22", "lamp");
    let after = linked_room("31", "32", "lamp");
    let digests = |text: &str| {
        let mut digests = brush_digests(&parse_inline(text));
        digests.sort_unstable();
        digests
    };
    assert_eq!(digests(&before).len(), 14, "room, pillar, two instances");
    assert_eq!(digests(&after), digests(&before));

    let root = tempfile::tempdir().expect("root");
    assert_eq!(build_text(root.path(), &before, true), None);
    let synced = build_text(root.path(), &after, true).expect("the earlier build's record");
    assert!((0..14).all(|brush| !synced.edited(brush)), "{synced:?}");
}

// The address still holds the real grouping: renaming the nested lamp group
// (which a link carries to every instance) regroups each instance's lamp
// brush under another address, so those two brushes alone read as changed.
#[test]
fn renaming_a_group_nested_in_a_linked_instance_changes_its_brushes_alone() {
    let base = brush_digests(&parse_inline(&linked_room("21", "22", "lamp")));
    let renamed = brush_digests(&parse_inline(&linked_room("21", "22", "bulb")));
    let kept = renamed.iter().filter(|d| base.contains(d)).count();
    assert_eq!(kept, base.len() - 2, "one lamp brush per instance");
}

// A group with no linked ancestor keeps its own id; a group in a linked
// instance reads from the outermost instance's id by name; a parent loop
// falls back to the group's own id.
#[test]
fn assembly_addresses_follow_the_outermost_linked_instance() {
    let map = parse_inline(&linked_room("21", "22", "lamp"));
    let address = |id: &str| {
        map.assemblies
            .iter()
            .find(|assembly| assembly.group_id == id)
            .map(|assembly| assembly.address.clone())
            .expect("the group")
    };
    assert_eq!(address("1"), ["1"]);
    assert_eq!(address("20"), ["20"]);
    assert_eq!(address("21"), ["20", "fixture"]);
    assert_eq!(address("22"), ["20", "fixture", "lamp"]);

    let looped = format!(
        "{}{}{}",
        Room::default().text(),
        group(
            &[
                ("_tb_name", "x"),
                ("_tb_id", "40"),
                ("_tb_group", "41"),
                ("_tb_linked_group_id", "{link-2}"),
            ],
            [0, 0, 0],
            [16, 16, 16],
        ),
        group(
            &[("_tb_name", "y"), ("_tb_id", "41"), ("_tb_group", "40")],
            [0, 0, 32],
            [16, 16, 48],
        ),
    );
    let map = parse_inline(&looped);
    let addresses: Vec<_> = map
        .assemblies
        .iter()
        .map(|assembly| assembly.address.clone())
        .collect();
    assert_eq!(addresses, [vec!["1"], vec!["40"], vec!["41"]]);
}
