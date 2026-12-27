// GPU proof that a video's slow frames leave no trace in what the renderer
// remembers: one view of everything that owes its picture to frames before it, or
// to a clock, shows the same ticks at any factor.
// See: context/lib/rendering_pipeline.md §7.8, §9

#[path = "capture_support/scripted_run/mod.rs"]
#[allow(dead_code)]
mod scripted_run;
#[path = "capture_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::fs;

use serde_json::Value;

use scripted_run::{Camera, FixtureMod, Hue, Part, Run, Shot, UNIT, Video, component, map_point};
use support::workspace_root;

const MAP: &str = "scripted-run-history";
const SIZE: [u32; 2] = [640, 480];
const EYE: Camera = Camera {
    // The narrowest a capture may be, to show the far enemies large.
    fov_deg: 60.0,
    ..Camera::new([8.0, 240.0, 72.0], -6.0)
};
/// Past this many metres an enemy takes a new pose on one tick in `STRIDE`.
const FAR_METRES: f32 = 40.0;
const STRIDE: u32 = 4;

const FAR: Part = Part::new("the far enemy", 240..292, 130..215);
const NEAR: Part = Part::new("the near enemy", 40..210, 130..275);
const FOG: Part = Part::new("the fog", 0..170, 20..128);
const GLOW: Part = Part::new("the glow panel", 270..370, 50..128);
const FLASH: Part = Part::new("the flash", 450..620, 20..135);
/// What moves on every tick of the run below, wherever it shows.
const MOVING: [Part; 8] = [
    FOG,
    GLOW,
    FLASH,
    Part::new("the slider", 400..600, 180..215),
    Part::new("the walking enemy", 293..390, 130..215),
    Part::new("the burst", 200..310, 216..300),
    Part::new("the slider in the right pool", 370..600, 330..480),
    Part::new("the near enemy in the left pool", 40..210, 300..480),
];

/// The ticks of `shots` on which the paddle of the enemy in `part` is not where it
/// was before. The rest of its body never turns.
fn turns(part: &Part, shots: &[Shot]) -> Vec<u32> {
    shots
        .windows(2)
        .filter(|pair| paddle(part, &pair[0]) != paddle(part, &pair[1]))
        .map(|pair| pair[1].frame.tick)
        .collect()
}

fn paddle(part: &Part, shot: &Shot) -> Vec<[u32; 2]> {
    let paddle = part.hue(shot, Hue::Magenta);
    assert!(
        paddle.len() >= 100,
        "{} is {} pixels",
        part.what,
        paddle.len()
    );
    paddle
}

/// The light that `shot` shows in `part`, summed over its pixels and channels.
fn light(part: &Part, shot: &Shot) -> i64 {
    let picture = part.of(shot);
    let channels = picture.pixels().flat_map(|pixel| &pixel.0[..3]);
    channels.map(|channel| i64::from(*channel)).sum()
}

fn recorded(from: u32, to: u32) -> Video {
    Video::default().sized(SIZE).camera(EYE).from(from).to(to)
}

fn run(video: Video, to: u32) -> Run {
    Run::new(to).reflection_quality("very_high").video(video)
}

