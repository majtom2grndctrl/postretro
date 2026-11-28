//! Parser contracts for the map-tooling markers `map_region` and `map_note`:
//! the compiler drops both.
//! See: context/lib/build_pipeline.md §Custom FGD

use log::Level;
use postretro_test_log_capture::LogCapture;

use crate::map_data::MapData;
use crate::map_format::MapFormat;

use super::parse_map_file;

fn box_brush(min: [i32; 3], max: [i32; 3], texture: &str) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    format!(
        r#"{{
( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {texture} 0 0 0 1 1
( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {texture} 0 0 0 1 1
( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {texture} 0 0 0 1 1
( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {texture} 0 0 0 1 1
( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {texture} 0 0 0 1 1
( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {texture} 0 0 0 1 1
}}"#
    )
}

/// A worldspawn box, a spawn, a light and a trigger, then `markers`.
fn marked_map(markers: &[String]) -> String {
    let mut entities = vec![
        format!(
            "{{\n\"classname\" \"worldspawn\"\n{}\n}}",
            box_brush([0, 0, 0], [256, 256, 16], "world_tex")
        ),
        "{\n\"classname\" \"player_spawn\"\n\"origin\" \"64 64 40\"\n}".to_string(),
        "{\n\"classname\" \"light\"\n\"origin\" \"64 64 96\"\n\"light\" \"300\"\n\
         \"_color\" \"255 255 255\"\n\"_falloff_range\" \"320\"\n}"
            .to_string(),
        format!(
            "{{\n\"classname\" \"trigger_volume\"\n\"on_fire\" \"ring\"\n{}\n}}",
            box_brush([32, 32, 16], [96, 96, 80], "trigger")
        ),
    ];
    entities.extend(markers.iter().cloned());
    entities.join("\n")
}

/// A two-brush locked region overlapping the worldspawn box, a brushless
/// region, a note, and a note with no origin.
fn markers() -> Vec<String> {
    vec![
        format!(
            "{{\n\"classname\" \"map_region\"\n\"name\" \"arrival_hall\"\n\"locked\" \"1\"\n{}\n{}\n}}",
            box_brush([-32, -32, 8], [128, 128, 128], "region"),
            box_brush([128, 0, 8], [192, 64, 128], "region"),
        ),
        "{\n\"classname\" \"map_region\"\n\"name\" \"empty\"\n\"origin\" \"8 8 8\"\n}".to_string(),
        "{\n\"classname\" \"map_note\"\n\"origin\" \"48 48 48\"\n\
         \"text\" \"widen this doorway\"\n\"_tags\" \"door\"\n}"
            .to_string(),
        "{\n\"classname\" \"map_note\"\n\"text\" \"no origin\"\n}".to_string(),
    ]
}

fn parse_inline_map(map_text: &str) -> MapData {
    static NEXT_INLINE_MAP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT_INLINE_MAP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "postretro-map-marker-map-{}-{id}.map",
        std::process::id(),
    ));
    std::fs::write(&path, format!("{}\n", map_text.trim())).expect("write inline map");
    let result = parse_map_file(&path, MapFormat::IdTech2);
    let _ = std::fs::remove_file(&path);
    result.expect("inline map parses")
}

/// Everything the parser hands to shared stages, without the two per-source-
/// entity diagnostic lists, which name every entity in the file.
fn canonical_data(mut map: MapData) -> String {
    map.entities.clear();
    map.entity_brushes.clear();
    format!("{map:#?}")
}

#[test]
fn markers_leave_the_canonical_map_unchanged() {
    let without = parse_inline_map(&marked_map(&[]));
    let with = parse_inline_map(&marked_map(&markers()));

    assert_eq!(with.entities.len(), without.entities.len() + 4);
    assert!(
        !with
            .brush_volumes
            .iter()
            .flat_map(|brush| &brush.sides)
            .any(|side| side.texture == "region"),
        "no region brush side reaches the static world"
    );
    assert!(
        with.map_entities
            .iter()
            .all(|entity| !entity.classname.starts_with("map_")),
        "no marker becomes a runtime entity"
    );
    assert_eq!(canonical_data(with), canonical_data(without));
}

// `always_active` is checked on every other entity before the walk; a stray
// one on a marker must not fail the build.
#[test]
fn a_stray_engine_key_on_a_marker_never_fails_the_build() {
    let stray = |classname: &str| {
        format!(
            "{{\n\"classname\" \"{classname}\"\n\"origin\" \"8 8 40\"\n\
             \"always_active\" \"maybe\"\n\"angles\" \"north\"\n}}"
        )
    };
    let without = parse_inline_map(&marked_map(&[]));
    let with = parse_inline_map(&marked_map(&[stray("map_region"), stray("map_note")]));
    assert_eq!(canonical_data(with), canonical_data(without));
}

#[test]
fn markers_log_no_warning() {
    let capture = LogCapture::start();
    parse_inline_map(&marked_map(&markers()));
    let warnings: Vec<String> = capture
        .records()
        .iter()
        .filter(|record| record.level <= Level::Warn)
        .map(|record| record.message.clone())
        .collect();
    assert!(warnings.is_empty(), "{warnings:?}");
}
