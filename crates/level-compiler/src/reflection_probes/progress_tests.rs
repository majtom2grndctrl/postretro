// Every stage's progress through a whole pipeline run: each publishes a total that its
// cached and fresh units meet, the reflection-probe stage's placement, capture and
// prefilter units included, and the three mover stages on a map with a mover.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use crate::reflection_probes::reflection_probes_test_fixtures::TILE_INTERIOR;
use std::sync::{Arc, Mutex};

use super::capture_exclusion_test_fixtures::{pool_between, textured_room};
use super::exclusion_stage_tests::pipeline_build_reporting;
use super::placement_test_fixtures::{box_brush, entity, reflection_volume};
use crate::pipeline::{ORDERED_STAGES, StageId};
use crate::reporter::{BuildSummary, ProgressCounts, Reporter, StageProgress};

/// What a build told its reporter: each stage begun, the progress it
/// declared, and how it ended.
#[derive(Default)]
struct Recorded {
    begun: Vec<StageId>,
    declared: Vec<(StageId, StageProgress)>,
    ended: Vec<StageId>,
}

#[derive(Default)]
struct Recording(Mutex<Recorded>);

impl Reporter for Recording {
    fn begin_stage(&self, id: StageId) {
        self.0.lock().unwrap().begun.push(id);
    }
    fn declare_progress(&self, id: StageId, progress: StageProgress) {
        self.0.lock().unwrap().declared.push((id, progress));
    }
    fn finish_stage(&self, id: StageId) {
        self.0.lock().unwrap().ended.push(id);
    }
    fn skip_stage(&self, id: StageId) {
        self.0.lock().unwrap().ended.push(id);
    }
    fn finalize(&self, _: BuildSummary) {}
    fn finalize_failure(&self) {}
}

impl Recording {
    /// Each stage's final counts, from the last progress it declared.
    fn counts(&self, id: StageId) -> ProgressCounts {
        let recorded = self.0.lock().unwrap();
        recorded
            .declared
            .iter()
            .rev()
            .find(|(known, _)| *known == id)
            .unwrap_or_else(|| panic!("{id:?} declared no progress"))
            .1
            .counts()
    }

    /// Every begun stage, in order, each ended and each with a published
    /// total its cached and fresh units meet.
    fn assert_every_stage_balanced(&self) -> Vec<StageId> {
        let begun = self.0.lock().unwrap().begun.clone();
        let ended = self.0.lock().unwrap().ended.clone();
        for id in &begun {
            assert!(ended.contains(id), "{id:?} began and never ended");
            let counts = self.counts(*id);
            let total = counts
                .total
                .unwrap_or_else(|| panic!("{id:?} published no total"));
            assert_eq!(counts.done(), total, "{id:?}: {counts:?}");
        }
        begun
    }
}

/// The pool room with a reflection volume, a static and an animated light,
/// and, with `mover`, a plate sliding under the ceiling.
fn map_text(water: bool, mover: bool) -> String {
    let mut all = vec![entity("worldspawn", "", &textured_room())];
    if water {
        all.push(pool_between(-96.0, 96.0));
    } else {
        // A box over no water: placement drops it, and keeps no probe.
        all.push(reflection_volume(
            "",
            [-120.0, 100.0, 64.0],
            [-100.0, 120.0, 120.0],
        ));
    }
    all.push(entity(
        "light",
        "\"origin\" \"-64 0 96\"\n\"light\" \"300\"\n\"_falloff_range\" \"256\"",
        &[],
    ));
    all.push(entity(
        "light",
        "\"origin\" \"64 0 96\"\n\"light\" \"300\"\n\"_falloff_range\" \"256\"\n\"style\" \"1\"",
        &[],
    ));
    if mover {
        all.push(entity(
            "kinematic_mover",
            "\"name\" \"plate\"\n\"path\" \"plate_a\"\n\"speed\" \"2\"",
            &[box_brush([-32.0, -96.0, 104.0], [32.0, -32.0, 120.0])],
        ));
        all.push(entity(
            "kinematic_waypoint",
            "\"name\" \"plate_a\"\n\"next\" \"plate_b\"\n\"origin\" \"0 -64 112\"",
            &[],
        ));
        all.push(entity(
            "kinematic_waypoint",
            "\"name\" \"plate_b\"\n\"next\" \"\"\n\"origin\" \"0 64 112\"",
            &[],
        ));
    }
    all.join("\n") + "\n"
}

fn build(root: &std::path::Path, text: &str) -> Arc<Recording> {
    let recording = Arc::new(Recording::default());
    pipeline_build_reporting(root, &root.join("progress.map"), text, recording.clone());
    recording
}

/// Units the reflection-probe stage counts for `probes` captured probes:
/// placement, then each probe's tile rows and its colour-mip prefilter.
fn probe_units(probes: usize) -> usize {
    1 + probes * (TILE_INTERIOR as usize + 1)
}

// P2: through the pipeline, every stage of ORDERED_STAGES that runs, the
// three mover stages included, publishes a total that its cached and fresh
// units meet. The reflection-probe stage counts its placement, every
// capture row and each probe's prefilter: all fresh cold, and all cached on
// the no-op rebuild that hits both its memos.
#[test]
fn every_stage_publishes_a_total_including_movers_and_a_probe_hit() {
    let root = tempfile::tempdir().unwrap();
    let text = map_text(true, true);

    let cold = build(root.path(), &text);
    let begun = cold.assert_every_stage_balanced();
    let expected: Vec<StageId> = ORDERED_STAGES
        .iter()
        .copied()
        .filter(|&id| id != StageId::SdfAtlasBake)
        .collect();
    assert_eq!(begun, expected, "every planned stage runs, movers included");
    let probes = cold.counts(StageId::ReflectionProbes);
    let total = probes.total.unwrap();
    assert!(total > 1, "a probe is captured: {probes:?}");
    assert_eq!(
        (total - 1) % (TILE_INTERIOR as usize + 1),
        0,
        "rows and a prefilter unit per probe: {probes:?}"
    );
    assert_eq!(probes.fresh, total, "cold: {probes:?}");
    for mover_stage in [
        StageId::MoverPoseLight,
        StageId::MoverProbeShadows,
        StageId::MoverAnimatedShadows,
    ] {
        let counts = cold.counts(mover_stage);
        assert!(counts.total.is_some(), "{mover_stage:?}: {counts:?}");
    }

    let warm = build(root.path(), &text);
    warm.assert_every_stage_balanced();
    let hit = warm.counts(StageId::ReflectionProbes);
    assert_eq!(hit.total, Some(total), "the hit publishes the same total");
    assert_eq!(hit.cached, total, "placement and capture both hit: {hit:?}");
}

// P2: a probe stage whose placement keeps no probe publishes its one
// placement unit, and a map with no mover runs no mover stage.
#[test]
fn a_probe_stage_with_no_probes_publishes_its_placement_unit() {
    let root = tempfile::tempdir().unwrap();
    let recording = build(root.path(), &map_text(false, false));
    let begun = recording.assert_every_stage_balanced();
    assert!(!begun.iter().any(|id| id.is_mover_stage()), "{begun:?}");
    let probes = recording.counts(StageId::ReflectionProbes);
    assert_eq!(probes.total, Some(probe_units(0)), "{probes:?}");
}
