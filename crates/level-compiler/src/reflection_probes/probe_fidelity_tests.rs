// Reflection probes under bake fidelity, through the production pipeline in process: `low` and `high` share probe parts, and each equals `--release`.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity) · §Compiler pipeline step 14

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::section_tap::{TappedSection, arm_section_tap, take_section_tap};
use crate::coloured_bounce_test_fixtures::{Appearance, room_map, write_textures};

/// One in-process build of `map` into `out` with `flags`, over the stage
/// cache the flags name: the probe stage's id 54 as it returned it.
fn build(map: &Path, out: &Path, flags: &[&str]) -> TappedSection {
    let path = |path: &Path| path.to_string_lossy().into_owned();
    let args = crate::parse_args_from(
        [
            path(map),
            "-o".to_owned(),
            path(&out.join("out.prl")),
            "--baked-root".to_owned(),
            path(&out.join("baked")),
            // A coarse probe grid and lightmap keep the bake small.
            "--sh-probe-spacing".to_owned(),
            "2".to_owned(),
            "--lightmap-density".to_owned(),
            "0.25".to_owned(),
        ]
        .into_iter()
        .chain(flags.iter().map(|flag| (*flag).to_owned())),
    )
    .expect("arguments parse");
    let cache = crate::construct_stage_cache(&args);
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(Instant::now(), crate::logger::LogSink::default()),
    );
    arm_section_tap();
    crate::pipeline::lightmap_stage::with_reach_verify(false, || {
        crate::pipeline::run(
            &args,
            cache,
            Instant::now(),
            reporter,
            Arc::new(crate::governor::Governor::new(2, false)),
        )
    })
    .unwrap_or_else(|error| panic!("{} compiles: {error:#}", map.display()));
    take_section_tap()
        .expect("the build reached the probe stage")
        .expect("the pool places a probe")
}

// AC 16 and AC 22's `low` arm: bake fidelity reaches no probe input, so a
// `high` build after a `low` one over the same cache serves every probe
// from the `low` build's entries, and neither marks a probe approximate.
// Both equal `--release`, which opens no stage cache.
#[test]
fn low_then_high_shares_probe_parts_and_both_equal_release() {
    let root = tempfile::tempdir().unwrap();
    write_textures(root.path());
    std::fs::create_dir_all(root.path().join("maps")).unwrap();
    let map = root.path().join("maps/pool_room.map");
    std::fs::write(&map, room_map(Appearance::RedWall, true, false)).unwrap();
    let cache = root.path().join("cache");
    let cache = cache.to_str().expect("a UTF-8 path");

    let low = build(
        &map,
        root.path(),
        &["--bake-fidelity", "low", "--cache-dir", cache],
    );
    let logs = LogCapture::start();
    let high = build(
        &map,
        root.path(),
        &["--bake-fidelity", "high", "--cache-dir", cache],
    );
    let probes = high.probes;
    assert!(probes > 0);
    logs.assert_logged_once(
        Level::Info,
        &format!("[cache] reflection_probes hit: {probes} of {probes} probe(s) hit"),
    );
    assert!(
        logs.records().iter().all(|record| {
            !(record.message.contains("[ReflectionProbes]")
                && record.message.contains("approximate"))
        }),
        "no probe is marked approximate"
    );
    drop(logs);
    let release_dir = root.path().join("release");
    std::fs::create_dir_all(&release_dir).unwrap();
    let release = build(&map, &release_dir, &["--release"]);
    assert_eq!(low, high);
    assert_eq!(high, release);
}
