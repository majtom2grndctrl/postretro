//! A playback row's drain columns: admission, cold staging, late counts, and
//! each pool's repack kind, copies and growth layers copied and zeroed.
//! Split from `tests.rs`; its fixtures are in scope.
//! See: context/lib/testing_guide.md

use super::*;

#[test]
fn playback_row_drain_columns_carry_admission_cold_growth_and_late_counts() {
    let before = PlaybackDrainCounters {
        lightmap_staging_created: 2,
        sh_staging_created: 1,
        ..PlaybackDrainCounters::default()
    };
    let warm = RowDrain::new(
        crate::streaming::request::PerResource([
            admission(2, 4_096),
            admission(3, 65_536),
            Default::default(),
        ]),
        before,
        before,
        (Some(4), Some(0)),
    );
    assert_eq!(
        (warm.lightmap_admitted_items, warm.lightmap_admitted_bytes),
        (3, 65_536)
    );
    assert_eq!((warm.sh_admitted_items, warm.sh_admitted_bytes), (2, 4_096));
    assert!(!warm.cold && !warm.pool_grew);
    assert_eq!(warm.lightmap_late_block_frames, Some(4));

    let after = PlaybackDrainCounters {
        sh_staging_created: 2,
        lightmap_pool: PlaybackPoolCounters {
            growths: 1,
            growth_layers_copied: 4,
            ..PlaybackPoolCounters::default()
        },
        ..before
    };
    let cold = RowDrain::new(DrainAdmission::default(), before, after, (None, None));
    assert!(cold.cold && cold.cold_sh && !cold.cold_lightmap);
    assert!(cold.pool_grew && cold.lightmap_pool_grew && !cold.mask_pool_grew);
    assert_eq!(cold.lightmap_pool_growth_layers_copied, 4);
    assert_eq!(cold.lightmap_pool_repack, RowRepack::None);
    let json = serde_json::to_value(cold).unwrap();
    assert!(
        json["lightmap_late_block_frames"].is_null(),
        "a resource that does not stream reads null"
    );
    assert_eq!(json["sh_admitted_bytes"], 0);
    assert_eq!(json["lightmap_pool_growth_layers_copied"], 4);
    assert_eq!(json["mask_pool_growth_layers_copied"], 0);
    assert_eq!(json["lightmap_pool_repack"], "none");
    assert_eq!(json["lightmap_pool_compaction_failed"], false);
}

// The worst-frame report reads each pool's repack kind, its copies and the
// layers a growth copied off the row; counters are cumulative, so a row
// carries only the work done between its frame's two reads.
#[test]
fn playback_row_drain_columns_carry_each_pools_repack_kind_copies_and_growth_layers() {
    let pool = |repacks, compactions, compaction_rollbacks, repack_copies, growths, layers| {
        PlaybackPoolCounters {
            repacks,
            compactions,
            compaction_rollbacks,
            repack_copies,
            growths,
            growth_layers_copied: layers,
            // Distinct from the copies: a growth zeroes its spare beside them.
            growth_layers_zeroed: layers + growths,
        }
    };
    let before = PlaybackDrainCounters {
        lightmap_pool: pool(3, 1, 1, 40, 1, 2),
        mask_pool: pool(2, 0, 0, 9, 0, 0),
        ..PlaybackDrainCounters::default()
    };
    // The lightmap pool compacts (its repack count moves with it); the mask
    // pool's compaction finds no copy order, so it falls back to a downward
    // repack and grows from 3 layers.
    let after = PlaybackDrainCounters {
        lightmap_pool: pool(4, 2, 1, 1_116, 1, 2),
        mask_pool: pool(3, 0, 1, 15, 1, 3),
        ..before
    };
    let drain = RowDrain::new(DrainAdmission::default(), before, after, (None, None));
    assert_eq!(drain.lightmap_pool_repack, RowRepack::Compaction);
    assert_eq!(drain.lightmap_pool_repack_copies, 1_076);
    assert!(!drain.lightmap_pool_grew);
    assert_eq!(drain.lightmap_pool_growth_layers_copied, 0);
    assert_eq!(drain.mask_pool_repack, RowRepack::Downward);
    assert_eq!(drain.mask_pool_repack_copies, 6);
    assert!(drain.mask_pool_grew && drain.pool_grew);
    assert_eq!(drain.mask_pool_growth_layers_copied, 3);
    assert_eq!(drain.mask_pool_growth_layers_zeroed, 4);
    assert_eq!(drain.lightmap_pool_growth_layers_zeroed, 0);
    assert!(drain.mask_pool_compaction_failed, "a rollback this frame");
    assert!(
        !drain.lightmap_pool_compaction_failed,
        "an earlier frame's rollback is not this frame's"
    );

    let json = serde_json::to_value(drain).unwrap();
    assert_eq!(json["lightmap_pool_repack"], "compaction");
    assert_eq!(json["lightmap_pool_repack_copies"], 1_076);
    assert_eq!(json["mask_pool_repack"], "downward");
    assert_eq!(json["mask_pool_repack_copies"], 6);
    assert_eq!(json["mask_pool_growth_layers_copied"], 3);
    assert_eq!(json["lightmap_pool_growth_layers_copied"], 0);
    assert_eq!(json["mask_pool_compaction_failed"], true);
    assert_eq!(json["lightmap_pool_compaction_failed"], false);

    let idle = RowDrain::new(DrainAdmission::default(), after, after, (None, None));
    assert_eq!(idle.lightmap_pool_repack, RowRepack::None);
    assert_eq!(idle.mask_pool_repack_copies, 0);
    assert!(!idle.pool_grew);
    assert!(!idle.mask_pool_compaction_failed);

    // The fields ride the row: a pushed row serializes them flat in `drain`.
    let mut record = PlaybackRecord::new(&args(0), &pose_file(90.0, 1));
    record.push_row(
        plan(RowKind::Route, 0),
        Some(9),
        UNMARKED,
        RowFill::new(None, drain),
    );
    let row = &serde_json::to_value(&record).unwrap()["rows"][0]["drain"];
    assert_eq!(row["lightmap_pool_repack"], "compaction");
    assert_eq!(row["mask_pool_growth_layers_copied"], 3);
    assert_eq!(row["mask_pool_growth_layers_zeroed"], 4);
    assert_eq!(row["mask_pool_compaction_failed"], true);
}

