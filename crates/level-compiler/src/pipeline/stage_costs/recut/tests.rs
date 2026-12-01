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

// A build reads the nearest earlier build's record before it files its own:
// the first build has none, a re-save names no brush edited, a crate move
// names the crate alone, and a corrupt record reads as none.
#[test]
fn a_build_reads_the_last_builds_record_and_names_only_edited_brushes() {
    let root = tempfile::tempdir().expect("root");
    let input = root.path().join("recut.map");
    std::fs::write(&input, b"// map").unwrap();
    let open = || StageCache::open_for_build(root.path().join("cache"), &input, u64::MAX).unwrap();
    let edits = |room: &Room| brush_edits(Some(&open()), &parse_inline(&room.text()));

    assert_eq!(
        brush_edits(None, &parse_inline(&Room::default().text())),
        None
    );
    assert_eq!(edits(&Room::default()), None, "no earlier record");
    let resaved = edits(&Room {
        rotate: 2,
        reverse_sides: true,
        ..Room::default()
    })
    .expect("the base build's record");
    assert!((0..8).all(|brush| !resaved.edited(brush)), "{resaved:?}");

    let moved = Room {
        crate_min: [32, 32, 16],
        ..Room::default()
    };
    let map = parse_inline(&moved.text());
    let crate_index = map
        .brush_source_labels
        .iter()
        .position(|label| label == "entity 0 'worldspawn' brush 6")
        .expect("the crate's label") as u32;
    let crate_moved = brush_edits(Some(&open()), &map).expect("a record");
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
