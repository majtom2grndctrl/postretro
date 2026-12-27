// GPU proof that a video shows a level's sky as play does: its clouds drift by
// the tick, move on between two slow ones, and stand where they would have.
// See: context/lib/rendering_pipeline.md §7.3b, §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::{Camera, FixtureMod, Run, Video};

/// Facing the wall that wears the sky, up into its clouds.
const UP_AT_THE_SKY: Camera = Camera::new([896.0, 768.0, 200.0], 25.0);

/// The ticks slowed, and the last tick recorded.
const SLOW: (u32, u32) = (30, 40);
const LAST: u32 = 45;

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_sky -- --ignored`"]
fn clouds_drift_through_a_slow_span_and_end_where_play_has_them() {
    let fixture = FixtureMod::bake_under_sky("sky-perf");
    let video = Video::default().camera(UP_AT_THE_SKY).from(SLOW.0).to(LAST);
    let take = |video| fixture.take(&Run::new(LAST + 1).video(video));
    let Some(plain) = take(video.clone()) else {
        return;
    };
    let slow = take(video.slow(SLOW.0, SLOW.1, 4)).expect("the first run's adapter");

    let ticks = slow.ticks();
    assert_eq!(plain.shots.len(), ticks.len());
    for (plain, slow) in plain.shots.iter().zip(ticks) {
        let tick = plain.frame.tick;
        assert_eq!(tick, slow.frame.tick);
        assert!(plain.image == slow.image, "tick {tick} differs");
    }
    for pair in plain.shots.windows(2) {
        let tick = pair[1].frame.tick;
        assert!(pair[0].image != pair[1].image, "still at tick {tick}");
    }
    for tick in SLOW.0..SLOW.1 {
        let still = slow
            .through(tick)
            .windows(2)
            .filter(|pair| pair[0].image == pair[1].image)
            .count();
        assert_eq!(still, 0, "frames that hold still after tick {tick}");
    }
}
