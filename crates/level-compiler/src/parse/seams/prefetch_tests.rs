//! `level_seam_prefetch`: the seam it names, and what a bad name does.

use super::tests::{entity, map, parse, player_spawn, seam, seam_box};
use crate::map_data::MapData;
use crate::parse::seams::SEAM_PREFETCH_CLASSNAME;
use log::Level;
use postretro_test_log_capture::LogCapture;

fn seam_in_mode(name: &str, mode: &str) -> String {
    seam(&format!(
        "\"name\" \"{name}\"\n\"target\" \"next\"\n\"mode\" \"{mode}\""
    ))
}

/// A one-brush region over the Quake box x 0..64.
fn prefetch(properties: &str) -> String {
    entity(
        SEAM_PREFETCH_CLASSNAME,
        properties,
        &[seam_box([0, 0, 0], [64, 64, 64])],
    )
}

fn prefetch_for(name: &str) -> String {
    prefetch(&format!("\"seam\" \"{name}\""))
}

/// A map of `entities` after a player start, so the first is map entity 2.
fn parse_with(entities: &[String]) -> anyhow::Result<MapData> {
    let mut all = vec![player_spawn()];
    all.extend_from_slice(entities);
    parse(&map(&all))
}

fn failure(entities: &[String]) -> String {
    format!("{:#}", parse_with(entities).unwrap_err())
}

#[test]
fn a_prefetch_region_names_its_seam_in_either_map_order_with_all_its_brushes() {
    let region = entity(
        SEAM_PREFETCH_CLASSNAME,
        "\"seam\" \"hatch\"",
        &[
            seam_box([0, 0, 0], [64, 64, 64]),
            seam_box([64, 0, 0], [128, 64, 64]),
        ],
    );
    let door = seam_in_mode("door", "seamless");
    let hatch = seam_in_mode("hatch", "seamless");
    for entities in [
        [region.clone(), door.clone(), hatch.clone()],
        [door.clone(), hatch.clone(), region.clone()],
    ] {
        let parsed = parse_with(&entities).unwrap();
        let [region] = parsed.seam_prefetch_regions.as_slice() else {
            panic!("one region: {:?}", parsed.seam_prefetch_regions);
        };
        assert_eq!(region.seam_index, 1, "hatch is the second seam");
        assert_eq!(region.brushes.len(), 2);
    }
}

#[test]
fn a_prefetch_region_adds_no_world_brush_volume_or_entity() {
    let door = seam_in_mode("door", "seamless");
    let base = parse_with(std::slice::from_ref(&door)).unwrap();
    let parsed = parse_with(&[door, prefetch_for("door")]).unwrap();
    assert_eq!(parsed.brush_volumes.len(), base.brush_volumes.len());
    assert_eq!(
        parsed.environment_volumes.len(),
        base.environment_volumes.len()
    );
    assert_eq!(parsed.trigger_volumes.len(), base.trigger_volumes.len());
    assert_eq!(parsed.map_entities.len(), base.map_entities.len());
    assert_eq!(parsed.seams, base.seams);
}

#[test]
fn an_unknown_seam_name_fails_the_build_naming_the_entity_and_the_name() {
    let error = failure(&[seam_in_mode("door", "seamless"), prefetch_for("dor")]);
    assert!(error.contains("entity 3 'level_seam_prefetch'"), "{error}");
    assert!(error.contains("unknown seam `dor`"), "{error}");
}

#[test]
fn a_missing_or_blank_seam_name_fails_the_build() {
    for properties in ["", "\"seam\" \" \""] {
        let error = failure(&[seam_in_mode("door", "seamless"), prefetch(properties)]);
        assert!(error.contains("requires non-blank `seam`"), "{error}");
    }
}

// A classic seam's duplicate fails too, so changing its mode never does.
#[test]
fn two_regions_naming_one_seam_fail_the_build_and_two_seams_may_have_one_each() {
    for mode in ["seamless", "classic"] {
        let error = failure(&[
            seam_in_mode("door", mode),
            prefetch_for("door"),
            prefetch_for("door"),
        ]);
        assert!(error.contains("entity 4 'level_seam_prefetch'"), "{error}");
        assert!(error.contains("already entity 3"), "{error}");
    }

    let parsed = parse_with(&[
        seam_in_mode("door", "seamless"),
        seam_in_mode("hatch", "seamless"),
        prefetch_for("door"),
        prefetch_for("hatch"),
    ])
    .unwrap();
    let seams: Vec<u32> = parsed
        .seam_prefetch_regions
        .iter()
        .map(|region| region.seam_index)
        .collect();
    assert_eq!(seams, [0, 1]);
}

#[test]
fn a_region_naming_a_classic_seam_warns_once_and_is_ignored() {
    const IGNORED: &str = "seam `door` is classic";
    let capture = LogCapture::start();
    let parsed = parse_with(&[seam_in_mode("door", "classic"), prefetch_for("door")]).unwrap();
    assert!(parsed.seam_prefetch_regions.is_empty());
    capture.assert_logged_once(Level::Warn, IGNORED);

    capture.clear();
    let parsed = parse_with(&[seam_in_mode("door", "seamless"), prefetch_for("door")]).unwrap();
    assert_eq!(parsed.seam_prefetch_regions.len(), 1);
    capture.assert_not_logged(Level::Warn, IGNORED);
}

#[test]
fn the_fgd_offers_the_one_key_the_compiler_reads() {
    let fgd_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/TrenchBroom/postretro.fgd"
    );
    let fgd = std::fs::read_to_string(fgd_path).expect("read committed postretro.fgd");
    let (before, rest) = fgd
        .split_once(&format!("= {SEAM_PREFETCH_CLASSNAME} :"))
        .expect("postretro.fgd declares the prefetch brush");
    let declaration = before.rsplit("\n@").next().unwrap();
    assert!(declaration.starts_with("SolidClass"), "{declaration}");
    let (body, _) = rest.split_once("\n]").expect("a closed class body");
    let keys: Vec<&str> = body
        .lines()
        .filter_map(|line| line.trim().split_once("(string)"))
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, ["seam"]);
}
