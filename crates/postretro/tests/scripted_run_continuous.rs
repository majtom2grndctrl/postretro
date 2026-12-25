// GPU proof of a continuous capture run: it draws the player's own view on every
// tick, so what the renderer carries from frame to frame reaches a capture as it
// would in play, and the captures themselves add nothing to it but overrides.
// See: context/lib/rendering_pipeline.md §4, §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::actors::HALL;
use scripted_run::{
    Camera, Eye, FixtureMod, Frame, Input, Mode, Run, Shot, UNIT, View, assert_same_pngs,
    component, map_point, of_player, room_y, shown_weights,
};

const POOLS: &str = "scripted-run-pools";
/// On this tick the player, who faces +x, turns to the room behind it.
const TURN: u32 = 10;

/// A run of the pools map in which the player stands and turns on [`TURN`]. The
/// light of the room behind reaches none of what it saw before.
fn turning(ticks: u32) -> Run {
    let look = |direction| Input {
        aim: Some(direction),
        ..Input::default()
    };
    Run::new(ticks)
        .mode(Mode::Settled)
        .input(0, look([0.0, 0.0, -1.0]))
        .input(TURN, look([0.0, 0.0, 1.0]))
}

/// The promotion weight of the light tagged `tag` that each of `shots`, which
/// the player took from `eye`, shows.
fn weights_shown<const N: usize>(
    fixture: &FixtureMod,
    tag: &str,
    eye: Eye,
    shots: [&Shot; N],
) -> [f32; N] {
    let [baked, promoted] = [0.0, 1.0].map(|weight| {
        fixture
            .pinned(Frame::large(0, eye), &[tag], weight)
            .expect("the run's adapter")
    });
    shown_weights(&baked, &promoted, shots)
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_continuous -- --ignored`"]
fn continuous_promotion_crossfades_over_ticks() {
    const LAST: u32 = TURN + 60;
    let fixture = FixtureMod::bake(POOLS);
    let run = turning(LAST)
        .frames([TURN + 1, TURN + 6, LAST].map(|tick| Frame::large(tick, View::Player)));
    let Some(first) = fixture.capture(&run) else {
        return;
    };
    let second = fixture.capture(&run).expect("the first run's adapter");
    assert_same_pngs(&first, &second, "a second run draws other bytes");

    let [begun, partial, full] = &first.shots[..] else {
        panic!("three captures");
    };
    let eye = Eye::near_player(&first.document, 0.0);
    let shown = weights_shown(&fixture, "turned", eye, [begun, partial, full]);
    // A promotion takes 0.3 s, 18 ticks, and these are 1, 6 and 60 into it.
    for (weight, due) in shown.into_iter().zip([1.0 / 18.0, 1.0 / 3.0, 1.0]) {
        assert!(
            (weight - due).abs() < 0.1,
            "the shadow shows weights {shown:?}, one of them due at {due}"
        );
    }
    assert!(shown[1] - shown[0] > 0.1, "{shown:?}");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_continuous -- --ignored`"]
fn continuous_player_pose_ignores_same_tick_overrides() {
    // Mid-crossfade. The override looks into a room the fading light does not
    // reach, so drawn first it would take this tick's step of the fade.
    const TICK: u32 = TURN + 6;
    let elsewhere = Frame::large(TICK, Camera::new([8.0, 104.0, 72.0], -35.0));
    let own = Frame::large(TICK, View::Player);
    let fixture = FixtureMod::bake(POOLS);
    let base = turning(TICK).frames([Frame::large(TICK - 1, View::Player)]);
    let Some(without) = fixture.capture(&base.clone().frames([own])) else {
        return;
    };
    assert!(
        without.at(TICK - 1, View::Player).png != without.at(TICK, View::Player).png,
        "one step of the fade must show"
    );
    for (place, frames) in [("before", [elsewhere, own]), ("after", [own, elsewhere])] {
        let with = fixture
            .capture(&base.clone().frames(frames))
            .expect("the first run's adapter");
        let why = format!("an override listed {place} the player's own view shows in it");
        assert_same_pngs(&without, &with, &why);
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_continuous -- --ignored`"]
fn continuous_tick_zero_equals_isolated() {
    let fixture = FixtureMod::bake("scripted-run-player");
    let run = Run::new(1).frames([Frame::large(0, View::Player)]);
    let Some(isolated) = fixture.capture(&run) else {
        return;
    };
    let continuous = fixture
        .capture(&run.mode(Mode::Settled))
        .expect("the first run's adapter");
    assert_same_pngs(&isolated, &continuous, "tick 0 differs between the modes");
    // A first frame that let its promotions fade in would show a light at 0.06.
    let spawned = Eye::of_player(&fixture.batch(&Run::new(0)), 0.0);
    let [shown] = weights_shown(&fixture, "stage_light", spawned, [&continuous.shots[0]]);
    assert!((shown - 1.0).abs() < 0.1, "the shadow shows weight {shown}");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_continuous -- --ignored`"]
fn continuous_player_pose_captures_add_no_draw() {
    const TICK: u32 = 60;
    /// Past it, a skinned entity takes a new pose on one drawn frame in four.
    const FAR_METRES: f32 = 40.0;
    // At this size two ticks of the mast's swing move 8 pixels of its edge.
    let own = |tick| Frame::new(tick, View::Player).sized([640, 480]);
    let fixture = FixtureMod::bake("scripted-run-actors");
    // The player stands in the hall and faces the mast from the start.
    let alone = Run::new(TICK).frames([own(TICK)]);
    let Some(run) = fixture.capture(&alone.clone().mode(Mode::Settled)) else {
        return;
    };
    let mast = component(&run.document, "mast", "transform").expect("the hall's mast");
    let player = map_point(&of_player(&run.document, "transform")["position"]);
    assert_eq!(player[1].round(), room_y(HALL));
    let ahead = (map_point(&mast["position"])[0] - player[0]) * UNIT;
    assert!(ahead > FAR_METRES, "the mast is {ahead} m off");

    // Two draws more would shift which of four frames samples the pose by two.
    // An isolated capture always samples its own.
    let shoot = |run: &Run| fixture.capture(run).expect("the first run's adapter");
    let poses = shoot(&Run::new(TICK).frames([own(TICK - 2), own(TICK)]));
    assert!(
        poses.shots[0].png != poses.shots[1].png,
        "two ticks of the swing must show"
    );
    let more = shoot(&alone.frames([own(0), own(30)]).mode(Mode::Settled));
    assert_same_pngs(&run, &more, "the captures before it show in the last");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_continuous -- --ignored`"]
fn continuous_run_without_a_pawn_names_the_mode() {
    // The map places no `player_spawn`. The one capture would need no player.
    let fixture = FixtureMod::bake("scripted-run-promotion");
    let run = Run::new(3)
        .mode(Mode::Settled)
        .frames([Frame::new(3, Camera::new([8.0, 96.0, 64.0], 0.0))]);
    let Some(failure) = fixture.failure(&run) else {
        return;
    };
    for named in ["capture.mode", "\"continuous\"", "tick 0", "local pawn"] {
        assert!(
            failure.stderr.contains(named),
            "the failure does not name `{named}`:\n{}",
            failure.stderr
        );
    }
    assert_eq!(failure.written, [false]);
}
