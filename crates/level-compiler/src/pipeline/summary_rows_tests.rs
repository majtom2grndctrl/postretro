// The Build Summary's rows on real builds: the SH rows, Packing's sub-rows,
// top-level rows that never overlap, and, run alone, a residual within its
// bound.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::coverage_proof_stage::COVERAGE_PROOF_ROW;
use super::light_setup_stage::LIGHT_SETUP_ROW;
use super::packing_stage::BUILD_FINISH_ROW;
use super::partition_stage::WATERTIGHTNESS_ROW;
use super::probe_grid_stage::PROBE_GRID_ROW;
use super::sh_analysis_span::SH_ANALYSIS_ROW;
use super::sh_gates_stage::SH_GATES_ROW;
use super::stage_costs::SH_COST_ROW;
use super::stamp_encode_stage::STAMP_ENCODE_ROW;
use super::surface_class_stage::SURFACE_CLASSES_ROW;
use super::{CACHE_OPEN_ROW, LIGHT_FOG_ENCODE_ROW, StageId};
use crate::coloured_bounce_test_fixtures::{
    Appearance, mover_entity, room_map, without_fluid, write_texture, write_textures,
};
use crate::reporter::{
    BuildSummary, PlainReporter, Reporter, SUMMARY_RESIDUAL_BOUND, StageProgress, TimingRow,
    overlapping_rows,
};

/// The plain reporter, keeping the summary it finalizes.
struct KeepSummary {
    plain: PlainReporter,
    summary: Mutex<Option<BuildSummary>>,
}

impl Reporter for KeepSummary {
    fn begin_stage(&self, id: StageId) {
        self.plain.begin_stage(id);
    }
    fn begin_background_stage(&self, id: StageId) {
        self.plain.begin_background_stage(id);
    }
    fn declare_progress(&self, id: StageId, progress: StageProgress) {
        self.plain.declare_progress(id, progress);
    }
    fn finish_stage(&self, id: StageId) {
        self.plain.finish_stage(id);
    }
    fn skip_stage(&self, id: StageId) {
        self.plain.skip_stage(id);
    }
    fn finalize(&self, summary: BuildSummary) {
        self.plain.finalize(BuildSummary::new(
            summary.timings.clone(),
            summary.total,
            summary.details.clone(),
        ));
        *self.summary.lock().unwrap() = Some(summary);
    }
    fn finalize_failure(&self) {
        self.plain.finalize_failure();
    }
}

/// One build's summary and the instant its clock started.
struct Built {
    summary: BuildSummary,
    started: Instant,
}

/// Compile `map` in process, cold or over `cache_dir`, with `flags`.
fn compile(map: &Path, out: &Path, cache_dir: Option<&Path>, flags: &[&str]) -> Built {
    let path = |path: &Path| path.to_string_lossy().into_owned();
    let cache_flags = match cache_dir {
        Some(dir) => vec!["--cache-dir".to_owned(), path(dir)],
        None => vec!["--no-cache".to_owned()],
    };
    let args = crate::parse_args_from(
        [
            path(map),
            "-o".to_owned(),
            path(&out.join("out.prl")),
            "--baked-root".to_owned(),
            path(&out.join("baked")),
        ]
        .into_iter()
        .chain(flags.iter().map(|flag| (*flag).to_owned()))
        .chain(cache_flags),
    )
    .unwrap();
    // The clock starts before the cache opens, as prl-build's does.
    let started = Instant::now();
    let cache = cache_dir.map(|_| crate::construct_stage_cache(&args).expect("a warm build"));
    let reporter = Arc::new(KeepSummary {
        plain: PlainReporter::new(started, crate::logger::LogSink::default()),
        summary: Mutex::new(None),
    });
    crate::pipeline::run(
        &args,
        cache,
        started,
        Arc::clone(&reporter) as Arc<dyn Reporter>,
        Arc::new(crate::governor::Governor::new(2, false)),
    )
    .unwrap_or_else(|error| panic!("{} compiles: {error:#}", map.display()));
    let summary = reporter.summary.lock().unwrap().take().expect("a summary");
    Built { summary, started }
}

fn top_level<'a>(summary: &'a BuildSummary, label: &str) -> Option<&'a TimingRow> {
    summary
        .timings
        .iter()
        .find(|row| row.is_top_level() && row.label == label)
}

