// GPU proof that a capture run steps the photosensitivity limiter once per tick:
// emissive glow and ghosts rise by the tick, whatever else the run draws.
// See: docs/agent-runs.md · context/lib/rendering_pipeline.md §7.9
//
// The limiter lets a strength rise by 4 a second, so by 4/60 = 0.067 a tick. A
// run that stepped it twice a tick would double every part-way value below, and
// one that never did would show 0 or full. Each range excludes all three.

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::ops::Range;

use scripted_run::actors::{
    ACTOR_X, ARMED_GHOSTS, FUSE_ARM, FUSE_GHOST, PADDLE_PIVOT_Z, RAMPED_GHOSTS,
};
use scripted_run::approach::{FACING_GLOW, FUSE_GLOW, GLOW};
use scripted_run::effects::{FUSE_LATER, GLOW_LATER, PANELS, SLIDER};
use scripted_run::{
    Camera, Captured, FixtureMod, Frame, Mode, Run, assert_same_pngs, component, room_y,
};

fn assert_within(what: &str, value: f32, range: Range<f32>) {
    assert!(range.contains(&value), "{what}: {value}, not in {range:?}");
}

/// Linear light at the middle of the ghost's upright paddle in `room`. The ghost
/// is unlit over black, so its channel is the ghost's opacity times its tint.
fn ghost_at(run: &Captured, tick: u32, room: u32) -> [f32; 3] {
    const PADDLE_MIDDLE: f32 = 16.0;
    let middle = [ACTOR_X, room_y(room), PADDLE_PIVOT_Z + PADDLE_MIDDLE];
    run.room(tick, room).light_at(middle)
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_limiter -- --ignored`"]
fn emissive_clamp_steps_once_per_tick() {
    const K: u32 = 10;
    /// 0.5 s after the volume brightens.
    const LATER: u32 = K + 30;
    let fixture = FixtureMod::bake("scripted-run-effects");
    let camera = Camera::of_room(PANELS);
    let wanted = [K + 1, K + 8, LATER].map(|tick| Frame::new(tick, camera));
    let shots = [(K, FUSE_LATER)];
    let sparse = Run::new(LATER).shots(&shots).frames(wanted);
    let Some(sparse) = fixture.capture(&sparse) else {
        return;
    };

    // The panel's glow map is white and its volume tops out at 1, so the strength
    // the limiter judges is the strength shown.
    let full = sparse.at(LATER, camera).light_at(GLOW_LATER)[0];
    assert!(full > 0.95, "full strength by {LATER}: {full}");
    let shown = |tick| sparse.at(tick, camera).light_at(GLOW_LATER)[0] / full;
    assert_within("k+1, 1 step", shown(K + 1), 0.04..0.10);
    // 8 steps are 0.533.
    assert_within("k+8, 8 steps", shown(K + 8), 0.45..0.62);

    // A run that ends at tick k+1, so its dump is of the state just drawn.
    let short = Run::new(K + 1).shots(&shots).frames([wanted[0]]);
    let short = fixture.capture(&short).expect("the first run's adapter");
    let volume = component(&short.document, "glow_later", "emissive_volume").expect("the volume");
    assert_eq!(
        volume["brightness"], 1.0,
        "the dump keeps the script's value"
    );

    // Captures between the wanted ones, some on one tick. Each loads its view
    // from nothing, as those above did, so what they add is frames drawn.
    let elsewhere = Camera::of_room(SLIDER);
    let dense = Run::new(LATER)
        .shots(&shots)
        .frames([3, K, K + 1, K + 2, K + 4, K + 20].map(|tick| Frame::new(tick, elsewhere)))
        .frames(wanted)
        .frames([K + 4, K + 5, K + 12].map(|tick| Frame::new(tick, camera)));
    let dense = fixture.capture(&dense).expect("the first run's adapter");
    assert_same_pngs(&sparse, &dense, "the run also captured between");
}

/// How many frames the renderer drew from the last view of `run`, each time it
/// turned to it but the last. The log names the frame a view changed on.
fn frames_from_last_view(run: &Captured) -> Vec<u64> {
    let changes: Vec<(u64, &str)> = run
        .stderr
        .lines()
        .filter(|line| line.contains("view_proj changed"))
        .map(|line| {
            let (_, rest) = line.split_once("[cull f=").expect("the frame's number");
            let (frame, rest) = rest.split_once(']').expect("the frame's number ends");
            let (_, view) = rest.split_once("hash=").expect("the view's hash");
            (frame.parse().expect("a number"), view)
        })
        .collect();
    let (_, last) = changes.last().expect("the renderer logs its views");
    changes
        .windows(2)
        .filter(|pair| pair[0].1 == *last)
        .map(|pair| pair[1].0 - pair[0].0)
        .collect()
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_limiter -- --ignored`"]
fn emissive_clamp_ignores_preload_frames() {
    const K: u32 = 10;
    const LATER: u32 = K + 30;
    /// Of full strength: a seventh of one tick's step.
    const SLACK: f32 = 0.01;
    let fixture = FixtureMod::bake("scripted-run-approach");
    // A settled run keeps what each view loaded, where an isolated one starts
    // empty each time. The player waits at the start, whose view never loads
    // this room, so only an earlier capture of it can.
    let run = |ticks: &[u32]| {
        Run::new(LATER)
            .mode(Mode::Settled)
            .env("RUST_LOG", "postretro_renderer=debug")
            .shots(&[(K, FUSE_GLOW)])
            .frames(ticks.iter().map(|&tick| Frame::new(tick, FACING_GLOW)))
    };
    let Some(cold) = fixture.capture(&run(&[K + 1, LATER])) else {
        return;
    };
    let warm = fixture
        .capture(&run(&[K, K + 1, LATER]))
        .expect("the first run's adapter");

    let [cold_frames] = frames_from_last_view(&cold)[..] else {
        panic!("one capture came before the last");
    };
    let [_, warm_frames] = frames_from_last_view(&warm)[..] else {
        panic!("two captures came before the last");
    };
    assert_eq!(warm_frames, 1, "the capture at tick k loaded the view");
    assert!(
        cold_frames > warm_frames,
        "the first capture of the view needed no preload: {cold_frames} frames"
    );

    let [cold, warm] = [&cold, &warm].map(|run| {
        let light = |tick| run.at(tick, FACING_GLOW).light_at(GLOW)[0];
        let full = light(LATER);
        assert!(full > 0.95, "full strength by {LATER}: {full}");
        light(K + 1) / full
    });
    assert_within("k+1, 1 step", cold, 0.04..0.10);
    assert!(
        (cold - warm).abs() < SLACK,
        "{cold_frames} frames show {cold} of full, and {warm_frames} show {warm}"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_limiter -- --ignored`"]
fn ghost_link_steps_apply_at_the_next_tick() {
    // The link arms at the start of tick k+1, and its ghost is a member from the
    // state after it: strength 0 at k+2, then one step a tick.
    const K: u32 = 25;
    let fixture = FixtureMod::bake("scripted-run-actors");
    let camera = Camera::of_room(RAMPED_GHOSTS);
    let run = Run::new(K + 32)
        .shots(&[(K, FUSE_ARM)])
        .frames([1, 2, 3, 7, 32].map(|after| Frame::new(K + after, camera)));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    for after in [1, 2] {
        let shot = run.at(K + after, camera);
        let drawn = shot.pixels(|pixel| pixel != [0; 3]).len();
        assert_eq!(drawn, 0, "k+{after} shows {drawn} pixels of a ghost");
    }
    // The ramp takes the tint's blue from its style's value to 0 and leaves its
    // red alone, so red alone tells the opacity.
    let full = ghost_at(&run, K + 32, RAMPED_GHOSTS);
    assert_within("the style's red, 0.8", full[0], 0.72..0.88);
    let opacity = |after| ghost_at(&run, K + after, RAMPED_GHOSTS)[0] / full[0];
    assert_within("k+3, 1 step", opacity(3), 0.04..0.10);
    // 5 steps are 0.333.
    assert_within("k+7, 5 steps", opacity(7), 0.27..0.40);
    // 30 ticks of the 60 the ramp takes.
    assert_within("k+32, half the ramp", full[2] / full[0], 0.42..0.58);
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_limiter -- --ignored`"]
fn ghost_fade_steps_once_per_tick() {
    // The enemy exists from the state after tick k, where its ghost starts at 0.
    const K: u32 = 35;
    /// 0.1 s and 0.5 s after that state.
    const PART: u32 = K + 7;
    const LATER: u32 = K + 31;
    let fixture = FixtureMod::bake("scripted-run-actors");
    let camera = Camera::of_room(ARMED_GHOSTS);
    let base = Run::new(LATER).shots(&[(K, FUSE_GHOST)]);
    let wanted = [PART, LATER].map(|tick| Frame::new(tick, camera));
    let sparse = base.clone().frames(wanted);
    let Some(first) = fixture.capture(&sparse) else {
        return;
    };
    let full = ghost_at(&first, LATER, ARMED_GHOSTS)[0];
    // Opaque: the style's tint, 0.8, over the paddle's own red, 1.
    assert_within("0.5 s on", full, 0.72..0.88);
    // 6 steps are 0.4.
    let part = ghost_at(&first, PART, ARMED_GHOSTS)[0] / full;
    assert_within("0.1 s on, 6 steps", part, 0.33..0.47);

    let second = fixture.capture(&sparse).expect("the first run's adapter");
    assert_same_pngs(&first, &second, "the same runspec ran twice");

    let elsewhere = Camera::of_room(RAMPED_GHOSTS);
    let dense = base
        .frames([K + 1, K + 3, K + 4, PART, K + 12].map(|tick| Frame::new(tick, elsewhere)))
        .frames(wanted)
        .frames([K + 1, K + 3, K + 5, K + 12].map(|tick| Frame::new(tick, camera)));
    let dense = fixture.capture(&dense).expect("the first run's adapter");
    assert_same_pngs(&first, &dense, "the run also captured between");
}
