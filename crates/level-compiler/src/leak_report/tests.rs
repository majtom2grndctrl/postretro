// The leak-only mode's records: shape, order and units.
// See: context/lib/testing_guide.md

use glam::DVec3;
use serde_json::json;

use super::*;
use crate::map_data::LeakSeed;

fn map_with_seeds(seeds: Vec<LeakSeed>) -> MapData {
    let mut map = crate::parse::parse_map_file(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/leaks/empty.map"),
        MapFormat::IdTech2,
    )
    .expect("parses");
    map.leak_seeds = seeds;
    map
}

fn seed(entity: usize, authored_units: [f64; 3]) -> LeakSeed {
    let authored = map_units_to_engine(DVec3::from(authored_units), MapFormat::IdTech2);
    LeakSeed {
        entity,
        classname: "player_spawn".to_string(),
        point: authored,
        authored,
        source_label: String::new(),
    }
}

fn close(value: &Value, expected: [f64; 3]) -> bool {
    let array = value.as_array().expect("a point");
    array
        .iter()
        .zip(expected)
        .all(|(got, want)| (got.as_f64().expect("a number") - want).abs() < 1e-9)
}

#[test]
fn records_list_entity_seeds_then_from_points_in_map_units() {
    let map = map_with_seeds(vec![seed(1, [64.0, 64.0, 24.0])]);
    let opening = map_units_to_engine(DVec3::new(272.0, 128.0, 64.0), MapFormat::IdTech2);
    let check = LeakCheck {
        probe_in_solid: false,
        outcomes: vec![
            SeedOutcome::Leaks {
                path: vec![opening],
                see_through: Vec::new(),
            },
            SeedOutcome::Solid,
        ],
    };
    let from = [DVec3::new(-8.0, 128.0, 64.0)];
    let report = records(
        &check,
        &map,
        &SurfaceClasses::default(),
        &from,
        MapFormat::IdTech2,
    );
    assert_eq!(report["probe"], json!("empty"));
    let seeds = report["seeds"].as_array().expect("seeds");
    assert_eq!(seeds.len(), 2);
    assert_eq!(seeds[0]["entity"], json!(1));
    assert_eq!(seeds[0]["classname"], json!("player_spawn"));
    assert!(close(&seeds[0]["origin"], [64.0, 64.0, 24.0]), "{report}");
    assert_eq!(seeds[0]["outcome"], json!("leaks"));
    assert!(
        close(&seeds[0]["path"][0], [272.0, 128.0, 64.0]),
        "{report}"
    );
    assert_eq!(seeds[1]["from"], json!(0));
    assert_eq!(seeds[1]["origin"], json!([-8.0, 128.0, 64.0]));
    assert_eq!(seeds[1]["outcome"], json!("solid"));
    assert_eq!(seeds[1]["path"], json!([]));
    assert!(
        seeds[0].get("see_through").is_none(),
        "a way out through open air names no brush: {report}"
    );
}

#[test]
fn a_leak_through_see_through_brushes_lists_each_ones_place_and_texture() {
    let mut map = map_with_seeds(vec![seed(1, [64.0, 64.0, 24.0])]);
    let root = tempfile::tempdir().expect("a content root");
    let grate = root.path().join("textures/fences/grate.png");
    std::fs::create_dir_all(grate.parent().expect("a folder")).expect("a textures folder");
    let mut image = image::RgbaImage::from_pixel(8, 8, image::Rgba([90, 90, 90, 255]));
    image.get_pixel_mut(3, 3).0[3] = 0;
    image.save(&grate).expect("the diffuse writes");
    map.brush_volumes[2].sides[1].texture = "textures/fences/GRATE".to_string();
    let classes = SurfaceClasses::of_map(
        &map,
        &TextureIndex::of_root(&root.path().join("textures")),
        &MaterialsToml::load(root.path()),
        None,
    );
    let check = LeakCheck {
        probe_in_solid: false,
        outcomes: vec![SeedOutcome::Leaks {
            path: Vec::new(),
            see_through: vec![2],
        }],
    };
    let report = records(&check, &map, &classes, &[], MapFormat::IdTech2);
    assert_eq!(
        report["seeds"][0]["see_through"],
        json!([{"entity": 0, "brush": 2, "texture": "fences/grate"}])
    );
}

#[test]
fn a_probe_in_solid_reports_no_seed() {
    let map = map_with_seeds(vec![seed(1, [0.0, 0.0, 0.0])]);
    let check = LeakCheck {
        probe_in_solid: true,
        outcomes: Vec::new(),
    };
    assert_eq!(
        records(
            &check,
            &map,
            &SurfaceClasses::default(),
            &[],
            MapFormat::IdTech2
        ),
        json!({"probe": "solid", "seeds": []})
    );
}
