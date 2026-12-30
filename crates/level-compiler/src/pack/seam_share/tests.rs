//! The share's threshold, its two readings, and what an author sees.

use log::Level;
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::level_load_cost::{
    LevelLoadCost, LevelModels, LoadTerm, ShAtlasLoad, ShDeltaLoad,
};
use postretro_level_format::lightmap::{
    IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F, LIGHTMAP_POOL_LAYER_EDGE, LightmapBlock,
    LightmapMode,
};
use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::map_entity::{MapEntityRecord, MapEntitySection};
use postretro_level_format::memory_target::SEAM_SIDE_BYTES;
use postretro_level_format::mover_probe_channel::MoverLightNamespace;
use postretro_level_format::pool_window_cost::WindowCost;
use postretro_level_format::seam_windows::SeamWindowRecord;
use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::pack::bound_report::mib;
use crate::pack::sh_mandatory_bound::ClusterLists;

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
            models: LevelModels::Placed(&entities.entries),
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
        settle: HeldComposeWork {
            rows: 3505,
            row_passes: 10515,
            frames: 107,
        },
        crossing: RegionCrossing::WayIn(4.5),
    }
}

/// What every `door` prints under its share.
const DOOR_COSTS: [&str; 2] = [
    "  entering this map here: 3505 rows of probe lighting for the whole seam, 10515 row-passes, \
     107 frames; composing takes at least 1.8 s at 60 frames a second",
    "  leaving it here: a player at 15 m/s reaches the seam 0.3 s after entering its prefetch \
     region",
];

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
    let share = format!(
        "Seam window \"door\": {} of lighting; this map's share while the seam holds two maps: \
         817.5 MiB of 817.5 MiB",
        mib(room)
    );
    assert_eq!(at_limit.lines(), [&share, DOOR_COSTS[0], DOOR_COSTS[1]]);
    assert!(
        logged_warnings(&at_limit).is_empty(),
        "exactly at the limit is not above it"
    );

    let over = SeamShareReport::new(vec![door(room + 1)], load);
    let lines = over.lines();
    assert_eq!(lines.len(), 4, "{lines:?}");
    let warnings = logged_warnings(&over);
    let [warning] = warnings.as_slice() else {
        panic!("one warning: {warnings:?}");
    };
    let text = lines[3].strip_prefix("  warning: ").expect("a warning");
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
    assert_eq!(report.lines().len(), 7);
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
    let [first, _, _, second, _, _, note] = lines.as_slice() else {
        panic!("two seams and one note: {lines:?}");
    };
    for line in [first, second] {
        assert!(line.contains("maps: at least "), "{line}");
    }
    assert_eq!(
        note,
        "  share at least: counts the models this map places and the build can read; scripts may \
         load more"
    );
    assert!(logged_warnings(&report).is_empty());
}

