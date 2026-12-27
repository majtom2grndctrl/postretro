// GPU proof of light and fog in slow motion: a fade that starts in a slow span
// keeps its time, and what a script starts or ends keeps its moment.
// See: context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use serde_json::Value;

use scripted_run::trigger::{FUSE, STAGE};
use scripted_run::{
    Aim, Eye, FixtureMod, Frame, Hue, Input, Part, Run, Video, first_hit, shown_weights,
};

const FACTOR: u32 = 4;
const SIZE: [u32; 2] = [320, 240];

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_light -- --ignored`"]
fn slow_fade_stays_within_a_tick_step() {
    /// On this tick the player turns to a room whose light then promotes.
    const TURN: u32 = 4;
    /// A promotion takes 0.3 s, and the light first shows on the tick after the
    /// turn.
    const FADE: u32 = 18;
    const FULL: u32 = TURN + FADE;
    const TO: u32 = FULL + 2;
    /// What a tick adds to the weight.
    const STEP: f32 = 1.0 / FADE as f32;
    /// How far 8-bit colour puts a weight off, over a whole shadow. At factor 1
    /// every weight is known, and shows it.
    const ROUNDING: f32 = 0.005;
    let look = |yaw_deg| Input {
        aim: Some(Aim::new(yaw_deg, 0.0)),
        ..Input::default()
    };
    let run = Run::new(TO).input(0, look(0.0)).input(TURN, look(180.0));
    let fixture = FixtureMod::bake("scripted-run-pools");
    let eye = Eye::near_player(&fixture.batch(&run), 0.0);
    let from = TURN + 1;
    let video = Video::default().sized(SIZE).from(from);
    let Some(plain) = fixture.take(&run.clone().video(video)) else {
        return;
    };
    let video = Video::default().sized(SIZE).slow(TURN, TO, FACTOR);
    let slow = fixture
        .take(&run.video(video))
        .expect("the first run's adapter");
    let [baked, promoted] = [0.0, 1.0].map(|weight| {
        fixture
            .pinned(Frame::large(0, eye), &["turned"], weight)
            .expect("the first run's adapter")
    });
    for tick in from..=TO {
        let shots = [&plain, &slow].map(|take| take.at(tick));
        let [plain, slow] = shown_weights(&baked, &promoted, shots);
        let due = (STEP * (tick - TURN) as f32).min(1.0);
        assert!(
            (plain - due).abs() < ROUNDING,
            "tick {tick} shows weight {plain} at factor 1, due at {due}"
        );
        assert!(
            (slow - plain).abs() < STEP + 2.0 * ROUNDING,
            "tick {tick} shows weight {slow}, and {plain} at factor 1"
        );
        assert!(
            tick <= FULL || slow > 1.0 - ROUNDING,
            "tick {tick} still shows weight {slow}"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_light -- --ignored`"]
fn scripted_starts_wait_for_their_tick() {
    const FIRE: u32 = 2;
    const TO: u32 = 18;
    /// How many ticks after its start the finite animation ends, but for a
    /// quarter.
    const LASTS: u32 = 6;
    const STARTED: Part = Part::new("the light that starts", 190..320, 70..180);
    const FOG: Part = Part::new("the fog", 136..184, 90..150);
    const FINITE: Part = Part::new("the light that ends", 0..130, 70..180);

    let fixture = FixtureMod::bake("scripted-run-trigger");
    let stage = Video::default()
        .sized(SIZE)
        .camera(STAGE)
        .slow(FIRE, TO, FACTOR);
    let run = Run::new(TO).shots(&[(FIRE, FUSE)]).video(stage);
    let Some(take) = fixture.take(&run) else {
        return;
    };
    // The reaction runs on the tick that the rocket hits, whose events the dump
    // lists. What a tick does shows on the next frame.
    let document: Value = serde_json::from_slice(&take.dump).expect("the dump is JSON");
    let start = first_hit(&document) + 1;
    assert!(start > FIRE + 1 && start + LASTS < TO, "it hits by {start}");

    let frames = take.through(start - 1);
    let (shown, waiting) = frames.split_last().expect("frames");
    assert_eq!(waiting.len() as u32, FACTOR);
    for part in [STARTED, FOG, FINITE] {
        let before = part.of(waiting[0]);
        for (quarter, shot) in waiting.iter().enumerate() {
            let what = part.what;
            assert!(
                part.of(shot) == before,
                "{what} shows early, by {quarter}/4"
            );
        }
        assert!(part.of(shown) != before, "{} starts late", part.what);
    }
    let coloured = |part: &Part, hue| {
        let [before, after] = [waiting[0], shown].map(|shot| part.hue(shot, hue).len());
        assert!(
            before == 0 && after >= 500,
            "{}: {before} pixels of {hue:?}, then {after}",
            part.what
        );
    };
    coloured(&STARTED, Hue::Red);
    coloured(&FINITE, Hue::Red);
    coloured(&FOG, Hue::Green);

    // It runs until its last quarter begins, and rests from there.
    let frames = take.through(start + LASTS - 1);
    let [running @ .., ended, next] = &frames[..] else {
        panic!("frames");
    };
    let mut last = FINITE.of(running[0]);
    for (quarter, shot) in running[1..].iter().chain([ended]).enumerate() {
        let now = FINITE.of(shot);
        assert!(now != last, "it stops short of {}/4", quarter + 1);
        last = now;
    }
    assert!(FINITE.of(next) == last, "it runs on past its end");
    assert!(FINITE.hue(next, Hue::Blue).len() >= 500, "it ends blue");
}
