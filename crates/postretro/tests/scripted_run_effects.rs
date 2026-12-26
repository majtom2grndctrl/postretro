// GPU proof of when a capture run shows lights, particles, fog and movers: each
// on the tick after the one that changed it, where the dump says it is.
// See: docs/agent-runs.md · context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::effects::{
    BURST, CARRIED_LIGHT, EMITTER, FUSE_LATER, FUSE_VANISH, INSTALL_LANTERN, LATE_FOG,
    LATE_LANTERN, SLIDER,
};
use scripted_run::{
    Camera, Captured, FixtureMod, Frame, Hue, Run, Shot, centroid, component, map_point, room_y,
};

const MAP: &str = "scripted-run-effects";
/// Fewer pixels than any fixture subject covers at 160x120, the smallest being
/// one billboard.
const MIN_PIXELS: usize = 60;
/// A mover's block is the only lit thing between these heights, in map units.
const BLOCK_Z: (f32, f32) = (48.0, 64.0);

/// The lit pixels of the block that slides through `room`, whose near face
/// stands at x 128. Nothing else behind that band of the picture is lit: the
/// walls are black and the floor starts below it.
fn block_pixels(shot: &Shot, room: u32) -> Vec<[u32; 2]> {
    let row = |z: f32| shot.project([128.0, room_y(room), z])[1];
    let (top, bottom) = (row(BLOCK_Z.1), row(BLOCK_Z.0));
    let mut pixels = shot.pixels(|[r, g, b]| {
        let (least, most) = (r.min(g).min(b), r.max(g).max(b));
        // Grey, so not the actor's paddle.
        most > 16 && most - least < 12
    });
    pixels.retain(|[_, y]| (top..bottom).contains(&(*y as f32)));
    pixels
}

/// Across the picture, where the dump puts the centre of the block's near face.
fn dumped_block_x(shot: &Shot, document: &serde_json::Value, tag: &str) -> f32 {
    let transform = component(document, tag, "transform").expect("the mover's transform");
    let [_, y, z] = map_point(&transform["position"]);
    shot.project([128.0, y, z])[0]
}

fn rooms(tick: u32, rooms: &[u32]) -> impl Iterator<Item = Frame> {
    rooms
        .iter()
        .map(move |&room| Frame::new(tick, Camera::of_room(room)))
}

