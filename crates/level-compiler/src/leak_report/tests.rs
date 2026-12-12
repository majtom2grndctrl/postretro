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
            },
            SeedOutcome::Solid,
        ],
    };
    let from = [DVec3::new(-8.0, 128.0, 64.0)];
    let report = records(&check, &map, &from, MapFormat::IdTech2);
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
}

#[test]
fn a_probe_in_solid_reports_no_seed() {
    let map = map_with_seeds(vec![seed(1, [0.0, 0.0, 0.0])]);
    let check = LeakCheck {
        probe_in_solid: true,
        outcomes: Vec::new(),
    };
    assert_eq!(
        records(&check, &map, &[], MapFormat::IdTech2),
        json!({"probe": "solid", "seeds": []})
    );
}
