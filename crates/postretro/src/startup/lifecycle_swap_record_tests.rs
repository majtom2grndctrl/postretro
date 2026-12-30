//! What a windowed run's frame record calls the frames of a swap, beside what
//! the swap says of itself.
//! See: context/lib/boot_sequence.md §3 (The stepper) · context/lib/development_guide.md §6.4

use std::time::{Duration, Instant};

use serde_json::json;

use super::lifecycle_swap::STEPPER_CPU_CAP;
use super::lifecycle_swap_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::cpu_timing::{CpuFrameTimer, FrameStage, TimingGate};
use crate::play_input::frame_record_tests::{column, lines, record_frames};

/// A frame that has run longer than the limit when it ends, `change` its
/// housekeeping, as a redraw times one.
fn slow_frame(app: &mut App, change: impl FnOnce(&mut App)) {
    let start = Instant::now() - Duration::from_millis(100);
    app.cpu_timer.begin_frame(start);
    app.open_recorded_frame(start);
    let stages = app.cpu_timer.stages();
    let housekeeping = stages.scope(FrameStage::Housekeeping);
    change(app);
    drop(housekeeping);
    app.cpu_timer.finish_frame(Instant::now());
    app.close_recorded_frame();
}

fn frame(app: &mut App, change: impl FnOnce(&mut App)) {
    app.open_recorded_frame(Instant::now());
    change(app);
    app.close_recorded_frame();
}

#[test]
fn a_swaps_frames_are_named_as_the_stepper_ran_them() {
    let mut app = crowd_app();
    pace(&mut app, |_| STEPPER_CPU_CAP);
    let kept = record_frames(&mut app);
    frame(&mut app, |_| ());
    frame(&mut app, |app| assert!(app.swap_through_seam(DOOR)));
    while app.swap_under_way().is_some() {
        frame(&mut app, App::change_levels);
    }
    let stepped = ended_swap(&app).stepper_frames;
    assert!(stepped > 2, "{stepped}");
    frame(&mut app, App::change_levels);
    frame(&mut app, App::change_levels);

    let lines = lines(&mut app, &kept);
    let mut kinds = vec!["settling", "swap"];
    kinds.extend(vec!["stepper"; stepped - 1]);
    kinds.extend(["last_stepper", "first_after", "ordinary"]);
    assert_eq!(column(&lines, "kind"), kinds);
    let mut levels = vec![json!(SOURCE)];
    levels.resize(kinds.len(), json!(DESTINATION));
    assert_eq!(column(&lines, "level"), levels);
}

// Regression: a level change keeps the swap frame out of every timing window,
// and its stages were lost with it.
#[test]
fn a_slow_swap_and_stepper_frame_carry_their_cpu_by_stage() {
    let mut app = crowd_app();
    pace(&mut app, |_| STEPPER_CPU_CAP);
    app.cpu_timer = CpuFrameTimer::new(TimingGate::ON);
    let kept = record_frames(&mut app);
    slow_frame(&mut app, |app| assert!(app.swap_through_seam(DOOR)));
    assert_eq!(app.cpu_timer.partial_frames(), 0, "no window counts it");
    slow_frame(&mut app, App::change_levels);

    let lines = lines(&mut app, &kept);
    assert_eq!(column(&lines, "kind"), ["swap", "stepper"]);
    for line in &lines {
        assert_eq!(line["cpu"], "stages", "{line}");
        let stages = line["cpu_stages"].as_array().unwrap();
        let change = stages.iter().find(|stage| stage["stage"] == "housekeeping");
        assert!(change.unwrap()["ms"].as_f64().unwrap() > 0.0, "{line}");
    }
}