/// The rows every build carries, as Y3 states them: the SH rows and the
/// spans that had no row each have a top-level row, the bounds sit under
/// Packing, no top-level span holds another, every top-level span lies
/// inside Total, and Total less the top-level rows is glue within its bound.
fn assert_summary_structure(name: &str, built: &Built) {
    let summary = &built.summary;
    let shape: Vec<_> = summary
        .timings
        .iter()
        .map(|row| (row.parent, row.label, row.duration, row.spans.len()))
        .collect();
    for label in [
        SURFACE_CLASSES_ROW,
        LIGHT_SETUP_ROW,
        WATERTIGHTNESS_ROW,
        PROBE_GRID_ROW,
        SH_GATES_ROW,
        SH_COST_ROW,
        SH_ANALYSIS_ROW,
        COVERAGE_PROOF_ROW,
        LIGHT_FOG_ENCODE_ROW,
        STAMP_ENCODE_ROW,
        BUILD_FINISH_ROW,
        StageId::EntityShadowLights.label(),
        StageId::LightmapBake.label(),
        StageId::ShadowmaskAtlas.label(),
        StageId::Packing.label(),
    ] {
        assert!(
            top_level(summary, label).is_some(),
            "{name}: a top-level `{label}` row in {shape:#?}"
        );
    }
    for label in ["SH bound", "Lightmap bound"] {
        let row = summary.timings.iter().find(|row| row.label == label);
        assert_eq!(
            row.and_then(|row| row.parent),
            Some(StageId::Packing.label()),
            "{name}: `{label}` sits under Packing in {shape:#?}"
        );
    }

    let ended = built.started + summary.total;
    for row in summary.timings.iter().filter(|row| row.is_top_level()) {
        assert!(
            !row.spans.is_empty(),
            "{name}: `{}` records its span",
            row.label
        );
        assert!(
            row.spans
                .iter()
                .all(|span| built.started <= span.start && span.end <= ended),
            "{name}: `{}` lies inside Total",
            row.label
        );
    }
    let overlaps = overlapping_rows(&summary.timings);
    assert!(overlaps.is_empty(), "{name}: {overlaps:?} in {shape:#?}");

    let residual = summary
        .residual()
        .unwrap_or_else(|| panic!("{name}: the top-level rows sum past Total: {shape:#?}"));
    eprintln!("{name}: residual {residual:?} of {:?}", summary.total);
}

/// Assert `built`'s residual is within [`SUMMARY_RESIDUAL_BOUND`]. The
/// residual is wall time between stages, so a loaded machine stretches it:
/// only the run-alone test below holds the bound.
fn assert_residual_within_bound(name: &str, built: &Built) {
    let summary = &built.summary;
    let residual = summary
        .residual()
        .unwrap_or_else(|| panic!("{name}: the top-level rows sum past Total"));
    assert!(
        residual <= SUMMARY_RESIDUAL_BOUND,
        "{name}: residual {residual:?} over {SUMMARY_RESIDUAL_BOUND:?}: {:#?}",
        summary.timings
    );
}

/// The mover room's map text: a probe grid, a lit room and one mover.
fn write_mover_room(root: &Path) -> std::path::PathBuf {
    write_textures(root);
    write_texture(root, "lift", [40, 160, 40]);
    std::fs::create_dir_all(root.join("maps")).unwrap();
    let map = root.join("maps/mover_room.map");
    let text =
        without_fluid(room_map(Appearance::RedWall, true, true)) + &mover_entity("bounce/lift");
    std::fs::write(&map, text).unwrap();
    map
}

const MOVER_ROOM_FLAGS: [&str; 4] = ["--sh-probe-spacing", "2", "--lightmap-density", "0.25"];

// Y3 on the fixture with a probe grid and a mover, cold and as a warm
// no-op over the cold build's cache: the Mover Pose Light row stays its
// own top-level row, outside the SH analysis span.
#[test]
fn a_mover_room_summary_partitions_total_cold_and_warm() {
    let root = tempfile::tempdir().unwrap();
    let map = write_mover_room(root.path());
    let flags = MOVER_ROOM_FLAGS;
    let cache = root.path().join("cache");

    for (name, cache_dir) in [
        ("mover room cold", None),
        ("mover room seeding", Some(cache.as_path())),
        ("mover room warm", Some(cache.as_path())),
    ] {
        let built = compile(&map, root.path(), cache_dir, &flags);
        assert_summary_structure(name, &built);
        let summary = &built.summary;
        assert!(
            top_level(summary, StageId::MoverPoseLight.label()).is_some(),
            "{name}: the mover keeps its Mover Pose Light row"
        );
        assert_eq!(
            top_level(summary, CACHE_OPEN_ROW).is_some(),
            cache_dir.is_some(),
            "{name}: a Cache Open row only with a cache"
        );
    }
}

// Y3 over a subset of the gate fixtures, chosen for cost: an area light,
// and animated weight maps with their texel-step sub-row. The other gate
// fixtures add seconds each in a debug build and no row this subset lacks.
#[test]
fn gate_fixture_summaries_partition_total() {
    for name in ["area-light-panel", "test_animated_weight_maps_single"] {
        let out = tempfile::tempdir().unwrap();
        let built = compile(
            &crate::fixture_pipeline::fixture_path(name),
            out.path(),
            None,
            &[],
        );
        assert_summary_structure(name, &built);
    }
}

// Y3's residual bound, on the mover room cold and the gate subset. The
// residual is wall time, which other work on the machine stretches, so this
// runs on demand and alone:
// `cargo test -p postretro-level-compiler --bin prl-build summary_residual -- --ignored`.
#[test]
#[ignore = "wall-clock bound: run alone"]
fn summary_residual_stays_within_its_bound() {
    let root = tempfile::tempdir().unwrap();
    let map = write_mover_room(root.path());
    let built = compile(&map, root.path(), None, &MOVER_ROOM_FLAGS);
    assert_residual_within_bound("mover room cold", &built);
    for name in ["area-light-panel", "test_animated_weight_maps_single"] {
        let out = tempfile::tempdir().unwrap();
        let built = compile(
            &crate::fixture_pipeline::fixture_path(name),
            out.path(),
            None,
            &[],
        );
        assert_residual_within_bound(name, &built);
    }
}
