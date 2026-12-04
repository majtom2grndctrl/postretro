// A map priced past its ray-record ceiling says SH baked whole only when it does: the
// gate's price alone warns of nothing, a volume miss warns once by name and its Build
// Summary says so, and a volume hit, which traces no ray, says neither.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::super::bounce::DEFAULT_BOUNCE_FILL;
use super::super::ray_record_test_fixtures::{SPACING, bake_with, layout, lights, map_file, room};
use super::super::test_scene::Scene;
use super::super::{plan_sh_base, ray_record_price};
use super::locality::RecordOutcome;
use crate::cache::{RayRecordVerdict, StageCache};
use crate::map_data::MapLight;
use crate::sh_bake::static_light_refs;

/// The gate's price of `lights` over `scene` through `cache`, as the
/// pipeline makes it.
fn priced(scene: &Scene, lights: &[MapLight], cache: &StageCache) -> RayRecordVerdict {
    let grid = layout(scene, lights);
    let valid = grid.validity.iter().filter(|&&v| v != 0).count() as u64;
    scene.with_ctx(lights, |ctx| {
        let (handoff, _) = plan_sh_base(
            &scene.geometry,
            &static_light_refs(ctx),
            0,
            SPACING,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced");
        cache
            .price_ray_records(u64::MAX, ray_record_price(&handoff, valid))
            .verdict
    })
}

#[test]
fn past_the_ceiling_only_a_volume_miss_warns_and_says_sh_baked_whole() {
    let lights = lights();
    let scene = room(1.0, &[], &[]);
    let root = tempfile::tempdir().expect("root");
    let map = map_file(root.path(), "ceiling-room.map");
    let cache_dir = root.path().join("cache");
    let past = "SH ray records past their ceiling: ceiling-room.map";
    let capture = LogCapture::start();

    // First build: the volume misses, so SH bakes whole.
    let miss = StageCache::open_for_build(&cache_dir, &map, u64::MAX)
        .unwrap()
        .with_ray_record_budget(1024);
    let verdict = priced(&scene, &lights, &miss);
    assert_eq!(verdict, RayRecordVerdict::PastCeiling);
    capture.assert_not_logged(Level::Warn, past);
    let (_, records) = bake_with(&scene, &lights, Some(&miss), verdict);
    assert_eq!(records.outcome, RecordOutcome::PastCeiling);
    capture.assert_logged_once(Level::Warn, past);
    let lines = miss.summary_lines(u64::MAX);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("priced past") && line.ends_with("; SH baked whole")),
        "{lines:?}"
    );
    miss.finish_successful_build(u64::MAX);

    // Second build, still past the ceiling: the volume hits and no ray
    // traces.
    capture.clear();
    let hit = StageCache::open_for_build(&cache_dir, &map, u64::MAX)
        .unwrap()
        .with_ray_record_budget(1024);
    let verdict = priced(&scene, &lights, &hit);
    assert_eq!(verdict, RayRecordVerdict::PastCeiling);
    let (_, records) = bake_with(&scene, &lights, Some(&hit), verdict);
    assert_eq!(records.outcome, RecordOutcome::VolumeHit);
    capture.assert_not_logged(Level::Warn, past);
    let lines = hit.summary_lines(u64::MAX);
    assert!(
        lines.iter().any(|line| line.contains("priced past")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains("SH baked whole")),
        "{lines:?}"
    );
}
