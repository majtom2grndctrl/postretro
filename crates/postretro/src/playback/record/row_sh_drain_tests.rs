//! A playback row's SH drain columns: the frame's evictions, releases,
//! staging and installs, and its drain's CPU time per phase under CPU
//! timing.
//! Split from `tests.rs`; its fixtures are in scope.
//! See: context/lib/testing_guide.md

use postretro_renderer::cpu_stages::RenderStage;
use postretro_renderer::{ShBudgetInForce, ShDrainCounters, ShDrainPhase, ShLimitedStep};

use super::*;
use crate::sh_streaming::controller::ShStreamFacts;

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
    assert_eq!(phases.value(ShDrainPhase::Targets.label()), Some(2_000));
    assert_eq!(
        phases.value(ShDrainPhase::Other.label()),
        Some(frame_ns(ShDrainPhase::Other))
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
            .and_then(|phases| phases.value(ShDrainPhase::Promotion.label())),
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

// The write stream's columns: from the renderer's counters, the frame's share
// of slices landed, batches landed with their build time, the stream
// thread's busy time and the staging it created, and whether a request was
// out after the drain; from the controller, its view after the drain. With
// no SH session the controller's read null, never zero.
#[test]
fn a_row_carries_its_frames_sh_stream_facts() {
    let counters = |scale: u64, out_drains: u64| ShDrainCounters {
        slices_landed: 5 * scale,
        stream_batches: 2 * scale,
        stream_build_ns: 700_000 * scale,
        stream_batch_bytes: (1 << 20) * scale,
        stream_busy_ns: 900_000 * scale,
        drains_with_batch_out: out_drains,
        ..sh_counters(scale)
    };
    let with_staging = |sh: ShDrainCounters, created: u64| PlaybackDrainCounters {
        sh_staging_created: created,
        ..with_sh(Some(sh))
    };
    let facts = ShStreamFacts {
        carried_departures: 3,
        waiting_clusters: 4,
        longest_wait_drains: 9,
        longest_mandatory_wait_drains: 6,
        longest_wait_while_mandatory_drains: 2,
        in_hand_bytes: 40 << 20,
        largest_landed_bytes: 15 << 20,
        largest_landed_drains: 7,
    };
    let row = RowDrain::new(
        DrainAdmission::default(),
        with_staging(counters(1, 4), 2),
        with_staging(counters(3, 5), 3),
        (None, Some(0)),
    )
    .with_sh_stream(Some(facts));
    assert_eq!((row.sh_slices_landed, row.sh_stream_batches), (10, 4));
    assert_eq!(
        (row.sh_stream_build_ns, row.sh_stream_busy_ns),
        (1_400_000, 1_800_000)
    );
    assert_eq!(
        row.sh_stream_batch_bytes,
        2 << 20,
        "landed batches' whole bytes"
    );
    assert!(row.sh_batch_out);
    assert_eq!(row.sh_stream_staging_created, 1);

    let json = serde_json::to_value(row).unwrap();
    for (key, value) in [
        ("sh_slices_landed", 10),
        ("sh_stream_batches", 4),
        ("sh_stream_build_ns", 1_400_000),
        ("sh_stream_batch_bytes", 2 << 20),
        ("sh_stream_busy_ns", 1_800_000),
        ("sh_stream_staging_created", 1),
        ("sh_carried_clusters", 3),
        ("sh_waiting_clusters", 4),
        ("sh_longest_wait_drains", 9),
        ("sh_longest_mandatory_wait_drains", 6),
        ("sh_longest_wait_while_mandatory_drains", 2),
        ("sh_in_hand_bytes", 40 << 20),
        ("sh_largest_landed_bytes", 15 << 20),
        ("sh_largest_landed_drains", 7),
    ] {
        assert_eq!(json[key], value, "{key}");
    }
    assert_eq!(json["sh_batch_out"], true);

    // A drain that left nothing out, and a frame whose level has no SH
    // session: the controller's facts read null.
    let idle = RowDrain::new(
        DrainAdmission::default(),
        with_staging(counters(1, 4), 2),
        with_staging(counters(1, 4), 2),
        (None, None),
    )
    .with_sh_stream(None);
    assert!(!idle.sh_batch_out);
    assert_eq!((idle.sh_stream_busy_ns, idle.sh_slices_landed), (0, 0));
    let json = serde_json::to_value(idle).unwrap();
    for key in [
        "sh_carried_clusters",
        "sh_waiting_clusters",
        "sh_longest_wait_drains",
        "sh_longest_mandatory_wait_drains",
        "sh_longest_wait_while_mandatory_drains",
        "sh_in_hand_bytes",
        "sh_largest_landed_bytes",
        "sh_largest_landed_drains",
    ] {
        assert!(json[key].is_null(), "{key} absent, never zero");
    }
}

// The waiting budget's columns: the time budget, whether it was raised and
// the landing bound the frame's drain ran under, the latest drain's rather
// than a difference. A drain that ran unlimited, and a level whose SH does
// not stream, read null.
#[test]
fn a_row_carries_the_budget_its_sh_drain_ran_under() {
    let raised = ShBudgetInForce {
        time_ns: 1_400_000,
        raised: true,
        landing_bytes: 2_446_677,
    };
    let counters = |scale: u64, budget| ShDrainCounters {
        budget,
        ..sh_counters(scale)
    };
    let base = ShBudgetInForce {
        time_ns: 600_000,
        raised: false,
        landing_bytes: 1 << 20,
    };
    let row = RowDrain::new(
        DrainAdmission::default(),
        with_sh(Some(counters(1, Some(base)))),
        with_sh(Some(counters(2, Some(raised)))),
        (None, Some(0)),
    );
    assert_eq!(row.sh_budget_ns, Some(1_400_000));
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(json["sh_budget_ns"], 1_400_000);
    assert_eq!(json["sh_budget_raised"], true);
    assert_eq!(json["sh_landing_bound_bytes"], 2_446_677);

    for (before, after) in [
        (Some(counters(1, Some(raised))), Some(counters(2, None))),
        (None, None),
    ] {
        let json = serde_json::to_value(RowDrain::new(
            DrainAdmission::default(),
            with_sh(before),
            with_sh(after),
            (None, None),
        ))
        .unwrap();
        for key in ["sh_budget_ns", "sh_budget_raised", "sh_landing_bound_bytes"] {
            assert!(json[key].is_null(), "{key} absent, never zero");
        }
    }
}

// A pool growth's columns: its ask, its swap, the dense slots and sparse
// rows its slices copied that frame, and the bytes of its new generation the
// upload thread zeroed, each the frame's share of the renderer's counters. A
// level whose SH does not stream reads 0 and false.
#[test]
fn a_row_carries_its_frames_sh_growth_facts() {
    let counters = |scale: u64, swapped: u64| ShDrainCounters {
        growths_asked: scale,
        growths_swapped: swapped,
        growth_slots_copied: 256 * scale,
        growth_rows_copied: 40 * scale,
        growth_zeroed_bytes: (8 << 20) * scale,
        ..sh_counters(scale)
    };
    let row = RowDrain::new(
        DrainAdmission::default(),
        with_sh(Some(counters(1, 0))),
        with_sh(Some(counters(3, 1))),
        (None, Some(0)),
    );
    assert!(row.sh_growth_asked && row.sh_grew);
    assert_eq!(
        (
            row.sh_growth_slots_copied,
            row.sh_growth_rows_copied,
            row.sh_growth_zeroed_bytes
        ),
        (512, 80, 16 << 20)
    );
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(json["sh_growth_asked"], true);
    assert_eq!(json["sh_grew"], true);
    assert_eq!(json["sh_growth_slots_copied"], 512);
    assert_eq!(json["sh_growth_rows_copied"], 80);
    assert_eq!(json["sh_growth_zeroed_bytes"], 16 << 20);

    // A spread's frame before its swap copies without growing.
    let spreading = RowDrain::new(
        DrainAdmission::default(),
        with_sh(Some(counters(1, 1))),
        with_sh(Some(counters(2, 1))),
        (None, Some(0)),
    );
    assert!(!spreading.sh_grew);
    assert_eq!(spreading.sh_growth_slots_copied, 256);

    let json = serde_json::to_value(RowDrain::new(
        DrainAdmission::default(),
        with_sh(None),
        with_sh(None),
        (None, None),
    ))
    .unwrap();
    assert_eq!(json["sh_growth_asked"], false);
    assert_eq!(json["sh_grew"], false);
    for key in [
        "sh_growth_slots_copied",
        "sh_growth_rows_copied",
        "sh_growth_zeroed_bytes",
    ] {
        assert_eq!(json[key], 0, "{key}");
    }
}

// A step its counted ceiling stopped before the clock names where a fast
// machine meets a count first. Counts run over the level, so a row reads
// only a stop of its own frame.
#[test]
fn a_row_names_the_sh_steps_a_ceiling_stopped_in_its_own_frame() {
    let stops = |counts: [u64; ShLimitedStep::COUNT]| {
        with_sh(Some(ShDrainCounters {
            ceiling_stops: counts,
            ..ShDrainCounters::default()
        }))
    };
    let row = RowDrain::new(
        DrainAdmission::default(),
        stops([2, 1, 0, 0]),
        stops([2, 2, 0, 0]),
        (None, Some(0)),
    );
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(
        json["sh_steps_at_ceiling"],
        serde_json::json!({
            "promotion": false, "eviction": true, "placement": false, "clear": false
        })
    );
    let unstreamed = RowDrain::new(
        DrainAdmission::default(),
        with_sh(None),
        with_sh(None),
        (None, None),
    );
    assert_eq!(unstreamed.sh_steps_at_ceiling, None);
}
