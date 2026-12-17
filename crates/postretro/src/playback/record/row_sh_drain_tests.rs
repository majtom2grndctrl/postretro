//! A playback row's SH drain columns (streaming-frame-bounds--sh-pool Task
//! 2): the frame's evictions, releases, staging and installs, and its drain's
//! CPU time per phase under CPU timing.
//! Split from `tests.rs`; its fixtures are in scope.
//! See: context/lib/testing_guide.md

use postretro_renderer::cpu_stages::RenderStage;
use postretro_renderer::{ShDrainCounters, ShDrainPhase};

use super::*;

fn sh_counters(scale: u64) -> ShDrainCounters {
    let mut counters = ShDrainCounters {
        evicted_clusters: 3 * scale,
        released_words: 12_000 * scale,
        released_rows: 40 * scale,
        staged_bytes: 2_097_152 * scale,
        copy_commands: 412 * scale,
        placed_clusters: 2 * scale,
        placed_bytes: 30_929_712 * scale,
        installed_clusters: scale,
        installed_bytes: 15_464_856 * scale,
        ..ShDrainCounters::default()
    };
    for (index, ns) in counters.phase_ns.iter_mut().enumerate() {
        *ns = (index as u64 + 1) * 1_000 * scale;
    }
    counters
}

fn with_sh(sh_drain: Option<ShDrainCounters>) -> PlaybackDrainCounters {
    PlaybackDrainCounters {
        sh_drain,
        ..PlaybackDrainCounters::default()
    }
}

/// A committed frame whose renderer ran its SH drain stage for `sh_drain_ns`.
fn frame_with_sh_drain(timer: &mut CpuFrameTimer, sh_drain_ns: Option<u64>) {
    let start = Instant::now();
    timer.begin_frame(start);
    let stages = timer.stages();
    stages.add_nanos(FrameStage::Render, 9_000);
    drop(stages);
    let render = StageFrame::<RenderStage>::new(timer.gate());
    if let Some(ns) = sh_drain_ns {
        render.add_nanos(RenderStage::ShDrain, ns);
    }
    timer
        .nested_mut()
        .extend_from(&render, Some(FrameStage::Render.label()));
    timer.commit_frame(start + Duration::from_nanos(10_000));
}

// Counters are cumulative, so a row carries only its frame's share: the
// clusters evicted and installed, the words and rows released, the bytes and
// copies staged, and each phase's nanoseconds, keyed by the phase's label.
#[test]
fn a_row_carries_its_frames_sh_drain_facts_and_phase_times() {
    let row = RowDrain::new(
        DrainAdmission::default(),
        with_sh(Some(sh_counters(1))),
        with_sh(Some(sh_counters(3))),
        (None, Some(0)),
    );
    assert_eq!(row.sh_evicted_clusters, 6);
    assert_eq!((row.sh_released_words, row.sh_released_rows), (24_000, 80));
    assert_eq!(
        (row.sh_staged_bytes, row.sh_copy_commands),
        (4_194_304, 824)
    );
    assert_eq!(
        (row.sh_placed_clusters, row.sh_placed_bytes),
        (4, 61_859_424)
    );
    assert_eq!(
        (row.sh_installed_clusters, row.sh_installed_bytes),
        (2, 30_929_712)
    );
    // `sh_counters` gives phase i (i + 1) µs per unit of scale; the row
    // differences scale 3 and 1.
    let frame_ns = |phase: ShDrainPhase| (phase as u64 + 1) * 2_000;
    let phases = row.sh_phases_ns.expect("SH streams");
    assert_eq!(phases.value(ShDrainPhase::Targets), 2_000);
    assert_eq!(
        phases.value(ShDrainPhase::Other),
        frame_ns(ShDrainPhase::Other)
    );

    let json = serde_json::to_value(row).unwrap();
    assert_eq!(json["sh_evicted_clusters"], 6);
    assert_eq!(json["sh_released_words"], 24_000);
    assert_eq!(json["sh_released_rows"], 80);
    assert_eq!(json["sh_staged_bytes"], 4_194_304);
    assert_eq!(json["sh_copy_commands"], 824);
    assert_eq!(json["sh_placed_clusters"], 4);
    assert_eq!(json["sh_placed_bytes"], 61_859_424);
    assert_eq!(json["sh_installed_clusters"], 2);
    assert_eq!(json["sh_installed_bytes"], 30_929_712);
    let mut keys: Vec<&str> = json["sh_phases_ns"]
        .as_object()
        .expect("a phase map")
        .keys()
        .map(String::as_str)
        .collect();
    let mut labels: Vec<&str> = ShDrainPhase::ALL
        .iter()
        .map(|phase| phase.label())
        .collect();
    keys.sort_unstable();
    labels.sort_unstable();
    assert_eq!(keys, labels, "every phase, by label");
    assert_eq!(
        json["sh_phases_ns"]["staging_acquire"],
        frame_ns(ShDrainPhase::StagingAcquire)
    );
}

// Phase times stand only beside a timed `render_sh_drain`: with CPU timing
// off, on a frame whose drain stage did not run, and on a level whose SH
// does not stream, they read null while the counted facts stay.
#[test]
fn sh_phase_times_read_null_unless_the_frames_sh_drain_was_timed() {
    let drain = RowDrain::new(
        DrainAdmission::default(),
        with_sh(Some(sh_counters(1))),
        with_sh(Some(sh_counters(2))),
        (None, Some(0)),
    );

    let mut off = CpuFrameTimer::new(TimingGate::OFF);
    frame_with_sh_drain(&mut off, Some(5_000));
    let fill = RowFill::new(off.committed_record(), drain);
    assert_eq!(fill.drain.sh_phases_ns, None);
    assert_eq!(fill.drain.sh_evicted_clusters, 3, "facts count untimed");
    let json = serde_json::to_value(fill).unwrap();
    assert!(
        json["drain"]["sh_phases_ns"].is_null(),
        "absent, never zero"
    );
    assert_eq!(json["drain"]["sh_staged_bytes"], 2_097_152);

    let mut on = CpuFrameTimer::new(TimingGate::ON);
    frame_with_sh_drain(&mut on, None);
    let fill = RowFill::new(on.committed_record(), drain);
    assert_eq!(fill.drain.sh_phases_ns, None, "no SH drain stage ran");

    frame_with_sh_drain(&mut on, Some(5_000));
    let fill = RowFill::new(on.committed_record(), drain);
    let cpu = fill.cpu_ns.expect("timed");
    assert_eq!(cpu.value("render_sh_drain"), Some(5_000));
    assert_eq!(
        fill.drain
            .sh_phases_ns
            .map(|phases| phases.value(ShDrainPhase::Promotion)),
        Some(2_000)
    );

    let unstreamed = RowDrain::new(
        DrainAdmission::default(),
        with_sh(None),
        with_sh(None),
        (None, None),
    );
    let fill = RowFill::new(on.committed_record(), unstreamed);
    assert_eq!(fill.drain.sh_phases_ns, None, "SH does not stream");
    assert_eq!(fill.drain.sh_staged_bytes, 0);
}
