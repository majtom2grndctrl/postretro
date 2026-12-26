// GPU proof of how a capture run streams its level: a settled view lacks nothing
// it needs, a streamed run completes, and the runspec alone chooses.
// See: context/lib/rendering_pipeline.md §4, §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::{
    Aim, Camera, Eye, FixtureMod, Frame, Hue, Input, MapPoint, Mode, Run, STREAMING_VARIABLES,
    Take, Video, View, assert_same_pngs, differing_pixels,
};

const MAP: &str = "scripted-run-approach";
/// The player has reached the hall, and turns to the room on its left.
const TURN: u32 = 80;
/// The room on the hall's right. The player never sees into it.
const UNSEEN: Camera = Camera::new([2008.0, -344.0, 72.0], -20.0);
/// An isolated capture loads its one view into empty pools. Any other loads what
/// it lacks beside what is there, so a texel may lie elsewhere and filter a step
/// or two apart, along few edges; lavapipe shows none. A resource that lands late
/// changes 222 pixels or more by more: SH in the room entered, the lightmap in
/// the unseen one, a probe in either.
const SLACK: u8 = 4;
const MAX_STRAY: usize = 100;

/// A run whose player crosses the level and turns on [`TURN`], captured from
/// [`UNSEEN`] while the player is still at the start, and from the player's own
/// eye on the first tick it sees the room on its left. Neither room is among
/// what the level streams in for the start. At this reflection quality a pool
/// reflects its room's probe and nothing else.
fn entering() -> Run {
    crossing(TURN + 1).frames([
        Frame::large(1, UNSEEN),
        Frame::large(TURN + 1, View::Player),
    ])
}

