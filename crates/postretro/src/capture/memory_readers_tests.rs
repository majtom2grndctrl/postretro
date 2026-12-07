//! One memory snapshot through every memory reader: each carries the same
//! snapshot, `unclaimed` row included, and none re-derives a total.
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::time::Instant;

use postretro_memory::MemorySnapshot;
use postretro_renderer::{MemoryPanel, memory_sections};
use serde_json::Value;

use super::report_memory::{CaptureMemoryReport, CaptureShStreaming};
use crate::observe_live::LiveMemory;
use crate::observe_live::live_reads_tests::{
    UNCLAIMED_BYTES, UNCLAIMED_LABEL, fixture_snapshot, live_dump,
};

/// A memory reader: renders `snapshot` its own way, then reads back the
/// snapshot that rendering carries.
type Reader = fn(&MemorySnapshot) -> MemorySnapshot;

/// The capture report's `memory` block, as the report serializes it.
fn through_capture_block(snapshot: &MemorySnapshot) -> MemorySnapshot {
    let block = CaptureMemoryReport::new(snapshot.clone(), CaptureShStreaming::NotStreamed);
    let json = serde_json::to_value(block).expect("the memory block serializes");
    serde_json::from_value(json["snapshot"].clone()).expect("the block carries the snapshot")
}

/// Observe-live's `memory` section, through a live dump's bytes.
fn through_live_section(snapshot: &MemorySnapshot) -> MemorySnapshot {
    let read = |_| snapshot.clone();
    let dump = live_dump(true, true, LiveMemory::Read(&read));
    serde_json::from_value(dump["memory"]["snapshot"].clone())
        .expect("the live section carries the snapshot")
}

/// The dev panel's memory block, as its refresh stores it.
fn through_dev_panel(snapshot: &MemorySnapshot) -> MemorySnapshot {
    let mut panel = MemoryPanel::default();
    assert!(panel.refresh_with(Instant::now(), |_| snapshot.clone()));
    assert_eq!(
        panel.sections(),
        memory_sections(snapshot),
        "the panel's rows are its snapshot's rows"
    );
    panel.snapshot().expect("the panel read").clone()
}

/// The `playback_memory_window` telemetry event and the v2 playback record,
/// each carrying the snapshot a played run's window read, through the sink's
/// line and the written file.
fn playback_readers() -> Vec<(&'static str, Reader)> {
    vec![
        (
            "playback memory window event",
            crate::playback::through_memory_window_event,
        ),
        ("playback record", crate::playback::through_playback_record),
    ]
}

// The capture block, the live section and the dev panel's data each carry
// one snapshot whole, the unclaimed row included. Every reader carries the
// snapshot's serde form, so a total is read, never recomputed; the panel's
// rows come from that same snapshot.
#[test]
fn readers_render_one_snapshot_identically() {
    let snapshot = fixture_snapshot(2048);
    assert_eq!(
        snapshot.unclaimed.len(),
        1,
        "the fixture holds one unclaimed row"
    );
    assert_eq!(snapshot.unclaimed[0].label, UNCLAIMED_LABEL);
    assert_eq!(snapshot.unclaimed[0].bytes, UNCLAIMED_BYTES);
    let expected_json = serde_json::to_value(&snapshot).unwrap();
    let expected_rows = memory_sections(&snapshot);
    let unclaimed_rows = &expected_rows
        .iter()
        .find(|section| section.title == "Unclaimed")
        .expect("the panel has an unclaimed section")
        .rows;
    assert_eq!(unclaimed_rows.len(), 1);
    assert!(
        unclaimed_rows[0].0.starts_with(UNCLAIMED_LABEL),
        "{unclaimed_rows:?}"
    );

    let mut readers: Vec<(&str, Reader)> = vec![
        ("capture block", through_capture_block),
        ("live section", through_live_section),
        ("dev panel", through_dev_panel),
    ];
    readers.extend(playback_readers());
    for (name, reader) in readers {
        let read = reader(&snapshot);
        assert_eq!(read, snapshot, "{name} carries the snapshot whole");
        let json: Value = serde_json::to_value(&read).unwrap();
        assert_eq!(json, expected_json, "{name} renders the same serde form");
        assert_eq!(
            memory_sections(&read),
            expected_rows,
            "{name} gives the panel's rows"
        );
    }
}
