use super::super::request::VideoView;
use super::*;

/// The labels of the frames that a video of `from` to `to` with `slow` spans,
/// each its `from`, `to` and factor, holds of a run of `run_ticks`. They must be
/// as many as the schedule says ahead, each later than the last.
fn recorded(from: u32, to: Option<u32>, slow: &[[u32; 3]], run_ticks: u32) -> Vec<String> {
    let request = VideoRequest {
        output: Some("a.mp4".into()),
        sheet: None,
        resolution: [64, 48],
        from,
        to,
        slow: slow
            .iter()
            .map(|&[from, to, factor]| SlowSpan { from, to, factor })
            .collect(),
        view: VideoView::Player { viewmodel: false },
    };
    let schedule = FrameSchedule::new(&request, run_ticks);
    let frames: Vec<VideoFrame> = (0..=run_ticks)
        .flat_map(|tick| {
            schedule
                .frames_before(tick)
                .chain([schedule.frame_on(tick)])
        })
        .filter(|frame| frame.recorded)
        .collect();
    assert!(
        frames
            .windows(2)
            .all(|pair| pair[0].time() < pair[1].time())
    );
    assert_eq!(schedule.recorded_frames() as usize, frames.len());
    frames
        .iter()
        .map(|frame| frame.label().to_string())
        .collect()
}

fn ticks(ticks: impl IntoIterator<Item = u32>) -> Vec<String> {
    ticks.into_iter().map(|tick| tick.to_string()).collect()
}

#[test]
fn schedule_records_one_frame_for_each_tick_of_the_span_ends_included() {
    assert_eq!(recorded(60, Some(200), &[], 240), ticks(60..=200));
}

// The installed level is a frame of its own before the first tick runs.
#[test]
fn schedule_without_a_span_records_the_installed_level_and_every_tick() {
    assert_eq!(recorded(0, None, &[], 60), ticks(0..=60));
    assert_eq!(recorded(58, None, &[], 60), ticks([58, 59, 60]));
    assert_eq!(recorded(0, Some(1), &[], 60), ticks([0, 1]));
}

#[test]
fn slow_span_adds_frames_after_its_first_tick_and_through_its_last() {
    assert_eq!(
        recorded(60, Some(200), &[[88, 120, 4]], 240).len(),
        141 + 96
    );
    assert_eq!(
        recorded(5, Some(9), &[[5, 6, 4], [7, 8, 2], [8, 9, 3]], 12),
        [
            "5", "5 1/4", "5 2/4", "5 3/4", "6", "7", "7 1/2", "8", "8 1/3", "8 2/3", "9"
        ]
    );
}