// The lightmap drain's bounded steps, its installs and the probe drain's
// work ride the row as its frame's share of the level's counts.
#[test]
fn playback_row_drain_columns_carry_lightmap_steps_installs_and_probe_records() {
    use postretro_renderer::{PlaybackStepCounters, ProbeDrainCounters};

    let before = PlaybackDrainCounters {
        lightmap_installs: 10,
        lightmap_waiter_pairs: 1,
        lightmap_steps: Some(PlaybackStepCounters {
            ns: [10, 20, 30, 40],
            ceiling_stops: [0, 0, 3, 0],
        }),
        lightmap_phases_ns: Some([5; 8]),
        lightmap_target_units: 256,
        probes: ProbeDrainCounters {
            installed: 5,
            evicted: 2,
        },
        ..PlaybackDrainCounters::default()
    };
    let after = PlaybackDrainCounters {
        lightmap_installs: 42,
        lightmap_waiter_pairs: 4,
        lightmap_steps: Some(PlaybackStepCounters {
            ns: [10, 1_020, 130, 41],
            ceiling_stops: [0, 0, 3, 1],
        }),
        lightmap_phases_ns: Some([2_005, 5, 5, 105, 5, 5, 5, 6]),
        lightmap_target_units: 640,
        probes: ProbeDrainCounters {
            installed: 21,
            evicted: 5,
        },
        ..before
    };
    let admission = crate::streaming::request::PerResource([
        Default::default(),
        Default::default(),
        admission(16, 1_048_576),
    ]);
    let row = serde_json::to_value(RowDrain::new(admission, before, after, (None, None))).unwrap();
    assert_eq!(row["lightmap_installed_pairs"], 32);
    assert_eq!(row["lightmap_waiter_pairs"], 3);
    assert_eq!(
        row["lightmap_steps_ns"],
        serde_json::json!({
            "waiters": 0, "placement": 1_000, "room_holding": 100, "reset_clearing": 1
        })
    );
    assert_eq!(
        row["lightmap_steps_at_ceiling"],
        serde_json::json!({
            "waiters": false, "placement": false, "room_holding": false, "reset_clearing": true
        }),
        "an earlier frame's stop is not this frame's"
    );
    assert_eq!(
        row["lightmap_phases_ns"],
        serde_json::json!({
            "submit": 2_000, "stream_land": 0, "pool_growth": 0, "targets": 100,
            "plan": 0, "stream_send": 0, "outcome": 0, "other": 1
        })
    );
    assert_eq!(row["lightmap_target_units"], 384);
    assert_eq!(
        (&row["probe_installed"], &row["probe_evicted"]),
        (&16.into(), &3.into())
    );
    assert_eq!(row["probe_admitted_items"], 16);
    assert_eq!(row["probe_admitted_bytes"], 1_048_576);

    let unstreamed = serde_json::to_value(RowDrain::new(
        DrainAdmission::default(),
        PlaybackDrainCounters::default(),
        PlaybackDrainCounters::default(),
        (None, None),
    ))
    .unwrap();
    assert!(
        unstreamed["lightmap_steps_ns"].is_null(),
        "absent, never zero"
    );
    assert!(unstreamed["lightmap_steps_at_ceiling"].is_null());
    assert!(unstreamed["lightmap_phases_ns"].is_null());
}