fn count(run: &Captured, tick: u32, room: u32, hue: Hue) -> usize {
    run.room(tick, room).hue(hue).len()
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_effects -- --ignored`"]
fn tick_zero_draws_install_time_light_and_no_particles() {
    let fixture = FixtureMod::bake(MAP);
    let run = Run::new(0)
        .frames(rooms(0, &[INSTALL_LANTERN, LATE_LANTERN, EMITTER, BURST]))
        .frames([Frame::large(0, Camera::of_room(SLIDER))]);
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    let lit = count(&run, 0, INSTALL_LANTERN, Hue::Green);
    assert!(
        lit >= MIN_PIXELS,
        "the `levelLoad` lantern lights {lit} pixels"
    );
    assert_eq!(count(&run, 0, LATE_LANTERN, Hue::Green), 0);
    assert_eq!(count(&run, 0, EMITTER, Hue::Green), 0);
    assert_eq!(count(&run, 0, BURST, Hue::Blue), 0);

    let slider = run.room(0, SLIDER);
    let drawn = centroid(&block_pixels(slider, SLIDER))[0];
    // Its first waypoint.
    let spawn = slider.project([128.0, room_y(SLIDER) + 32.0, 56.0])[0];
    assert!(
        (drawn - spawn).abs() < 3.0,
        "drawn at {drawn}, spawned at {spawn}"
    );
    assert!(
        slider.hue(Hue::Magenta).len() >= MIN_PIXELS,
        "the actor draws"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_effects -- --ignored`"]
fn emitter_and_burst_billboards_follow_ticks() {
    let fixture = FixtureMod::bake(MAP);
    // The burst's particles live 0.2 s = 12 ticks and are born on tick 0.
    const LIFE: u32 = 12;
    let run = Run::new(30)
        .frames(rooms(0, &[EMITTER, BURST]))
        .frames(rooms(LIFE / 2, &[BURST]))
        .frames(rooms(LIFE + 2, &[BURST]))
        .frames(rooms(30, &[EMITTER]));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    assert_eq!(count(&run, 0, EMITTER, Hue::Green), 0);
    let emitted = count(&run, 30, EMITTER, Hue::Green);
    assert!(emitted >= MIN_PIXELS, "the emitter shows {emitted} pixels");

    assert_eq!(count(&run, 0, BURST, Hue::Blue), 0);
    let burst = count(&run, LIFE / 2, BURST, Hue::Blue);
    assert!(burst >= MIN_PIXELS, "the burst shows {burst} pixels");
    assert_eq!(count(&run, LIFE + 2, BURST, Hue::Blue), 0, "outlived");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_effects -- --ignored`"]
fn effects_of_tick_k_draw_at_k_plus_one() {
    const K: u32 = 10;
    let fixture = FixtureMod::bake(MAP);
    let run = Run::new(K + 1)
        .shots(&[(K, FUSE_LATER)])
        .frames(rooms(K, &[LATE_LANTERN, LATE_FOG]))
        .frames(rooms(K + 1, &[LATE_LANTERN, LATE_FOG]));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    for (what, room, hue) in [
        ("light spawned", LATE_LANTERN, Hue::Green),
        ("fog enabled", LATE_FOG, Hue::Red),
    ] {
        assert_eq!(
            count(&run, K, room, hue),
            0,
            "{what} on tick {K} shows then"
        );
        let shown = count(&run, K + 1, room, hue);
        assert!(shown >= MIN_PIXELS, "{what}: {shown} pixels one tick on");
    }
}

/// Mean difference, in 8-bit red, between pixels side by side across the edges
/// that lie `offset` past every multiple of 8, over pairs the fog covers.
fn step_across(shot: &Shot, offset: u32) -> f32 {
    let mut total = 0.0;
    let mut pairs = 0.0;
    for y in 0..shot.image.height() {
        for x in (8 + offset..shot.image.width()).step_by(8) {
            let [left, right] = [x - 1, x].map(|x| shot.image.get_pixel(x, y).0[0]);
            if left.min(right) > 40 {
                total += f32::from(left.abs_diff(right));
                pairs += 1.0;
            }
        }
    }
    assert!(pairs >= 500.0, "the fog covers only {pairs} such pairs");
    total / pairs
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_effects -- --ignored`"]
fn capture_run_uses_the_maps_fog_scale() {
    // The map asks for fog_pixel_scale 8, where the default is 4. The fog's
    // samples scale up nearest-neighbour onto black, so its picture steps at
    // every 8th pixel and is flat between, but for one level of dither.
    let fixture = FixtureMod::bake(MAP);
    let camera = Camera::of_room(LATE_FOG);
    let run = Run::new(11)
        .shots(&[(10, FUSE_LATER)])
        .frames([Frame::large(11, camera)]);
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    let fog = run.at(11, camera);
    let (edge, middle) = (step_across(fog, 0), step_across(fog, 4));
    // Dither moves each pixel by at most one level, so a pair by at most two.
    assert!(
        middle <= 2.0,
        "a scale of 4 or less steps mid-block: {middle}"
    );
    assert!(edge > 2.0 * middle.max(1.0), "blocks do not show: {edge}");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_effects -- --ignored`"]
fn capture_draws_the_dumped_mover_pose() {
    const N: u32 = 30;
    let fixture = FixtureMod::bake(MAP);
    let camera = Camera::of_room(SLIDER);
    let play = |ticks| Run::new(ticks).shots(&[(N - 1, FUSE_VANISH)]);
    let run = play(N).frames([N - 1, N].map(|tick| Frame::large(tick, camera)));
    let Some(run) = fixture.capture(&run) else {
        return;
    };

    let shot = run.at(N, camera);
    let drawn = centroid(&block_pixels(shot, SLIDER))[0];
    let dumped = dumped_block_x(shot, &run.document, "slider");
    let before = dumped_block_x(shot, &fixture.batch(&play(N - 1)), "slider");
    // 8 m/s is 0.13 m a tick, 7 pixels here.
    assert!((dumped - before).abs() > 5.0, "{before} then {dumped}");
    assert!(
        (drawn - dumped).abs() < 2.5,
        "drawn at {drawn}, dumped at {dumped}, a tick before at {before}"
    );

    assert!(run.at(N - 1, camera).hue(Hue::Magenta).len() >= MIN_PIXELS);
    assert!(component(&run.document, "vanishes", "mesh").is_none());
    assert_eq!(
        shot.hue(Hue::Magenta).len(),
        0,
        "a removed actor still draws"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_effects -- --ignored`"]
fn carried_light_follows_its_mover() {
    // The light reaches 48 units and the block travels 64, so a light left at
    // the block's first place would leave the block dark where it ends up.
    const TICKS: u32 = 45;
    let fixture = FixtureMod::bake(MAP);
    let camera = Camera::of_room(CARRIED_LIGHT);
    let run = Run::new(TICKS).frames([0, TICKS].map(|tick| Frame::new(tick, camera)));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    let start = run.at(0, camera);
    let end = run.at(TICKS, camera);
    let from = start.project([128.0, room_y(CARRIED_LIGHT) + 32.0, 56.0])[0];
    let to = dumped_block_x(end, &run.document, "carrier");
    assert!(
        (from - to).abs() > 25.0,
        "the mover travelled: {from} to {to}"
    );
    for (shot, mover) in [(start, from), (end, to)] {
        let pixels = block_pixels(shot, CARRIED_LIGHT);
        assert!(
            pixels.len() >= 20,
            "the block is lit: {} pixels",
            pixels.len()
        );
        let lit = centroid(&pixels)[0];
        assert!((lit - mover).abs() < 5.0, "lit at {lit}, mover at {mover}");
    }
}
