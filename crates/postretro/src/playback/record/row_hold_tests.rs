//! A playback row's lightmap hold columns (streaming-frame-bounds--lightmap-pool
//! Task 7): the hold, the delta it withheld, and the bytes that rode uncharged.
//! See: context/lib/testing_guide.md

use super::*;

// Counters are cumulative, so a row carries only its frame's share: a held
// drain, the delta the first batch after the hold carried, and the waiters'
// payload bytes that rode it outside the shared drain budget.
#[test]
fn a_row_carries_its_frames_hold_delta_and_uncharged_bytes() {
    let before = PlaybackDrainCounters {
        lightmap_held_drains: 4,
        lightmap_post_hold_target_deltas: 7,
        lightmap_waiter_bytes: 1_000,
        ..PlaybackDrainCounters::default()
    };
    let held = PlaybackDrainCounters {
        lightmap_held_drains: 5,
        ..before
    };
    let row = RowDrain::new(DrainAdmission::default(), before, held, (None, None));
    assert!(row.lightmap_held);
    assert_eq!(
        (row.lightmap_post_hold_delta, row.lightmap_uncharged_bytes),
        (0, 0)
    );

    let after = PlaybackDrainCounters {
        lightmap_post_hold_target_deltas: 10,
        lightmap_waiter_bytes: 4_096 + 1_000,
        ..held
    };
    let row = RowDrain::new(DrainAdmission::default(), held, after, (None, None));
    assert!(!row.lightmap_held, "the drain that ends the hold");
    assert_eq!(row.lightmap_post_hold_delta, 3);
    assert_eq!(row.lightmap_uncharged_bytes, 4_096);

    let json = serde_json::to_value(row).unwrap();
    assert_eq!(json["lightmap_held"], false);
    assert_eq!(json["lightmap_post_hold_delta"], 3);
    assert_eq!(json["lightmap_uncharged_bytes"], 4_096);
}

// A row says whether a repack plan was out on the planning worker after its
// frame's drain, and on the frame one landed, how many frames it took.
#[test]
fn a_row_carries_its_frames_plan_in_flight_and_plan_frames() {
    let before = PlaybackDrainCounters {
        lightmap_plan_in_flight_drains: 2,
        lightmap_plans_landed: 1,
        lightmap_last_plan_drains: 2,
        ..PlaybackDrainCounters::default()
    };
    let out = PlaybackDrainCounters {
        lightmap_plan_in_flight_drains: 3,
        ..before
    };
    let row = RowDrain::new(DrainAdmission::default(), before, out, (None, None));
    assert!(row.lightmap_plan_in_flight);
    assert_eq!(row.lightmap_plan_frames, 0, "nothing landed this frame");

    let landed = PlaybackDrainCounters {
        lightmap_plans_landed: 2,
        lightmap_last_plan_drains: 3,
        ..out
    };
    let row = RowDrain::new(DrainAdmission::default(), out, landed, (None, None));
    assert!(!row.lightmap_plan_in_flight, "the plan landed");
    assert_eq!(row.lightmap_plan_frames, 3);
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(json["lightmap_plan_in_flight"], false);
    assert_eq!(json["lightmap_plan_frames"], 3);
}