/// The same run through `ticks`, without its captures.
fn crossing(ticks: u32) -> Run {
    let aim = |yaw_deg, forward| Input {
        aim: Some(Aim::new(yaw_deg, 0.0)),
        forward,
        ..Input::default()
    };
    Run::new(ticks)
        .reflection_quality("low")
        .input(0, aim(0.0, true))
        .input(TURN, aim(90.0, false))
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_residency -- --ignored`"]
fn settled_views_miss_nothing_and_streamed_runs_complete() {
    // In each view, a place lit by one of the three resources alone: a wall by
    // its lightmap, an actor's body by SH, and a black pool by its room's
    // probe, there the image of a spot on the far wall.
    const OVERRIDE: [MapPoint; 3] = [
        [2280.0, -248.0, 120.0],
        [2224.0, -344.0, 115.0],
        [2280.0, -248.0, -130.0],
    ];
    const ENTERED: [MapPoint; 3] = [
        [2108.0, 400.0, 100.0],
        [2238.0, 370.0, 16.0],
        [2188.0, 400.0, -64.0],
    ];
    /// Of linear light. The dimmest of them shows 0.06, and one whose resource
    /// is missing next to none.
    const MIN_LIGHT: f32 = 0.03;
    let fixture = FixtureMod::bake(MAP);
    let Some(isolated) = fixture.capture(&entering()) else {
        return;
    };
    let settled = fixture
        .capture(&entering().mode(Mode::Settled))
        .expect("the first run's adapter");
    let eye = Eye::near_player(&isolated.document, 0.0);
    let views = [(UNSEEN.into(), OVERRIDE), (View::from(eye), ENTERED)];
    for ((whole, shown), (view, points)) in isolated.shots.iter().zip(&settled.shots).zip(views) {
        let stray = differing_pixels(whole, shown, SLACK);
        assert!(
            stray <= MAX_STRAY,
            "from {view:?}, {stray} pixels differ from a view loaded alone"
        );
        let [whole, shown] = [whole, shown].map(|shot| shot.seen_from(view));
        for (resource, point) in ["lightmap", "SH", "probe"].into_iter().zip(points) {
            let [due, light] = [&whole, &shown].map(|shot| shot.light_at(point)[0]);
            assert!(due > MIN_LIGHT, "the {resource} lights {point:?} by {due}");
            assert!(
                (light - due).abs() < due * 0.1,
                "the {resource} lights {point:?} by {light}, and by {due} loaded alone"
            );
        }
    }

    let streamed = fixture
        .capture(&entering().mode(Mode::Streamed))
        .expect("the first run's adapter");
    assert_eq!(streamed.shots.len(), 2);
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_residency -- --ignored`"]
fn streaming_environment_is_ignored_with_one_warning() {
    // None is what any run chooses. The level's bake holds no SH that `off`
    // could load, so a run that obeyed it would fail.
    let steered = |run: Run| {
        STREAMING_VARIABLES
            .into_iter()
            .zip(["off", "all-resident", "all-resident", "1"])
            .fold(run.env("RUST_LOG", "warn"), |run, (variable, value)| {
                run.env(variable, value)
            })
    };
    let warnings = |stderr: &str| {
        STREAMING_VARIABLES.map(|variable| {
            let warns = |line: &&str| line.contains("WARN") && line.contains(variable);
            stderr.lines().filter(warns).count()
        })
    };
    let fixture = FixtureMod::bake(MAP);
    for mode in [Mode::Isolated, Mode::Settled, Mode::Streamed] {
        let run = entering().mode(mode);
        let Some(free) = fixture.capture(&run.clone().env("RUST_LOG", "warn")) else {
            return;
        };
        let steered = fixture
            .capture(&steered(run))
            .expect("the first run's adapter");
        assert_eq!(warnings(&free.stderr), [0; 4], "{mode:?}: none is set");
        assert_eq!(warnings(&steered.stderr), [1; 4], "{mode:?}: all are set");
        // Streamed bytes depend on when a read lands.
        if mode != Mode::Streamed {
            let why = format!("{mode:?}: the environment shows");
            assert_same_pngs(&free, &steered, &why);
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_residency -- --ignored`"]
fn streaming_steps_once_per_tick_at_any_factor() {
    // The hall comes into view, and then the room on its left.
    const SLOW: (u32, u32) = (64, TURN + 2);
    let fixture = FixtureMod::bake(MAP);
    let take = |video: Video| {
        let run = crossing(SLOW.1)
            .mode(Mode::Streamed)
            .env("RUST_LOG", "postretro_engine=debug")
            .video(video.sized([320, 240]));
        fixture.take(&run)
    };
    let Some(plain) = take(Video::default()) else {
        return;
    };
    let slow = Video::default().slow(SLOW.0, SLOW.1, 4);
    let slow = take(slow).expect("the first run's adapter");
    assert_eq!(slow.shots.len() as u32, SLOW.1 + 1 + 3 * (SLOW.1 - SLOW.0));

    // One before the first tick, for the level as installed.
    let due: Vec<String> = (0..=SLOW.1)
        .map(|tick| format!("streaming step at {:.3} s", f64::from(tick) / 60.0))
        .collect();
    for (what, take) in [("factor 1", &plain), ("factor 4", &slow)] {
        let steps: Vec<&str> = take
            .stderr
            .lines()
            .filter(|line| line.contains("streaming step at"))
            .collect();
        assert_eq!(steps.len(), due.len(), "{what}: the number of steps");
        for (step, due) in steps.iter().zip(&due) {
            assert!(step.contains(due), "{what}: `{step}`, not `{due}`");
        }
    }
    // Reads run in the background, so equal bytes are no promise. These are asked
    // for from 32 m off, half a second before the player sees what they hold.
    for (plain, slow) in plain.shots.iter().zip(slow.ticks()) {
        let tick = plain.frame.tick;
        assert_eq!(tick, slow.frame.tick);
        let stray = differing_pixels(plain, &slow, SLACK);
        assert!(stray <= MAX_STRAY, "tick {tick}: {stray} pixels differ");
    }
    let entered = |take: &Take| take.at(SLOW.1).hue(Hue::Blue).len();
    assert!(entered(&slow) >= 500, "the player sees the room's panel");
}
