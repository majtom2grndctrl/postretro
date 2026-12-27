// GPU proof of the frames a video run hands its encoder: one for each tick of
// the span, or as many as a slow span asks for, each tick's the still of its
// tick, whatever the drawing costs. A stand-in for ffmpeg keeps them.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::trigger::FUSE;
use scripted_run::{
    Aim, Camera, Eye, FixtureMod, Frame, Hue, Input, Mode, Run, STAND_IN_MODE, Shot, Take, Variant,
    Video, View, component, first_hit, map_point, of_player, shown_weights,
};

const RANGE: &str = "scripted-run-range";
const POOLS: &str = "scripted-run-pools";
/// On this tick the player of [`turning`] turns to a room whose light then
/// promotes.
const TURN: u32 = 10;
/// A promotion takes 0.3 s, and the light first shows on the tick after the turn.
const FADE: u32 = 18;

/// A run of the range in which the player looks up a little, walks from tick 4
/// on and fires a rocket on tick 8.
fn acting(ticks: u32) -> Run {
    let walking = Input {
        forward: true,
        ..Input::default()
    };
    Run::new(ticks)
        .input(
            0,
            Input {
                aim: Some(Aim::new(12.0, 4.0)),
                ..Input::default()
            },
        )
        .input(4, walking)
        .input(
            8,
            Input {
                fire: true,
                ..walking
            },
        )
        .input(9, walking)
}

/// A run of the pools in which the renderer's own clock fades a shadow in, from
/// the tick after [`TURN`].
fn turning(ticks: u32) -> Run {
    let look = |yaw_deg| Input {
        aim: Some(Aim::new(yaw_deg, 0.0)),
        ..Input::default()
    };
    Run::new(ticks).input(0, look(0.0)).input(TURN, look(180.0))
}

/// How long the engine waited for its encoder to take each frame, in
/// milliseconds. Needs `postretro_engine::observability` logged at trace.
fn waits(take: &Take) -> Vec<f64> {
    take.stderr
        .lines()
        .filter_map(|line| line.split_once("waited for the encoder for "))
        .map(|(_, wait)| {
            let wait = wait.strip_suffix(" ms").expect("a wait in milliseconds");
            wait.parse().expect("a wait is a number")
        })
        .collect()
}

