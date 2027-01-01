//! Prefabs and instances TrenchBroom 2026.2 saved, read back: which hold
//! what the prefab holds, by comparison and by its version. The maps are
//! `tests/fixtures/map/prefab/`, made by TrenchBroom's own map code run
//! without its window. Each name says what was done to the instance; `C`
//! and `F` are two prefabs.
//!
//! See: context/lib/testing_guide.md

use std::path::PathBuf;

use super::content::{Content, Reads};
use super::digest;
use super::digest::{matches_version, version};
use super::facing::Aims;
use super::same::same;
use crate::map::document::{Document, Face, SurfaceField};
use crate::map::edit::uv;
use crate::map::fgd::Definitions;
use crate::map::geometry::Plane;
use crate::map::query::diff::textures::Wraps;
use crate::map::view::View;

const FORMATS: [&str; 2] = ["standard", "valve"];

pub(crate) fn saved(name: &str) -> String {
    let root = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let path = PathBuf::from(root).join(format!("tests/fixtures/map/prefab/{name}.map"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn wraps(texture: &str) -> Wraps {
    let size = match texture {
        "test/grid64" => [64, 64],
        "test/wide128x32" => [128, 32],
        _ => [1, 1],
    };
    Wraps {
        locked: size,
        drawn: size,
    }
}

/// `ask`, with the engine's classes and the sizes of the textures the maps
/// use.
pub(super) fn reading<T>(ask: impl FnOnce(&Reads<'_>) -> T) -> T {
    let definitions = Definitions::of(None);
    ask(&Reads {
        definitions: &definitions,
        wraps: &wraps,
    })
}

/// The version of the prefab `text`.
pub(crate) fn version_of(text: &str) -> String {
    let document = Document::parse(text.to_string()).expect("a map");
    let content = Content::of_prefab(&View::of(&document));
    reading(|reads| version(&content, reads).to_string())
}

/// How the instances of `map` read against `prefab`: whether each holds what
/// it holds, and whether its content matches the prefab's version.
fn read(prefab: &str, map: &str) -> Vec<(bool, bool)> {
    let parse = |text: &str| Document::parse(text.to_string()).expect("a map");
    let (prefab, map) = (parse(prefab), parse(map));
    let (prefab, map) = (View::of(&prefab), View::of(&map));
    // Set C holds its prefab as the one group of a map.
    let grouped = prefab
        .groups
        .first()
        .filter(|group| group.name.starts_with("prefab:"));
    let prefab = match grouped {
        Some(_) => Content::of_instance(&prefab, 0).expect("a placement"),
        None => Content::of_prefab(&prefab),
    };
    let instances = (0..map.groups.len()).filter(|&at| map.groups[at].name.starts_with("prefab:"));
    reading(|reads| {
        let version = version(&prefab, reads);
        let aims = Aims::of(&prefab, reads);
        instances
            .map(|at| {
                let instance = Content::of_instance(&map, at).expect("a placement");
                (
                    same(&prefab, &instance, reads),
                    matches_version(&instance, version, &aims, reads),
                )
            })
            .collect()
    })
}

const HOLDS: (bool, bool) = (true, true);
/// Current, though its content once outdated reads as edited.
const COMPARED: (bool, bool) = (true, false);
const EDITED: (bool, bool) = (false, false);

/// Each map: its prefab, its name, and how its instances read in Standard
/// and in Valve 220.
type Case = (
    &'static str,
    &'static str,
    &'static [(bool, bool)],
    &'static [(bool, bool)],
);

const DOOR: &str = "F_door.prefab_@";

#[rustfmt::skip]
const SAVED: &[Case] = &[
    ("C0_prefab_@.in", "C1_placed_@.in", &[HOLDS], &[HOLDS]),
    ("C0_prefab_@.in", "C_move16_@.out", &[HOLDS], &[HOLDS]),
    ("C0_prefab_@.in", "C_move-offgrid_@.out", &[HOLDS], &[HOLDS]),
    ("C0_prefab_@.in", "C_rot90_@.out", &[HOLDS], &[HOLDS]),
    ("C0_prefab_@.in", "C_mirror-x_@.out", &[HOLDS], &[HOLDS]),
    // A Standard line loses some projections off the quarter turns.
    ("C0_prefab_@.in", "C_rot45-own_@.out", &[COMPARED], &[HOLDS]),
    ("C0_prefab_@.in", "C_rot45-own-x_@.out", &[COMPARED], &[HOLDS]),
    ("C0_prefab_@.in", "C_rot45-far577_@.out", &[COMPARED], &[HOLDS]),
    ("C0_prefab_@.in", "C_rot45-far577-x8_@.out", &[EDITED], &[HOLDS]),
    // Eight turns about three axes round each facing eight times.
    ("C0_prefab_@.in", "C_rot45-far577-xyz-x8_@.out", &[EDITED], &[HOLDS]),
    // Its texture lock was off, so its textures stayed behind.
    ("C0_prefab_@.in", "C_move16-lockoff_@.out", &[EDITED], &[EDITED]),
    // The first copy's light reads 450; the duplicate stands apart.
    ("C0_prefab_@.in", "C_duplicate_@.out", &[EDITED, HOLDS], &[EDITED, HOLDS]),
    ("C0_prefab_@.in", "C_linked-rot45-edit-other_@.out", &[EDITED, EDITED], &[EDITED, EDITED]),
    ("C0_prefab_@.in", "C_regroup-inside_@.out", &[EDITED], &[EDITED]),
    ("C0_prefab_@.in", "C_regroup-inside-then-rot45_@.out", &[EDITED], &[EDITED]),
    ("C0_prefab-inner_@.in", "C1_placed-inner_@.in", &[HOLDS], &[HOLDS]),
    ("C0_prefab-inner_@.in", "C_separate-1-of-3_@.out", &[EDITED; 3], &[EDITED; 3]),
    (DOOR, "F_door-placed_@", &[HOLDS], &[HOLDS]),
    (DOOR, "F_door-move16_@", &[HOLDS], &[HOLDS]),
    (DOOR, "F_door-rot90_@", &[HOLDS], &[HOLDS]),
    (DOOR, "F_door-mirror-x_@", &[HOLDS], &[HOLDS]),
    (DOOR, "F_door-rot45_@", &[COMPARED], &[HOLDS]),
    (DOOR, "F_door-rot45-back_@", &[EDITED], &[HOLDS]),
    (DOOR, "F_door-rot45-at-5300_@", &[COMPARED], &[HOLDS]),
    (DOOR, "F_door-separate-1-of-3_@", &[HOLDS; 3], &[HOLDS; 3]),
    (DOOR, "F_door-linked-rot45-leaf-edited_@", &[EDITED; 2], &[EDITED; 2]),
    (DOOR, "F_door-linked-leaf-renamed_@", &[EDITED; 2], &[EDITED; 2]),
    // The prefab does not protect the light they protect.
    (DOOR, "F_door-light-protected-rot45_@", &[EDITED; 2], &[EDITED; 2]),
    ("F_door.prefab-layered_@", "F_door-rot90_@", &[HOLDS], &[HOLDS]),
    ("F_bulb.prefab_@", "F_bulb-moved-rot45_@", &[HOLDS], &[HOLDS]),
];

#[test]
fn instances_trenchbroom_saved_read_as_current() {
    let mut wrong = Vec::new();
    for &(prefab, map, standard, valve) in SAVED {
        for (format, expected) in FORMATS.into_iter().zip([standard, valve]) {
            let named = |name: &str| saved(&name.replace('@', format));
            let found = read(&named(prefab), &named(map));
            if found != expected {
                wrong.push(format!("{map} {format}: {found:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each edit of a placed instance, as text taken out and text put in its
/// place, where the placement only shifts.
#[rustfmt::skip]
const EDITS: &[(&str, &str, &str)] = &[
    ("a corner moved by 1/8", "( 269 229 129 )", "( 269 229 129.125 )"),
    ("a texture", "( 248 124 128 ) ( 248 125 128 ) ( 248 124 129 ) test/grid64", "( 248 124 128 ) ( 248 125 128 ) ( 248 124 129 ) test/wide128x32"),
    ("an offset shifted by a texel", "-0.9911384352281948 1.7216797", "-0.9911384352281948 2.7216797"),
    ("an offset shifted by an eighth of one", "-0.9911384352281948 1.7216797", "-0.9911384352281948 1.8466797"),
    ("the offset of a texture not found, by whole texels", "test/absent [ 0 -1 0 0 ]", "test/absent [ 0 -1 0 3 ]"),
    ("a scale", "-0.9911384352281948 1.7216797 ] 270 1 1", "-0.9911384352281948 1.7216797 ] 270 1 1.01"),
    ("a light's brightness", "\"label\" \"bulb\"\n\"light\" \"300\"", "\"label\" \"bulb\"\n\"light\" \"310\""),
    ("a key added", "\"name\" \"open\"", "\"name\" \"open\"\n\"wait\" \"1\""),
    ("a key taken away", "\"target_scope\" \"group\"\n", ""),
    ("a key protected here alone", "\"label\" \"bulb\"", "\"label\" \"bulb\"\n\"_tb_protected_properties\" \"light\""),
    ("a class", "\"light_spot\"", "\"light_dynamic_spot\""),
    ("a facing by a degree", "30 -45 0", "31 -45 0"),
    ("a facing given", "\"origin\" \"288 192 64\"", "\"origin\" \"288 192 64\"\n\"angles\" \"0 90 0\""),
    ("an entity moved by 1/8", "288 192 64", "288 192.125 64"),
    ("a group renamed", "\"leaf\"", "\"left_leaf\""),
    ("a group moved out of another", "\"knob\"\n\"_tb_id\" \"1\"\n\"_tb_linked_group_id\" \"37163bdc-790a-4505-bdae-33e45a441e18\"\n\"_tb_transformation\" \"1 0 0 256 0 1 0 128 0 0 1 32 0 0 0 1\"\n\"_tb_group\" \"2\"", "\"knob\"\n\"_tb_id\" \"1\"\n\"_tb_group\" \"3\""),
    ("an entity taken out of a group", "\"_falloff_range\" \"512\"\n\"_tb_group\" \"2\"", "\"_falloff_range\" \"512\"\n\"_tb_group\" \"3\""),
];

/// Each change that is no edit.
#[rustfmt::skip]
const NO_EDITS: &[(&str, &str, &str)] = &[
    ("a rotation field", "] 270 1 1", "] 12.5 1 1"),
    ("an offset a whole texture on", "[ 0 0 -1 45 ]", "[ 0 0 -1 109 ]"),
    ("a point snapped by a turn", "( 256 129 32 )", "( 256.001 129.001 32 )"),
    ("a facing of no turn", "\"origin\" \"288 192 64\"", "\"origin\" \"288 192 64\"\n\"angles\" \"0 0 0\""),
    ("ids", "\"_tb_linked_group_id\" \"37163bdc", "\"_tb_linked_group_id\" \"47163bdc"),
];

#[test]
fn each_edit_reads_as_edited_and_nothing_else_does() {
    let (prefab, placed) = (saved("F_door.prefab_valve"), saved("F_door-placed_valve"));
    let mut wrong = Vec::new();
    for (edits, expected) in [(EDITS, EDITED), (NO_EDITS, HOLDS)] {
        for &(what, out, put) in edits {
            assert!(placed.contains(out), "{what}: the map holds no `{out}`");
            let found = read(&prefab, &placed.replace(out, put));
            if found != [expected] {
                wrong.push(format!("{what}: {found:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Off the quarter turns, where every number of a copy is rounded, the
/// finest step of TrenchBroom's grid still shows, and so does half a texel.
#[test]
fn an_edit_shows_in_an_instance_turned_by_45() {
    for format in FORMATS {
        let prefab = saved(&format!("F_door.prefab_{format}"));
        for map in ["F_door-rot45", "F_door-rot45-at-5300"] {
            let mut document = Document::parse(saved(&format!("{map}_{format}"))).expect("a map");
            let outer = document
                .entities
                .iter()
                .position(|entity| entity.brushes.len() == 2)
                .expect("the instance");
            let before = document.clone();
            let mut brush = |edit: &dyn Fn(&mut Face)| {
                document = before.clone();
                let face = &mut document.entities[outer].edit().brushes[0].edit().faces[0];
                edit(face);
                face.source.text = None;
                read(&prefab, &document.print())
            };
            let pushed = brush(&|face| {
                let out = Plane::from_points(&face.points).expect("a plane").normal;
                face.points = face.points.map(|point| point + out * 0.125);
            });
            let slid = brush(&|face| {
                let [at, _] = uv::offset_fields(&face.surface);
                let SurfaceField::Number(offset) = &mut face.surface.fields[at] else {
                    panic!("an offset is a number");
                };
                *offset += 0.5;
            });
            // One turn explains the spot light's aim, so a degree more shows.
            let text = saved(&format!("{map}_{format}"));
            let aim = text.rfind("\"mangle\" \"").expect("a spot light") + 10;
            let yaw: u32 = text[aim..]
                .split(' ')
                .next()
                .unwrap_or_default()
                .parse()
                .expect("a yaw");
            let aimed = format!(
                "{}{}{}",
                &text[..aim],
                yaw + 1,
                &text[aim + yaw.to_string().len()..]
            );
            let aimed = read(&prefab, &aimed);
            assert_eq!(
                [pushed, slid, aimed],
                [[EDITED], [EDITED], [EDITED]],
                "{map} {format}"
            );
        }
    }
}

// Regression: 4 and 4.01 fell on one step of the digest, so an update dropped
// the edit from an outdated instance.
#[test]
fn a_small_change_of_a_scale_shows_in_the_version() {
    let prefab = saved("F_door.prefab_valve");
    let scaled = |scale: &str| {
        let line = "] 0 1 1";
        assert!(prefab.contains(line));
        version_of(&prefab.replacen(line, &format!("] 0 {scale} 1"), 1))
    };
    for (scale, other) in [
        ("1", "1.001"),
        ("4", "4.01"),
        ("8", "8.01"),
        ("0.25", "0.251"),
    ] {
        assert_ne!(scaled(scale), scaled(other), "{scale} and {other}");
    }
}

/// Protected in the prefab too, `light` is each copy's own.
#[test]
fn a_protected_value_is_no_content() {
    for format in FORMATS {
        let prefab = saved(&format!("F_door.prefab_{format}"));
        let bulb = "\"label\" \"bulb\"";
        let protects = format!("{bulb}\n\"_tb_protected_properties\" \"light\"");
        let found = read(
            &prefab.replace(bulb, &protects),
            &saved(&format!("F_door-light-protected-rot45_{format}")),
        );
        let turned = if format == "valve" { HOLDS } else { COMPARED };
        assert_eq!(found, [HOLDS, turned], "{format}");
    }
}

/// The version of a prefab is what its instances' names hold for good, so
/// one method gives one answer on every machine.
#[test]
fn a_prefabs_version_does_not_change_under_the_same_method() {
    const PINNED: [[&str; 2]; 3] = [
        ["a948f4634", "ac20bef02"],
        ["a948f4634", "ac20bef02"],
        ["a44a0c96c", "a44a0c96c"],
    ];
    let versions = [DOOR, "F_door.prefab-layered_@", "F_bulb.prefab_@"]
        .map(|name| FORMATS.map(|format| version_of(&saved(&name.replace('@', format)))));
    assert_eq!(versions[0], versions[1], "a layer is no content");
    assert_eq!(versions, PINNED);
}

#[test]
fn a_version_reads_as_it_is_written_and_no_other_way() {
    let version = |text: &str| digest::Version::read(text).map(|version| version.to_string());
    assert_eq!(version("a00f3e2d3"), Some("a00f3e2d3".to_string()));
    for other in [
        "",
        "a",
        "b00f3e2d3",
        "a00F3E2D3",
        "a+0f3e2d3",
        "a00f3e2d",
        "a00f3e2d31",
    ] {
        assert_eq!(version(other), None, "{other:?}");
    }
}
