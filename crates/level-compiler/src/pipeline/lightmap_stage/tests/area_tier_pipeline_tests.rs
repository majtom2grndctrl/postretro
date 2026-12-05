//! Area-light reach tiers through the whole compiler: a hall whose dim panel's
//! tier passes its exact reach over a lit crate and a mover builds the same PRL,
//! every section, and the same texel-step warnings and mover-light lines, as a
//! build tracing at the exact reach; warm equals cold, and an in-tier intensity
//! edit re-traces no partition.
//! See: context/lib/build_pipeline.md §Compiler pipeline (Area lights)

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use postretro_test_log_capture::LogCapture;

use crate::area_light::derived_reach;
use crate::cache::CacheTestAccess;
use crate::coloured_bounce_test_fixtures::{box_brush, box_brush_sides, write_texture};
use crate::pipeline::lightmap_stage::light_tier::{
    REACH_TIER_RATIO, ReachTiers, reach_tier_top, with_reach_tiers,
};
use crate::pipeline::lightmap_stage::with_reach_verify;

/// Map units per metre.
const UNITS_PER_M: f64 = 1.0 / 0.0254;
/// The glass: 64 units square, its emitting face 120 units up.
const GLASS_MIN: [f64; 3] = [32.0, 64.0, 120.0];
const GLASS_MAX: [f64; 3] = [96.0, 128.0, 120.0];
/// `light 9`: radiance 9/300, derived reach ≈ 4.5 m in the √2 tier topped at
/// 4√2 ≈ 5.66 m.
const BASE_LIGHT: u32 = 9;
/// `light 11`: reach ≈ 4.98 m, the same tier.
const IN_TIER_LIGHT: u32 = 11;
/// A crate on the floor whose top lies wholly between the two.
const CRATE: ([i32; 3], [i32; 3]) = ([248, 136, 0], [280, 168, 16]);
/// A 16-unit mover sliding 16 units north, at both ends past the exact
/// reach sphere and inside the tier's.
const MOVER: ([i32; 3], [i32; 3]) = ([264, 88, 0], [280, 104, 16]);
const MOVER_TRAVEL: i32 = 16;

/// A sealed white hall, 320 × 192 × 128 units, lit only by a ceiling panel
/// at `light`, with the crate and the mover in the band its tier adds.
fn band_hall(light: u32) -> String {
    let white = "bounce/white";
    let world = [
        box_brush([-16, -16, -16], [336, 208, 0], white),
        box_brush([-16, -16, 128], [336, 208, 144], white),
        box_brush([-16, -16, 0], [0, 208, 128], white),
        box_brush([320, -16, 0], [336, 208, 128], white),
        box_brush([0, -16, 0], [320, 0, 128], white),
        box_brush([0, 192, 0], [320, 208, 128], white),
        box_brush(CRATE.0, CRATE.1, white),
    ]
    .join("\n");
    let glass = box_brush_sides(
        [
            GLASS_MIN[0] as i32,
            GLASS_MIN[1] as i32,
            GLASS_MIN[2] as i32,
        ],
        [GLASS_MAX[0] as i32, GLASS_MAX[1] as i32, 128],
        [white, white, white, white, "bounce/glass", white],
    );
    let mover = box_brush(MOVER.0, MOVER.1, white);
    let centre = |axis: usize| (MOVER.0[axis] + MOVER.1[axis]) / 2;
    let (x, y, z) = (centre(0), centre(1), centre(2));
    let y_end = y + MOVER_TRAVEL;
    format!(
        "{{\n\"classname\" \"worldspawn\"\n{world}\n}}\n\
         {{\n\"classname\" \"player_spawn\"\n\"origin\" \"160 40 32\"\n}}\n\
         {{\n\"classname\" \"light_area\"\n\"light\" \"{light}\"\n{glass}\n}}\n\
         {{\n\"classname\" \"kinematic_mover\"\n\"name\" \"cart\"\n\"path\" \"cart_a\"\n\
         \"speed\" \"1\"\n{mover}\n}}\n\
         {{\n\"classname\" \"kinematic_waypoint\"\n\"name\" \"cart_a\"\n\"next\" \"cart_b\"\n\
         \"origin\" \"{x} {y} {z}\"\n}}\n\
         {{\n\"classname\" \"kinematic_waypoint\"\n\"name\" \"cart_b\"\n\
         \"origin\" \"{x} {y_end} {z}\"\n}}\n"
    )
}

