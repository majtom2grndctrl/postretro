//! The share's threshold, its two readings, and what an author sees.

use log::Level;
use postretro_level_format::level_load_cost::{LevelLoadCost, LoadTerm, ShAtlasLoad, ShDeltaLoad};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::map_entity::{MapEntityRecord, MapEntitySection};
use postretro_level_format::memory_target::SEAM_SIDE_BYTES;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::pack::bound_report::mib;

struct NoAssets;

impl LoadAssets for NoAssets {
    fn material_sidecar(&mut self, _key: &[u8; 32]) -> Option<Vec<u8>> {
        None
    }

    fn model(&mut self, _handle: &str) -> Option<ModelLoad> {
        None
    }
}

/// A level that loads `sh_layers` whole 2048² irradiance layers (none loads no
/// volume) and places one `classname`.
fn load(sh_layers: u32, classname: Option<&str>) -> LevelLoadCost {
    let entities = MapEntitySection {
        entries: classname
            .map(|classname| MapEntityRecord {
                classname: classname.to_owned(),
                origin: [0.0; 3],
                angles: [0.0; 3],
                key_values: Vec::new(),
                tags: Vec::new(),
            })
            .into_iter()
            .collect(),
    };
    let volumes = ShLoad::Whole(WholeShLoad {
        grid_dimensions: [1; 3],
        base: ShAtlasLoad {
            format: IRRADIANCE_FORMAT_RGBA16F,
            dimensions: [2048; 2],
            layers: sh_layers,
        },
        direct: None,
        indirect_delta: ShDeltaLoad::default(),
        direct_delta: ShDeltaLoad::default(),
        animated_direct_delta: None,
    });
    price_level_load(
        &LevelLoad {
            entities: Some(&entities),
            sh: (sh_layers > 0).then_some(volumes),
            ..LevelLoad::default()
        },
        &mut NoAssets,
    )
}

fn door(window_bytes: u64) -> PricedSeam {
    PricedSeam {
        name: "door".to_owned(),
        window_bytes,
    }
}

fn logged_warnings(report: &SeamShareReport) -> Vec<String> {
    let capture = LogCapture::start();
    report.log();
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn)
        .map(|record| record.message)
        .collect()
}

#[test]
fn a_share_warns_above_half_of_what_two_maps_have_and_not_at_it() {
    let load = load(0, None);
    let room = SEAM_SIDE_BYTES - load.total();

    let at_limit = SeamShareReport::new(vec![door(room)], load);
    assert_eq!(
        at_limit.lines(),
        [format!(
            "Seam window \"door\": {} of lighting; this map's share while the seam holds two \
             maps: 724.0 MiB of 724.0 MiB",
            mib(room)
        )]
    );
    assert!(
        logged_warnings(&at_limit).is_empty(),
        "exactly at the limit is not above it"
    );

    let over = SeamShareReport::new(vec![door(room + 1)], load);
    let lines = over.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    let warnings = logged_warnings(&over);
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    let text = lines[1].strip_prefix("  warning: ").expect("a warning");
    assert_eq!(*warning, format!("[Compiler] {text}"));
    assert!(text.contains("\"door\""), "{text}");
    assert!(
        text.contains("a smaller level_seam_prefetch region"),
        "the window is most of it: {text}"
    );
}

#[test]
fn each_seam_is_judged_on_its_own_window() {
    let load = load(0, None);
    let report = SeamShareReport::new(vec![door(1), door(SEAM_SIDE_BYTES)], load);
    assert_eq!(logged_warnings(&report).len(), 1);
    assert_eq!(report.lines().len(), 3);
}

#[test]
fn a_map_too_large_without_its_window_is_told_its_largest_part() {
    // A stored and a composed atlas of 32 layers, 32 MiB each.
    let load = load(32, None);
    assert!(load.total() > SEAM_SIDE_BYTES);
    let warnings = logged_warnings(&SeamShareReport::new(vec![door(1)], load));
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    assert!(
        warning.contains(&format!(
            "the largest part is {}, {}",
            LoadTerm::ShVolumes.label(),
            mib(load.bytes(LoadTerm::ShVolumes))
        )),
        "{warning}"
    );
    assert!(!warning.contains("level_seam_prefetch"), "{warning}");
}

#[test]
fn a_share_scripts_can_raise_reads_as_at_least_without_a_warning() {
    let load = load(0, Some("player_spawn"));
    assert!(load.is_lower_bound());
    let report = SeamShareReport::new(vec![door(1), door(2)], load);
    let lines = report.lines();
    let [first, second, note] = lines.as_slice() else {
        panic!("two seams and one note: {lines:?}");
    };
    for line in [first, second] {
        assert!(line.contains("maps: at least "), "{line}");
    }
    assert_eq!(
        note,
        "  at least: counts the models this map places and the build can read; scripts may load \
         more"
    );
    assert!(logged_warnings(&report).is_empty());
}

#[test]
fn a_share_nothing_can_raise_reads_as_exact() {
    let lines = SeamShareReport::new(vec![door(1)], load(0, None)).lines();
    assert_eq!(lines.len(), 1);
    assert!(!lines[0].contains("at least"), "{lines:?}");
}

#[test]
fn a_map_without_a_seamless_seam_prints_nothing() {
    let load = load(32, Some("player_spawn"));
    for report in [
        SeamShareReport::default(),
        SeamShareReport::new(Vec::new(), load),
    ] {
        assert!(report.lines().is_empty());
        assert!(logged_warnings(&report).is_empty());
    }
}
