// GPU proof that a capture in isolated mode owes nothing to the ones before it:
// each has the bytes a run with that capture alone writes. Every test also
// proves that the earlier capture left something the later one could show.
// See: context/lib/rendering_pipeline.md §7.3a, §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::actors::{
    ACTOR_X, FUSE_CUT, FUSE_FADE, FUSE_RECUT, HALL, PADDLE_PIVOT_Z, TURNER,
};
use scripted_run::{
    Camera, Eye, FixtureMod, Frame, Hue, Input, MapPoint, Run, Shot, UNIT, View, centroid,
    component, map_point, room_y,
};

const POOLS: &str = "scripted-run-pools";
/// Over the near edge of the right pool of the twin room.
const RIGHT: Camera = Camera::new([8.0, 104.0, 72.0], -35.0);

/// The pixels of `hue` within `reach` of where `point` lands.
fn near(shot: &Shot, hue: Hue, point: MapPoint, reach: f32) -> usize {
    let [x, y] = shot.project(point);
    shot.hue(hue)
        .iter()
        .filter(|pixel| {
            (pixel[0] as f32 - x).abs() <= reach && (pixel[1] as f32 - y).abs() <= reach
        })
        .count()
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_isolated -- --ignored`"]
fn isolated_captures_ignore_residency_history() {
    // 51 m from the twin room.
    const FAR: Camera = Camera::new([2024.0, 512.0, 72.0], -35.0);
    const SIZES: [[u32; 2]; 2] = [[320, 240], [200, 120]];
    // At this quality a pool reflects its room's probe and nothing else. Each
    // point is the image of a lit spot on the far wall, and lies in no other
    // light: the pools are black.
    const QUALITY: &str = "low";
    const IN_TWIN: MapPoint = [280.0, 200.0, -154.0];
    const IN_FAR: MapPoint = [2296.0, 570.0, -104.0];
    /// Of linear light. The dimmer of the two shows 0.05.
    const MIN_LIGHT: f32 = 0.02;
    let fixture = FixtureMod::bake(POOLS);
    let run = Run::new(6).reflection_quality(QUALITY).frames([
        Frame::new(5, RIGHT).sized(SIZES[0]),
        Frame::new(5, FAR).sized(SIZES[1]),
        Frame::new(6, RIGHT).sized(SIZES[0]),
    ]);
    let Some(run) = fixture.capture_isolated(&run) else {
        return;
    };
    for (shot, image) in run.shots.iter().zip([IN_TWIN, IN_FAR, IN_TWIN]) {
        let size: [u32; 2] = shot.image.dimensions().into();
        assert_eq!(size, shot.frame.resolution);
        let reflected = shot.light_at(image)[0];
        assert!(
            reflected > MIN_LIGHT,
            "the pool shows {reflected} of its own probe"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_isolated -- --ignored`"]
fn isolated_capture_drops_planar_and_fog_history() {
    const TICK: u32 = 5;
    // Between the pools, where the left scores 1.12 times the right: enough to
    // be picked, too little to take the pick from a held right one.
    const BETWEEN: Camera = Camera::new([8.0, 204.0, 72.0], -35.0);
    // Where each pool shows the paddle of the actor hung over it. The surfaces
    // lie at -2 and -10.
    const IN_RIGHT: MapPoint = [230.0, 119.0, -143.0];
    const IN_LEFT: MapPoint = [230.0, 311.0, -159.0];
    const REACH: f32 = 28.0;
    /// The smaller of the paddles' images covers 241.
    const MIN_PIXELS: usize = 100;
    let fixture = FixtureMod::bake(POOLS);
    let run = Run::new(TICK)
        .reflection_quality("very_high")
        .frames([RIGHT, BETWEEN].map(|camera| Frame::new(TICK, camera).sized([640, 480])));
    let Some(run) = fixture.capture_isolated(&run) else {
        return;
    };
    let [first, second] = &run.shots[..] else {
        panic!("two captures");
    };
    let mirrored = |shot, point| near(shot, Hue::Magenta, point, REACH);
    let right = mirrored(first, IN_RIGHT);
    assert!(
        right >= MIN_PIXELS,
        "the first mirrors the right pool: {right}"
    );
    let left = mirrored(second, IN_LEFT);
    assert!(
        left >= MIN_PIXELS,
        "the second mirrors the left pool: {left}"
    );
    let held = mirrored(second, IN_RIGHT);
    assert_eq!(held, 0, "the second mirrors the first one's pool");
    // Green fog fills the room behind a door only the first sees through. That
    // the second uploads none of it, no pixel can tell.
    let fogged = [first, second].map(|shot| shot.hue(Hue::Green).len());
    assert!(
        fogged[0] >= MIN_PIXELS && fogged[1] == 0,
        "green pixels: {fogged:?}"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_isolated -- --ignored`"]
fn isolated_far_entity_resamples_its_pose() {
    // The actor this far off takes a new pose on one frame in four, whichever
    // that is, so of the two later captures at least one falls between.
    const FAR_METRES: f32 = 40.0;
    const TICKS: [u32; 3] = [6, 18, 30];
    let camera = Camera {
        // The narrowest a capture may be. The paddle covers about 19 by 6 pixels.
        fov_deg: 60.0,
        ..Camera::new([8.0, room_y(HALL), 40.0], 0.0)
    };
    let fixture = FixtureMod::bake("scripted-run-actors");
    let run =
        Run::new(TICKS[2]).frames(TICKS.map(|tick| Frame::new(tick, camera).sized([640, 480])));
    let Some(run) = fixture.capture_isolated(&run) else {
        return;
    };
    let actor = component(&run.document, "mast", "transform").expect("the hall's mast");
    let ahead = (map_point(&actor["position"])[0] - camera.position[0]) * UNIT;
    assert!(ahead > FAR_METRES, "the actor is {ahead} m off");
    // Every single-capture run samples its own pose, so these are the clip's:
    // 36 degrees apart, which moves the paddle's middle 6 pixels.
    let poses: Vec<[f32; 2]> = run
        .shots
        .iter()
        .map(|shot| centroid(&shot.hue(Hue::Magenta)))
        .collect();
    for pair in poses.windows(2) {
        let moved = (pair[0][0] - pair[1][0]).hypot(pair[0][1] - pair[1][1]);
        assert!(
            moved > 4.0,
            "the pose must change between captures: {poses:?}"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_isolated -- --ignored`"]
fn isolated_override_fogs_at_settled_weight() {
    const TICK: u32 = 100;
    /// Height of the murk's surface, in metres.
    const SURFACE: f32 = -4.0 * UNIT;
    const ABOVE: Camera = Camera::new([8.0, 512.0, 72.0], -35.0);
    /// Fewer than the pool covers.
    const MIN_FOGGED: usize = 2000;
    let fixture = FixtureMod::bake(POOLS);
    let wade = |ticks: u32| {
        Run::new(ticks).input(
            0,
            Input {
                aim: Some([0.0, 0.0, -1.0]),
                forward: true,
                ..Input::default()
            },
        )
    };
    // In at a walk, the player's eye goes under by itself and stays there.
    for ticks in [TICK - 30, TICK] {
        let eye = Eye::of_player(&fixture.batch(&wade(ticks)), 0.0).position[1];
        assert!(eye < SURFACE - 0.1, "tick {ticks}: the eye is at {eye} m");
    }
    let run = wade(TICK).frames([Frame::large(TICK, View::Player), Frame::large(TICK, ABOVE)]);
    let Some(wet) = fixture.capture_isolated(&run) else {
        return;
    };
    assert!(
        !wet.shots[0].hue(Hue::Blue).is_empty(),
        "the player sees the panel under the surface"
    );
    // The player stands on the ledge throughout.
    let dry = Run::new(TICK).frames([Frame::large(TICK, ABOVE)]);
    let dry = fixture.capture(&dry).expect("the first run's adapter");
    // Only the murk's depth fog is red; the bed under it is grey.
    let fogged = dry.shots[0].hue(Hue::Red).len();
    assert!(fogged >= MIN_FOGGED, "{fogged} fogged pixels");
    assert!(
        wet.shots[1].png == dry.shots[0].png,
        "the fog from above depends on where the player's eye has been"
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_isolated -- --ignored`"]
fn isolated_interrupt_uses_the_fallback_clip() {
    // Every fade lasts 60 ticks, and each interrupt comes a fifth of the way
    // into one, so the paddle has just left the pose it fades from.
    const FADE: u32 = 10;
    const CUT: u32 = 22;
    const RECUT: u32 = 34;
    let fixture = FixtureMod::bake("scripted-run-actors");
    let camera = Camera::of_room(TURNER);
    let run = Run::new(40)
        .shots(&[(FADE, FUSE_FADE), (CUT, FUSE_CUT), (RECUT, FUSE_RECUT)])
        .frames([28, 40].map(|tick| Frame::large(tick, camera)));
    let Some(run) = fixture.capture_isolated(&run) else {
        return;
    };
    let angles = [0, 1].map(|index| {
        let shot = &run.shots[index];
        let [x, y] = centroid(&shot.hue(Hue::Magenta));
        let [pivot_x, pivot_y] = shot.project([ACTOR_X, room_y(TURNER), PADDLE_PIVOT_Z]);
        (pivot_y - y).atan2(x - pivot_x).to_degrees()
    });
    // Up is 90, right 0 and left 150. The first cut froze a fifth of the way
    // from up to right, at 72, and a tenth later the paddle is at 80. The
    // second cut froze a fifth of the way from that pose to left, at 88. With
    // the pose gone the engine takes the clip being left, so 150. A tenth
    // later, on the way up, the paddle is at 88 or 144.
    assert!((angles[0] - 80.0).abs() < 12.0, "first capture: {angles:?}");
    assert!(
        (angles[1] - 144.0).abs() < 12.0,
        "second capture: {angles:?}"
    );
}