// AC 40 and 43 (P18): the row carries what the lightmap budget cut and a
// reset cleared, as counts between its frame's two reads, and each
// resource's stream wait and batches out as gauges after the drain, the
// probes' from the renderer's batches out; each is null where its resource
// does not stream.
#[test]
fn playback_row_carries_cuts_clears_and_each_resources_stream_wait() {
    use postretro_renderer::PlaybackStreamWait;

    let before = PlaybackDrainCounters {
        lightmap_cut_pairs: 3,
        lightmap_band_cuts: 1,
        lightmap_entries_cleared: 256,
        lightmap_table_write_runs: 7,
        lightmap_stream_wait: Some(PlaybackStreamWait {
            items: 9,
            batches: 2,
        }),
        probe_stream_wait: Some(PlaybackStreamWait::default()),
        ..PlaybackDrainCounters::default()
    };
    let after = PlaybackDrainCounters {
        lightmap_cut_pairs: 8,
        lightmap_band_cuts: 1,
        lightmap_entries_cleared: 400,
        lightmap_table_write_runs: 9,
        lightmap_stream_wait: Some(PlaybackStreamWait {
            items: 4,
            batches: 1,
        }),
        probe_stream_wait: Some(PlaybackStreamWait {
            items: 16,
            batches: 2,
        }),
        ..PlaybackDrainCounters::default()
    };
    let row = RowDrain::new(DrainAdmission::default(), before, after, (Some(0), None));
    assert_eq!((row.lightmap_cut_pairs, row.lightmap_band_cuts), (5, 0));
    assert_eq!(
        (row.lightmap_entries_cleared, row.lightmap_table_write_runs),
        (144, 2)
    );
    assert_eq!(
        (row.lightmap_stream_wait, row.lightmap_batches_out),
        (Some(4), Some(1)),
        "a gauge reads after the drain, never a difference"
    );
    assert_eq!(
        (row.probe_stream_wait, row.probe_batches_out),
        (Some(16), Some(2))
    );
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(json["lightmap_cut_pairs"], 5);
    assert_eq!(json["lightmap_stream_wait"], 4);
    assert_eq!(json["probe_batches_out"], 2);

    let none = RowDrain::new(
        DrainAdmission::default(),
        PlaybackDrainCounters::default(),
        PlaybackDrainCounters::default(),
        (None, None),
    );
    let json = serde_json::to_value(none).unwrap();
    for field in [
        "lightmap_stream_wait",
        "lightmap_batches_out",
        "probe_stream_wait",
        "probe_batches_out",
        "probe_plan_steps_ns",
        "probe_plan_cut",
        "probe_plan_steps_at_ceiling",
    ] {
        assert!(json[field].is_null(), "{field} reads null unstreamed");
    }
}

// AC 40 (P18): the probe plan's budgeted step time, its cuts and its
// ceiling stops ride the row apart from `probe_drain`, as the plans' work
// between the frame's two reads.
#[test]
fn playback_row_carries_the_probe_plans_steps_cuts_and_ceiling_stops() {
    use crate::probe_streaming::plan_budget::ProbePlanCounters;

    let before = ProbePlanCounters {
        steps_ns: 1_000,
        cut: 2,
        ceiling_stops: [0, 1],
    };
    let after = ProbePlanCounters {
        steps_ns: 251_000,
        cut: 5,
        ceiling_stops: [0, 2],
    };
    let row = RowDrain::new(
        DrainAdmission::default(),
        PlaybackDrainCounters::default(),
        PlaybackDrainCounters::default(),
        (None, None),
    )
    .with_probe_plan(Some(before), Some(after));
    assert_eq!(row.probe_plan_steps_ns, Some(250_000));
    assert_eq!(row.probe_plan_cut, Some(3));
    let stops = row.probe_plan_steps_at_ceiling.expect("probes stream");
    assert_eq!(
        (stops.value("departures"), stops.value("installs")),
        (Some(false), Some(true))
    );
    // A session new this frame counts from zero.
    let fresh = RowDrain::default().with_probe_plan(None, Some(after));
    assert_eq!(fresh.probe_plan_cut, Some(5));
    assert_eq!(
        RowDrain::default()
            .with_probe_plan(Some(before), None)
            .probe_plan_cut,
        None
    );
}
