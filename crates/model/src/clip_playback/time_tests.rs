use super::*;
use crate::clip_playback::test_fixtures::TestRng;

const TICK: f32 = 0.016_667;

#[track_caller]
fn assert_close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1.0e-5,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn fitted_time_grows_to_the_clips_end_and_ends_only_with_its_duration() {
    let mut rng = TestRng::new(0x51ab_0003);
    for _ in 0..2_000 {
        let length = rng.range(0.05, 6.0);
        let total_ms = rng.range(1.0, 8_000.0) as u32;
        let total = f64::from(total_ms);
        let fitted = |elapsed_ms| ClipTime::fitted(length, total_ms, elapsed_ms).unwrap();

        let mut last = fitted(-5.0);
        assert_eq!(last.seconds(), 0.0);
        for step in 0..64 {
            let now = fitted(total * f64::from(step) / 64.0);
            assert!(now.seconds() >= last.seconds(), "{last:?} then {now:?}");
            assert!(now.seconds() <= length && !now.is_finished(), "{now:?}");
            last = now;
        }
        for elapsed_ms in [total, total + 0.01, total * 3.0] {
            let end = fitted(elapsed_ms);
            assert_eq!(end.seconds(), length, "the end is the clip's last key");
            assert!(end.is_finished());
        }
    }
}

#[test]
fn a_zero_duration_has_no_clip_time() {
    for elapsed_ms in [0.0, 16.667] {
        assert_eq!(ClipTime::fitted(1.0, 0, elapsed_ms), None);
        assert_eq!(ClipTime::fitted_end(1.0, 0, elapsed_ms, TICK), None);
    }
}

#[test]
fn a_clip_played_once_holds_its_last_frame() {
    let early = ClipTime::once(0.25, 100.0);
    assert_close(early.seconds(), 0.1);
    assert!(!early.is_finished());
    for elapsed_ms in [250.0, 900.0] {
        let end = ClipTime::once(0.25, elapsed_ms);
        assert_eq!(end.seconds(), 0.25);
        assert!(end.is_finished());
    }
}

#[test]
fn a_looped_clip_wraps_and_never_finishes() {
    let wrapped = ClipTime::looped(0.4, 1_000.0);
    assert_eq!(wrapped.pass(), 2);
    assert_close(wrapped.seconds(), 0.2);

    // Elapsed times a rounding step either side of a wrap must not run backward
    // or show a time outside the clip.
    let mut rng = TestRng::new(0x51ab_0004);
    for _ in 0..500 {
        let length = rng.range(0.03, 4.0);
        let mut last = ClipTime::looped(length, 0.0);
        for wrap in 1..40 {
            let wrap_ms = f64::from(length) * f64::from(wrap) * 1000.0;
            for elapsed_ms in [wrap_ms.next_down(), wrap_ms, wrap_ms.next_up()] {
                let now = ClipTime::looped(length, elapsed_ms);
                assert!(last.is_no_further_than(&now), "{last:?} then {now:?}");
                assert!((0.0..length).contains(&now.seconds()), "{now:?}");
                assert!(!now.is_finished());
                last = now;
            }
        }
    }
}

#[test]
fn an_action_counts_as_run_out_within_two_ticks_of_its_duration() {
    const HZ_30: f32 = 1.0 / 30.0;
    const HZ_240: f32 = 1.0 / 240.0;
    for (total_ms, ticks, tick_dt, expected) in [
        // 500 ms is thirty ticks but for a sliver: 28 is two whole ticks short.
        (500, 30, TICK, true),
        (500, 29, TICK, true),
        (500, 28, TICK, false),
        (500, 14, HZ_30, true),
        (500, 13, HZ_30, false),
        (500, 119, HZ_240, true),
        (500, 118, HZ_240, false),
        // 320 ms is 19.2 ticks.
        (320, 20, TICK, true),
        (320, 19, TICK, true),
        (320, 18, TICK, true),
        (320, 17, TICK, false),
        // Longer than its duration, as a lower that waits for its repoint.
        (320, 90, TICK, true),
    ] {
        let elapsed_ms = elapsed_over_ticks_ms(f64::from(ticks), tick_dt);
        assert_eq!(
            ran_out(total_ms, elapsed_ms, tick_dt),
            expected,
            "{total_ms} ms ended after {ticks} ticks of {tick_dt} s"
        );
    }
}