/// Distance in metres from map point `p` to the glass.
fn glass_distance(p: [f64; 3]) -> f64 {
    let d = |axis: usize| {
        (GLASS_MIN[axis] - p[axis])
            .max(0.0)
            .max(p[axis] - GLASS_MAX[axis])
    };
    (d(0).powi(2) + d(1).powi(2) + d(2).powi(2)).sqrt() / UNITS_PER_M
}

/// Distance in metres from map point `p` to the glass's centre.
fn centre_distance(p: [f64; 3]) -> f64 {
    let c = |axis: usize| (GLASS_MIN[axis] + GLASS_MAX[axis]) / 2.0 - p[axis];
    (c(0).powi(2) + c(1).powi(2) + c(2).powi(2)).sqrt() / UNITS_PER_M
}

/// The nearest point of box `(min, max)` to the glass's centre.
fn nearest_to_centre((min, max): ([i32; 3], [i32; 3])) -> [f64; 3] {
    let c = |axis: usize| {
        ((GLASS_MIN[axis] + GLASS_MAX[axis]) / 2.0)
            .clamp(f64::from(min[axis]), f64::from(max[axis]))
    };
    [c(0), c(1), c(2)]
}

/// The exact reach at `light`, the √2 tier's top, and the panel's
/// circumradius, in metres.
fn reaches(light: u32) -> (f64, f64, f64) {
    let side = (GLASS_MAX[0] - GLASS_MIN[0]) / UNITS_PER_M;
    let reach = derived_reach(f64::from(light) / 300.0, side * side) as f32;
    let tier = reach_tier_top(reach, REACH_TIER_RATIO);
    (f64::from(reach), f64::from(tier), side * 0.5 * 2f64.sqrt())
}

/// One in-process build's PRL and the lines a tier must not move.
struct Built {
    prl: Vec<u8>,
    /// Texel-step warnings and `[MoverLight]` lines, in order.
    lines: Vec<String>,
    /// A cached build's partition and directory accesses.
    accesses: Option<(CacheTestAccess, CacheTestAccess)>,
}

/// Compile `map` in process from `<root>/maps/hall.map`, cold, or warm over
/// `<root>/cache` with reach verify off (verify mode reads no lightmap
/// entry).
fn compile(root: &Path, map: &str, cached: bool) -> Built {
    let map_path = root.join("maps/hall.map");
    std::fs::create_dir_all(map_path.parent().unwrap()).unwrap();
    std::fs::write(&map_path, map).unwrap();
    let out = root.join("hall.prl");
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut argv = vec![
        path(&map_path),
        "-o".to_owned(),
        path(&out),
        "--baked-root".to_owned(),
        path(&root.join("baked")),
    ];
    if cached {
        argv.extend(["--cache-dir".to_owned(), path(&root.join("cache"))]);
    } else {
        argv.push("--no-cache".to_owned());
    }
    let args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    let cache = crate::construct_stage_cache(&args);
    assert_eq!(cache.is_some(), cached, "the cache opens as asked");
    let tally = cache.clone();
    let logs = LogCapture::start();
    let run = || {
        crate::pipeline::run(
            &args,
            cache,
            Instant::now(),
            Arc::new(crate::reporter::PlainReporter::new(
                Instant::now(),
                crate::logger::LogSink::default(),
            )),
            Arc::new(crate::governor::Governor::new(2, false)),
        )
    };
    let result = if cached {
        with_reach_verify(false, run)
    } else {
        run()
    };
    result.unwrap_or_else(|error| panic!("the band hall compiles: {error:#}"));
    let lines = logs
        .records()
        .into_iter()
        .filter(|record| {
            (record.level == log::Level::Warn && record.message.contains("texel step"))
                || (record.message.starts_with("[MoverLight]") && !record.message.contains(" memo"))
        })
        .map(|record| without_timings(&record.message))
        .collect();
    Built {
        prl: std::fs::read(&out).expect("the PRL is written"),
        lines,
        accesses: tally.map(|cache| {
            (
                cache.test_access("lightmap_layer"),
                cache.test_access("lightmap_light"),
            )
        }),
    }
}

