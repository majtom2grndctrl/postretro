// GPU proof of how a capture run draws skinned things: their clips' poses, what
// they hold, and the shadow of a body the player's own view never draws.
// See: docs/agent-runs.md · context/lib/rendering_pipeline.md §7.8

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use scripted_run::actors::{
    ACTOR_X, FUSE_EQUIP, FUSE_SPAWN, GUARD, LATE_SWINGER, PADDLE_PIVOT_Z, SWINGER,
};
use scripted_run::{
    Camera, FixtureMod, Frame, Hue, Run, Shot, Variant, assert_same_pngs, centroid, components,
    map_point, room_y,
};

const MAP: &str = "scripted-run-actors";
/// Fewer pixels than the paddle or a held weapon covers at 160x120.
const MIN_PIXELS: usize = 60;

/// The paddle's pixels in the picture of `room`, and how many of them lie where
/// only the rest pose puts it: out to the right of its pivot. No clip turns it
/// there.
fn paddle(shot: &Shot, room: u32) -> (Vec<[u32; 2]>, usize) {
    // Past the body and the paddle's own half thickness.
    let clear = [ACTOR_X, room_y(room) - 8.0, PADDLE_PIVOT_Z];
    let limit = shot.project(clear)[0];
    let pixels = shot.hue(Hue::Magenta);
    let resting = pixels.iter().filter(|[x, _]| *x as f32 > limit).count();
    (pixels, resting)
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_actors -- --ignored`"]
fn skinned_entity_animates_between_captures() {
    const K: u32 = 5;
    // Quarters of the clip's one-second loop, out and back: whatever phase an
    // actor starts at, two of three poses a quarter apart differ.
    let ticks = [15, 30, 45];
    let fixture = FixtureMod::bake(MAP);
    let run = Run::new(45)
        .shots(&[(K, FUSE_SPAWN)])
        .frames(ticks.map(|tick| Frame::new(tick, Camera::of_room(SWINGER))))
        .frames(ticks.map(|tick| Frame::new(tick, Camera::of_room(LATE_SWINGER))));
    let Some(first) = fixture.capture(&run) else {
        return;
    };
    for (what, room) in [("placed", SWINGER), ("spawned mid-run", LATE_SWINGER)] {
        let poses = ticks.map(|tick| centroid(&paddle(first.room(tick, room), room).0));
        let moved = |from: usize, to: usize| {
            (poses[from][0] - poses[to][0]).hypot(poses[from][1] - poses[to][1])
        };
        let most = moved(0, 1).max(moved(1, 2)).max(moved(0, 2));
        // The 0.8 m paddle's middle swings 0.4 m about its pivot: 12 pixels
        // here, over 90 degrees.
        assert!(most > 3.0, "{what}: the paddle stands still at {poses:?}");
    }
    let second = fixture.capture(&run).expect("the first run's adapter");
    assert_same_pngs(&first, &second, "the same runspec ran twice");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_actors -- --ignored`"]
fn spawned_enemy_draws_its_clip_pose() {
    const K: u32 = 5;
    let fixture = FixtureMod::bake(MAP);
    let camera = Camera::of_room(LATE_SWINGER);
    let run = Run::new(K + 1)
        .shots(&[(K, FUSE_SPAWN)])
        .frames([K, K + 1].map(|tick| Frame::new(tick, camera)));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    let before = run.at(K, camera).hue(Hue::Magenta).len();
    assert_eq!(before, 0, "spawned on tick {K}, so not there yet");
    let (pixels, resting) = paddle(run.at(K + 1, camera), LATE_SWINGER);
    assert!(pixels.len() >= MIN_PIXELS, "{} paddle pixels", pixels.len());
    assert_eq!(resting, 0, "the paddle stands in the rest pose");
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_actors -- --ignored`"]
fn npc_equip_shows_two_ticks_after_the_request() {
    const K: u32 = 15;
    let fixture = FixtureMod::bake(MAP);
    let camera = Camera::of_room(GUARD);
    let run = Run::new(K + 2)
        .shots(&[(K, FUSE_EQUIP)])
        .frames([K + 1, K + 2].map(|tick| Frame::new(tick, camera)));
    let Some(run) = fixture.capture(&run) else {
        return;
    };
    let held = |tick| {
        let shot = run.at(tick, camera);
        (shot.hue(Hue::Red).len(), shot.hue(Hue::Blue).len())
    };
    let (red, blue) = held(K + 1);
    assert!(
        red >= MIN_PIXELS && blue == 0,
        "k+1: {red} red, {blue} blue"
    );
    let (red, blue) = held(K + 2);
    assert!(
        red == 0 && blue >= MIN_PIXELS,
        "k+2: {red} red, {blue} blue"
    );
}

// --- The player's own shadow ----------------------------------------------

const BODY_MAP: &str = "scripted-run-body";
/// Over the player's lane, looking steeply down at it.
const OVERHEAD: Camera = Camera::new([8.0, 128.0, 180.0], -50.0);
/// The spotlight, straight above the lane.
const SPOTLIGHT: [f32; 3] = [112.0, 128.0, 200.0];

/// How bright the floor is where the light throws the shadow of the slab in the
/// player's left hand, against the mirrored spot on their right. The lamp stands
/// over the line between the two, so without a shadow they match.
fn held_slab_shade(shot: &Shot, player: [f32; 3]) -> f32 {
    // The hand's place on the body: 0.7 m out, 1 m up.
    const HAND_OUT: f32 = 27.6;
    const HAND_UP: f32 = 39.4;
    let [light_x, light_y, light_z] = SPOTLIGHT;
    let stretch = light_z / (light_z - HAND_UP);
    let x = light_x + (player[0] - light_x) * stretch;
    let out = HAND_OUT * stretch;
    let left = shot.light_at([x, light_y + out, 0.0])[0];
    let right = shot.light_at([x, light_y - out, 0.0])[0];
    assert!(right > 0.01, "the floor is lit: {right}");
    left / right
}

fn player_point(document: &serde_json::Value) -> [f32; 3] {
    map_point(&document["player"]["position"])
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_actors -- --ignored`"]
fn player_body_shadow_carries_the_held_weapon() {
    // Half way between a full shadow and none; the lamp is the only light on
    // this floor and casts hard shadows.
    const SHADED: f32 = 0.5;
    /// The player walks onto the slab during this tick.
    const K: u32 = 29;

    let fixture = FixtureMod::bake(BODY_MAP);
    let armed = Run::new(0).frames([Frame::new(0, OVERHEAD)]);
    let Some(armed) = fixture.capture(&armed) else {
        return;
    };
    let shade = held_slab_shade(armed.at(0, OVERHEAD), player_point(&armed.document));
    assert!(shade < SHADED, "the spawn weapon throws a shadow: {shade}");

    fixture.set_variant(Variant {
        player_armed: false,
        ..Variant::default()
    });
    let walk = |ticks| {
        let run = Run::new(ticks)
            .walking()
            .frames([Frame::new(ticks, OVERHEAD)]);
        fixture.capture(&run).expect("the first run's adapter")
    };
    for (ticks, held) in [(K, false), (K + 1, true)] {
        let run = walk(ticks);
        let armed = components(&run.document, "inventory")
            .any(|(_, inventory)| !inventory["wieldables"][0].is_null());
        assert_eq!(armed, held, "after {ticks} ticks");
        // The slab on the floor stands ahead of the player, on their own line,
        // so its shadow reaches neither spot.
        let shade = held_slab_shade(run.at(ticks, OVERHEAD), player_point(&run.document));
        assert_eq!(shade < SHADED, held, "after {ticks} ticks: {shade}");
    }
}
