// The reflection-probe placement memo: what hits and misses it, and the warnings a hit replays.
// See: context/lib/build_pipeline.md §Build Cache

use log::Level;
use postretro_test_log_capture::{CapturedRecord, LogCapture};

use super::capture_exclusion_test_fixtures::{CaptureFixture, pool_between, textured_room};
use super::exclusion_stage_tests::pipeline_build;
use super::placement_memo::PLACEMENT_STAGE;
use super::placement_test_fixtures::{box_brush, entity, reflection_volume};
use super::probe_cache_test_fixtures::reads_and_writes;
use super::{MemoUse, bake_or_load_reflection_probes};
use crate::bake_control::BakeControl;
use crate::cache::{ProbePart, StageCache};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// The drop warning: a box over no water.
const DROP_WARNING: &str = "binds no up-facing fluid face";
/// The capture-point warning: the east pool's derived point in the block.
const POINT_WARNING: &str = "is in solid; dropped";

/// A block hanging 1.5 mm over the east pool's centroid: not flush, so the
/// water under it stays, and the derived capture point 2 mm up is inside it.
fn block() -> String {
    box_brush([40.0, -16.0, 16.059], [72.0, 16.0, 112.0])
}

/// The entities around the room: the west pool from map x `west_near`, the
/// east pool under the block, a box over no water, and a light of
/// `intensity`.
fn entities(west_near: f64, intensity: u32) -> Vec<String> {
    vec![
        pool_between(west_near, -16.0),
        pool_between(16.0, 96.0),
        reflection_volume("", [-120.0, 100.0, 64.0], [-100.0, 120.0, 120.0]),
        entity(
            "light",
            &format!(
                "\"origin\" \"0 96 112\"\n\"light\" \"{intensity}\"\n\"_falloff_range\" \"256\"\n\"_light_size\" \"0\""
            ),
            &[],
        ),
    ]
}

/// Where the animated light starts, by the west wall, and where it moves, by
/// the east wall: its short reach lights different faces from each.
const ANIMATED_WEST: i32 = -96;
const ANIMATED_EAST: i32 = 96;

/// An animated light (`style` 2) at map x `x` in the room's south half.
fn animated_light(x: i32) -> String {
    entity(
        "light",
        &format!(
            "\"origin\" \"{x} -96 64\"\n\"light\" \"200\"\n\"style\" \"2\"\n\"_falloff_range\" \"96\"\n\"_light_size\" \"0\""
        ),
        &[],
    )
}

/// The room with [`entities`] and the animated light at map x `animated_x`.
fn map_text(west_near: f64, intensity: u32, animated_x: i32) -> String {
    let mut world = textured_room();
    world.push(block());
    let mut all = vec![entity("worldspawn", "", &world)];
    all.extend(entities(west_near, intensity));
    all.push(animated_light(animated_x));
    all.join("\n") + "\n"
}

/// The `[ReflectionProbes]` warnings in `logs`, as logged.
fn probe_warnings(logs: &LogCapture) -> Vec<(String, String)> {
    logs.records()
        .into_iter()
        .filter(|record: &CapturedRecord| {
            record.level == Level::Warn && record.message.starts_with("[ReflectionProbes]")
        })
        .map(|record| (record.target, record.message))
        .collect()
}

