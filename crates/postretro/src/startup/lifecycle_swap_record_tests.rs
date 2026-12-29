//! What a windowed run's frame record calls the frames of a swap, beside what
//! the swap says of itself.
//! See: context/lib/boot_sequence.md §3 (The stepper) · context/lib/development_guide.md §6.4

use std::time::Instant;

use serde_json::json;

use super::lifecycle_swap::STEPPER_CPU_CAP;
use super::lifecycle_swap_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::play_input::frame_record_tests::{column, lines, record_frames};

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