/// `line` with each wall time (`0.02 s`, `1.5 ms`) replaced by `<t>`: the
/// only part of a mover-light line two equal builds may differ in.
fn without_timings(line: &str) -> String {
    let words: Vec<&str> = line.split(' ').collect();
    let mut kept = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let unit = words
            .get(i + 1)
            .map(|w| w.trim_end_matches([',', ';', ')']));
        if words[i].parse::<f64>().is_ok() && matches!(unit, Some("s" | "ms")) {
            kept.push("<t>".to_owned());
            i += 2;
        } else {
            kept.push(words[i].to_owned());
            i += 1;
        }
    }
    kept.join(" ")
}

// T2 (pin P22), with warm = cold and T1 through the whole pipeline: the
// panel's tier passes its exact reach over the crate's top and the mover at
// both ends. A tiered build equals a build tracing at the exact reach, every
// section, warning and mover-light line included; a first cached build and
// a warm in-tier intensity edit each equal cold, and the edit re-traces no
// partition.
#[test]
fn a_tiered_hall_builds_the_exact_reach_output_and_its_in_tier_edit_hits_its_partitions() {
    let (reach, tier, circumradius) = reaches(BASE_LIGHT);
    assert!(tier > reach, "the tier passes the exact reach");
    let crate_top = [CRATE.0[0], CRATE.0[1], CRATE.1[2]].map(f64::from);
    let crate_far = CRATE.1.map(f64::from);
    assert!(
        glass_distance(crate_top) > reach && glass_distance(crate_far) < tier,
        "the crate's top lies between the exact reach and the tier top"
    );
    for offset in [0, MOVER_TRAVEL] {
        let pose = (
            [MOVER.0[0], MOVER.0[1] + offset, MOVER.0[2]],
            [MOVER.1[0], MOVER.1[1] + offset, MOVER.1[2]],
        );
        let nearest = nearest_to_centre(pose);
        assert!(
            centre_distance(nearest) > circumradius + reach + 0.01
                && centre_distance(nearest) < circumradius + tier,
            "the mover at +{offset} lies past the exact reach sphere, inside the tier's"
        );
        assert!(
            glass_distance(nearest) > reach && glass_distance(nearest) < tier,
            "the mover at +{offset} lies in the band"
        );
    }
    assert_eq!(reaches(IN_TIER_LIGHT).1, tier, "the edit keeps the tier");

    let root = tempfile::tempdir().expect("hall root");
    for name in ["white", "glass", "glass_e"] {
        write_texture(root.path(), name, [255, 255, 255]);
    }
    let base = band_hall(BASE_LIGHT);
    let tiered = compile(root.path(), &base, false);
    let exact = with_reach_tiers(ReachTiers::Exact, || compile(root.path(), &base, false));
    assert!(
        tiered.prl == exact.prl,
        "the tiered PRL equals the exact-reach PRL"
    );
    assert_eq!(
        tiered.lines, exact.lines,
        "texel-step warnings and mover-light lines"
    );
    assert!(
        tiered
            .lines
            .iter()
            .any(|line| line.starts_with("[MoverLight]")),
        "the mover is analysed: {:?}",
        tiered.lines
    );

    let first = compile(root.path(), &base, true);
    assert!(
        first.prl == tiered.prl,
        "the first cached build equals cold"
    );
    assert_eq!(first.lines, tiered.lines);

    let edited = band_hall(IN_TIER_LIGHT);
    let warm = compile(root.path(), &edited, true);
    let cold = compile(root.path(), &edited, false);
    assert!(
        warm.prl == cold.prl,
        "the in-tier edit's warm build equals cold"
    );
    assert_eq!(warm.lines, cold.lines);
    let (partitions, directory) = warm.accesses.expect("a cached build");
    assert!(
        partitions.read_attempts > 0 && partitions.read_hits == partitions.read_attempts,
        "the edit reads its partitions from the cache: {partitions:?}"
    );
    assert_eq!(
        partitions.writes, 0,
        "no partition re-traces: {partitions:?}"
    );
    assert_eq!(directory.writes, 0, "the directory hits: {directory:?}");
}