// `assert_eq` would print both pictures.
#[track_caller]
fn assert_same_frames(first: &[Shot], second: &[Shot], why: &str) {
    assert_eq!(first.len(), second.len(), "{why}: the number of frames");
    for (first, second) in first.iter().zip(second) {
        assert!(
            first.image == second.image,
            "{why}: the frames of ticks {} and {} differ",
            first.frame.tick,
            second.frame.tick
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_frames -- --ignored`"]
fn video_sends_one_frame_per_tick_and_factor_per_slow_tick() {
    const TICKS: u32 = 60;
    let fixture = FixtureMod::bake(RANGE);
    let Some(whole) = fixture.take(&acting(TICKS).video(Video::default())) else {
        return;
    };
    assert_eq!(whole.shots.len(), 61);
    let still = fixture
        .capture(&acting(TICKS).frames([Frame::new(0, View::Player)]))
        .expect("the first run's adapter");
    assert!(
        whole.shots[0].image == still.shots[0].image,
        "the first frame is not the level as installed"
    );
    assert!(
        whole.shots[10].image != whole.shots[11].image,
        "a tick must show"
    );

    let span = fixture
        .take(&acting(TICKS).video(Video::default().from(20).to(34)))
        .expect("the first run's adapter");
    assert_same_frames(
        &whole.shots[20..=34],
        &span.shots,
        "a span of the run shows other frames",
    );

    // Slowed from its own first tick, which gains no frame before it.
    let slowed = Video::default().from(20).to(34).slow(20, 26, 4);
    let slowed = fixture
        .take(&acting(TICKS).video(slowed))
        .expect("the first run's adapter");
    assert_eq!(slowed.shots.len(), 15 + 6 * 3);
    assert!(
        slowed.shots[0].image == span.shots[0].image,
        "the slowed span does not start with its first tick"
    );
    assert_same_frames(&span.shots, &slowed.ticks(), "the slowed span's ticks");
    let last_slow = slowed.through(25);
    assert!(
        last_slow
            .windows(2)
            .all(|pair| pair[0].image != pair[1].image),
        "a frame between two ticks repeats another"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_frames -- --ignored`"]
fn video_frame_equals_the_continuous_still() {
    const TICKS: u32 = 24;
    // Here the weapon has a model, and lags and kicks as it is used.
    let fixture = FixtureMod::bake("scripted-run-player");
    fixture.set_variant(Variant {
        weapon_feel: true,
        ..Variant::default()
    });
    let shoot = |view, video| {
        let stills = (0..=TICKS).map(|tick| Frame::new(tick, view));
        let stills = fixture.capture(&acting(TICKS).mode(Mode::Settled).frames(stills))?;
        let take = fixture
            .take(&acting(TICKS).video(video))
            .expect("the first run's adapter");
        assert_same_frames(&stills.shots, &take.shots, &format!("{view:?}"));
        Some(take)
    };
    let Some(bare) = shoot(View::Player, Video::default()) else {
        return;
    };
    let armed = shoot(View::PlayerWithWeapon, Video::default().with_weapon())
        .expect("the first run's adapter");
    for tick in 0..=TICKS {
        let [bare, armed] = [&bare, &armed].map(|take| take.at(tick).hue(Hue::Blue).len());
        assert!(bare == 0 && armed > 0, "tick {tick}: {bare} and {armed}");
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_frames -- --ignored`"]
fn video_repeats_byte_identically() {
    let fixture = FixtureMod::bake(RANGE);
    // Through the shot and part of the rocket's flight.
    let video = Video::default().slow(6, 20, 4).with_sheet();
    let run = acting(30).video(video);
    let Some(first) = fixture.take(&run) else {
        return;
    };
    assert_eq!(first.shots.len(), 31 + 14 * 3);
    let second = fixture.take(&run).expect("the first run's adapter");
    assert_same_frames(&first.shots, &second.shots, "a second run");
    let [first, second] = [first, second].map(|take| take.sheet.expect("a sheet").png);
    // `assert_eq` would print both files.
    assert!(first == second, "a second run writes another sheet");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_frames -- --ignored`"]
fn dump_ignores_video_and_factor() {
    const FIRE: u32 = 2;
    const WALK: u32 = 4;
    const TICKS: u32 = 20;
    /// From the shot to well past what its hit sets off.
    const SLOW: (u32, u32) = (1, 18);
    let walking = Input {
        forward: true,
        ..Input::default()
    };
    let run = Run::new(TICKS).shots(&[(FIRE, FUSE)]).input(WALK, walking);
    let fixture = FixtureMod::bake("scripted-run-trigger");
    let stills = [0, TICKS].map(|tick| Frame::new(tick, View::Player));
    let Some(stills) = fixture.capture(&run.clone().mode(Mode::Settled).frames(stills)) else {
        return;
    };

    // Inside the span the player walks, the rocket flies and hits, the script it
    // sets off writes a store, and an enemy beside it all lives and walks.
    let (before, after) = (fixture.batch(&Run::new(0)), &stills.document);
    let walkers = |document| {
        let enemy = component(document, "walker", "transform").expect("the walker");
        [of_player(document, "transform"), enemy].map(|place| {
            let [x, y, _] = map_point(&place["position"]);
            [x, y]
        })
    };
    for (before, after) in walkers(&before).iter().zip(walkers(after)) {
        assert!(*before != after, "one still stands at {after:?}");
    }
    let health = component(after, "walker", "health").expect("the walker's health");
    assert!(health["current"].as_f64() > Some(0.0), "{health}");
    let hit = first_hit(after);
    assert!((SLOW.0..SLOW.1).contains(&hit), "it hits on tick {hit}");
    for (document, written) in [(&before, 0.0), (after, 1.0)] {
        assert_eq!(document["slots"]["wire.beforeWait"], written);
    }

    let above = Eye::from(Camera::new([160.0, 128.0, 140.0], -80.0));
    let behind = Eye {
        yaw_deg: 170.0,
        ..above
    };
    for video in [
        Video::default(),
        Video::default().slow(SLOW.0, SLOW.1, 4),
        Video::default().slow(SLOW.0, SLOW.1, 7),
        Video::default().from(5).to(9).with_weapon(),
        Video::default().camera(above),
        Video::default().path(&[(2, above), (TICKS, behind)]),
    ] {
        let take = fixture
            .take(&run.clone().video(video.clone()))
            .expect("the first run's adapter");
        // `assert_eq` would print both documents.
        assert!(take.dump == stills.dump, "{video:?} shows in the dump");
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_frames -- --ignored`"]
fn slowed_drawing_sends_the_same_frames() {
    /// On this tick the shadow is whole. The next frames repeat its picture.
    const FULL: u32 = TURN + FADE;
    /// In all, of milliseconds. Most frames wait for over 300 where drawing one
    /// takes 20.
    const MIN_WAIT: f64 = 1000.0;
    let fixture = FixtureMod::bake(POOLS);
    let run = turning(FULL + 2).video(Video::default().from(TURN));
    let Some(free) = fixture.take(&run) else {
        return;
    };
    // The fade shows on each of its ticks, and nothing else moves.
    for pair in free.shots.windows(2) {
        let tick = pair[1].frame.tick;
        assert_eq!(
            pair[0].image != pair[1].image,
            tick <= FULL,
            "the fade at tick {tick}"
        );
    }

    // It takes 0.4 s over each frame, and the next does not fit the pipe before.
    // A fade that ran by the wall clock would be over within one of them.
    let slowed = run
        .env(STAND_IN_MODE, "slow")
        .env("RUST_LOG", "postretro_engine::observability=trace");
    let slowed = fixture.take(&slowed).expect("the first run's adapter");
    let waits = waits(&slowed);
    assert_eq!(waits.len(), slowed.shots.len(), "a wait for each frame");
    assert!(
        waits.iter().sum::<f64>() > MIN_WAIT,
        "the slow encoder holds the engine back by {waits:?} ms"
    );
    assert_same_frames(&free.shots, &slowed.shots, "a slow encoder shows");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_frames -- --ignored`"]
fn ticks_before_the_span_are_drawn() {
    const SIZE: [u32; 2] = [320, 240];
    /// How far 8-bit colour puts a weight off, over a whole shadow. One tick more
    /// or less is ten times as much.
    const ROUNDING: f32 = 0.005;
    let fixture = FixtureMod::bake(POOLS);
    let eye = Eye::near_player(&fixture.batch(&turning(TURN + 2)), 0.0);
    // The light's sixth frame, and one 0.3 s after its first.
    let mut first_frames = Vec::new();
    for from in [TURN + 6, TURN + 1 + FADE] {
        let video = Video::default().sized(SIZE).from(from);
        let Some(take) = fixture.take(&turning(from + 1).video(video)) else {
            return;
        };
        assert_eq!(take.shots.len(), 2);
        first_frames.push(take.at(from).clone());
    }
    let [baked, promoted] = [0.0, 1.0].map(|weight| {
        fixture
            .pinned(Frame::large(0, eye), &["turned"], weight)
            .expect("the first run's adapter")
    });
    let shown = shown_weights(&baked, &promoted, [&first_frames[0], &first_frames[1]]);
    for (weight, due) in shown.into_iter().zip([1.0 / 3.0, 1.0]) {
        assert!(
            (weight - due).abs() < ROUNDING,
            "the first recorded frames show weights {shown:?}, one of them due at {due}"
        );
    }
}