fn hits_and_writes(cache: &StageCache, stage: &str) -> (usize, usize) {
    let access = cache.test_access(stage);
    (access.read_hits, access.writes)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

// P3: an unchanged rebuild, a light edit and an animated light's move hit
// the placement memo, a brush edit that moves a probe misses it, and a hit
// replays the cold build's drop and capture-point warnings word for word.
// The animated light's move changes only what the capture reads (its weight
// maps and the vertices' animated blocks), so capture re-runs. Every warm
// build's PRL is the cold build's.
#[test]
fn placement_memo_hits_unless_placement_moves_and_replays_its_warnings() {
    let warm = tempfile::tempdir().unwrap();
    let map = warm.path().join("memo.map");
    let warm_prl = || std::fs::read(warm.path().join("out.prl")).unwrap();
    let cold_prl = |text: &str| {
        let cold = tempfile::tempdir().unwrap();
        pipeline_build(cold.path(), &cold.path().join("memo.map"), text);
        std::fs::read(cold.path().join("out.prl")).unwrap()
    };
    let logs = LogCapture::start();

    let base = map_text(-96.0, 300, ANIMATED_WEST);
    let cache = pipeline_build(warm.path(), &map, &base);
    assert_eq!(hits_and_writes(&cache, PLACEMENT_STAGE), (0, 1), "cold");
    let cold_warnings = probe_warnings(&logs);
    let base_prl = warm_prl();
    for needle in [DROP_WARNING, POINT_WARNING] {
        assert_eq!(
            cold_warnings
                .iter()
                .filter(|(_, message)| message.contains(needle))
                .count(),
            1,
            "{needle}: {cold_warnings:?}"
        );
    }

    logs.clear();
    let cache = pipeline_build(warm.path(), &map, &base);
    assert_eq!(hits_and_writes(&cache, PLACEMENT_STAGE), (1, 0), "no-op");
    assert_eq!(
        reads_and_writes(&cache, ProbePart::Entry),
        (1, 0),
        "no-op capture"
    );
    assert_eq!(probe_warnings(&logs), cold_warnings, "a hit replays");
    assert_eq!(warm_prl(), base_prl, "no-op");

    let dimmed = map_text(-96.0, 240, ANIMATED_WEST);
    logs.clear();
    let cache = pipeline_build(warm.path(), &map, &dimmed);
    assert_eq!(
        hits_and_writes(&cache, PLACEMENT_STAGE),
        (1, 0),
        "light edit"
    );
    assert_eq!(probe_warnings(&logs), cold_warnings, "a light edit replays");
    assert_eq!(warm_prl(), cold_prl(&dimmed), "light edit");

    let animated = map_text(-96.0, 240, ANIMATED_EAST);
    logs.clear();
    let cache = pipeline_build(warm.path(), &map, &animated);
    assert_eq!(
        hits_and_writes(&cache, PLACEMENT_STAGE),
        (1, 0),
        "animated light move"
    );
    assert_eq!(
        reads_and_writes(&cache, ProbePart::Entry),
        (0, 1),
        "an animated light move re-captures"
    );
    let replayed = probe_warnings(&logs);
    for warning in cold_warnings
        .iter()
        .filter(|(_, message)| message.contains(DROP_WARNING) || message.contains(POINT_WARNING))
    {
        assert!(
            replayed.contains(warning),
            "an animated light move replays {warning:?}: {replayed:?}"
        );
    }
    assert_eq!(warm_prl(), cold_prl(&animated), "animated light move");

    // The west pool's near edge moves, and its derived probe with it.
    let moved = map_text(-64.0, 240, ANIMATED_EAST);
    let cache = pipeline_build(warm.path(), &map, &moved);
    assert_eq!(
        hits_and_writes(&cache, PLACEMENT_STAGE),
        (0, 1),
        "brush edit"
    );
    assert_eq!(warm_prl(), cold_prl(&moved), "brush edit");
}

// The stage reports what each memo did: a cold run misses both, a rerun hits
// both, and an uncached run looks up neither.
#[test]
fn stage_outcome_reports_each_memo() {
    let mut world = textured_room();
    world.push(block());
    let room = CaptureFixture::compile(&world, &entities(-96.0, 300));
    let control = BakeControl::unrestricted();
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let uses = |cache: Option<&StageCache>| {
        let outcome = room
            .with_inputs(|inputs| bake_or_load_reflection_probes(inputs, cache, &control))
            .unwrap();
        assert!(outcome.section.is_some(), "the west pool keeps its probe");
        (outcome.placement, outcome.capture)
    };
    assert_eq!(uses(Some(&cache)), (MemoUse::Miss, MemoUse::Miss));
    assert_eq!(uses(Some(&cache)), (MemoUse::Hit, MemoUse::Hit));
    assert_eq!(uses(None), (MemoUse::Uncached, MemoUse::Uncached));
}