/// Asserts that play may slow this model's animation by its distance: with hit
/// zones or pose masks it would not.
#[track_caller]
fn assert_plain_rig(model: &str) {
    let path = workspace_root().join(format!("content/dev/models/scripted-run/{model}.gltf"));
    let source = fs::read(path).expect("read the model");
    let document: Value = serde_json::from_slice(&source).expect("a glTF is JSON");
    assert!(document["skins"].is_array(), "{model} has no skeleton");
    for node in document["nodes"].as_array().expect("nodes") {
        for key in ["hitZone", "poseMask"] {
            assert!(node["extras"].get(key).is_none(), "{model}: {node}");
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_history -- --ignored`"]
fn tick_frames_ignore_the_factor() {
    // The far enemy changes state twice inside the span, and the slider turns
    // after it.
    const FROM: u32 = 14;
    const TO: u32 = 40;
    assert_plain_rig("mast");
    let fixture = FixtureMod::bake(MAP);
    let Some(plain) = fixture.take(&run(recorded(FROM, TO), TO)) else {
        return;
    };
    let document: Value = serde_json::from_slice(&plain.dump).expect("the dump is JSON");
    for tag in ["far", "pacer"] {
        let place = component(&document, tag, "transform").expect("an enemy");
        let ahead = (map_point(&place["position"])[0] - EYE.position[0]) * UNIT;
        assert!(ahead > FAR_METRES, "`{tag}` is {ahead} m off");
    }

    // The view holds something of each kind, and none of it rests. The left pool
    // shows an enemy that is still until its own change of state.
    let near = turns(&NEAR, &plain.shots);
    assert!(near[0] < TO - STRIDE, "the near enemy changes state late");
    assert!(
        near.iter().copied().eq(near[0]..=TO),
        "the near enemy turns on ticks {near:?}"
    );
    let [.., in_left_pool] = &MOVING;
    let (awake, moving) = ((near[0] - FROM) as usize, MOVING.len() - 1);
    in_left_pool.assert_moves(&plain.shots[awake..]);
    for part in &MOVING[..moving] {
        part.assert_moves(&plain.shots);
    }
    // The far one turns as its state changes, on a tick the stride skips, and
    // from then on when the stride says so. The second change fades: it turns on
    // every tick of the fade, and rests on the one after, which the stride skips.
    let far = turns(&FAR, &plain.shots);
    let (changed, first_due) = (far[0], far[1]);
    let due = |tick: u32| tick.abs_diff(first_due).is_multiple_of(STRIDE);
    let mut later = far[1..].iter().copied();
    let fade = later.find(|tick| !due(*tick)).expect("a second change");
    let faded = (fade..=TO).find(|tick| !far.contains(tick));
    let fading = fade..faded.expect("the fade ends");
    let turning = |tick: &u32| *tick == changed || due(*tick) || fading.contains(tick);
    assert!(
        !due(changed)
            && fade > first_due + STRIDE
            && far.iter().copied().eq((changed..=TO).filter(turning)),
        "the far enemy turns on ticks {far:?}"
    );

    for factor in [4, 7] {
        let slow = recorded(FROM, TO).slow(FROM, TO, factor);
        let slow = fixture
            .take(&run(slow, TO))
            .expect("the first run's adapter");
        assert_eq!(slow.shots.len() as u32, factor * (TO - FROM) + 1);
        for (plain, slow) in plain.shots.iter().zip(slow.ticks()) {
            let tick = plain.frame.tick;
            assert_eq!(tick, slow.frame.tick);
            // `assert_eq` would print both pictures.
            assert!(
                plain.image == slow.image,
                "tick {tick} shows something else at factor {factor}"
            );
        }
        // Between ticks it holds the pose of the tick before, but while it fades.
        for shot in &slow.shots {
            let tick = shot.frame.tick;
            if fading.contains(&tick) {
                continue;
            }
            assert!(
                paddle(&FAR, shot) == paddle(&FAR, slow.at(tick)),
                "the far enemy turns between ticks after {tick}, at factor {factor}"
            );
        }
        assert!(
            plain.dump == slow.dump,
            "the dump differs at factor {factor}"
        );
    }
}

// What the values are, `cpu_animated_values_move_within_their_ticks` proves.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture,observability --test scripted_run_video_history -- --ignored`"]
fn clocked_flash_fog_and_glow_show_on_every_frame() {
    // Early in the glow's climb, where a quarter of a tick, 1/192 of it, is more
    // than one step of an 8-bit channel.
    const FROM: u32 = 12;
    const TO: u32 = 15;
    let fixture = FixtureMod::bake(MAP);
    let video = recorded(FROM, TO).slow(FROM, TO, 4);
    let Some(take) = fixture.take(&run(video, TO)) else {
        return;
    };
    assert_eq!(take.shots.len(), 13);
    for part in [FLASH, FOG, GLOW] {
        part.assert_moves(&take.shots);
    }
    // The flash fades as it widens. These two only climb, and evenly, give or
    // take the steps of an 8-bit channel.
    for part in [FOG, GLOW] {
        let light: Vec<i64> = take.shots.iter().map(|shot| light(&part, shot)).collect();
        let mean = (light[light.len() - 1] - light[0]) / (light.len() as i64 - 1);
        assert!(
            light
                .windows(2)
                .all(|pair| (1..2 * mean).contains(&(pair[1] - pair[0]))),
            "{} does not climb evenly: {light:?}",
            part.what
        );
    }
}
