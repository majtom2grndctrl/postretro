//! A playback record's GPU rows: patched by frame index, the missing counted,
//! and none counted missing without GPU timing. Split from `tests.rs`; its
//! fixtures are in scope.
//! See: context/lib/testing_guide.md

use super::*;

#[test]
fn playback_record_patches_gpu_rows_by_frame_index_and_counts_the_missing() {
    let file = pose_file(100.0, 3);
    let mut record = PlaybackRecord::new(&args(1), &file);
    record.set_timing(true, GpuTimingSupport::Enabled);
    record.push_row(plan(RowKind::Hold, 0), None, UNMARKED, no_fill());
    record.push_row(plan(RowKind::NoDraw, 0), None, UNMARKED, no_fill());
    record.push_row(plan(RowKind::Route, 0), None, UNMARKED, no_fill());
    record.push_row(plan(RowKind::Route, 1), None, UNMARKED, no_fill());

    // Readbacks land out of order; a no-draw frame has no frame encoder, so
    // a sample naming it is counted apart, never placed.
    record.patch_gpu(sample(2, PlaybackGpuSpan::Malformed));
    record.patch_gpu(sample(0, PlaybackGpuSpan::Nanos(4_000_000)));
    record.patch_gpu(sample(1, PlaybackGpuSpan::Nanos(1)));
    record.patch_gpu(sample(9, PlaybackGpuSpan::Nanos(1)));
    record.finish_gpu(1, 0);

    let rows = record.rows();
    let hold = rows[0].gpu.expect("frame 0 landed");
    assert_eq!(hold.frame_us, Some(4_000.0));
    assert_eq!(hold.lightmap_drain_us, Some(250.0));
    assert_eq!(hold.probe_writes_us, Some(40.0));
    assert_eq!(
        hold.sh_upload_us, None,
        "a drain that did not run is absent"
    );
    assert!(rows[1].gpu.is_none());
    let malformed = rows[2].gpu.expect("frame 2 landed");
    assert_eq!(
        malformed.frame_us, None,
        "malformed reads absent, never zero"
    );
    assert!(rows[3].gpu.is_none(), "frame 3's readback never returned");

    let header = record.header_json();
    let gpu = &header["gpu_timing"];
    assert_eq!(gpu["state"], "enabled");
    assert_eq!(
        gpu["rows_missing"], 1,
        "route row 3; the no-draw row expects none"
    );
    assert_eq!(gpu["malformed_spans"], 1);
    assert_eq!(gpu["unmatched_samples"], 2);
    assert_eq!(gpu["readbacks_outstanding"], 1);
    let json = serde_json::to_value(&record).unwrap();
    assert!(json["rows"][3]["gpu"].is_null());
    assert_eq!(json["rows"][0]["gpu"]["frame_us"], 4_000.0);
}

#[test]
fn playback_record_counts_no_missing_rows_without_gpu_timing() {
    let mut record = PlaybackRecord::new(&args(0), &pose_file(100.0, 1));
    record.set_timing(true, GpuTimingSupport::NotRequested);
    record.push_row(plan(RowKind::Route, 0), None, UNMARKED, no_fill());
    record.finish_gpu(0, 0);
    let header = record.header_json();
    assert_eq!(header["gpu_timing"]["state"], "disabled");
    assert!(header["gpu_timing"]["rows_missing"].is_null());
}