#[test]
fn a_share_nothing_can_raise_reads_as_exact() {
    let lines = SeamShareReport::new(vec![door(1)], load(0, None)).lines();
    let [share, ..] = lines.as_slice() else {
        panic!("a line for the share");
    };
    assert!(!share.contains("at least"), "{lines:?}");
    assert!(!lines.iter().any(|line| line.contains("share at least")));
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

#[test]
fn a_region_with_no_way_in_or_no_way_out_says_so() {
    let line = |crossing| {
        let seam = PricedSeam {
            crossing,
            ..door(1)
        };
        SeamShareReport::new(vec![seam], load(0, None)).lines()[2].clone()
    };
    let covers = line(RegionCrossing::FarEnd(30.0));
    assert!(covers.contains("every way to the seam"), "{covers}");
    assert!(covers.contains("2.0 s from the far end"), "{covers}");
    let past = line(RegionCrossing::PastRegion(30.0));
    assert!(!past.contains("every way to the seam"), "{past}");
    assert!(past.contains("straight into the seam"), "{past}");
    assert!(past.contains("2.0 s from the region's far end"), "{past}");
    let apart = line(RegionCrossing::Apart);
    assert!(apart.contains("no way leads"), "{apart}");
}

fn dense_bound(worst_dense_slots: u32) -> ShMandatoryBoundEntry {
    ShMandatoryBoundEntry {
        lead: 0,
        worst_dense_slots,
        worst_cell: 0,
        families: Vec::new(),
    }
}

fn empty_directory() -> ClusterDirectorySection {
    ClusterDirectorySection {
        runtime_cell_count: 0,
        primitive_limit: 0,
        cell_limit: 0,
        clusters: Vec::new(),
        resources: Vec::new(),
        members: Vec::new(),
        ranges: Vec::new(),
        seam_portal_ids: Vec::new(),
        cluster_hints: Vec::new(),
        mandatory_bound: Vec::new(),
    }
}

/// A 5,000-slot window over a level with an id-35 atlas and `records`, and the
/// level's slot price.
fn direct_window(records: &[MoverDirectRecord]) -> (WindowCost, u64) {
    let octahedral = OctahedralShVolumeSection::placeholder();
    let direct = DirectShVolumeSection::placeholder();
    let emission = FinalizedShEmissionView::new(
        &octahedral,
        Some(&direct),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let demand = ClusterStorageDemand {
        cluster_nodes: ClusterLists::default(),
        node_slots: vec![8; 10_000],
        families: Vec::new(),
    };
    let pool = StreamedShPool {
        demand: &demand,
        level_bound: &[dense_bound(20_000)],
        directory: &empty_directory(),
        settle_clusters: &[],
        mover_direct_records: records,
    };
    let sh = windowed_sh_pool(emission, &pool).unwrap().unwrap();
    assert_eq!(sh.map.dense_slots, 80_000, "every stored tile once");
    let slot_bytes = sh.map.slot_bytes;
    let window = PoolWindow {
        sh: sized_bound(&[dense_bound(5_000)], &[]).unwrap().unwrap(),
        ..PoolWindow::default()
    };
    let pools = WindowedPools {
        sh: Some(sh),
        lightmap: None,
    };
    (price_pool_window(&pools, &window).unwrap(), slot_bytes)
}

// The runtime composes direct light at one texture pair more per slot, here
// because a mover gates a static term, with neither id 41 nor id 45 present.
#[test]
fn a_window_on_a_level_that_composes_direct_light_pays_1024_bytes_more_a_slot_in_both_roles() {
    let gate = MoverDirectRecord {
        namespace: MoverLightNamespace::StaticLight,
        carries_own_tile: true,
        light_index: 0,
        probe_mask: 1,
    };
    let (plain, plain_slot) = direct_window(&[]);
    let (composed, composed_slot) = direct_window(&[gate]);
    assert_eq!(composed_slot, plain_slot + 1024);
    for (plain, composed) in [
        (plain.first_pool.sh, composed.first_pool.sh),
        (plain.shrink.sh, composed.shrink.sh),
    ] {
        let slots = plain / plain_slot;
        assert!(slots >= 5_000, "{slots}");
        assert_eq!(composed - plain, slots * 1024);
    }
}

/// A level whose lightmap fills 64 pool layers, so a window's own bound and
/// not the whole level sizes the pool.
#[test]
fn a_window_pays_for_the_lightmap_layers_its_own_record_holds() {
    let edge = LIGHTMAP_POOL_LAYER_EDGE as u16;
    let lightmap = LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        mode: LightmapMode::Shadowed,
        blocks: (0..64)
            .map(|cell_id| LightmapBlock {
                cell_id,
                width: edge,
                height: edge,
                codec: BlockCodec::Raw,
                irradiance: Vec::new(),
                direction: Vec::new(),
            })
            .collect(),
    };
    let bounds = [30, 40].map(|lightmap| PerPool { lightmap, mask: 0 });
    let windows = SeamWindowsSection {
        records: (0..)
            .zip(bounds)
            .map(|(seam_index, lightmap_layers)| SeamWindowRecord {
                seam_index,
                seam_cells: vec![0],
                region_cells: vec![0],
                window_cells: vec![0],
                sh_bound: Vec::new(),
                lightmap_layers,
            })
            .collect(),
    };
    let seams = SeamsSection {
        seams: ["near", "far"]
            .map(|name| SeamRecord {
                source_entity: 0,
                name: name.to_owned(),
                target: "next".to_owned(),
                activation: SeamActivation::Touch,
                mode: SeamMode::Seamless,
                enabled_on_spawn: true,
                brushes: Vec::new(),
                landmark_origin: [0.0; 3],
                landmark_yaw: 0.0,
                reactions: Default::default(),
            })
            .to_vec(),
    };
    let octahedral = OctahedralShVolumeSection::placeholder();
    let emission =
        FinalizedShEmissionView::new(&octahedral, None, None, None, None, None, None, None, None)
            .unwrap();
    let report = resolve_seam_share(
        SeamShareInputs {
            windows: &windows,
            seams: &seams,
            emission,
            sh_pool: None,
            cells: &CellsSection {
                cells: Vec::new(),
                portal_refs: Vec::new(),
            },
            portals: &PortalsSection {
                vertices: Vec::new(),
                portals: Vec::new(),
            },
            lightmap: &lightmap,
            shadowmask: None,
            lightmap_streams: true,
            load: LevelLoad::default(),
        },
        &mut NoAssets,
    )
    .unwrap();

    let pools = WindowedPools {
        sh: None,
        lightmap: WindowedLightmapPools::of_indices(&lightmap.index(), None),
    };
    let lines = report.lines().join("\n");
    let priced = bounds.map(|lightmap| {
        let window = PoolWindow {
            lightmap,
            ..PoolWindow::default()
        };
        price_pool_window(&pools, &window).unwrap().larger().total()
    });
    assert!(priced[0] < priced[1], "{priced:?}");
    for (name, bytes) in ["near", "far"].into_iter().zip(priced) {
        let line = format!("Seam window \"{name}\": {} of lighting", mib(bytes));
        assert!(lines.contains(&line), "`{line}` in\n{lines}");
    }
}
